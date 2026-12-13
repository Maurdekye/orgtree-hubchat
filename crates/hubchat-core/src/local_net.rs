//! Android 17 (API 37+) Local Network Protection helpers:
//! - LAN-target classifier (literal private/link-local/ULA ranges, `.local`
//!   mDNS hosts, and split-DNS resolved hostnames, excluding Tailscale
//!   `100.64.0.0/10`, `fd7a:115c:a1e0::/48`, `*.ts.net`, and loopback).
//! - Permission state wire enum (`not_needed | granted | can_ask | denied_permanently`).
//! - Pending async request broker (`LocalNetworkBroker`) mirroring `PhotoBroker`.

use std::future::Future;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

/// Runtime state of Android 17's `ACCESS_LOCAL_NETWORK` permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalNetworkPermission {
    NotNeeded,
    Granted,
    CanAsk,
    DeniedPermanently,
}

impl LocalNetworkPermission {
    pub fn parse_raw(raw: &str) -> Self {
        match raw.trim() {
            "granted" => Self::Granted,
            "can_ask" => Self::CanAsk,
            "denied_permanently" => Self::DeniedPermanently,
            _ => Self::NotNeeded,
        }
    }

    pub fn is_blocked(self) -> bool {
        matches!(self, Self::CanAsk | Self::DeniedPermanently)
    }
}

fn normalize_host(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub fn is_tailscale_host(host: &str) -> bool {
    let h = normalize_host(host);
    h.len() > ".ts.net".len() && h.ends_with(".ts.net")
}

fn is_mdns_host(host: &str) -> bool {
    let h = normalize_host(host);
    h.len() > ".local".len() && h.ends_with(".local")
}

fn is_loopback_host(host: &str) -> bool {
    let h = normalize_host(host);
    h == "localhost" || h.ends_with(".localhost")
}

pub fn is_tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            // Tailscale IPv4 CGNAT range: 100.64.0.0/10 (100.64.0.0 - 100.127.255.255).
            a == 100 && (64..=127).contains(&b)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_tailscale_ip(IpAddr::V4(v4));
            }
            let s = v6.segments();
            // Tailscale IPv6 ULA prefix: fd7a:115c:a1e0::/48.
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

pub fn is_local_ip(ip: IpAddr) -> bool {
    if is_tailscale_ip(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_ip(IpAddr::V4(v4));
            }
            if v6.is_loopback() || v6.is_unspecified() {
                return false;
            }
            let s0 = v6.segments()[0];
            // ULA fc00::/7 (excluding Tailscale fd7a:115c:a1e0::/48 above) or link-local fe80::/10.
            (s0 & 0xfe00) == 0xfc00 || (s0 & 0xffc0) == 0xfe80
        }
    }
}

pub fn classify_host_ips(host: &str, ips: &[IpAddr]) -> bool {
    if is_tailscale_host(host) || is_loopback_host(host) {
        return false;
    }
    // If any resolved address is on the Tailscale overlay, treat it as a VPN target, not LAN.
    if ips.iter().any(|ip| is_tailscale_ip(*ip)) {
        return false;
    }
    if is_mdns_host(host) {
        return true;
    }
    ips.iter().any(|ip| is_local_ip(*ip))
}

/// Strip an IPv6 zone identifier (`%...` inside `[...]`, such as `[fe80::1%25wlan0]`)
/// before WHATWG URL parsing, which rejects `%` inside IPv6 host literals.
fn strip_ipv6_zone(with_scheme: &str) -> String {
    let Some(scheme_end) = with_scheme.find("://") else {
        return with_scheme.to_owned();
    };
    let auth_start = scheme_end + 3;
    let rest = &with_scheme[auth_start..];
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..auth_end];
    let Some(open) = auth.find('[') else {
        return with_scheme.to_owned();
    };
    let Some(rel_close) = auth[open..].find(']') else {
        return with_scheme.to_owned();
    };
    let close = open + rel_close;
    let inner = &auth[open + 1..close];
    let Some(pct) = inner.find('%') else {
        return with_scheme.to_owned();
    };
    let mut out = String::with_capacity(with_scheme.len());
    out.push_str(&with_scheme[..auth_start + open + 1]);
    out.push_str(&inner[..pct]);
    out.push_str(&with_scheme[auth_start + close..]);
    out
}

fn extract_host_and_port(input: &str) -> Option<(String, u16)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let sanitized = strip_ipv6_zone(&with_scheme);
    let parsed = url::Url::parse(&sanitized).ok()?;
    let host = parsed.host_str()?.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return None;
    }
    let port = parsed.port_or_known_default().unwrap_or(7371);
    Some((host.to_owned(), port))
}

pub async fn is_local_network_target_with<F, Fut>(input: &str, resolve: F) -> bool
where
    F: FnOnce(String, u16) -> Fut,
    Fut: Future<Output = std::io::Result<Vec<IpAddr>>>,
{
    let Some((host, port)) = extract_host_and_port(input) else {
        return false;
    };
    if is_tailscale_host(&host) || is_loopback_host(&host) {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_local_ip(ip);
    }
    if is_mdns_host(&host) {
        return true;
    }
    match resolve(host.clone(), port).await {
        Ok(ips) => classify_host_ips(&host, &ips),
        Err(_) => false,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn is_local_network_target(input: &str) -> bool {
    is_local_network_target_with(input, |host, port| async move {
        let lookup = tokio::net::lookup_host((host.as_str(), port));
        match tokio::time::timeout(std::time::Duration::from_secs(2), lookup).await {
            Ok(Ok(addrs)) => Ok(addrs.map(|sa| sa.ip()).collect()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "dns timeout")),
        }
    })
    .await
}

#[cfg(target_arch = "wasm32")]
pub async fn is_local_network_target(_input: &str) -> bool {
    false
}

/// Coordinates a single in-flight Android `ACCESS_LOCAL_NETWORK` runtime prompt
/// across the JNI boundary without blocking the calling async task or leaking
/// stale replies after a newer request supersedes an earlier one.
pub struct LocalNetworkBroker {
    next_id: AtomicU64,
    pending: Mutex<Option<(u64, oneshot::Sender<LocalNetworkPermission>)>>,
}

pub struct LocalNetworkGuard<'a> {
    broker: &'a LocalNetworkBroker,
    id: u64,
}

impl Drop for LocalNetworkGuard<'_> {
    fn drop(&mut self) {
        self.broker.clear(self.id);
    }
}

impl LocalNetworkBroker {
    pub const fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            pending: Mutex::new(None),
        }
    }

    pub fn begin(&self) -> (u64, LocalNetworkGuard<'_>, oneshot::Receiver<LocalNetworkPermission>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let prev = self
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .replace((id, tx));
        if let Some((_, old_tx)) = prev {
            let _ = old_tx.send(LocalNetworkPermission::CanAsk);
        }
        (id, LocalNetworkGuard { broker: self, id }, rx)
    }

    pub fn clear(&self, id: u64) {
        let mut slot = self.pending.lock().unwrap_or_else(|p| p.into_inner());
        if slot.as_ref().is_some_and(|(cur, _)| *cur == id) {
            *slot = None;
        }
    }

    pub fn finish(&self, id: u64, raw_state: &str) {
        let tx = {
            let mut slot = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            if slot.as_ref().is_some_and(|(cur, _)| *cur == id) {
                slot.take().map(|(_, tx)| tx)
            } else {
                None
            }
        };
        if let Some(tx) = tx {
            let _ = tx.send(LocalNetworkPermission::parse_raw(raw_state));
        }
    }
}

impl Default for LocalNetworkBroker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::sync::atomic::{AtomicUsize, Ordering as AOrd};
    use std::sync::Arc;

    #[test]
    fn literal_ipv4_local_ranges_and_boundaries() {
        for local in [
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.0.1",
            "192.168.1.200",
            "169.254.0.1",
            "169.254.169.254",
        ] {
            let ip: IpAddr = local.parse().unwrap();
            assert!(is_local_ip(ip), "expected {local} to be local");
        }
        for non_local in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "172.15.255.255",
            "172.32.0.1",
            "192.167.1.1",
            "192.169.1.1",
            "127.0.0.1",
            "127.1.2.3",
            "0.0.0.0",
        ] {
            let ip: IpAddr = non_local.parse().unwrap();
            assert!(!is_local_ip(ip), "expected {non_local} NOT to be local");
        }
    }

    #[test]
    fn literal_ipv6_local_ranges_and_ipv4_mapped() {
        for local in [
            "fc00::1",
            "fd12:3456:789a::1",
            "fd7a:115c:a1e1::1", // non-Tailscale ULA
            "fe80::1",
            "febf::1234",
            "::ffff:192.168.1.200",
            "::ffff:10.0.4.2",
        ] {
            let ip: IpAddr = local.parse().unwrap();
            assert!(is_local_ip(ip), "expected {local} to be local");
        }
        for non_local in [
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:8.8.8.8",
            "2001:4860:4860::8888",
            "2606:2800:220:1:248:1893:25c8:1946",
        ] {
            let ip: IpAddr = non_local.parse().unwrap();
            assert!(!is_local_ip(ip), "expected {non_local} NOT to be local");
        }
    }

    #[test]
    fn tailscale_ranges_and_hosts_are_excluded() {
        for ts_ip in [
            "100.64.0.1",
            "100.101.102.103",
            "100.127.255.254",
            "::ffff:100.101.102.103",
            "fd7a:115c:a1e0::1",
            "fd7a:115c:a1e0:ab12::34",
        ] {
            let ip: IpAddr = ts_ip.parse().unwrap();
            assert!(is_tailscale_ip(ip), "expected {ts_ip} to be Tailscale IP");
            assert!(!is_local_ip(ip), "Tailscale IP {ts_ip} must not classify as LAN");
        }
        // Adjacent non-Tailscale CGNAT neighbors are public, not Tailscale.
        assert!(!is_tailscale_ip(IpAddr::V4(Ipv4Addr::new(100, 63, 255, 255))));
        assert!(!is_tailscale_ip(IpAddr::V4(Ipv4Addr::new(100, 128, 0, 1))));
        // Non-Tailscale ULA prefix.
        assert!(!is_tailscale_ip("fd7a:115c:a1e1::1".parse().unwrap()));

        assert!(is_tailscale_host("work-wsl.tail1234.ts.net"));
        assert!(is_tailscale_host("HOME-PC.TAIL99.TS.NET."));
        assert!(!is_tailscale_host("ts.net"));
        assert!(!is_tailscale_host("notts.net"));
        assert!(!is_tailscale_host("star.neoja.com"));
    }

    #[tokio::test]
    async fn literal_urls_and_mdns_skip_dns_lookup() {
        let calls = Arc::new(AtomicUsize::new(0));
        let make_resolver = |calls: Arc<AtomicUsize>| {
            move |_h: String, _p: u16| async move {
                calls.fetch_add(1, AOrd::SeqCst);
                Ok(vec![])
            }
        };

        assert!(is_local_network_target_with("http://192.168.1.200:7378", make_resolver(calls.clone())).await);
        assert!(is_local_network_target_with("192.168.1.200:7378", make_resolver(calls.clone())).await);
        assert!(is_local_network_target_with("10.0.0.5", make_resolver(calls.clone())).await);
        assert!(is_local_network_target_with("https://[fd12::1]:7371", make_resolver(calls.clone())).await);
        assert!(is_local_network_target_with("http://[fe80::1%25wlan0]:7371", make_resolver(calls.clone())).await);
        assert!(is_local_network_target_with("home-pc.local:7371", make_resolver(calls.clone())).await);
        assert!(is_local_network_target_with("HOME-PC.LOCAL.", make_resolver(calls.clone())).await);

        assert!(!is_local_network_target_with("http://100.101.102.103:7378", make_resolver(calls.clone())).await);
        assert!(!is_local_network_target_with("http://[fd7a:115c:a1e0::1]:7378", make_resolver(calls.clone())).await);
        assert!(!is_local_network_target_with("https://home.tail1234.ts.net", make_resolver(calls.clone())).await);
        assert!(!is_local_network_target_with("http://localhost:7371", make_resolver(calls.clone())).await);
        assert!(!is_local_network_target_with("http://127.0.0.1:7371", make_resolver(calls.clone())).await);
        assert!(!is_local_network_target_with("https://1.1.1.1", make_resolver(calls.clone())).await);
        assert!(!is_local_network_target_with("", make_resolver(calls.clone())).await);

        assert_eq!(calls.load(AOrd::SeqCst), 0, "literal IPs, .local, localhost, and .ts.net must not invoke DNS");
    }

    #[tokio::test]
    async fn resolved_split_dns_hostnames_classify_correctly() {
        // Split-DNS hostname resolving to RFC 1918 LAN IP (the exact reported star.neoja.com:7378 case).
        let is_lan = is_local_network_target_with("star.neoja.com:7378", |host, port| async move {
            assert_eq!(host, "star.neoja.com");
            assert_eq!(port, 7378);
            Ok(vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 200))])
        })
        .await;
        assert!(is_lan, "split-DNS host resolving to 192.168.1.200 must classify as LAN");

        // Split-DNS HTTPS host with bare port (defaults to 443).
        let is_lan_https = is_local_network_target_with("https://hub.office.internal", |host, port| async move {
            assert_eq!(host, "hub.office.internal");
            assert_eq!(port, 443);
            Ok(vec![
                IpAddr::V4(Ipv4Addr::new(10, 0, 4, 2)),
                IpAddr::V6("fd12::2".parse::<Ipv6Addr>().unwrap()),
            ])
        })
        .await;
        assert!(is_lan_https);

        // Tailscale MagicDNS short hostname (the exact reported work-wsl:7378 case) -> excluded!
        let is_ts = is_local_network_target_with("http://work-wsl:7378", |host, port| async move {
            assert_eq!(host, "work-wsl");
            assert_eq!(port, 7378);
            Ok(vec![
                IpAddr::V4(Ipv4Addr::new(100, 101, 102, 103)),
                IpAddr::V6("fd7a:115c:a1e0::1".parse::<Ipv6Addr>().unwrap()),
            ])
        })
        .await;
        assert!(!is_ts, "MagicDNS host resolving to Tailscale 100.64/10 + fd7a::/48 must be excluded");

        // Hybrid resolution containing a Tailscale IP alongside a LAN IP stays excluded (VPN path).
        let is_hybrid = is_local_network_target_with("hybrid.internal:7371", |_, _| async {
            Ok(vec![
                IpAddr::V4(Ipv4Addr::new(100, 64, 0, 9)),
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 200)),
            ])
        })
        .await;
        assert!(!is_hybrid);

        // Public host stays false.
        let is_pub = is_local_network_target_with("https://hub.example.com", |_, _| async {
            Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
        })
        .await;
        assert!(!is_pub);

        // DNS failure / NXDOMAIN returns false (never falsely blocks).
        let is_err = is_local_network_target_with("missing.invalid:7371", |_, _| async {
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "nxdomain"))
        })
        .await;
        assert!(!is_err);
    }

    #[test]
    fn permission_wire_parsing_and_blocked_flag() {
        assert_eq!(LocalNetworkPermission::parse_raw("not_needed"), LocalNetworkPermission::NotNeeded);
        assert_eq!(LocalNetworkPermission::parse_raw("granted"), LocalNetworkPermission::Granted);
        assert_eq!(LocalNetworkPermission::parse_raw("can_ask"), LocalNetworkPermission::CanAsk);
        assert_eq!(LocalNetworkPermission::parse_raw("denied_permanently"), LocalNetworkPermission::DeniedPermanently);
        assert_eq!(LocalNetworkPermission::parse_raw("unexpected"), LocalNetworkPermission::NotNeeded);

        assert!(!LocalNetworkPermission::NotNeeded.is_blocked());
        assert!(!LocalNetworkPermission::Granted.is_blocked());
        assert!(LocalNetworkPermission::CanAsk.is_blocked());
        assert!(LocalNetworkPermission::DeniedPermanently.is_blocked());
    }

    #[tokio::test]
    async fn broker_delivers_states_supersedes_old_and_ignores_stale() {
        let broker = LocalNetworkBroker::new();
        let (id1, _g1, rx1) = broker.begin();
        broker.finish(id1, "granted");
        assert_eq!(rx1.await.unwrap(), LocalNetworkPermission::Granted);

        let (id2, _g2, rx2) = broker.begin();
        let (id3, _g3, rx3) = broker.begin();
        // Superseding resolves the abandoned waiter so it cannot wedge.
        assert_eq!(rx2.await.unwrap(), LocalNetworkPermission::CanAsk);
        // Stale finish for id2 must not resolve id3.
        broker.finish(id2, "granted");
        broker.finish(id3, "denied_permanently");
        assert_eq!(rx3.await.unwrap(), LocalNetworkPermission::DeniedPermanently);
    }
}

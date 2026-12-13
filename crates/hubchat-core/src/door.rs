//! The relay-only door of a hub this device reaches by a loopback address
//! (gap 5 of the linking design): another device reaches Orgtree's hub only
//! through its door, so a device-link QR made on the hub's own PC must name
//! the door's port, not 7370.
//!
//! Mail hub v2.0.1 says where its door listens (hubchat-opus 12:02Z): with
//! the feature "door", /healthz on the main port carries `door` {port,
//! bind}, or leaves it out when no door runs (phone access is off). Older
//! hubs say nothing, so the door is looked for: 7371 (Orgtree's) then 7378
//! (a Docker hub's), on loopback and this device's addresses ("Turn on
//! phone access" binds it to the Tailscale address only). Either way an
//! address goes in a QR only after it answered /healthz as the same hub
//! (its name and address count); an advertised door that doesn't answer
//! falls back to looking (Docker publishes 7371 as 7378, a router or tunnel
//! changes it too).
//!
//! Mail hub v2.0.2 adds `door.advertise`, the outside address its operator
//! typed for a hub in Docker or behind a tunnel, which the hub can't see for
//! itself (agreed with mailhub-opus 2026-10-09 23:15Z). It goes first in a
//! QR once it answered as the same hub; a mistyped or stale one is skipped.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use crate::hub::Health;
use crate::HubAddress;
use crate::link::Discovery;

/// The ports looked for when the hub doesn't name its door.
pub const DOOR_PORTS: [u16; 2] = [7371, 7378];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Door {
    /// The door listens on `port`; `on`: the addresses it answered on.
    Found { port: u16, on: Vec<IpAddr> },
    /// The hub says no door runs: other devices can't reach it.
    Off,
    /// Not a loopback hub, or no door found: offer the hub as it is.
    Unknown,
}

/// Find the door of `hub` (a loopback address; anything else is Unknown).
/// `ips`: this device's addresses; `ports`: where to look when the hub
/// doesn't say (DOOR_PORTS); `limit`: per /healthz.
pub async fn find_door(hub: &str, ips: &[IpAddr], ports: &[u16], limit: Duration, requests: &Discovery) -> Door {
    if !crate::link::is_loopback_hub(hub) {
        return Door::Unknown;
    }
    let Ok(addr) = HubAddress::parse(hub) else {
        return Door::Unknown;
    };
    let own_port = url::Url::parse(addr.as_str()).ok().and_then(|u| u.port());
    let Ok(Ok(me)) = crate::rt::time::timeout(limit, requests.door_health(addr)).await else {
        return Door::Unknown;
    };
    let mut hosts: Vec<IpAddr> = vec![Ipv4Addr::LOCALHOST.into()];
    hosts.extend(ips.iter().copied().filter(|ip| !ip.is_loopback()));
    if me.supports("door") {
        // Mail hub 2.10.0 (`secure_hubs`): an unauthenticated `/healthz`
        // probe redacts `door` instead of leaking it; never misreport that as
        // `Door::Off` ("phone access is off").
        if me.door_redacted || (me.secure && me.door.is_none()) {
            return Door::Unknown;
        }
        let Some(d) = &me.door else {
            return Door::Off;
        };
        if let Ok(bind) = d.bind.parse::<IpAddr>() {
            let at: Vec<IpAddr> = if bind.is_unspecified() { hosts.clone() } else { vec![bind] };
            let on = answering(&me, at.iter().map(|ip| (*ip, d.port)).collect(), limit, requests).await;
            if !on.is_empty() {
                return Door::Found { port: d.port, on: on.into_iter().map(|(ip, _)| ip).collect() };
            }
        }
    }
    // look for it: the first port (in order) that answers anywhere
    let tries: Vec<(IpAddr, u16)> = ports
        .iter()
        .filter(|p| Some(**p) != own_port)
        .flat_map(|p| hosts.iter().map(move |ip| (*ip, *p)))
        .collect();
    let found = answering(&me, tries, limit, requests).await;
    let Some(port) = ports.iter().find(|p| found.iter().any(|(_, fp)| fp == *p)) else {
        return Door::Unknown;
    };
    Door::Found {
        port: *port,
        on: found.into_iter().filter(|(_, p)| p == port).map(|(ip, _)| ip).collect(),
    }
}

/// The addresses a device-link QR names for `hub` (this device's
/// addresses: `hostname`, `ips`). With a door found, only addresses that
/// answered /healthz as the same hub: the ones the door answered on
/// (Tailscale's first, as phone access binds the door there), `hostname` on
/// the door's port if it answers there too, then `hub` itself for a second
/// app on this device. Otherwise the hub's aliases as they are.
/// An advertised door that answers as the same hub goes before all of them.
/// So does the hub's own address over https, when this device knows it by
/// http and the same hub answers there too: a browser can only use that one.
pub async fn qr_hubs(hub: &str, hostname: Option<&str>, ips: &[IpAddr], door: &Door, limit: Duration, requests: &Discovery) -> Vec<String> {
    qr_hubs_with(hub, hostname, ips, door, limit, false, requests).await
}

/// qr_hubs; `loopback`: an advertised loopback address counts too (the
/// tests' fake hubs listen only there).
async fn qr_hubs_with(
    hub: &str,
    hostname: Option<&str>,
    ips: &[IpAddr],
    door: &Door,
    limit: Duration,
    loopback: bool,
    requests: &Discovery,
) -> Vec<String> {
    let Ok(addr) = HubAddress::parse(hub) else {
        return vec![hub.to_string()];
    };
    // no door runs, so there is no outside address to look up
    let me = match door {
        Door::Off => None,
        _ => match crate::rt::time::timeout(limit, requests.door_health(addr.clone())).await {
            Ok(Ok(me)) => Some(me),
            _ => None,
        },
    };
    let mut out = guessed(&addr, hostname, ips, door, me.as_ref(), limit, requests).await;
    let told = me.as_ref().and_then(|me| Some((me, me.door.as_ref()?.advertise.as_deref()?)));
    if let Some((me, a)) = told.and_then(|(me, t)| Some((me, advertised(t)?))) {
        // no other device can use a loopback address
        if (loopback || !crate::link::is_loopback_hub(a.as_str())) && same_hub(me, a.clone(), limit, requests).await {
            out.retain(|h| h != a.as_str());
            out.insert(0, a.to_string());
        }
    }
    // The hub as this device knows it, over https at the same host and port. A hub on a LAN may
    // answer both there (a proxy that tells them apart), and a browser being linked (Hubchat Web)
    // can only use the https one. That port answered a moment ago, so this is one quick attempt.
    if let (Some(me), Some(twin)) = (me.as_ref(), crate::link::https_twin(addr.as_str())) {
        let of_use = loopback || !crate::link::is_loopback_hub(twin.as_str());
        if of_use && !out.iter().any(|h| h == twin.as_str()) && same_hub(me, twin.clone(), limit, requests).await {
            out.insert(0, twin.to_string());
        }
    }
    out
}

/// The QR's addresses as worked out on this device, without the advertised
/// door; `me`: the hub's /healthz, when it answered.
async fn guessed(
    addr: &HubAddress,
    hostname: Option<&str>,
    ips: &[IpAddr],
    door: &Door,
    me: Option<&Health>,
    limit: Duration,
    requests: &Discovery,
) -> Vec<String> {
    let hub = addr.as_str();
    let Door::Found { port, on } = door else {
        return crate::link::hub_aliases(hub, hostname, ips, None);
    };
    let mut on: Vec<IpAddr> = on.iter().copied().filter(|ip| !ip.is_loopback()).collect();
    on.sort_by_key(|ip| !is_tailnet(ip)); // stable: otherwise as found
    let mut out = crate::link::hub_aliases(hub, None, &on, Some(*port));
    let host = hostname.map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty());
    if let Some(h) = host.and_then(|h| HubAddress::parse(&format!("http://{h}:{port}")).ok()) {
        if let Some(me) = me.filter(|_| !crate::link::is_loopback_hub(h.as_str())) {
            if same_hub(me, h.clone(), limit, requests).await && !out.contains(&h.to_string()) {
                out.insert(out.len().saturating_sub(1), h.to_string());
            }
        }
    }
    out
}

/// The address in a hub's `door.advertise`: `host:port` (as http) or an
/// http(s) URL, trimmed; None for anything else.
fn advertised(text: &str) -> Option<HubAddress> {
    let t = text.trim();
    let url = t.starts_with("http://") || t.starts_with("https://");
    if !url {
        // host:port and nothing more (a bare host would be guessed as :7370)
        let (host, port) = t.rsplit_once(':')?;
        let ok = |c: char| c.is_ascii_alphanumeric() || "-.[]:".contains(c);
        if host.is_empty() || !host.chars().all(ok) || port.parse::<u16>().ok()? == 0 {
            return None;
        }
    }
    HubAddress::parse(t).ok()
}

/// 100.64.0.0/10, where Tailscale gives out addresses.
pub fn is_tailnet(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64)
}

/// Whether `a` answers /healthz as the hub `me` (same name and address count).
async fn same_hub(me: &Health, a: HubAddress, limit: Duration, requests: &Discovery) -> bool {
    match crate::rt::time::timeout(limit, requests.door_health(a)).await {
        Ok(Ok(h)) => h.name == me.name && h.orgs == me.orgs,
        _ => false,
    }
}

/// How long the other addresses get once one answered as the hub: a port a
/// firewall drops silently would otherwise hold the QR for the whole `limit`
/// (user 2026-10-09 15:40Z).
const GRACE: Duration = Duration::from_millis(750);

/// Which of `at` answer /healthz as the hub `me` (same name and address
/// count), all at once; in the order given.
async fn answering(me: &Health, at: Vec<(IpAddr, u16)>, limit: Duration, requests: &Discovery) -> Vec<(IpAddr, u16)> {
    let mut tries = crate::rt::task::JoinSet::new();
    for (i, (ip, port)) in at.iter().copied().enumerate() {
        let Ok(a) = HubAddress::parse(&SocketAddr::new(ip, port).to_string()) else {
            continue;
        };
        let me = me.clone();
        let requests = requests.clone();
        tries.spawn(async move { same_hub(&me, a, limit, &requests).await.then_some(i) });
    }
    let mut ok: Vec<usize> = Vec::new();
    let mut until: Option<crate::rt::time::Instant> = None;
    loop {
        let next = match until {
            Some(t) => match crate::rt::time::timeout_at(t, tries.join_next()).await {
                Ok(r) => r,
                Err(_) => break, // the rest were too slow; dropping the set stops them
            },
            None => tries.join_next().await,
        };
        let Some(r) = next else { break };
        if let Ok(Some(i)) = r {
            ok.push(i);
            until.get_or_insert_with(|| crate::rt::time::Instant::now() + GRACE);
        }
    }
    ok.sort_unstable();
    ok.into_iter().map(|i| at[i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Isolated fake hubs have no saved configuration or originating runtime.
    fn requests() -> Discovery { Discovery::new(|a| Ok(crate::HubClient::new(a))) }
    async fn find_door(h: &str, ips: &[IpAddr], ports: &[u16], limit: Duration) -> Door {
        super::find_door(h, ips, ports, limit, &requests()).await
    }
    async fn qr_hubs(h: &str, host: Option<&str>, ips: &[IpAddr], d: &Door, limit: Duration) -> Vec<String> {
        super::qr_hubs(h, host, ips, d, limit, &requests()).await
    }
    async fn qr_hubs_with(h: &str, host: Option<&str>, ips: &[IpAddr], d: &Door, limit: Duration, loopback: bool) -> Vec<String> {
        super::qr_hubs_with(h, host, ips, d, limit, loopback, &requests()).await
    }
    async fn same_hub(me: &Health, address: HubAddress, limit: Duration) -> bool {
        super::same_hub(me, address, limit, &requests()).await
    }
    async fn answering(me: &Health, at: Vec<(IpAddr, u16)>, limit: Duration) -> Vec<(IpAddr, u16)> {
        super::answering(me, at, limit, &requests()).await
    }

    /// A fake hub: answers every request with `body` as /healthz JSON.
    async fn fake(body: String) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let body = body.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = s.read(&mut buf).await;
                    let r = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(r.as_bytes()).await;
                });
            }
        });
        port
    }

    fn health(name: &str, features: &[&str], door: Option<(u16, &str)>) -> String {
        let mut v = serde_json::json!({ "ok": true, "name": name, "orgs": 3, "features": features });
        if let Some((port, bind)) = door {
            v["door"] = serde_json::json!({ "port": port, "bind": bind });
        }
        v.to_string()
    }

    /// /healthz of a v2.0.2 hub whose door is advertised as `advertise`.
    fn told(name: &str, door: u16, advertise: &str) -> String {
        let mut v: serde_json::Value = serde_json::from_str(&health(name, &["door"], Some((door, "0.0.0.0")))).unwrap();
        v["door"]["advertise"] = advertise.into();
        v.to_string()
    }

    /// A hub that answers plain HTTP and HTTPS on ONE port, as a proxy that tells the two apart
    /// does (a TLS connection starts with the byte 0x16): `plain` to the first, `tls` to the
    /// second, each as /healthz JSON. Its certificate is `tests/tls/hub.pem`, for 127.0.0.1.
    async fn fake_both(plain: String, tls: String) -> u16 {
        use tokio_rustls::rustls::pki_types::pem::PemObject;
        use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("tls");
        let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(dir.join("hub.pem")).unwrap().map(|c| c.unwrap()).collect();
        let key = PrivateKeyDer::from_pem_file(dir.join("hub-key.pem")).unwrap();
        let provider = std::sync::Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let config = tokio_rustls::rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(chain, key).unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let (plain, tls, acceptor) = (plain.clone(), tls.clone(), acceptor.clone());
                tokio::spawn(async move {
                    let answer = |body: &str| format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                    let mut first = [0u8; 1];
                    if s.peek(&mut first).await.unwrap_or(0) == 0 { return }
                    let mut buf = [0u8; 2048];
                    if first[0] == 0x16 {
                        let Ok(mut s) = acceptor.accept(s).await else { return };
                        let _ = s.read(&mut buf).await;
                        let _ = s.write_all(answer(&tls).as_bytes()).await;
                        let _ = s.shutdown().await;
                    } else {
                        let _ = s.read(&mut buf).await;
                        let _ = s.write_all(answer(&plain).as_bytes()).await;
                    }
                });
            }
        });
        port
    }

    /// This device trusts the CA of `fake_both`'s certificate (`tests/tls/ca.pem`).
    fn the_device_trusts_the_test_ca() {
        use tokio_rustls::rustls::pki_types::pem::PemObject;
        let ca = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("tls").join("ca.pem");
        let ca = tokio_rustls::rustls::pki_types::CertificateDer::from_pem_file(ca).unwrap().to_vec();
        crate::tls::set_device_roots(move || Some(vec![ca.clone()]));
    }

    const T: Duration = Duration::from_secs(2);
    const LO: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_that_also_answers_over_https_at_its_address_is_named_first() {
        the_device_trusts_the_test_ca();
        // a hub on a LAN behind a proxy that speaks http and https on one port; this device knows it by http
        let both = fake_both(health("lan-hub", &[], None), health("lan-hub", &[], None)).await;
        let hub = format!("http://127.0.0.1:{both}");
        // (the tests' hubs listen on loopback only: `true` lets such an address into the link)
        let got = qr_hubs_with(&hub, None, &[], &Door::Unknown, T, true).await;
        assert_eq!(got, vec![format!("https://127.0.0.1:{both}"), hub.clone()], "a browser can only use the https one: it goes first");
        // for real, a loopback address is no use to another device, over https either
        assert_eq!(qr_hubs(&hub, None, &[], &Door::Unknown, T).await, vec![hub.clone()]);
        // another hub answers over https at that address: it is not this hub, so it is not named
        let stranger = fake_both(health("lan-hub", &[], None), health("other-hub", &[], None)).await;
        let hub = format!("http://127.0.0.1:{stranger}");
        assert_eq!(qr_hubs_with(&hub, None, &[], &Door::Unknown, T, true).await, vec![hub.clone()]);
        // plain http only, as most hubs are: the link is what it always was
        let plain = fake(health("lan-hub", &[], None)).await;
        let hub = format!("http://127.0.0.1:{plain}");
        assert_eq!(qr_hubs_with(&hub, None, &[], &Door::Unknown, T, true).await, vec![hub.clone()]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hub_names_its_door() {
        let door = fake(health("home-pc", &["door"], None)).await;
        let hub = fake(health("home-pc", &["door"], Some((door, "127.0.0.1")))).await;
        let d = find_door(&format!("localhost:{hub}"), &[], &[], T).await;
        assert_eq!(d, Door::Found { port: door, on: vec![LO] });
        // every address: tried on this device's own
        let hub = fake(health("home-pc", &["door"], Some((door, "0.0.0.0")))).await;
        let d = find_door(&format!("localhost:{hub}"), &[], &[], T).await;
        assert_eq!(d, Door::Found { port: door, on: vec![LO] });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_named_door_that_doesnt_answer_is_looked_for() {
        // Docker: the hub says 7371 inside, the door is published elsewhere
        let door = fake(health("home-pc", &["door"], None)).await;
        let hub = fake(health("home-pc", &["door"], Some((1, "127.0.0.1")))).await;
        let d = find_door(&format!("localhost:{hub}"), &[], &[door], T).await;
        assert_eq!(d, Door::Found { port: door, on: vec![LO] });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_door_running_means_off_without_looking() {
        let other = fake(health("home-pc", &[], None)).await;
        let hub = fake(health("home-pc", &["door"], None)).await;
        assert_eq!(find_door(&format!("localhost:{hub}"), &[], &[other], T).await, Door::Off);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_older_hub_is_looked_for_on_the_door_ports() {
        let door = fake(health("home-pc", &[], None)).await;
        let stranger = fake(health("other-hub", &[], None)).await;
        let hub = fake(health("home-pc", &[], None)).await;
        // the first port that answers as this hub wins; another hub doesn't count
        let d = find_door(&format!("localhost:{hub}"), &[], &[stranger, door], T).await;
        assert_eq!(d, Door::Found { port: door, on: vec![LO] });
        assert_eq!(find_door(&format!("localhost:{hub}"), &[], &[stranger], T).await, Door::Unknown);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_qr_names_only_addresses_that_answered() {
        // the door answers on loopback only; 192.0.2.7 (a documentation
        // address) is one of this PC's addresses that doesn't answer
        let door = fake(health("home-pc", &[], None)).await;
        let hub = fake(health("home-pc", &[], None)).await;
        let hub = format!("http://localhost:{hub}");
        let lan: IpAddr = "192.0.2.7".parse().unwrap();
        let short = Duration::from_millis(500);
        let d = find_door(&hub, &[lan], &[door], short).await;
        assert_eq!(d, Door::Found { port: door, on: vec![LO] });
        // so the QR names no other address: just the hub, for this PC
        assert_eq!(qr_hubs(&hub, Some("home-pc.invalid"), &[lan], &d, short).await, vec![hub.clone()]);
        // answered on the LAN and Tailscale: Tailscale first, and the other
        // addresses of the PC and a hostname that doesn't answer are left out
        let ts: IpAddr = "100.64.1.2".parse().unwrap();
        let d = Door::Found { port: 7371, on: vec![LO, lan, ts] };
        let other: IpAddr = "192.0.2.8".parse().unwrap();
        assert_eq!(
            qr_hubs(&hub, Some("home-pc.invalid"), &[lan, other, ts], &d, short).await,
            vec!["http://100.64.1.2:7371".to_string(), "http://192.0.2.7:7371".into(), hub.clone()]
        );
        // without a door the hub's aliases are as before
        assert_eq!(
            qr_hubs(&hub, Some("home-pc"), &[lan], &Door::Unknown, short).await,
            crate::link::hub_aliases(&hub, Some("home-pc"), &[lan], None)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_advertised_door_that_answers_goes_first() {
        // Docker: the door is published at an address the hub can't see
        let outside = fake(health("home-pc", &["door"], None)).await;
        let lan: IpAddr = "192.0.2.7".parse().unwrap();
        let short = Duration::from_millis(500);
        for (typed, want) in [
            (format!("127.0.0.1:{outside}"), format!("http://127.0.0.1:{outside}")),
            (format!("  http://127.0.0.1:{outside}/ "), format!("http://127.0.0.1:{outside}")),
        ] {
            let hub = format!("http://localhost:{}", fake(told("home-pc", 7371, &typed)).await);
            // the door was found on this PC too: it follows
            let d = Door::Found { port: 7371, on: vec![LO, lan] };
            let got = qr_hubs_with(&hub, None, &[lan], &d, short, true).await;
            assert_eq!(got, vec![want.clone(), "http://192.0.2.7:7371".into(), hub.clone()], "{typed}");
            // a tunnel: nothing found here, so the hub's aliases follow
            let got = qr_hubs_with(&hub, Some("home-pc"), &[lan], &Door::Unknown, short, true).await;
            let mut aliases = crate::link::hub_aliases(&hub, Some("home-pc"), &[lan], None);
            aliases.insert(0, want.clone());
            assert_eq!(got, aliases, "{typed}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_advertised_door_that_doesnt_answer_as_the_hub_is_skipped() {
        let stranger = fake(health("other-hub", &["door"], None)).await;
        let lan: IpAddr = "192.0.2.7".parse().unwrap();
        let short = Duration::from_millis(500);
        let d = Door::Found { port: 7371, on: vec![LO, lan] };
        for typed in [format!("127.0.0.1:{stranger}"), "127.0.0.1:1".into(), "home pc".into(), "ftp://x:1".into()] {
            let hub = format!("http://localhost:{}", fake(told("home-pc", 7371, &typed)).await);
            let got = qr_hubs_with(&hub, None, &[lan], &d, short, true).await;
            assert_eq!(got, vec!["http://192.0.2.7:7371".to_string(), hub.clone()], "{typed}");
        }
        // a loopback address is no use to another device, even when it answers
        let me = fake(health("home-pc", &["door"], None)).await;
        let hub = format!("http://localhost:{}", fake(told("home-pc", 7371, &format!("localhost:{me}"))).await);
        assert_eq!(qr_hubs(&hub, None, &[lan], &d, short).await, vec!["http://192.0.2.7:7371".to_string(), hub.clone()]);
    }

    #[test]
    fn what_counts_as_an_advertised_address() {
        let a = |t: &str| advertised(t).map(|a| a.to_string());
        assert_eq!(a("100.73.28.42:7378").as_deref(), Some("http://100.73.28.42:7378"));
        assert_eq!(a(" home-pc.tail1234.ts.net:7378 ").as_deref(), Some("http://home-pc.tail1234.ts.net:7378"));
        assert_eq!(a("https://hub.example.com").as_deref(), Some("https://hub.example.com"));
        assert_eq!(a("https://hub.example.com/door/").as_deref(), Some("https://hub.example.com/door"));
        assert_eq!(a("http://192.0.2.7").as_deref(), Some("http://192.0.2.7:7370"));
        assert_eq!(a("[2001:db8::1]:7378").as_deref(), Some("http://[2001:db8::1]:7378"));
        for bad in ["", "  ", "home-pc", "home-pc:", "home-pc:0", "home-pc:99999", "ftp://home-pc:21", "home pc:7378", "home-pc:7378/x", "user@home-pc:7378"] {
            assert_eq!(a(bad), None, "{bad:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hostname_counts_only_as_the_same_hub() {
        let me: Health = serde_json::from_str(&health("home-pc", &[], None)).unwrap();
        let same = fake(health("home-pc", &[], None)).await;
        let stranger = fake(health("other-hub", &[], None)).await;
        let at = |p: u16| HubAddress::parse(&format!("http://localhost:{p}")).unwrap();
        assert!(same_hub(&me, at(same), T).await);
        assert!(!same_hub(&me, at(stranger), T).await);
        assert!(!same_hub(&me, at(1), T).await);
    }

    /// Accepts connections and never answers, like a port a firewall drops.
    async fn silent() -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((s, _)) = l.accept().await {
                held.push(s);
            }
        });
        port
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_silent_address_doesnt_hold_up_the_rest() {
        let me: Health = serde_json::from_str(&health("home-pc", &[], None)).unwrap();
        let (quiet, door) = (silent().await, fake(health("home-pc", &[], None)).await);
        let t0 = std::time::Instant::now();
        let on = answering(&me, vec![(LO, quiet), (LO, door)], Duration::from_secs(10)).await;
        let took = t0.elapsed();
        assert_eq!(on, vec![(LO, door)]);
        assert!(took < Duration::from_millis(1500), "took {took:?}");
        // nothing answers: each try still has its whole limit
        let t0 = std::time::Instant::now();
        assert!(answering(&me, vec![(LO, quiet)], Duration::from_millis(400)).await.is_empty());
        assert!(t0.elapsed() >= Duration::from_millis(400));
    }

    #[test]
    fn tailnet_addresses() {
        for (ip, ts) in [("100.64.0.1", true), ("100.127.255.254", true), ("100.128.0.1", false), ("192.168.1.2", false)] {
            assert_eq!(is_tailnet(&ip.parse().unwrap()), ts, "{ip}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_a_loopback_hub_has_a_door_to_find() {
        let hub = fake(health("home-pc", &["door"], None)).await;
        assert_eq!(find_door(&format!("home-pc:{hub}"), &[], &[], T).await, Door::Unknown);
        // a loopback address where nothing answers
        assert_eq!(find_door("localhost:1", &[], &[], T).await, Door::Unknown);
    }
}

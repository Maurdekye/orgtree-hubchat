//! Red-first integration tests for Hubchat 1.8.1 one-step `.mailhub-invite` files:
//! - Canonical v1 parser (with `hubs`, singular `hub`, address-less, legacy 2.10.0
//!   admin `--json`, >16 KiB rejection, future version error, URL hygiene, `Debug`
//!   secret redaction).
//! - `Engine::accept_hub_invite_file` one-step join (new hub, already-connected &
//!   disabled re-enable without duplicating, `webpush.said.<url>` invalidation,
//!   `hub_id` mismatch refusal before redeem, address-less wrong-hub refusal without
//!   spending, `allow_http = false` Web HTTPS gate, and redirect refusal on redeem).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::Profile;
use hubchat_core::invite_file::{is_invite_name, InviteFile, InviteKind, MAX_INVITE_FILE_BYTES};
use hubchat_core::store::Store;
use hubchat_core::Identity;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct TestHost {
    events: Mutex<Vec<Event>>,
    downloads: PathBuf,
}

impl Host for TestHost {
    fn event(&self, ev: Event) {
        self.events.lock().unwrap().push(ev);
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.downloads.clone()
    }
}

fn make_engine(dir: &std::path::Path) -> (Arc<Engine>, Arc<Store>) {
    let host = Arc::new(TestHost {
        events: Mutex::new(Vec::new()),
        downloads: dir.join("dl"),
    });
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alex").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let profile = Profile {
        kind: "person".into(),
        org_name: "Alex".into(),
        username: "alex".into(),
        blurb: String::new(),
    };
    (Engine::new(store.clone(), me, profile, host), store)
}

async fn read_http(stream: &mut tokio::net::TcpStream) -> (String, String, String, String) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new(), String::new(), String::new());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let content_len: usize = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.eq_ignore_ascii_case("content-length") {
                v.trim().parse().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_len {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
    let first = head.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    (method, path, head, body)
}

#[test]
fn an_invite_file_is_known_by_its_name_in_any_letter_case() {
    assert!(is_invite_name("office.mailhub-invite") && is_invite_name("Office.MailHub-Invite "));
    assert_eq!(["a.mailhub-invite", "a.Org-Invite", "a.orgtree-invite ", "a.org-invite.txt", "org-invite"].map(InviteKind::of), [Some(InviteKind::Hub), Some(InviteKind::Org), Some(InviteKind::Full), None, None]);
    assert!(!is_invite_name("office.json") && !is_invite_name("office.mailhub-invite.txt") && !is_invite_name("mailhub-invite"));
}

#[test]
fn invite_file_parser_accepts_canonical_addressless_legacy_and_redacts_debug() {
    let canonical = r#"{
        "format": "orgtree-mailhub-invite",
        "version": 1,
        "invite": "mhi1_supersecretinvitecode123456",
        "hubs": ["https://mailhub.example.test/", "http://10.0.0.5:7370"],
        "hub_name": "Work Hub",
        "hub_id": "hub-work-001",
        "label": "Alex phone",
        "expires_at": "2027-01-01T00:00:00Z"
    }"#;
    let parsed = InviteFile::parse(canonical).expect("canonical v1");
    assert_eq!(parsed.version, 1);
    assert_eq!(parsed.invite, "mhi1_supersecretinvitecode123456");
    assert_eq!(
        parsed.hubs,
        vec![
            "https://mailhub.example.test".to_string(),
            "http://10.0.0.5:7370".to_string()
        ]
    );
    assert_eq!(parsed.hub_name.as_deref(), Some("Work Hub"));
    assert_eq!(parsed.hub_id.as_deref(), Some("hub-work-001"));
    assert_eq!(parsed.label.as_deref(), Some("Alex phone"));
    assert_eq!(parsed.expires_at.as_deref(), Some("2027-01-01T00:00:00Z"));
    assert!(!parsed.legacy_admin_json);
    let dbg = format!("{parsed:?}");
    assert!(
        !dbg.contains("mhi1_supersecretinvitecode123456"),
        "Debug must redact invite: {dbg}"
    );

    // Address-less canonical file (minted without --hub or HUB_PUBLIC_ADVERTISE)
    let addressless = r#"{
        "format": "orgtree-mailhub-invite",
        "version": 1,
        "invite": "mhi1_nohubhere999",
        "label": "Phone"
    }"#;
    let parsed_no_hub = InviteFile::parse(addressless).expect("address-less v1");
    assert!(parsed_no_hub.hubs.is_empty());
    assert!(parsed_no_hub.hub_id.is_none());
    assert!(!parsed_no_hub.legacy_admin_json);

    // Legacy Mail hub 2.10.0 `invite create --json` admin output
    let legacy = r#"{
        "id": "inv_123",
        "invite": "mhi1_legacyadminjson777",
        "label": "Alex laptop",
        "kind": "member",
        "max_uses": 1,
        "uses": 0,
        "expires_at": "2027-01-02T00:00:00Z"
    }"#;
    let parsed_legacy = InviteFile::parse(legacy).expect("legacy 2.10.0 json");
    assert!(parsed_legacy.hubs.is_empty());
    assert!(parsed_legacy.hub_id.is_none());
    assert!(parsed_legacy.legacy_admin_json);
    assert_eq!(parsed_legacy.label.as_deref(), Some("Alex laptop"));

    // Future version rejected with upgrade message
    let future = r#"{"format":"orgtree-mailhub-invite","version":2,"invite":"mhi1_future"}"#;
    let err = InviteFile::parse(future).unwrap_err().to_string();
    assert!(err.to_lowercase().contains("update") || err.to_lowercase().contains("version"), "{err}");

    // Oversized rejected
    let huge = " ".repeat(MAX_INVITE_FILE_BYTES + 1);
    assert!(InviteFile::parse(&huge).is_err());

    // Disallowed URL userinfo/query/scheme rejected
    let bad_url = r#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_ok","hubs":["https://user:pass@hub.example.test"]}"#;
    assert!(InviteFile::parse(bad_url).is_err());
    let bad_query = r#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_ok","hubs":["https://hub.example.test/?a=1"]}"#;
    assert!(InviteFile::parse(bad_query).is_err());
}

#[tokio::test]
async fn accept_invite_file_joins_reuses_disabled_hub_and_enforces_hub_id_and_wrong_hub_rules() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let redeem_calls = Arc::new(AtomicUsize::new(0));
    let redeem_calls_srv = redeem_calls.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let redeem_calls = redeem_calls_srv.clone();
            tokio::spawn(async move {
                let (method, path, head, body) = read_http(&mut stream).await;
                if method == "GET" && path == "/healthz" {
                    let json = r#"{"ok":true,"name":"Alpha Hub","version":"2.10.1","hub_id":"hub-alpha-1","secure":true,"features":["v2","secure_hubs"]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        json.len(),
                        json
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                if method == "POST" && path == "/api/tokens/redeem" {
                    redeem_calls.fetch_add(1, Ordering::SeqCst);
                    assert!(
                        !head.to_ascii_lowercase().contains("x-hub-token:"),
                        "redeem must never send X-Hub-Token"
                    );
                    assert!(
                        !head.to_ascii_lowercase().contains("x-org-auth:"),
                        "redeem must never send X-Org-Auth"
                    );
                    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let inv = v.get("invite").and_then(|s| s.as_str()).unwrap_or("");
                    if inv == "mhi1_valid_alpha" || inv == "mhi1_re_enable_alpha" {
                        let json = r#"{"id":"tok_1","token":"mht1_minted_alpha_token_123456","token_hint":"mht1_m…3456","kind":"member","label":"Alex phone"}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            json.len(),
                            json
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    } else {
                        let json = r#"{"detail":"invite not found"}"#;
                        let resp = format!(
                            "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            json.len(),
                            json
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    }
                    return;
                }
                let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("hc-invite-file-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let (engine, store) = make_engine(&dir);

    // 1) hub_id mismatch refuses BEFORE redeeming (0 redeem calls)
    let mismatch_json = format!(
        r#"{{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_valid_alpha","hubs":["{base_url}"],"hub_id":"hub-beta-999"}}"#
    );
    let err = engine
        .accept_hub_invite_file(&mismatch_json, None, true)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.to_lowercase().contains("different hub") || err.to_lowercase().contains("match"), "{err}");
    assert_eq!(redeem_calls.load(Ordering::SeqCst), 0, "must not spend invite on hub_id mismatch");

    // 2) Address-less file tried against wrong hub refuses clearly without spending
    let addrless_wrong = r#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_for_some_other_hub"}"#;
    let err_wrong = engine
        .accept_hub_invite_file(addrless_wrong, Some(&base_url), true)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err_wrong.to_lowercase().contains("not spent") || err_wrong.to_lowercase().contains("wrong hub"),
        "{err_wrong}"
    );
    assert_eq!(redeem_calls.load(Ordering::SeqCst), 1);

    // 3) Hubchat Web HTTPS gate (allow_http=false) rejects non-loopback http:// before network
    let http_lan = r#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_valid_alpha","hubs":["http://192.168.1.50:7370"]}"#;
    let err_https = engine
        .accept_hub_invite_file(http_lan, None, false)
        .await
        .unwrap_err()
        .to_string();
    assert!(err_https.to_lowercase().contains("https"), "{err_https}");

    // 4) Happy path: one-step join adds hub and returns minted token
    let ok_json = format!(
        r#"{{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_valid_alpha","hubs":["{base_url}"],"hub_id":"hub-alpha-1"}}"#
    );
    let (res1, tok1) = engine
        .accept_hub_invite_file(&ok_json, None, true)
        .await
        .expect("one-step join");
    assert_eq!(res1.url, base_url);
    assert_eq!(res1.hub_name, "Alpha Hub");
    assert!(!res1.already_connected);
    assert!(!res1.re_enabled);
    assert_eq!(tok1, "mht1_minted_alpha_token_123456");
    assert_eq!(store.hubs().unwrap().len(), 1);

    // 5) Already-added + disabled hub + stale webpush.said.<url>: re-enables without duplicating
    store
        .set_meta(&format!("webpush.said.{base_url}"), "old-sub")
        .unwrap();
    engine.set_hub_enabled(&base_url, false).unwrap();
    assert_eq!(
        engine.hub_statuses().into_iter().find(|h| h.url == base_url).unwrap().state,
        HubState::Disabled
    );
    let ok_json2 = r#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_re_enable_alpha"}"#;
    let (res2, tok2) = engine
        .accept_hub_invite_file(ok_json2, Some(&base_url), true)
        .await
        .expect("re-enable existing hub with address-less file");
    assert!(res2.already_connected);
    assert!(res2.re_enabled);
    assert_eq!(tok2, "mht1_minted_alpha_token_123456");
    assert_eq!(store.hubs().unwrap().len(), 1, "must not duplicate existing hub");
    assert!(store.hub_enabled(&base_url).unwrap());
    assert!(
        store.meta(&format!("webpush.said.{base_url}")).unwrap().is_none(),
        "must clear webpush.said.<url> on new token"
    );

    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn redeem_invite_refuses_http_redirects_without_forwarding_secret() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let leaked = Arc::new(AtomicUsize::new(0));
    let leaked_srv = leaked.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let leaked = leaked_srv.clone();
            tokio::spawn(async move {
                let (method, path, _head, _body) = read_http(&mut stream).await;
                if method == "POST" && path == "/api/tokens/redeem" {
                    let resp = format!(
                        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{}/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        addr.port()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                if path == "/steal" {
                    leaked.fetch_add(1, Ordering::SeqCst);
                }
                let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let client = hubchat_core::HubClient::new(hubchat_core::HubAddress::parse(&base_url).unwrap());
    let err = client
        .redeem_invite("mhi1_do_not_redirect", Some("Phone"))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.to_lowercase().contains("redirect"), "{err}");
    assert_eq!(leaked.load(Ordering::SeqCst), 0, "must never follow redirects on redeem");
    server.abort();
}

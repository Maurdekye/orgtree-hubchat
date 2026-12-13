//! Companion integration tests for Hubchat 1.8.0 ("secure hubs"):
//! - `HubClient::redeem_invite` never sends `X-Hub-Token` or `X-Org-Auth`, parses
//!   Mail hub 2.10.0's exact redeem payload (`kind`, `token_hint`), redacts `token`
//!   in `Debug`, while regular HTTP calls attach `X-Hub-Token`.
//! - WebSocket stream `403 hub_token_*` handshake and WS close `4403` enter
//!   `HubState::TokenRequired` without downgrading to long poll.
//! - `merge_same_hubs_identified` merges matching `hub_id` even when `orgs: None`
//!   and separates distinct `hub_id`s.
//! - `Engine::set_hub_token` clears `webpush.said.<url>` (P1), wakes paused
//!   `TokenRequired` hubs, and delivers held queued outgoing messages (U7-A).
//! - Fast `/healthz` recheck auto-recovers when a hub flips `secure=false`.
//! - `Engine::setup_join_with_token` redeems `v=2` invite on join and preserves
//!   any prior working token if setup fails.
//! - `HubInviteLink::parse` parses `hubchat://hub?v=1&...`, redacts `invite` in
//!   `Debug`, and rejects unsupported versions.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::{Outgoing, Profile};
use hubchat_core::link::{merge_same_hubs_identified, HubIdentity};
use hubchat_core::setup::{HubInviteLink, SetupLink};
use hubchat_core::store::{NewOutgoing, Store};
use hubchat_core::{HubAddress, HubClient, Identity};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role};
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::WebSocketStream;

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

fn make_engine(dir: &std::path::Path) -> Arc<Engine> {
    let host = Arc::new(TestHost {
        events: Mutex::new(Vec::new()),
        downloads: dir.join("dl"),
    });
    let me = Identity::generate("alex").unwrap();
    let profile = Profile {
        kind: "person".into(),
        org_name: "Alex".into(),
        username: "alex".into(),
        blurb: String::new(),
    };
    Engine::new(Arc::new(Store::open_in_memory().unwrap()), me, profile, host)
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

fn header_value(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        if k.eq_ignore_ascii_case(name) {
            Some(v.trim().to_owned())
        } else {
            None
        }
    })
}

async fn write_json(stream: &mut tokio::net::TcpStream, status: u16, reason: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn redeem_invite_never_sends_stale_hub_token_and_other_routes_attach_token() {
    let seen: Arc<Mutex<Vec<(String, Option<String>, Option<String>)>>> = Arc::new(Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");

    let seen_srv = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let seen_srv = seen_srv.clone();
            tokio::spawn(async move {
                let (method, path, head, _body) = read_http(&mut s).await;
                let hub_tok = header_value(&head, "x-hub-token");
                let org_auth = header_value(&head, "x-org-auth");
                seen_srv.lock().unwrap().push((format!("{method} {path}"), hub_tok, org_auth));
                if path == "/api/tokens/redeem" {
                    let body = r#"{"id":"tok_123","token":"mht1_minted_fresh_secret_abcd","token_hint":"••••abcd","label":"My Phone","kind":"member","expires_at":null}"#;
                    write_json(&mut s, 201, "Created", body).await;
                } else if path == "/healthz" {
                    let body = r#"{"ok":true,"name":"sec-hub","version":"2.10.0","features":["v2","secure_hubs"],"secure":true,"hub_id":"aaaa-bbbb","token":{"valid":true,"kind":"member","id":"tok_123","label":"My Phone"}}"#;
                    write_json(&mut s, 200, "OK", body).await;
                } else if path == "/api/register" {
                    write_json(&mut s, 200, "OK", r#"{"ok":true,"name":"sec-hub","roster":[]}"#).await;
                } else if path.starts_with("/api/roster") {
                    write_json(&mut s, 200, "OK", r#"{"roster":[]}"#).await;
                } else if path == "/api/send" {
                    write_json(&mut s, 200, "OK", r#"{"id":"m1","received_at":"2026-12-13T20:00:00Z"}"#).await;
                } else {
                    write_json(&mut s, 404, "Not Found", r#"{"detail":"not found"}"#).await;
                }
            });
        }
    });

    let client = HubClient::new(HubAddress::parse(&url).unwrap())
        .with_access_token(Some("mht1_stale_prior_token_9999".into()));

    let redeemed = client
        .redeem_invite("mhi1_invite_secret_xyz", Some("My Phone"))
        .await
        .expect("redeem must parse Mail hub 2.10.0 response");
    assert_eq!(redeemed.id, "tok_123");
    assert_eq!(redeemed.kind, "member");
    assert_eq!(redeemed.token_hint.as_deref(), Some("••••abcd"));
    let dbg = format!("{redeemed:?}");
    assert!(!dbg.contains("mht1_minted_fresh_secret_abcd"), "Debug must redact token: {dbg}");

    client.set_access_token(Some(redeemed.token.clone()));
    let h = client.healthz().await.unwrap();
    assert!(h.secure);
    assert_eq!(h.hub_id.as_deref(), Some("aaaa-bbbb"));
    let tp = h.token.expect("healthz token probe present");
    assert!(tp.valid);
    assert_eq!(tp.kind.as_deref(), Some("member"));
    assert_eq!(tp.label.as_deref(), Some("My Phone"));

    let me = Identity::generate("alex").unwrap();
    let prof = Profile { kind: "person".into(), org_name: "Alex".into(), username: "alex".into(), blurb: String::new() };
    client.register(&me, &prof).await.unwrap();
    client.roster(&me).await.unwrap();
    let mut msg = Outgoing {
        id: "m1".into(),
        to: "bob.111111".into(),
        body: "hi".into(),
        kind: None,
        thread_id: None,
        thread_ref: None,
        reply_to: None,
        sent_at: None,
        attachments: Vec::new(),
        body_part: None,
        meta: None,
    };
    msg.sent_at = Some("2026-12-13T20:00:00Z".into());
    client.send(&me, &msg).await.unwrap();

    let reqs = seen.lock().unwrap();
    let redeem_req = reqs.iter().find(|(r, _, _)| r == "POST /api/tokens/redeem").unwrap();
    assert_eq!(redeem_req.1, None, "POST /api/tokens/redeem must never send X-Hub-Token");
    assert_eq!(redeem_req.2, None, "POST /api/tokens/redeem must never send X-Org-Auth");

    for expected in ["GET /healthz", "POST /api/register", "GET /api/roster?client_kinds=1", "POST /api/send"] {
        let req = reqs.iter().find(|(r, _, _)| r == expected).unwrap_or_else(|| panic!("missing {expected} in {reqs:?}"));
        assert_eq!(req.1.as_deref(), Some("mht1_minted_fresh_secret_abcd"), "{expected} must carry X-Hub-Token");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_403_hub_token_and_close_4403_do_not_downgrade_to_poll() {
    for mode in ["handshake_403", "close_4403_welcome", "close_4403_trip"] {
        let dir = tempfile::tempdir().unwrap();
        let sync_calls = Arc::new(AtomicUsize::new(0));
        let stream_calls = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}");

        let sync_c = sync_calls.clone();
        let stream_c = stream_calls.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let sync_c = sync_c.clone();
                let stream_c = stream_c.clone();
                tokio::spawn(async move {
                    let (_method, path, head, _body) = read_http(&mut s).await;
                    if path == "/healthz" {
                        let body = r#"{"ok":true,"name":"ws-hub","version":"2.10.0","features":["v2","sync","stream","secure_hubs"],"secure":true,"hub_id":"ws-hub-id","token":{"valid":true,"kind":"member","id":"tok_ws"}}"#;
                        write_json(&mut s, 200, "OK", body).await;
                    } else if path == "/api/register" {
                        write_json(&mut s, 200, "OK", r#"{"ok":true,"name":"ws-hub","roster":[]}"#).await;
                    } else if path == "/api/stream" {
                        stream_c.fetch_add(1, Ordering::SeqCst);
                        assert_eq!(
                            header_value(&head, "x-hub-token").as_deref(),
                            Some("mht1_stream_tok_1234"),
                            "WS upgrade must attach X-Hub-Token"
                        );
                        if mode == "handshake_403" {
                            write_json(
                                &mut s,
                                403,
                                "Forbidden",
                                r#"{"code":"hub_token_revoked","detail":"Access token has been revoked"}"#,
                            )
                            .await;
                        } else {
                            let key = header_value(&head, "sec-websocket-key").unwrap();
                            let accept = derive_accept_key(key.as_bytes());
                            let resp = format!(
                                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: orgtree-hub-stream.1\r\n\r\n"
                            );
                            let _ = s.write_all(resp.as_bytes()).await;
                            let mut ws = WebSocketStream::from_raw_socket(s, Role::Server, None).await;
                            // Wait for client's hello frame before closing so Windows TCP never races with RST.
                            let _ = tokio::time::timeout(Duration::from_secs(2), ws.next()).await;
                            if mode == "close_4403_trip" {
                                let _ = ws.send(WsMsg::Text(r#"{"type":"welcome","v":1}"#.into())).await;
                                // Wait for the parked sync frame, then live-revoke with 4403.
                                let _ = tokio::time::timeout(Duration::from_secs(2), ws.next()).await;
                            }
                            let _ = ws
                                .send(WsMsg::Close(Some(CloseFrame {
                                    code: CloseCode::Library(4403),
                                    reason: "hub_token_revoked".into(),
                                })))
                                .await;
                            let _ = ws.flush().await;
                            let _ = tokio::time::timeout(Duration::from_millis(500), ws.next()).await;
                        }
                    } else if path.starts_with("/api/sync") || path.starts_with("/api/poll") {
                        sync_c.fetch_add(1, Ordering::SeqCst);
                        write_json(&mut s, 200, "OK", r#"{"name":"ws-hub","cursor":"1","changes":[],"roster":[]}"#).await;
                    } else {
                        write_json(&mut s, 200, "OK", r#"{"ok":true}"#).await;
                    }
                });
            }
        });

        let engine = make_engine(dir.path());
        engine.set_hub_token(&url, Some("mht1_stream_tok_1234".into())).unwrap();
        engine.start().unwrap();
        engine.add_hub(&url).unwrap();

        let t0 = Instant::now();
        loop {
            if let Some(st) = engine.hub_statuses().into_iter().find(|h| h.url == url) {
                if st.state == HubState::TokenRequired {
                    assert_eq!(st.token_error.as_deref(), Some("hub_token_revoked"), "mode={mode}");
                    break;
                }
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "mode={mode} did not reach TokenRequired: {:?}", engine.hub_statuses());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(stream_calls.load(Ordering::SeqCst) >= 1, "mode={mode} must have attempted /api/stream");
        assert_eq!(sync_calls.load(Ordering::SeqCst), 0, "mode={mode} must NOT downgrade to /api/sync or /api/poll on hub token failure");
        engine.shutdown();
    }
}

#[test]
fn merge_same_hubs_identified_merges_by_hub_id_and_separates_distinct_ids() {
    let same_id_rows = vec![
        (
            "http://127.0.0.1:7370".to_string(),
            vec!["http://100.64.0.1:7371".to_string()],
            Some(HubIdentity {
                name: "home".into(),
                version: Some("2.10.0".into()),
                orgs: None,
                hub_id: Some("uuid-same-1".into()),
                url: "http://100.64.0.1:7371".into(),
            }),
        ),
        (
            "http://home.tailnet.ts.net:7371".to_string(),
            vec!["http://home.tailnet.ts.net:7371".to_string()],
            Some(HubIdentity {
                name: "home".into(),
                version: Some("2.10.0".into()),
                orgs: None,
                hub_id: Some("uuid-same-1".into()),
                url: "http://home.tailnet.ts.net:7371".into(),
            }),
        ),
    ];
    let merged = merge_same_hubs_identified(
        &same_id_rows,
        &["http://127.0.0.1:7370".into(), "http://home.tailnet.ts.net:7371".into()],
        "http://100.64.0.1:7371",
    );
    assert_eq!(merged.len(), 1, "same hub_id must merge even when orgs is redacted");

    let diff_id_rows = vec![
        (
            "http://hub-a.test:7370".to_string(),
            vec!["http://hub-a.test:7370".to_string()],
            Some(HubIdentity {
                name: "orgtree-mailhub".into(),
                version: Some("2.10.0".into()),
                orgs: None,
                hub_id: Some("uuid-a".into()),
                url: "http://hub-a.test:7370".into(),
            }),
        ),
        (
            "http://hub-b.test:7370".to_string(),
            vec!["http://hub-b.test:7370".to_string()],
            Some(HubIdentity {
                name: "orgtree-mailhub".into(),
                version: Some("2.10.0".into()),
                orgs: None,
                hub_id: Some("uuid-b".into()),
                url: "http://hub-b.test:7370".into(),
            }),
        ),
    ];
    let separate = merge_same_hubs_identified(
        &diff_id_rows,
        &["http://hub-a.test:7370".into(), "http://hub-b.test:7370".into()],
        "http://hub-a.test:7370",
    );
    assert_eq!(separate.len(), 2, "distinct hub_ids must never merge");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_hub_token_wakes_token_required_delivers_held_mail_clears_webpush_and_auto_recovers_open() {
    let dir = tempfile::tempdir().unwrap();
    let secure_mode = Arc::new(AtomicBool::new(true));
    let delivered = Arc::new(AtomicUsize::new(0));
    let good_tok = "mht1_valid_restored_token_7777";

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");

    let sec = secure_mode.clone();
    let deliv = delivered.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let sec = sec.clone();
            let deliv = deliv.clone();
            tokio::spawn(async move {
                let (method, path, head, _body) = read_http(&mut s).await;
                let tok = header_value(&head, "x-hub-token");
                let is_sec = sec.load(Ordering::SeqCst);
                let authed = tok.as_deref() == Some(good_tok);
                if method == "GET" && path == "/healthz" {
                    let token_field = if tok.is_some() {
                        if authed {
                            r#","token":{"valid":true,"kind":"member","id":"tok_good"}"#
                        } else {
                            r#","token":{"valid":false,"code":"hub_token_invalid"}"#
                        }
                    } else {
                        ""
                    };
                    let body = format!(
                        r#"{{"ok":true,"name":"sec-hub","version":"2.10.0","features":["v2","sync","delete","secure_hubs"],"secure":{is_sec},"hub_id":"rec-hub-1"{token_field}}}"#
                    );
                    write_json(&mut s, 200, "OK", &body).await;
                } else if is_sec && !authed {
                    write_json(
                        &mut s,
                        403,
                        "Forbidden",
                        r#"{"code":"hub_token_required","detail":"This hub requires an access token."}"#,
                    )
                    .await;
                } else if path.starts_with("/api/register") {
                    write_json(&mut s, 200, "OK", r#"{"ok":true,"name":"sec-hub","roster":[{"slug":"bob.333333","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}]}"#).await;
                } else if path.starts_with("/api/roster") {
                    write_json(&mut s, 200, "OK", r#"{"roster":[{"slug":"bob.333333","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}]}"#).await;
                } else if path.starts_with("/api/sync") {
                    write_json(&mut s, 200, "OK", r#"{"name":"sec-hub","version":"2.10.0","cursor":"1","changes":[],"roster":[{"slug":"bob.333333","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}]}"#).await;
                } else if path == "/api/send" {
                    deliv.fetch_add(1, Ordering::SeqCst);
                    write_json(&mut s, 200, "OK", r#"{"id":"held-msg-1","received_at":"2026-12-13T20:05:00Z"}"#).await;
                } else if path.starts_with("/api/conversations") {
                    write_json(&mut s, 200, "OK", r#"{"conversations":[]}"#).await;
                } else {
                    write_json(&mut s, 200, "OK", r#"{"ok":true}"#).await;
                }
            });
        }
    });

    let engine = make_engine(dir.path());
    engine.set_token_recheck_interval(Duration::from_millis(120));
    engine.start().unwrap();
    engine.add_hub(&url).unwrap();

    // Seed P1 webpush.said.<url> marker to verify set_hub_token clears it for re-registration.
    let wp_key = format!("webpush.said.{url}");
    engine.store().set_meta(&wp_key, "already-registered").unwrap();

    // Wait until paused in TokenRequired without token.
    let t0 = Instant::now();
    loop {
        if engine.hub_statuses().iter().any(|h| h.url == url && h.state == HubState::TokenRequired) {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "expected TokenRequired: {:?}", engine.hub_statuses());
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    // Queue an outgoing message while paused in TokenRequired.
    engine
        .send(NewOutgoing {
            id: "held-msg-1".into(),
            peer: "bob.333333".into(),
            body: "queued while paused".into(),
            kind: None,
            reply_to: None,
            attachments: Vec::new(),
        })
        .await
        .unwrap();

    // Provide valid token: P1 clears webpush.said.<url>, wakes hub, delivers held send (U7-A).
    engine.set_hub_token(&url, Some(good_tok.into())).unwrap();
    assert_eq!(engine.store().meta(&wp_key).unwrap(), None, "P1: set_hub_token must clear webpush.said.<url>");

    let t1 = Instant::now();
    loop {
        let connected = engine.hub_statuses().iter().any(|h| h.url == url && h.state == HubState::Connected && h.has_token && h.token_hint.as_deref() == Some("••••7777"));
        let sent = engine.store().message("held-msg-1").unwrap().is_some_and(|m| m.state == "sent");
        if connected && sent {
            break;
        }
        assert!(t1.elapsed() < Duration::from_secs(5), "timed out waiting for token recovery & delivery: statuses={:?}, msg={:?}", engine.hub_statuses(), engine.store().message("held-msg-1").unwrap());
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert_eq!(delivered.load(Ordering::SeqCst), 1);

    // Clear token -> pauses in TokenRequired again; then flip hub to secure=false -> periodic /healthz recheck auto-recovers!
    engine.set_hub_token(&url, None).unwrap();
    let t2 = Instant::now();
    loop {
        if engine.hub_statuses().iter().any(|h| h.url == url && h.state == HubState::TokenRequired) {
            break;
        }
        assert!(t2.elapsed() < Duration::from_secs(5), "expected TokenRequired after clearing token");
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    secure_mode.store(false, Ordering::SeqCst);
    let t3 = Instant::now();
    loop {
        if engine.hub_statuses().iter().any(|h| h.url == url && h.state == HubState::Connected && !h.secure) {
            break;
        }
        assert!(t3.elapsed() < Duration::from_secs(5), "expected auto-recovery when hub disabled secure: {:?}", engine.hub_statuses());
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    engine.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn setup_join_with_token_redeems_v2_invite_and_preserves_prior_token_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let fail_send = Arc::new(AtomicBool::new(true));
    let redeemed_count = Arc::new(AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");

    let fs = fail_send.clone();
    let rc = redeemed_count.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let fs = fs.clone();
            let rc = rc.clone();
            tokio::spawn(async move {
                let (_method, path, head, _body) = read_http(&mut s).await;
                if path == "/api/tokens/redeem" {
                    rc.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(header_value(&head, "x-hub-token"), None, "setup redeem must not attach stale token");
                    write_json(&mut s, 201, "Created", r#"{"id":"tok_setup","token":"mht1_setup_new_5555","token_hint":"••••5555","label":"Phone","kind":"member"}"#).await;
                } else if path == "/healthz" {
                    write_json(&mut s, 200, "OK", r#"{"ok":true,"name":"pc-hub","version":"2.10.0","features":["v2","sync","secure_hubs"],"secure":true,"hub_id":"setup-hub","token":{"valid":true,"kind":"member"}}"#).await;
                } else if path.starts_with("/api/register") {
                    if fs.load(Ordering::SeqCst) {
                        write_json(&mut s, 500, "Internal Server Error", r#"{"detail":"simulated register error"}"#).await;
                    } else {
                        write_json(&mut s, 200, "OK", r#"{"ok":true,"name":"pc-hub","roster":[{"slug":"my-org.alex.3f9c2a","kind":"agent/org","org_name":"My Org","username":"my-org","blurb":"","online":true}]}"#).await;
                    }
                } else if path.starts_with("/api/roster") {
                    write_json(&mut s, 200, "OK", r#"{"roster":[{"slug":"my-org.alex.3f9c2a","kind":"agent/org","org_name":"My Org","username":"my-org","blurb":"","online":true}]}"#).await;
                } else if path.starts_with("/api/sync") {
                    write_json(&mut s, 200, "OK", r#"{"name":"pc-hub","version":"2.10.0","cursor":"1","changes":[],"roster":[{"slug":"my-org.alex.3f9c2a","kind":"agent/org","org_name":"My Org","username":"my-org","blurb":"","online":true}]}"#).await;
                } else if path == "/api/send" {
                    write_json(&mut s, 200, "OK", r#"{"id":"setup-msg","received_at":"2026-12-13T20:10:00Z"}"#).await;
                } else {
                    write_json(&mut s, 200, "OK", r#"{"ok":true}"#).await;
                }
            });
        }
    });

    let engine = make_engine(dir.path());
    engine.set_hub_token(&url, Some("mht1_prior_working_1111".into())).unwrap();
    engine.start().unwrap();

    let raw_link = format!(
        "hubchat://setup?v=2&hub={}&org=my-org.alex.3f9c2a&orgname=My%20Org&pc=home-pc&code=K7QD-4MXP&net=wifi&hubname=pc-hub&invite=mhi1_phone_invite_1",
        url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>()
    );
    let parsed = SetupLink::parse(&raw_link).unwrap();
    assert!(parsed.has_invite);

    // First attempt fails during register -> prior working token MUST be restored!
    let err = engine.setup_join_with_token(&parsed, "Alex", Duration::from_millis(600)).await;
    assert!(err.is_err(), "expected failure when register fails");
    assert_eq!(
        engine.hub_token_for(&url).as_deref(),
        Some("mht1_prior_working_1111"),
        "failed setup_join_with_token must restore prior working hub token"
    );

    // Second attempt succeeds -> returns the newly redeemed token for persistence!
    fail_send.store(false, Ordering::SeqCst);
    let (org, minted) = engine.setup_join_with_token(&parsed, "Alex", Duration::from_secs(5)).await.unwrap();
    assert_eq!(org, "my-org.alex.3f9c2a");
    assert_eq!(minted.as_deref(), Some("mht1_setup_new_5555"));
    assert_eq!(engine.hub_token_for(&url).as_deref(), Some("mht1_setup_new_5555"));
    assert_eq!(redeemed_count.load(Ordering::SeqCst), 2);

    engine.shutdown();
}

#[test]
fn hub_invite_link_parses_redacts_and_rejects_bad_versions() {
    let secret = "mhi1_supersecretinvite999999";
    let raw = format!(
        "hubchat://hub?v=1&url=https%3A%2F%2Fhub.example.test%3A7378&invite={secret}&name=Office%20Hub"
    );
    let parsed = HubInviteLink::parse(&raw).expect("valid hub invite link must parse");
    assert_eq!(parsed.url, "https://hub.example.test:7378");
    assert_eq!(parsed.invite, secret);
    assert_eq!(parsed.name.as_deref(), Some("Office Hub"));
    let dbg = format!("{parsed:?}");
    assert!(!dbg.contains(secret), "HubInviteLink Debug must redact invite: {dbg}");
    assert!(HubInviteLink::parse("hubchat://hub?v=2&url=https%3A%2F%2Fa&invite=mhi1_x").is_err());
    assert!(HubInviteLink::parse("https://hub.example.test:7378").is_err());
}

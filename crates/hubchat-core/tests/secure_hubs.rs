//! Phase 2C (Hubchat 1.8.0) red-first integration tests for secure hubs:
//! - Astra #6: redacted `/healthz` (`secure=true`, `door_redacted=true`, no `door`)
//!   must return `Door::Unknown`, never `Door::Off`.
//! - Astra #6: `merge_same_hubs` must never merge two distinct secure hubs that
//!   both redact `orgs: None` and share `(name, version)`.
//! - Astra #8 + U7-A + C3: `403 hub_token_*` holds the hub in `"token_required"`
//!   with no retry backoff hammer, keeps queued outgoing messages queued (never
//!   permanently failed), and lets Android `check_now` finish promptly.
//! - U5: `hubchat://setup?v=2&...&invite=...` parses cleanly and redacts the
//!   invite secret in `Debug` output; `v=3` returns `NeedsNewer`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hubchat_core::door::{find_door, Door};
use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::Profile;
use hubchat_core::link::{merge_same_hubs, Discovery};
use hubchat_core::setup::{SetupError, SetupLink};
use hubchat_core::store::{NewOutgoing, Store};
use hubchat_core::{HubClient, Identity};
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

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, String, String) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            return (String::new(), String::new(), String::new());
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
    (method, path, format!("{head}{body}"))
}

async fn write_json(stream: &mut tokio::net::TcpStream, status: u16, reason: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn door_redacted_secure_hub_never_reports_door_off() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (_m, path, _raw) = read_http_request(&mut s).await;
                if path == "/healthz" {
                    let body = r#"{"ok":true,"name":"sec-hub","version":"2.10.0","features":["v2","door","secure_hubs"],"secure":true,"hub_id":"11111111-1111-4111-8111-111111111111","door_redacted":true}"#;
                    write_json(&mut s, 200, "OK", body).await;
                } else {
                    write_json(&mut s, 404, "Not Found", r#"{"detail":"not found"}"#).await;
                }
            });
        }
    });

    let requests = Discovery::new(|a| Ok(HubClient::new(a)));
    let door = find_door(&url, &[], &[], Duration::from_secs(2), &requests).await;
    assert_eq!(
        door,
        Door::Unknown,
        "redacted secure hub /healthz must yield Door::Unknown, never Door::Off"
    );
}

#[test]
fn merge_same_hubs_never_merges_two_redacted_secure_hubs() {
    let rows = vec![
        (
            "http://hub-a.test:7370".to_string(),
            vec!["http://hub-a.test:7370".to_string()],
            Some(("orgtree-mailhub".to_string(), Some("2.10.0".to_string()), None)),
        ),
        (
            "http://hub-b.test:7370".to_string(),
            vec!["http://hub-b.test:7370".to_string()],
            Some(("orgtree-mailhub".to_string(), Some("2.10.0".to_string()), None)),
        ),
    ];
    let bundle_hubs = vec![
        "http://hub-a.test:7370".to_string(),
        "http://hub-b.test:7370".to_string(),
    ];
    let merged = merge_same_hubs(&rows, &bundle_hubs, "http://hub-a.test:7370");
    assert_eq!(
        merged.len(),
        2,
        "two distinct redacted secure hubs with orgs=None must stay separate rows"
    );
}

#[test]
fn setup_v2_parses_with_invite_and_redacts_debug() {
    let secret = "mhi1_secretinvitevalue1234567890";
    let raw = format!(
        "hubchat://setup?v=2&hub=http%3A%2F%2F127.0.0.1%3A7371&org=my-org.alex.3f9c2a\
         &orgname=My%20Org&pc=home-pc&code=K7QD-4MXP&net=wifi&hubname=home-pc&invite={secret}"
    );
    let parsed = SetupLink::parse(&raw).expect("setup v2 with invite must parse");
    assert_eq!(parsed.hub, "http://127.0.0.1:7371");
    assert_eq!(parsed.org, "my-org.alex.3f9c2a");
    let dbg = format!("{parsed:?}");
    assert!(
        !dbg.contains(secret),
        "SetupLink Debug output must redact invite secret: {dbg}"
    );
    assert_eq!(
        SetupLink::parse("hubchat://setup?v=3"),
        Err(SetupError::NeedsNewer { v: "3".into() })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn secure_hub_403_token_required_holds_sends_and_check_now_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let secure_mode = Arc::new(AtomicBool::new(false));
    let register_calls = Arc::new(AtomicUsize::new(0));
    let send_calls = Arc::new(AtomicUsize::new(0));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");

    let sec = secure_mode.clone();
    let reg = register_calls.clone();
    let snd = send_calls.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let sec = sec.clone();
            let reg = reg.clone();
            let snd = snd.clone();
            tokio::spawn(async move {
                let (method, path, _raw) = read_http_request(&mut s).await;
                let is_sec = sec.load(Ordering::SeqCst);
                if method == "GET" && path == "/healthz" {
                    let body = if is_sec {
                        r#"{"ok":true,"name":"sec-hub","version":"2.10.0","features":["v2","sync","delete","secure_hubs"],"secure":true,"hub_id":"22222222-2222-4222-8222-222222222222"}"#
                    } else {
                        r#"{"ok":true,"name":"sec-hub","version":"2.10.0","features":["v2","sync","delete","secure_hubs"],"secure":false,"hub_id":"22222222-2222-4222-8222-222222222222"}"#
                    };
                    write_json(&mut s, 200, "OK", body).await;
                } else if is_sec && (path.starts_with("/api/send") || snd.load(Ordering::SeqCst) > 0) {
                    if path.starts_with("/api/register") {
                        reg.fetch_add(1, Ordering::SeqCst);
                    } else if path.starts_with("/api/send") {
                        snd.fetch_add(1, Ordering::SeqCst);
                    }
                    write_json(
                        &mut s,
                        403,
                        "Forbidden",
                        r#"{"code":"hub_token_revoked","detail":"Access token has been revoked"}"#,
                    )
                    .await;
                } else if path.starts_with("/api/register") {
                    reg.fetch_add(1, Ordering::SeqCst);
                    write_json(&mut s, 200, "OK", r#"{"ok":true,"name":"sec-hub","roster":[{"slug":"bob.222222","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}]}"#).await;
                } else if path.starts_with("/api/sync") {
                    if is_sec {
                        tokio::time::sleep(Duration::from_millis(80)).await;
                    }
                    let body = r#"{"name":"sec-hub","version":"2.10.0","cursor":"1","changes":[],"roster":[{"slug":"bob.222222","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}]}"#;
                    write_json(&mut s, 200, "OK", body).await;
                } else if path.starts_with("/api/directory") || path.starts_with("/api/roster") {
                    let body = r#"{"entries":[{"slug":"bob.222222","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}],"orgs":[{"slug":"bob.222222","kind":"person","org_name":"Bob","username":"bob","blurb":"","online":true}]}"#;
                    write_json(&mut s, 200, "OK", body).await;
                } else if path.starts_with("/api/conversations") {
                    write_json(&mut s, 200, "OK", r#"{"conversations":[]}"#).await;
                } else {
                    write_json(&mut s, 200, "OK", r#"{"ok":true}"#).await;
                }
            });
        }
    });

    let engine = make_engine(dir.path());
    engine.start().unwrap();
    engine.add_hub(&url).unwrap();

    // Wait until connected while hub is open and Bob is in directory.
    let t0 = Instant::now();
    loop {
        let connected = engine
            .hub_statuses()
            .iter()
            .any(|h| h.url == url && h.state == HubState::Connected);
        let has_bob = engine
            .store()
            .directory()
            .unwrap_or_default()
            .iter()
            .any(|c| c.address == "bob.222222");
        if connected && has_bob {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "timed out waiting for open connect");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Flip hub to secure mode (revoked token / no token) BEFORE sending a message.
    secure_mode.store(true, Ordering::SeqCst);

    let msg_id = "msg-hold-1";
    engine
        .send(NewOutgoing {
            id: msg_id.into(),
            peer: "bob.222222".into(),
            body: "hello while secure".into(),
            kind: None,
            reply_to: None,
            attachments: Vec::new(),
        })
        .await
        .unwrap();

    // Wait for send attempt to hit 403 hub_token_revoked.
    let t1 = Instant::now();
    while send_calls.load(Ordering::SeqCst) == 0 {
        assert!(t1.elapsed() < Duration::from_secs(5), "timed out waiting for send attempt");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;

    // U7-A: Outgoing message MUST stay queued, NEVER permanently failed!
    let stored = engine.store().message(msg_id).unwrap().unwrap();
    assert_eq!(
        stored.state, "queued",
        "403 hub_token_revoked must hold outgoing message in queue, not permanently fail it (got state={}, error={:?})",
        stored.state, stored.error
    );

    // Hub status must transition to token_required (not refused/disconnected) with no retry backoff timer.
    let t2 = Instant::now();
    loop {
        if let Some(st) = engine.hub_statuses().into_iter().find(|h| h.url == url) {
            let state_json = serde_json::to_value(&st.state).unwrap();
            if state_json == serde_json::json!("token_required") {
                assert_eq!(
                    st.retry_at_ms, None,
                    "token_required must pause with retry_at_ms = None"
                );
                break;
            }
        }
        assert!(
            t2.elapsed() < Duration::from_secs(5),
            "hub did not transition to token_required: {:?}",
            engine.hub_statuses()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Astra #8: Android periodic check_now must finish promptly even with a held queued send on a token_required hub.
    let done = engine.check_now(Duration::from_secs(2)).await;
    assert!(
        done,
        "check_now must return true promptly when only token_required hubs hold queued messages"
    );

    engine.shutdown();
}

//! Contact-wide hub pinning across threads (docket
//! hub-pinning-covers-threads-a-contact-s-pinned-hu, user 2026-12-07:
//! "when i pin a particular hub, all thread communications should route over
//! that hub as well").
use super::*;
use crate::hub::RosterEntry;
use crate::hub_threads::HubThread;
use crate::hub_v2::SyncedMessage;
use crate::store::NewAttachment;

const PAT: &str = "pat.abcdef";
const PEER_OWNER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct CapturingHost {
    events: Mutex<Vec<Event>>,
    root: PathBuf,
}
impl CapturingHost {
    fn new(root: PathBuf) -> Arc<Self> {
        Arc::new(Self { events: Mutex::new(Vec::new()), root })
    }
    fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}
impl Host for CapturingHost {
    fn event(&self, e: Event) {
        self.events.lock().unwrap().push(e);
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.root.join("dl")
    }
    fn staging_dir(&self) -> PathBuf {
        self.root.join("stage")
    }
}

struct MockHub {
    url: String,
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for MockHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl MockHub {
    fn seen(&self) -> Vec<(String, String, String)> {
        self.seen.lock().unwrap().clone()
    }
    fn clear(&self) {
        self.seen.lock().unwrap().clear();
    }
}

async fn mock_hub() -> MockHub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                let (head, body) = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&buf[..at]).to_string();
                    let len = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    while buf.len() < at + 4 + len {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    break (head, String::from_utf8_lossy(&buf[at + 4..at + 4 + len]).to_string());
                };
                let method = head.split(' ').next().unwrap_or("").to_string();
                let path = head.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                log.lock().unwrap().push((method.clone(), path.clone(), body.clone()));
                if method == "GET" && path.starts_with("/api/attachments/") {
                    let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello";
                    let _ = stream.write_all(answer.as_bytes()).await;
                    return;
                }
                let json = if path == "/api/threads" {
                    let req: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let with = req["with"].as_str().unwrap_or(PAT);
                    let thread = req["thread"].as_str().unwrap_or("t");
                    serde_json::json!({
                        "thread": {
                            "id": format!("created-{thread}"),
                            "with": with,
                            "peer_owner": PEER_OWNER,
                            "thread": thread,
                            "state": "open",
                            "rev": 1,
                            "created_by": with,
                            "created_at": "2026-12-07T00:00:00.000Z",
                            "state_by": with,
                            "state_at": "2026-12-07T00:00:00.000Z"
                        }
                    })
                    .to_string()
                } else if path == "/api/threads/state" {
                    let req: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let with = req["with"].as_str().unwrap_or(PAT);
                    let thread = req["thread"].as_str().unwrap_or("t");
                    let state = req["state"].as_str().unwrap_or("closed");
                    let id = req["thread_ref"].as_str().unwrap_or("t-ref");
                    let rev = req["if_rev"].as_i64().unwrap_or(1) + 1;
                    serde_json::json!({
                        "thread": {
                            "id": id,
                            "with": with,
                            "peer_owner": PEER_OWNER,
                            "thread": thread,
                            "state": state,
                            "rev": rev,
                            "created_by": with,
                            "created_at": "2026-12-07T00:00:00.000Z",
                            "state_by": with,
                            "state_at": "2026-12-07T00:05:00.000Z"
                        }
                    })
                    .to_string()
                } else if path == "/api/threads/picture" {
                    let req: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let id = req["thread_ref"].as_str().unwrap_or("t-ref");
                    let with = req["with"].as_str().unwrap_or(PAT);
                    let thread = req["thread"].as_str().unwrap_or("t");
                    let pic = req["picture"].clone();
                    let meta = serde_json::json!({
                        "revision": pic["revision"],
                        "sha256": pic["sha256"],
                        "width": pic["width"],
                        "height": pic["height"],
                        "bytes": pic["bytes"]
                    });
                    serde_json::json!({
                        "changed": true,
                        "id": id,
                        "with": with,
                        "peer_owner": PEER_OWNER,
                        "thread": {
                            "id": id,
                            "with": with,
                            "peer_owner": PEER_OWNER,
                            "thread": thread,
                            "state": "open",
                            "rev": 2,
                            "picture": meta
                        },
                        "picture": pic
                    })
                    .to_string()
                } else if path == "/api/reactions" {
                    let req: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let mid = req["message_id"].as_str().unwrap_or("m");
                    let emoji = req["emoji"].as_str().unwrap_or("👍");
                    let op = req["op"].as_str().unwrap_or("add");
                    let reactions = if op == "add" {
                        serde_json::json!([{ "by": "me.actor", "emoji": emoji, "at": "2026-12-07T00:02:00.000Z" }])
                    } else {
                        serde_json::json!([])
                    };
                    serde_json::json!({
                        "ok": true,
                        "message_id": mid,
                        "changed": true,
                        "reactions": reactions
                    })
                    .to_string()
                } else if path == "/api/history" {
                    r#"{"messages":[],"before":null}"#.to_string()
                } else if path == "/api/attachments/copy" {
                    r#"{"id":"att-copy-1","name":"note.txt","bytes":5}"#.to_string()
                } else if path == "/api/attachments" {
                    r#"{"id":"att-hub-1","name":"note.txt","bytes":5}"#.to_string()
                } else if path == "/api/receipts" {
                    r#"{"recorded":1}"#.to_string()
                } else if path == "/api/typing" || path == "/api/devices/active" || path.ends_with("/cancel") {
                    r#"{"ok":true}"#.to_string()
                } else {
                    r#"{"id":"x","received_at":"2026-12-07T00:00:00.000Z"}"#.to_string()
                };
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    MockHub { url, seen, task }
}

/// Start two local mock hubs and return `(first, second)` sorted by URL so
/// Automatic deterministically prefers `first` when both are online and equal.
async fn ordered_hubs() -> (MockHub, MockHub) {
    let a = mock_hub().await;
    let b = mock_hub().await;
    if a.url < b.url { (a, b) } else { (b, a) }
}

fn hub_thread(with: &str, name: &str, id: &str) -> HubThread {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "with": with,
        "peer_owner": PEER_OWNER,
        "thread": name,
        "state": "open",
        "rev": 1,
        "created_by": with,
        "created_at": "2026-12-07T00:00:00.000Z",
        "state_by": with,
        "state_at": "2026-12-07T00:00:00.000Z"
    }))
    .unwrap()
}

fn roster_pat(online: bool) -> RosterEntry {
    serde_json::from_value(serde_json::json!({
        "slug": PAT,
        "kind": "person",
        "username": "Pat",
        "online": online
    }))
    .unwrap()
}

fn synced_incoming(id: &str, from: &str, to: &str, thread: Option<&str>, body: &str, att_id: Option<&str>) -> SyncedMessage {
    let atts = match att_id {
        Some(aid) => serde_json::json!([{ "id": aid, "name": "note.txt", "bytes": 5 }]),
        None => serde_json::json!([]),
    };
    let mut v = serde_json::json!({
        "id": id,
        "from": from,
        "to": to,
        "body": body,
        "received_at": "2026-12-07T00:01:00.000Z",
        "state": "received",
        "attachments": atts
    });
    if let Some(t) = thread {
        v["thread"] = serde_json::json!(t);
    }
    serde_json::from_value(v).unwrap()
}

fn attach_hub(e: &Engine, url: &str, name: &str, state: HubState, features: &[&str]) {
    let stop = CancelFlag::default();
    let client = HubClient::new(HubAddress::parse(url).unwrap()).bind_stop(stop.clone());
    e.store.add_hub(url, "2026-12-07T00:00:00Z").unwrap();
    e.store.hub_ok(url, name, Some(10_000_000), "2026-12-07T00:00:00Z").unwrap();
    e.hubs.lock().unwrap().insert(
        url.to_owned(),
        HubRuntime {
            client,
            stop,
            read_grant: None,
            retry_now: Arc::new(tokio::sync::Notify::new()),
            kick: Arc::new(tokio::sync::Notify::new()),
            fill: Arc::new(tokio::sync::Notify::new()),
            status: HubStatus { hub_id: None, max_feed_history: None,
                url: url.to_owned(),
                name: name.to_owned(),
                state,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: 10_000_000,
                features: features.iter().map(|s| (*s).to_owned()).collect(),
                version: Some("2.9.0".into()),
                answered_ms: None,
                waiting_since_ms: None,
                translation: None,
                clock_offset_ms: None,
                supports_reactions_cached: false,
                secure: false,
                has_token: false,
                token_hint: None,
                token_error: None,
            },
        },
    );
}

fn set_hub_state(e: &Engine, url: &str, state: HubState) {
    e.hubs.lock().unwrap().get_mut(url).unwrap().status.state = state;
}

fn new_engine(root: PathBuf) -> (Arc<Engine>, Arc<CapturingHost>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("thread-pin").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let host = CapturingHost::new(root);
    let e = Engine::new(store, me, Profile::default(), host.clone());
    (e, host)
}

fn all_features() -> &'static [&'static str] {
    &["threads", "thread_pictures", "typing", "reactions", "cancel_send", "attachment-copy", "active", "client_kinds", "private_read"]
}

fn tiny_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, 1, 1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&[42, 128, 220, 255]).unwrap();
    bytes
}

fn queue_msg(store: &Store, id: &str, peer: &str, attachments: Vec<NewAttachment>) {
    store
        .queue_outgoing(
            &NewOutgoing {
                id: id.into(),
                peer: peer.into(),
                body: format!("msg {id}"),
                kind: None,
                reply_to: None,
                attachments,
            },
            &now(),
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pinned_contact_routes_all_thread_sends_and_attachments_over_pinned_hub() {
    let dir = std::env::temp_dir().join(format!("hc-pin-send-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("note.txt");
    std::fs::write(&file, b"hello").unwrap();

    let (first, second) = ordered_hubs().await;
    let (e, host) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    let t1 = crate::chat::key(PAT, Some("design"));
    let t2 = crate::chat::key(PAT, Some("ops"));
    for (name, id) in [("design", "t-design"), ("ops", "t-ops")] {
        e.store.put_thread(&first.url, &hub_thread(PAT, name, &format!("{id}-1"))).unwrap();
        e.store.put_thread(&second.url, &hub_thread(PAT, name, &format!("{id}-2"))).unwrap();
    }

    // POSITIVE CONTROL: unpinned Automatic picks `first` for main and threads.
    assert_eq!(e.send_route(PAT).unwrap().next.as_deref(), Some(first.url.as_str()));
    assert_eq!(e.send_route(&t1).unwrap().next.as_deref(), Some(first.url.as_str()));

    // Pinning the main chat routes ALL threads with that contact through `second`.
    host.take_events();
    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    let r1 = e.send_route(&t1).unwrap();
    let r2 = e.send_route(&t2).unwrap();
    assert_eq!(r1.pinned.as_deref(), Some(second.url.as_str()), "thread t1 must inherit contact pin");
    assert_eq!(r1.next.as_deref(), Some(second.url.as_str()), "thread t1 next hub must be pinned hub");
    assert_eq!(r2.pinned.as_deref(), Some(second.url.as_str()), "thread t2 must inherit contact pin");
    assert_eq!(r2.next.as_deref(), Some(second.url.as_str()), "thread t2 next hub must be pinned hub");

    let ev_peers: Vec<String> = host
        .take_events()
        .into_iter()
        .filter_map(|ev| match ev {
            Event::Chat { peer } => Some(peer),
            _ => None,
        })
        .collect();
    assert!(ev_peers.contains(&PAT.to_string()), "main chat notified: {ev_peers:?}");
    assert!(ev_peers.contains(&t1), "thread t1 notified on main pin change: {ev_peers:?}");
    assert!(ev_peers.contains(&t2), "thread t2 notified on main pin change: {ev_peers:?}");

    // Queue a thread message WITH an attachment in t1 and a plain thread message in t2.
    queue_msg(
        &e.store,
        "m-att",
        &t1,
        vec![NewAttachment { name: "note.txt".into(), bytes: 5, source: file.to_string_lossy().into_owned() }],
    );
    queue_msg(&e.store, "m-t2", &t2, vec![]);
    assert!(e.send_one("m-att").await.unwrap());
    assert!(e.send_one("m-t2").await.unwrap());

    assert!(first.seen().is_empty(), "non-pinned hub must receive zero thread sends/uploads: {:?}", first.seen());
    let paths: Vec<String> = second.seen().into_iter().map(|(_, p, _)| p).collect();
    assert!(paths.contains(&"/api/attachments".to_string()), "attachment must upload to pinned hub: {paths:?}");
    assert_eq!(
        paths.iter().filter(|p| p.as_str() == "/api/threads/send").count(),
        2,
        "both thread messages must send via pinned hub: {paths:?}"
    );
    second.clear();

    // Forwarding a hub-only attachment from `first` into thread `t1` while pinned to `second`
    // must NOT server-side copy on `first`; it passes through and uploads/sends to `second`.
    let src = synced_incoming("src-hub-only", PAT, &e.me.address(), None, "file from office", Some("att-src"));
    e.store.upsert_synced(&first.url, &e.me.address(), &src).unwrap();
    e.forward("fwd-1", &t1, "src-hub-only").await.unwrap();
    assert!(
        !first.seen().iter().any(|(_, p, _)| p == "/api/attachments/copy"),
        "forward into pinned thread must never server-copy on non-pinned hub: {:?}",
        first.seen()
    );
    assert!(e.send_one("fwd-1").await.unwrap());
    let fwd_paths: Vec<String> = second.seen().into_iter().map(|(_, p, _)| p).collect();
    assert!(fwd_paths.contains(&"/api/attachments".to_string()), "forwarded file uploads to pinned hub: {fwd_paths:?}");
    assert!(fwd_paths.contains(&"/api/threads/send".to_string()), "forwarded message sends via pinned hub: {fwd_paths:?}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unpin_restores_normal_routing_for_main_and_all_threads() {
    let dir = std::env::temp_dir().join(format!("hc-pin-unpin-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = ordered_hubs().await;
    let (e, _) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    let t1 = crate::chat::key(PAT, Some("design"));
    let t2 = crate::chat::key(PAT, Some("ops"));
    for (name, id) in [("design", "t-design"), ("ops", "t-ops")] {
        e.store.put_thread(&first.url, &hub_thread(PAT, name, &format!("{id}-1"))).unwrap();
        e.store.put_thread(&second.url, &hub_thread(PAT, name, &format!("{id}-2"))).unwrap();
    }

    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    // Take the pinned hub offline: main chat AND all threads must wait (no silent fallback to `first`).
    set_hub_state(&e, &second.url, HubState::Disconnected);
    queue_msg(&e.store, "q-main", PAT, vec![]);
    queue_msg(&e.store, "q-t1", &t1, vec![]);
    queue_msg(&e.store, "q-t2", &t2, vec![]);
    assert!(!e.send_one("q-main").await.unwrap(), "pinned main chat waits while pinned hub is down");
    assert!(!e.send_one("q-t1").await.unwrap(), "thread t1 must wait rather than silently falling back");
    assert!(!e.send_one("q-t2").await.unwrap(), "thread t2 must wait rather than silently falling back");
    assert!(first.seen().is_empty(), "zero silent fallback sends on non-pinned hub");

    // Unpinning restores Automatic routing for main chat and every thread at once.
    e.set_send_hub(PAT, None).unwrap();
    for peer in [PAT, t1.as_str(), t2.as_str()] {
        let r = e.send_route(peer).unwrap();
        assert_eq!(r.pinned, None, "{peer} must be unpinned");
        assert_eq!(r.next.as_deref(), Some(first.url.as_str()), "{peer} must resume Automatic routing");
    }
    assert!(e.send_one("q-main").await.unwrap());
    assert!(e.send_one("q-t1").await.unwrap());
    assert!(e.send_one("q-t2").await.unwrap());
    assert_eq!(first.seen().len(), 3, "all three queued messages must now go via Automatic hub");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pin_changed_from_inside_thread_applies_to_main_chat_and_sibling_threads() {
    let dir = std::env::temp_dir().join(format!("hc-pin-from-thread-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = ordered_hubs().await;
    let (e, host) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    let t1 = crate::chat::key(PAT, Some("design"));
    let t2 = crate::chat::key(PAT, Some("ops"));
    for (name, id) in [("design", "t-design"), ("ops", "t-ops")] {
        e.store.put_thread(&first.url, &hub_thread(PAT, name, &format!("{id}-1"))).unwrap();
        e.store.put_thread(&second.url, &hub_thread(PAT, name, &format!("{id}-2"))).unwrap();
    }

    // Change the pin from inside thread t1.
    host.take_events();
    e.set_send_hub(&t1, Some(&second.url)).unwrap();
    assert_eq!(e.send_route(PAT).unwrap().pinned.as_deref(), Some(second.url.as_str()), "main chat must get pin changed in thread");
    assert_eq!(e.send_route(PAT).unwrap().next.as_deref(), Some(second.url.as_str()));
    assert_eq!(e.send_route(&t2).unwrap().pinned.as_deref(), Some(second.url.as_str()), "sibling thread must get pin changed in thread");

    let ev_peers: Vec<String> = host
        .take_events()
        .into_iter()
        .filter_map(|ev| match ev {
            Event::Chat { peer } => Some(peer),
            _ => None,
        })
        .collect();
    assert!(ev_peers.contains(&PAT.to_string()), "main chat notified when thread changes pin");
    assert!(ev_peers.contains(&t1), "changed thread notified");
    assert!(ev_peers.contains(&t2), "sibling thread notified");

    // Unpin from inside sibling thread t2 -> clears main chat and all threads.
    e.set_send_hub(&t2, None).unwrap();
    for peer in [PAT, t1.as_str(), t2.as_str()] {
        let r = e.send_route(peer).unwrap();
        assert_eq!(r.pinned, None, "{peer} must be unpinned");
        assert_eq!(r.next.as_deref(), Some(first.url.as_str()));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreachable_or_missing_thread_pinned_hub_waits_and_never_falls_back() {
    let dir = std::env::temp_dir().join(format!("hc-pin-nofallback-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = ordered_hubs().await;
    let (e, _) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    // Thread held ONLY on `first` (not on pinned `second`).
    let only_first = crate::chat::key(PAT, Some("only-office"));
    e.store.put_thread(&first.url, &hub_thread(PAT, "only-office", "tid-only-1")).unwrap();
    e.set_send_hub(PAT, Some(&second.url)).unwrap();

    let r = e.send_route(&only_first).unwrap();
    assert_eq!(r.pinned.as_deref(), Some(second.url.as_str()));
    assert_eq!(r.next, None, "thread missing on pinned hub must wait, never fall back to non-pinned hub");
    assert_eq!(r.hubs.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), vec![first.url.as_str()]);
    queue_msg(&e.store, "q-only", &only_first, vec![]);
    assert!(!e.send_one("q-only").await.unwrap(), "queued send in thread not on pinned hub must wait");
    e.composing(&only_first, true);
    tokio::time::sleep(Duration::from_millis(80)).await;
    e.composing(&only_first, false);
    assert!(first.seen().is_empty(), "neither send nor typing may fall back to non-pinned hub: {:?}", first.seen());

    // Creating a new thread while pinned hub is disconnected must refuse, never silently create on `first`.
    set_hub_state(&e, &second.url, HubState::Disconnected);
    assert!(e.create_thread(PAT, "fresh").await.is_err(), "create_thread must refuse while pinned hub is down");
    assert!(first.seen().is_empty(), "create_thread must not fall back to non-pinned hub");

    // Creating a new thread while pinned hub lacks `threads` feature must refuse, never silently create on `first`.
    set_hub_state(&e, &second.url, HubState::Connected);
    e.hubs.lock().unwrap().get_mut(&second.url).unwrap().status.features.retain(|f| f != "threads");
    assert!(e.create_thread(PAT, "fresh").await.is_err(), "create_thread must refuse when pinned hub lacks threads");
    assert!(first.seen().is_empty(), "create_thread must not fall back when pinned hub lacks threads");

    // Once pinned hub supports threads and is connected, create_thread creates ONLY on pinned hub.
    e.hubs.lock().unwrap().get_mut(&second.url).unwrap().status.features.push("threads".into());
    let created = e.create_thread(PAT, "fresh").await.unwrap();
    assert_eq!(created.thread.hubs, vec![second.url.clone()], "thread created on pinned hub");
    assert!(first.seen().is_empty(), "non-pinned hub must not receive create_thread");
    assert_eq!(second.seen().len(), 1);
    assert_eq!(second.seen()[0].1, "/api/threads");

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pinned_contact_thread_typing_receipts_reactions_and_unsend_use_pinned_hub() {
    let dir = std::env::temp_dir().join(format!("hc-pin-traffic-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = ordered_hubs().await;
    let (e, _) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    let t1 = crate::chat::key(PAT, Some("design"));
    e.store.put_thread(&first.url, &hub_thread(PAT, "design", "td-1")).unwrap();
    e.store.put_thread(&second.url, &hub_thread(PAT, "design", "td-2")).unwrap();

    // Pin contact to `second`.
    e.set_send_hub(PAT, Some(&second.url)).unwrap();

    // 1. Typing in thread goes ONLY to pinned hub.
    e.composing(&t1, true);
    for _ in 0..20 {
        if !second.seen().is_empty() || !first.seen().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    e.composing(&t1, false);
    assert!(first.seen().is_empty(), "typing in thread must not go to non-pinned hub: {:?}", first.seen());
    assert!(!second.seen().is_empty() && second.seen().iter().all(|(_, p, _)| p == "/api/typing"), "typing must go to pinned hub: {:?}", second.seen());
    second.clear();

    // 2. Send in thread goes ONLY to pinned hub.
    queue_msg(&e.store, "m-pin", &t1, vec![]);
    assert!(e.send_one("m-pin").await.unwrap());
    assert!(first.seen().is_empty());
    assert_eq!(second.seen().len(), 1);
    assert_eq!(second.seen()[0].1, "/api/threads/send");
    second.clear();

    // 3. Reaction on a thread message held on BOTH hubs queues ONLY for pinned hub.
    let inc_both = synced_incoming("inc-both", PAT, &e.me.address(), Some("design"), "on both hubs", None);
    e.store.upsert_synced(&first.url, &e.me.address(), &inc_both).unwrap();
    e.store.upsert_synced(&second.url, &e.me.address(), &inc_both).unwrap();
    e.react("inc-both", "👍", "add").unwrap();
    assert!(e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().is_empty(), "reaction must not queue on non-pinned hub");
    assert_eq!(e.store.pending_reactions_for_hub(&second.url, i64::MAX).unwrap().len(), 1, "reaction must queue on pinned hub");

    // 4. Unsend of our thread message held on `second` hits only its holding hub `second` (and refuses if `second` is down).
    set_hub_state(&e, &second.url, HubState::Disconnected);
    assert!(e.cancel_message("m-pin").await.is_err());
    assert!(first.seen().is_empty(), "unsend must never touch non-holding hub");
    set_hub_state(&e, &second.url, HubState::Connected);
    let draft = e.cancel_message("m-pin").await.unwrap();
    assert_eq!(draft.peer, t1);
    assert!(first.seen().is_empty());
    assert_eq!(second.seen().len(), 1);
    assert_eq!(second.seen()[0].1, "/api/messages/m-pin/cancel");
    second.clear();

    // 5. Read receipt for the thread message (even though `first` inserted it first!) goes ONLY to pinned hub.
    let inc_first_only = synced_incoming("inc-first-only", PAT, &e.me.address(), Some("design"), "office only", None);
    e.store.upsert_synced(&first.url, &e.me.address(), &inc_first_only).unwrap();
    e.mark_read(&t1).await.unwrap();
    assert!(first.seen().is_empty(), "read receipt must not leak to non-pinned hub: {:?}", first.seen());
    assert_eq!(second.seen().len(), 1, "read receipt for inc-both must go to pinned hub: {:?}", second.seen());
    assert_eq!(second.seen()[0].1, "/api/receipts");
    assert!(second.seen()[0].2.contains("inc-both"));
    second.clear();

    // 6. Foreground thread active reporting attaches thread context ONLY on the pinned hub.
    e.active.store(true, std::sync::atomic::Ordering::Relaxed);
    *e.open_thread.lock().unwrap() = Some((PAT.into(), "design".into(), e.store.thread_of(PAT, "design").unwrap()));
    e.report_active(true).await;
    let first_act: Vec<serde_json::Value> = first
        .seen()
        .into_iter()
        .filter(|(_, p, _)| p == "/api/devices/active")
        .map(|(_, _, b)| serde_json::from_str(&b).unwrap())
        .collect();
    let second_act: Vec<serde_json::Value> = second
        .seen()
        .into_iter()
        .filter(|(_, p, _)| p == "/api/devices/active")
        .map(|(_, _, b)| serde_json::from_str(&b).unwrap())
        .collect();
    assert_eq!(first_act.len(), 1);
    assert!(first_act[0].get("thread").is_none(), "non-pinned hub must not get per-thread active pair: {}", first_act[0]);
    assert_eq!(second_act.len(), 1);
    assert_eq!(second_act[0]["thread"]["thread"], "design", "pinned hub must get per-thread active pair: {}", second_act[0]);

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsend_withdraws_from_holding_hubs_unchanged_and_docs_drop_pin_exception() {
    let dir = std::env::temp_dir().join(format!("hc-pin-unsend-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = ordered_hubs().await;
    let (e, _) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    let t1 = crate::chat::key(PAT, Some("design"));
    e.store.put_thread(&first.url, &hub_thread(PAT, "design", "td-1")).unwrap();
    e.store.put_thread(&second.url, &hub_thread(PAT, "design", "td-2")).unwrap();

    // Send a thread message on `first` BEFORE pinning to `second`.
    queue_msg(&e.store, "m-pre-pin", &t1, vec![]);
    assert!(e.send_one("m-pre-pin").await.unwrap());
    assert_eq!(first.seen().len(), 1);
    assert_eq!(first.seen()[0].1, "/api/threads/send");
    first.clear();

    // Seed a second outgoing thread message held on BOTH `first` and `second`.
    let out_both = synced_incoming("m-both", &e.me.address(), PAT, Some("design"), "on both", None);
    e.store.upsert_synced(&first.url, &e.me.address(), &out_both).unwrap();
    e.store.upsert_synced(&second.url, &e.me.address(), &out_both).unwrap();

    // Pin contact to `second`.
    e.set_send_hub(PAT, Some(&second.url)).unwrap();

    // Unsend of `m-pre-pin` (held ONLY on off-pin `first`): refuses if `first` is down,
    // and when `first` is connected contacts ONLY `first` (never `second`).
    set_hub_state(&e, &first.url, HubState::Disconnected);
    assert!(e.cancel_message("m-pre-pin").await.is_err(), "unsend must refuse when off-pin holding hub is disconnected");
    assert!(second.seen().is_empty(), "unsend must not contact non-holding pinned hub");
    assert!(e.store.message("m-pre-pin").unwrap().is_some(), "local copy stays when holding hub unreachable");

    set_hub_state(&e, &first.url, HubState::Connected);
    let draft = e.cancel_message("m-pre-pin").await.unwrap();
    assert_eq!(draft.peer, t1);
    assert_eq!(first.seen().len(), 1, "unsend must contact off-pin holding hub: {:?}", first.seen());
    assert_eq!(first.seen()[0].1, "/api/messages/m-pre-pin/cancel");
    assert!(second.seen().is_empty(), "unsend must not contact non-holding pinned hub: {:?}", second.seen());
    assert!(e.store.message("m-pre-pin").unwrap().is_none());
    first.clear();

    // Unsend of `m-both` (held on BOTH `first` and `second`): refuses if off-pin `first` is down,
    // and when both are connected contacts BOTH hubs so no off-pin copy remains deliverable.
    set_hub_state(&e, &first.url, HubState::Disconnected);
    assert!(e.cancel_message("m-both").await.is_err(), "unsend must refuse when any holding hub is unreachable");
    assert!(second.seen().is_empty(), "no partial cancel when off-pin holding hub is disconnected");
    assert!(e.store.message("m-both").unwrap().is_some());

    set_hub_state(&e, &first.url, HubState::Connected);
    e.cancel_message("m-both").await.unwrap();
    assert_eq!(first.seen().len(), 1, "unsend must cancel off-pin copy on first: {:?}", first.seen());
    assert_eq!(first.seen()[0].1, "/api/messages/m-both/cancel");
    assert_eq!(second.seen().len(), 1, "unsend must cancel pinned copy on second: {:?}", second.seen());
    assert_eq!(second.seen()[0].1, "/api/messages/m-both/cancel");
    assert!(e.store.message("m-both").unwrap().is_none());

    // User 2026-12-07: unsend is unchanged behaviour (not pin traffic), never described as a pin exception.
    let docs = include_str!("../../../docs/threads.md");
    let pin_doc = docs
        .lines()
        .find(|l| l.contains("Hub pinning is per contact"))
        .expect("docs/threads.md must document per-contact hub pinning")
        .to_ascii_lowercase();
    assert!(
        !pin_doc.contains("exception"),
        "docs/threads.md hub-pinning section must not describe unsend as a pin exception: {pin_doc}"
    );
    assert!(
        docs.lines()
            .filter(|l| {
                let lc = l.to_ascii_lowercase();
                lc.contains("unsend") || lc.contains("cancel_send")
            })
            .all(|l| !l.to_ascii_lowercase().contains("exception")),
        "docs/threads.md must not describe unsend as an exception"
    );
    assert!(
        pin_doc.contains("unsend") && pin_doc.contains("not pin traffic"),
        "docs/threads.md hub-pinning section must state that unsend is not pin traffic: {pin_doc}"
    );
    assert!(
        !docs.contains("reactions, unsend,"),
        "docs/threads.md must not list unsend as pin-only traffic"
    );

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_reactions_recheck_current_pin_at_drain_and_expose_visible_waiting_state() {
    let dir = std::env::temp_dir().join(format!("hc-pin-react-drain-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = ordered_hubs().await;
    let (e, host) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_hub_reactions(&first.url, true).unwrap();
    e.store.set_hub_reactions(&second.url, true).unwrap();
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    e.store.put_thread(&first.url, &hub_thread(PAT, "design", "td-1")).unwrap();
    e.store.put_thread(&second.url, &hub_thread(PAT, "design", "td-2")).unwrap();

    let client_first = e.hubs.lock().unwrap().get(&first.url).unwrap().client.clone();
    let client_second = e.hubs.lock().unwrap().get(&second.url).unwrap().client.clone();
    let rx_feats = vec!["reactions".to_string()];

    // Case A: message ONLY on `first`. Queue reaction while unpinned, then pin contact to `second`.
    let m_first_only = synced_incoming("rx-first-only", PAT, &e.me.address(), Some("design"), "office only", None);
    e.store.upsert_synced(&first.url, &e.me.address(), &m_first_only).unwrap();
    e.react("rx-first-only", "👍", "add").unwrap();
    assert_eq!(e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().len(), 1);

    e.set_send_hub(PAT, Some(&second.url)).unwrap();

    // Drain on `first` MUST NOT send off-pin; drain on `second` MUST NOT send because `second` lacks message.
    e.tell_reactions(&client_first, &first.url, &rx_feats).await.unwrap();
    e.tell_reactions(&client_second, &second.url, &rx_feats).await.unwrap();
    assert!(first.seen().is_empty(), "tell_reactions must never drain to off-pin hub: {:?}", first.seen());
    assert!(second.seen().is_empty(), "pinned hub must not post reaction for message it doesn't hold: {:?}", second.seen());
    assert_eq!(
        e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().len(),
        1,
        "queued reaction must remain queued while pinned hub doesn't hold message"
    );

    // Off-pin hub lacking `reactions` feature must NOT drop a reaction pinned elsewhere.
    host.take_events();
    e.tell_reactions(&client_first, &first.url, &[]).await.unwrap();
    assert_eq!(
        e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().len(),
        1,
        "off-pin hub lacking reactions feature must not drop queued reaction"
    );
    assert!(
        !host.take_events().iter().any(|ev| matches!(ev, Event::ReactionFailed { .. })),
        "off-pin hub must not emit ReactionFailed"
    );

    // Message JSON must expose visible waiting state (`pending_reactions` with `not_on_pinned_hub: true`).
    let msg_json = serde_json::to_value(e.store.message("rx-first-only").unwrap().unwrap()).unwrap();
    let pending_arr = msg_json["pending_reactions"]
        .as_array()
        .expect("Message JSON must expose pending_reactions for visible waiting state");
    assert_eq!(pending_arr.len(), 1, "expected 1 pending reaction: {msg_json}");
    assert_eq!(pending_arr[0]["emoji"], "👍");
    assert_eq!(pending_arr[0]["op"], "add");
    assert_eq!(pending_arr[0]["not_on_pinned_hub"], true);

    // Unpin back to Automatic -> `first` now drains the queued reaction and clears visible waiting state.
    e.set_send_hub(PAT, None).unwrap();
    e.tell_reactions(&client_first, &first.url, &rx_feats).await.unwrap();
    assert_eq!(first.seen().len(), 1, "after unpinning, first must drain queued reaction: {:?}", first.seen());
    assert_eq!(first.seen()[0].1, "/api/reactions");
    assert!(e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().is_empty());
    let msg_after = serde_json::to_value(e.store.message("rx-first-only").unwrap().unwrap()).unwrap();
    assert!(
        msg_after.get("pending_reactions").is_none(),
        "completed reaction must clear pending_reactions: {msg_after}"
    );
    first.clear();

    // Case B: message held on BOTH `first` and `second`.
    // Queue while pinned to `first` (offline), then switch pin to `second` (connected).
    let m_both = synced_incoming("rx-both", PAT, &e.me.address(), Some("design"), "on both", None);
    e.store.upsert_synced(&first.url, &e.me.address(), &m_both).unwrap();
    e.store.upsert_synced(&second.url, &e.me.address(), &m_both).unwrap();
    e.set_send_hub(PAT, Some(&first.url)).unwrap();
    set_hub_state(&e, &first.url, HubState::Disconnected);
    e.react("rx-both", "❤️", "add").unwrap();
    assert_eq!(e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().len(), 1);
    assert!(e.store.pending_reactions_for_hub(&second.url, i64::MAX).unwrap().is_empty());

    // Reconnect `first`, switch pin to `second`.
    set_hub_state(&e, &first.url, HubState::Connected);
    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    e.tell_reactions(&client_first, &first.url, &rx_feats).await.unwrap();
    assert!(first.seen().is_empty(), "old pinned hub must not drain after pin moved: {:?}", first.seen());

    e.tell_reactions(&client_second, &second.url, &rx_feats).await.unwrap();
    assert_eq!(second.seen().len(), 1, "new pinned hub holding message must drain queued reaction: {:?}", second.seen());
    assert_eq!(second.seen()[0].1, "/api/reactions");
    assert!(
        e.store.pending_reactions_for_hub(&first.url, i64::MAX).unwrap().is_empty(),
        "stale off-pin pending row must be cleared once pinned hub completes it"
    );
    assert!(e.store.pending_reactions_for_hub(&second.url, i64::MAX).unwrap().is_empty());
    let both_after = serde_json::to_value(e.store.message("rx-both").unwrap().unwrap()).unwrap();
    assert!(both_after.get("pending_reactions").is_none());

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_and_retried_outbound_paths_recheck_current_pin_at_drain() {
    let dir = std::env::temp_dir().join(format!("hc-pin-all-drain-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("note.txt");
    std::fs::write(&file, b"hello").unwrap();

    let (first, second) = ordered_hubs().await;
    let (e, _) = new_engine(dir.clone());
    attach_hub(&e, &first.url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second.url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first.url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second.url, &[roster_pat(true)]).unwrap();

    let t1 = crate::chat::key(PAT, Some("design"));
    e.store.put_thread(&first.url, &hub_thread(PAT, "design", "td-1")).unwrap();
    e.store.put_thread(&second.url, &hub_thread(PAT, "design", "td-2")).unwrap();

    let client_first = e.hubs.lock().unwrap().get(&first.url).unwrap().client.clone();
    let client_second = e.hubs.lock().unwrap().get(&second.url).unwrap().client.clone();

    // 1. Queued hub-only forwarded attachment: server-copied on `first` while unpinned, then pinned to `second`.
    // At drain time `route_of` MUST NOT route to off-pin `first`; must wait until unpinned.
    let src = synced_incoming("src-fwd", PAT, &e.me.address(), None, "file from office", Some("att-src"));
    e.store.upsert_synced(&first.url, &e.me.address(), &src).unwrap();
    e.forward("fwd-off-pin", &t1, "src-fwd").await.unwrap();
    assert!(first.seen().iter().any(|(_, p, _)| p == "/api/attachments/copy"));
    first.clear();

    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    let fwd_msg = e.store.message("fwd-off-pin").unwrap().unwrap();
    assert!(
        e.route_of(&fwd_msg, &e.connected_hubs()).unwrap().is_none(),
        "hub-only forward on off-pin hub must wait rather than bypassing the pin"
    );
    assert!(!e.send_one("fwd-off-pin").await.unwrap());
    assert!(first.seen().is_empty(), "off-pin hub must not receive queued forward send: {:?}", first.seen());

    // Unpinning allows the queued forward on `first` to drain.
    e.set_send_hub(PAT, None).unwrap();
    assert!(e.send_one("fwd-off-pin").await.unwrap());
    assert!(first.seen().iter().any(|(_, p, _)| p == "/api/threads/send"));
    first.clear();

    // 2. Stale-route `send_one_on` (sends & attachments): route picked for `first` BEFORE pin changed to `second`.
    // Must re-check current pin before uploading/sending, leave row cleanly queued, and zero requests on `first`.
    queue_msg(
        &e.store,
        "m-stale-route",
        &t1,
        vec![NewAttachment { name: "note.txt".into(), bytes: 5, source: file.to_string_lossy().into_owned() }],
    );
    let stale_route = (first.url.clone(), client_first.clone(), 10_000_000u64);
    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    assert!(
        !e.send_one_on("m-stale-route", stale_route).await.unwrap(),
        "send_one_on must refuse stale off-pin route"
    );
    assert!(first.seen().is_empty(), "off-pin hub must receive zero uploads or sends: {:?}", first.seen());
    let queued_row = e.store.message("m-stale-route").unwrap().unwrap();
    assert_eq!(queued_row.state, "queued");
    assert!(queued_row.error.is_none());
    // Now normal drain uses pinned `second`.
    assert!(e.send_one("m-stale-route").await.unwrap());
    assert!(second.seen().iter().any(|(_, p, _)| p == "/api/attachments"));
    assert!(second.seen().iter().any(|(_, p, _)| p == "/api/threads/send"));
    second.clear();

    // 3. Queued thread reopen (`tell_threads`): queued while unpinned on closed hubs, then pinned to `second`.
    // Reopen stays strictly pinned (never posts to off-pin `first`); explicit Close converges across connected
    // holding hubs per user 2026-12-08 ruling #3 (covered in engine_thread_move_tests).
    let closed = |id: &str| -> HubThread {
        serde_json::from_value(serde_json::json!({
            "id": id, "with": PAT, "peer_owner": PEER_OWNER, "thread": "design", "state": "closed", "rev": 2,
            "created_by": PAT, "created_at": "2026-12-07T00:00:00.000Z", "state_by": PAT, "state_at": "2026-12-07T00:05:00.000Z"
        })).unwrap()
    };
    e.store.put_thread(&first.url, &closed("td-1")).unwrap();
    e.store.put_thread(&second.url, &closed("td-2")).unwrap();
    e.set_send_hub(PAT, None).unwrap();
    e.set_thread_open(PAT, "design", true).unwrap();
    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    let thread_feats = vec!["threads".to_string()];
    e.tell_threads(&client_first, &first.url, &thread_feats).await.unwrap();
    assert!(first.seen().is_empty(), "tell_threads must not post reopen to off-pin hub: {:?}", first.seen());
    e.tell_threads(&client_second, &second.url, &thread_feats).await.unwrap();
    assert_eq!(second.seen().len(), 1, "pinned hub must receive owed thread reopen: {:?}", second.seen());
    assert_eq!(second.seen()[0].1, "/api/threads/state");
    second.clear();

    // 4. Unloaded read receipts (`read_unloaded`): must skip off-pin hub even if caller passed it.
    let mut clients = HashMap::new();
    clients.insert(first.url.clone(), client_first.clone());
    clients.insert(second.url.clone(), client_second.clone());
    e.store.set_meta(&start_key(&first.url), "1700000000000").unwrap();
    e.read_unloaded(
        &t1,
        &[crate::store::Unloaded {
            hub: first.url.clone(),
            count: 2,
            before: None,
            listed_id: None,
        }],
        &clients,
    )
    .await;
    assert!(first.seen().is_empty(), "read_unloaded must not contact off-pin hub: {:?}", first.seen());

    // 5. Thread picture (`set_thread_picture`): posts ONLY to pinned hub, never off-pin hub.
    e.set_thread_picture(PAT, "design", None, Some((tiny_png(), 1))).await.unwrap();
    assert!(first.seen().is_empty(), "set_thread_picture must not post to off-pin hub: {:?}", first.seen());
    assert_eq!(second.seen().len(), 1);
    assert_eq!(second.seen()[0].1, "/api/threads/picture");
    second.clear();

    // 6. Mid-typing pin switch: beats redirect immediately from `first` to `second`.
    e.set_send_hub(PAT, Some(&first.url)).unwrap();
    e.composing(&t1, true);
    for _ in 0..20 {
        if !first.seen().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(!first.seen().is_empty(), "typing must start on first while pinned to first");
    e.set_send_hub(PAT, Some(&second.url)).unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    first.clear();
    second.clear();
    e.composing(&t1, true);
    for _ in 0..50 {
        if !second.seen().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    e.composing(&t1, false);
    assert!(first.seen().is_empty(), "typing after pin switch must not hit old hub: {:?}", first.seen());
    assert!(!second.seen().is_empty() && second.seen().iter().all(|(_, p, _)| p == "/api/typing"));

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_picture_get_retry_rechecks_current_pin_mid_flight() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = std::env::temp_dir().join(format!("hc-pin-tpic-get-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();

    // Bind two listeners and sort by URL so store.thread_hubs (ORDER BY hub) deterministically tries `first` before `second`.
    let l1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let l2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let u1 = format!("http://{}", l1.local_addr().unwrap());
    let u2 = format!("http://{}", l2.local_addr().unwrap());
    let ((first_listener, first_url), (second_listener, second_url)) =
        if u1 < u2 { ((l1, u1), (l2, u2)) } else { ((l2, u2), (l1, u1)) };

    let first_seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let second_seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let first_entered = Arc::new(tokio::sync::Notify::new());
    let first_release = Arc::new(tokio::sync::Notify::new());

    let t1 = {
        let seen = first_seen.clone();
        let entered = first_entered.clone();
        let release = first_release.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = first_listener.accept().await {
                let seen = seen.clone();
                let entered = entered.clone();
                let release = release.clone();
                tokio::spawn(async move {
                    let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                    let head = loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break String::from_utf8_lossy(&buf[..at]).to_string();
                        }
                    };
                    let method = head.split(' ').next().unwrap_or("").to_string();
                    let path = head.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                    seen.lock().unwrap().push((method.clone(), path.clone()));
                    if method == "GET" && path == "/api/threads/picture" {
                        entered.notify_one();
                        release.notified().await;
                    }
                    let _ = stream
                        .write_all(b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                        .await;
                });
            }
        })
    };

    let valid_pic = crate::pictures::from_png(crate::pictures::next_revision(None).unwrap(), tiny_png(), 1).unwrap();
    let second_body = serde_json::json!({
        "id": "td-2",
        "with": PAT,
        "peer_owner": PEER_OWNER,
        "thread": "design",
        "picture": valid_pic
    })
    .to_string();
    let t2 = {
        let seen = second_seen.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = second_listener.accept().await {
                let seen = seen.clone();
                let body = second_body.clone();
                tokio::spawn(async move {
                    let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                    let head = loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break String::from_utf8_lossy(&buf[..at]).to_string();
                        }
                    };
                    let method = head.split(' ').next().unwrap_or("").to_string();
                    let path = head.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                    seen.lock().unwrap().push((method, path));
                    let answer = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        })
    };

    let (e, _) = new_engine(dir.clone());
    attach_hub(&e, &first_url, "Office", HubState::Connected, all_features());
    attach_hub(&e, &second_url, "Home", HubState::Connected, all_features());
    e.store.set_roster(&first_url, &[roster_pat(true)]).unwrap();
    e.store.set_roster(&second_url, &[roster_pat(true)]).unwrap();
    e.store.put_thread(&first_url, &hub_thread(PAT, "design", "td-1")).unwrap();
    e.store.put_thread(&second_url, &hub_thread(PAT, "design", "td-2")).unwrap();
    assert!(e.store.send_hub(PAT).unwrap().is_none(), "must start unpinned");

    // Start thread_picture while uncached and unpinned; pin to `first` while `first`'s GET is in flight.
    let e_bg = Arc::clone(&e);
    let fetch = tokio::spawn(async move { e_bg.thread_picture(PAT, "design").await });
    tokio::time::timeout(Duration::from_secs(5), first_entered.notified())
        .await
        .expect("first hub must receive the initial unpinned GET");
    e.set_send_hub(PAT, Some(&first_url)).unwrap();
    first_release.notify_one();

    let res = fetch.await.unwrap().unwrap();
    assert_eq!(
        *first_seen.lock().unwrap(),
        vec![("GET".to_string(), "/api/threads/picture".to_string())],
        "first hub should have received the initial GET"
    );
    assert!(
        second_seen.lock().unwrap().is_empty(),
        "thread_picture GET retry must re-check current pin and never contact off-pin hub: {:?}",
        second_seen.lock().unwrap()
    );
    assert!(res.is_none(), "off-pin fallback must not populate cached picture");

    // Positive control: pinning to `second` lets `thread_picture` fetch from `second` without touching `first`.
    e.set_send_hub(PAT, Some(&second_url)).unwrap();
    let got = e.thread_picture(PAT, "design").await.unwrap();
    assert!(got.is_some(), "pinned hub holding thread picture must succeed");
    assert_eq!(second_seen.lock().unwrap().len(), 1);
    assert_eq!(first_seen.lock().unwrap().len(), 1, "off-pin first hub must receive no further GET");

    t1.abort();
    t2.abort();
    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Multi-hub, "a plan stays" (docs/multi-hub.md): a message the priority hub
/// may have taken is asked of that hub only; one it surely didn't get is free.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_a_priority_hub_may_have_never_goes_through_another_one() {
    let dir = std::env::temp_dir().join(format!("hc-handed-{}", uuid::Uuid::new_v4().simple()));
    let (e, _host) = new_engine(dir);
    // takes the request, never answers; and one that isn't there
    let mute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mute_url = format!("http://{}", mute.local_addr().unwrap());
    let task = tokio::spawn(async move {
        while let Ok((mut s, _)) = mute.accept().await {
            let _ = tokio::io::AsyncReadExt::read(&mut s, &mut [0u8; 4096]).await;
        }
    });
    let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gone_url = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    for url in [&mute_url, &gone_url] {
        attach_hub(&e, url, "Hub", HubState::Connected, all_features());
        e.store.set_roster(url, &[roster_pat(true)]).unwrap();
    }

    e.set_send_hub(PAT, Some(&gone_url)).unwrap();
    queue_msg(&e.store, "free", PAT, vec![]);
    let _ = e.send_one("free").await;
    assert_eq!(e.store.handed("free").unwrap(), None);

    e.set_send_hub(PAT, Some(&mute_url)).unwrap();
    queue_msg(&e.store, "held", PAT, vec![]);
    let _ = e.send_one("held").await;
    assert_eq!(e.store.handed("held").unwrap(), Some((mute_url.clone(), false)));

    // it went by what the hubs said about their devices, and the other hub would be next now
    e.store.hand_over("held", &mute_url, true).unwrap();
    e.set_send_hub(PAT, Some(&gone_url)).unwrap();
    let route = |id: &str| e.route_of(&e.store.message(id).unwrap().unwrap(), &e.connected_hubs()).unwrap().map(|r| r.0);
    assert_eq!(route("held").as_deref(), Some(mute_url.as_str()));
    assert_eq!(route("free").as_deref(), Some(gone_url.as_str()));
    set_hub_state(&e, &mute_url, HubState::Disconnected);
    assert_eq!(route("held"), None, "waits for the hub that may have it");
    // without that knowledge the person's choice of another hub moves it, as before
    e.store.hand_over("held", &mute_url, false).unwrap();
    assert_eq!(route("held").as_deref(), Some(gone_url.as_str()));
    // removed here: free again
    e.store.hand_over("held", &mute_url, true).unwrap();
    e.hubs.lock().unwrap().remove(&mute_url);
    assert_eq!(route("held").as_deref(), Some(gone_url.as_str()));
    task.abort();
}

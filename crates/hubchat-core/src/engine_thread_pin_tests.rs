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
                            "peer_owner": "o1",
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
        "peer_owner": "o1",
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
            retry_now: Arc::new(tokio::sync::Notify::new()),
            kick: Arc::new(tokio::sync::Notify::new()),
            fill: Arc::new(tokio::sync::Notify::new()),
            status: HubStatus {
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
    &["threads", "typing", "reactions", "cancel_send", "attachment-copy", "active", "client_kinds", "private_read"]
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

    // 4. Unsend of our thread message hits ONLY pinned hub (and refuses without touching `first` if `second` is down).
    set_hub_state(&e, &second.url, HubState::Disconnected);
    assert!(e.cancel_message("m-pin").await.is_err());
    assert!(first.seen().is_empty(), "unsend must never touch non-pinned hub when pinned hub is offline");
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

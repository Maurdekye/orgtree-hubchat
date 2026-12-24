//! Automatic thread move when switching a contact's pinned hub (docket
//! threads-switching-a-thread-s-pinned-hub-moves-th, user 2026-12-08:
//! "if i swithc a pinned hub for a thread, the thres should judt be crssted
//! there snd messsges move theee, like when adding a client to a new hub").
use super::*;
use crate::hub::RosterEntry;
use crate::hub_threads::{HubThread, ThreadChange};
use crate::hub_v2::SyncedMessage;
use crate::pictures::{from_png, next_revision};
use crate::store::NewAttachment;
use std::collections::VecDeque;

const PAT: &str = "primordial-engine.org.ce07d8";
const PEER_OWNER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct MoveHost {
    events: Mutex<Vec<Event>>,
    root: PathBuf,
}
impl MoveHost {
    fn new(root: PathBuf) -> Arc<Self> {
        Arc::new(Self { events: Mutex::new(Vec::new()), root })
    }
}
impl Host for MoveHost {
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

#[derive(Clone)]
enum CreateBehavior {
    Ok,
    ConflictClosed { id: String, rev: i64, state_at: String },
    RateLimit { retry_after: u64, detail: String },
    Status { code: u16, detail: String },
}

struct MockMoveHubState {
    name: String,
    version: String,
    features: Vec<String>,
    roster: Vec<serde_json::Value>,
    create_plan: VecDeque<CreateBehavior>,
    seen: Vec<(String, String, serde_json::Value)>,
    next_tid: usize,
    parked_syncs: usize,
}

struct MockMoveHub {
    url: String,
    state: Arc<Mutex<MockMoveHubState>>,
    notify: Arc<tokio::sync::Notify>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for MockMoveHub {
    fn drop(&mut self) {
        self.notify.notify_waiters();
        self.task.abort();
    }
}
impl MockMoveHub {
    fn seen(&self) -> Vec<(String, String, serde_json::Value)> {
        self.state.lock().unwrap().seen.clone()
    }
    fn clear(&self) {
        self.state.lock().unwrap().seen.clear();
    }
}

async fn start_move_hub(name: &str, features: &[&str], roster: Vec<serde_json::Value>) -> MockMoveHub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(Mutex::new(MockMoveHubState {
        name: name.to_owned(),
        version: "2.9.0".to_owned(),
        features: features.iter().map(|s| (*s).to_owned()).collect(),
        roster,
        create_plan: VecDeque::new(),
        seen: Vec::new(),
        next_tid: 1,
        parked_syncs: 0,
    }));
    let notify = Arc::new(tokio::sync::Notify::new());
    let (st_srv, nt_srv) = (state.clone(), notify.clone());
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let (st, nt) = (st_srv.clone(), nt_srv.clone());
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut buf = [0u8; 8192];
                let split = loop {
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&bytes[..split]).to_string();
                let len = head
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap_or(0)))
                    .unwrap_or(0);
                while bytes.len() < split + len {
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    bytes.extend_from_slice(&buf[..n]);
                }
                let req_line = head.lines().next().unwrap_or("").to_string();
                let method = req_line.split(' ').next().unwrap_or("").to_string();
                let path = req_line.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                let req_json: serde_json::Value = if len > 0 {
                    serde_json::from_slice(&bytes[split..split + len]).unwrap_or(serde_json::Value::Null)
                } else {
                    serde_json::Value::Null
                };

                if !matches!(path.as_str(), "/healthz" | "/api/register" | "/api/roster" | "/api/sync" | "/api/conversations") {
                    st.lock().unwrap().seen.push((method.clone(), path.clone(), req_json.clone()));
                }

                let (status, extra_hdr, body): (u16, String, serde_json::Value) = if path == "/healthz" {
                    let s = st.lock().unwrap();
                    (
                        200,
                        String::new(),
                        serde_json::json!({
                            "ok": true,
                            "name": s.name,
                            "orgs": 1,
                            "version": s.version,
                            "features": s.features,
                            "max_attachment_bytes": 10_000_000
                        }),
                    )
                } else if path == "/api/register" {
                    let s = st.lock().unwrap();
                    (200, String::new(), serde_json::json!({ "name": s.name, "roster": s.roster }))
                } else if path == "/api/roster" {
                    let s = st.lock().unwrap();
                    (200, String::new(), serde_json::json!({ "roster": s.roster }))
                } else if path == "/api/conversations" {
                    (200, String::new(), serde_json::json!({ "conversations": [] }))
                } else if path == "/api/sync" {
                    let wait = req_json.get("wait").and_then(|v| v.as_u64()).unwrap_or(0);
                    let first_cursor = req_json.get("cursor").and_then(|v| v.as_str()).is_none();
                    if wait > 0 && !first_cursor {
                        let wake = nt.notified();
                        tokio::pin!(wake);
                        wake.as_mut().enable();
                        st.lock().unwrap().parked_syncs += 1;
                        let _ = tokio::time::timeout(Duration::from_millis(600), wake).await;
                    }
                    let s = st.lock().unwrap();
                    let online: Vec<String> = s
                        .roster
                        .iter()
                        .filter(|r| r["online"].as_bool() == Some(true))
                        .filter_map(|r| r["slug"].as_str().map(str::to_owned))
                        .collect();
                    let mut resp = serde_json::json!({
                        "name": s.name,
                        "version": s.version,
                        "cursor": "c1",
                        "changes": [],
                        "roster": s.roster,
                        "roster_removed": [],
                        "online": online,
                        "more": false
                    });
                    if s.features.iter().any(|f| f == "threads") {
                        resp["threads"] = serde_json::json!({ "cursor": "1", "changes": [], "more": false, "reset": false });
                    }
                    (200, String::new(), resp)
                } else if path == "/api/threads" && method == "POST" {
                    let mut s = st.lock().unwrap();
                    let behavior = s.create_plan.pop_front().unwrap_or(CreateBehavior::Ok);
                    let with = req_json["with"].as_str().unwrap_or(PAT).to_owned();
                    let thread = req_json["thread"].as_str().unwrap_or("t").to_owned();
                    match behavior {
                        CreateBehavior::Ok => {
                            let n = s.next_tid;
                            s.next_tid += 1;
                            let id = format!("b-{thread}-{n}");
                            (
                                200,
                                String::new(),
                                serde_json::json!({
                                    "thread": {
                                        "id": id,
                                        "with": with,
                                        "peer_owner": PEER_OWNER,
                                        "thread": thread,
                                        "state": "open",
                                        "rev": 1,
                                        "created_by": with,
                                        "created_at": "2026-12-08T21:05:00.000Z",
                                        "state_by": with,
                                        "state_at": "2026-12-08T21:05:00.000Z"
                                    }
                                }),
                            )
                        }
                        CreateBehavior::ConflictClosed { id, rev, state_at } => (
                            409,
                            String::new(),
                            serde_json::json!({
                                "detail": "thread already exists",
                                "thread": {
                                    "id": id,
                                    "with": with,
                                    "peer_owner": PEER_OWNER,
                                    "thread": thread,
                                    "state": "closed",
                                    "rev": rev,
                                    "created_by": with,
                                    "created_at": "2026-12-08T20:00:00.000Z",
                                    "state_by": with,
                                    "state_at": state_at
                                }
                            }),
                        ),
                        CreateBehavior::RateLimit { retry_after, detail } => (
                            429,
                            format!("Retry-After: {retry_after}\r\n"),
                            serde_json::json!({ "detail": detail, "retry_after": retry_after }),
                        ),
                        CreateBehavior::Status { code, detail } => (code, String::new(), serde_json::json!({ "detail": detail })),
                    }
                } else if path == "/api/threads/state" && method == "POST" {
                    let with = req_json["with"].as_str().unwrap_or(PAT);
                    let thread = req_json["thread"].as_str().unwrap_or("t");
                    let state = req_json["state"].as_str().unwrap_or("open");
                    let id = req_json["thread_ref"].as_str().unwrap_or("b-ref");
                    let rev = req_json["if_rev"].as_i64().unwrap_or(1) + 1;
                    (
                        200,
                        String::new(),
                        serde_json::json!({
                            "thread": {
                                "id": id,
                                "with": with,
                                "peer_owner": PEER_OWNER,
                                "thread": thread,
                                "state": state,
                                "rev": rev,
                                "created_by": with,
                                "created_at": "2026-12-08T20:00:00.000Z",
                                "state_by": with,
                                "state_at": "2026-12-08T21:06:00.000Z"
                            }
                        }),
                    )
                } else if path == "/api/threads/picture" && method == "POST" {
                    let with = req_json["with"].as_str().unwrap_or(PAT);
                    let thread = req_json["thread"].as_str().unwrap_or("t");
                    let id = req_json["thread_ref"].as_str().unwrap_or("b-ref");
                    let pic = req_json["picture"].clone();
                    let meta = serde_json::json!({
                        "revision": pic["revision"],
                        "sha256": pic["sha256"],
                        "width": pic["width"],
                        "height": pic["height"],
                        "bytes": pic["bytes"]
                    });
                    (
                        200,
                        String::new(),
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
                        }),
                    )
                } else if path == "/api/attachments" && method == "POST" {
                    (200, String::new(), serde_json::json!({ "id": "att-b-1", "name": "note.txt", "bytes": 5 }))
                } else if path == "/api/threads/send" && method == "POST" {
                    let id = req_json["id"].as_str().unwrap_or("m");
                    (200, String::new(), serde_json::json!({ "id": id, "received_at": "2026-12-08T21:10:00.000Z" }))
                } else {
                    (200, String::new(), serde_json::json!({ "ok": true }))
                };
                let data = body.to_string();
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{data}",
                    data.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    MockMoveHub { url, state, notify, task }
}

async fn wait_until(max_ms: u64, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(max_ms);
    loop {
        if cond() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn roster_entry(slug: &str, online: bool) -> serde_json::Value {
    serde_json::json!({ "slug": slug, "kind": "agent/org", "org_name": "Primordial", "username": "Primordial", "online": online })
}

fn roster_struct(slug: &str, online: bool) -> RosterEntry {
    serde_json::from_value(roster_entry(slug, online)).unwrap()
}

fn hub_thread_at(with: &str, name: &str, id: &str, state: &str, rev: i64, state_at: &str) -> HubThread {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "with": with,
        "peer_owner": PEER_OWNER,
        "thread": name,
        "state": state,
        "rev": rev,
        "created_by": with,
        "created_at": "2026-12-08T18:00:00.000Z",
        "state_by": with,
        "state_at": state_at
    }))
    .unwrap()
}

fn tiny_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, 1, 1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&[30, 144, 255, 255]).unwrap();
    bytes
}

fn dead_hub_url() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    format!("http://{addr}")
}

fn new_engine(root: PathBuf) -> (Arc<Engine>, Arc<Store>, Identity) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("thread-move").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let host = MoveHost::new(root);
    let e = Engine::new(store.clone(), me.clone(), Profile::default(), host);
    (e, store, me)
}

fn full_features() -> &'static [&'static str] {
    &["v2", "sync", "threads", "thread_pictures", "typing", "reactions", "cancel_send", "uploads"]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pin_switch_with_old_hub_down_creates_thread_mirrors_picture_and_drains_queued_messages_and_attachments() {
    let dir = std::env::temp_dir().join(format!("hc-tmove-outage-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("note.txt");
    std::fs::write(&file, b"hello").unwrap();

    // Hub A is completely down (closed port); Hub B is up and lists PAT.
    let dead_a = dead_hub_url();
    let hub_b = start_move_hub("Home", full_features(), vec![roster_entry(PAT, true)]).await;

    let (e, store, _) = new_engine(dir.clone());
    store.add_hub(&dead_a, "2026-12-08T18:00:00Z").unwrap();
    store.hub_ok(&dead_a, "Primordial", Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
    store.add_hub(&hub_b.url, "2026-12-08T18:00:00Z").unwrap();
    store.hub_ok(&hub_b.url, "Home", Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
    store.set_roster(&dead_a, &[roster_struct(PAT, true)]).unwrap();
    store.set_roster(&hub_b.url, &[roster_struct(PAT, true)]).unwrap();
    store.set_meta(&cursor_key(&hub_b.url), "c1").unwrap();
    store.set_meta(&crate::store::threads_cursor_key(&hub_b.url), "1").unwrap();

    // Three threads exist ONLY on dead Hub A: two open ("world-creation", "ops") and one closed ("archived").
    let t_world = crate::chat::key(PAT, Some("world-creation"));
    store.put_thread(&dead_a, &hub_thread_at(PAT, "world-creation", "tid-a-1", "open", 1, "2026-12-08T19:00:00.000Z")).unwrap();
    store.put_thread(&dead_a, &hub_thread_at(PAT, "ops", "tid-a-2", "open", 1, "2026-12-08T19:01:00.000Z")).unwrap();
    store.put_thread(&dead_a, &hub_thread_at(PAT, "archived", "tid-a-3", "closed", 2, "2026-12-08T19:02:00.000Z")).unwrap();

    // Cached verified picture on "world-creation" (learned while Hub A was up).
    let pic = from_png(next_revision(None).unwrap(), tiny_png(), 1).unwrap();
    store
        .merge_thread_picture(&e.me.address(), &dead_a, PAT, "world-creation", "tid-a-1", PEER_OWNER, &pic)
        .unwrap();

    let of_world = store.thread_of(PAT, "world-creation").unwrap().unwrap();
    let of_archived = store.thread_of(PAT, "archived").unwrap().unwrap();

    // Queue 2 outgoing messages in "world-creation" (second with staged attachment) while only dead Hub A holds it.
    e.send(NewOutgoing {
        id: "m-world-1".into(),
        peer: t_world.clone(),
        body: "first queued msg".into(),
        kind: None,
        reply_to: None,
        attachments: vec![],
    })
    .await
    .unwrap();
    e.send(NewOutgoing {
        id: "m-world-2".into(),
        peer: t_world.clone(),
        body: "second with file".into(),
        kind: None,
        reply_to: None,
        attachments: vec![NewAttachment {
            name: "note.txt".into(),
            bytes: 5,
            source: file.to_string_lossy().into_owned(),
        }],
    })
    .await
    .unwrap();

    e.start().unwrap();
    assert!(
        wait_until(2000, || e.hub_statuses().into_iter().any(|h| h.url == hub_b.url && h.state == HubState::Connected)).await,
        "Hub B must connect"
    );

    // Switch pin to Hub B from inside "world-creation" while Hub A is down.
    e.set_send_hub(&t_world, Some(&hub_b.url)).unwrap();

    // Wait for both queued messages to be sent on Hub B and for picture mirror + second open thread to complete.
    let done = wait_until(3000, || {
        let m1_sent = store.message("m-world-1").unwrap().is_some_and(|m| m.state == "sent" && m.hub.as_deref() == Some(hub_b.url.as_str()));
        let m2_sent = store.message("m-world-2").unwrap().is_some_and(|m| m.state == "sent" && m.hub.as_deref() == Some(hub_b.url.as_str()));
        let seen = hub_b.seen();
        let ops_created = seen.iter().any(|(_, p, b)| p == "/api/threads" && b["thread"] == "ops");
        let pic_mirrored = seen.iter().any(|(_, p, b)| p == "/api/threads/picture" && b["thread"] == "world-creation");
        m1_sent && m2_sent && ops_created && pic_mirrored
    })
    .await;

    let seen = hub_b.seen();
    assert!(done, "pin switch with old hub down must create open threads, mirror picture, and drain queued messages+attachments on Hub B; seen={seen:?}");

    // Active thread ("world-creation") must be created BEFORE sibling ("ops"), and closed ("archived") must NOT be eagerly created.
    let created_order: Vec<String> = seen
        .iter()
        .filter(|(m, p, _)| m == "POST" && p == "/api/threads")
        .filter_map(|(_, _, b)| b["thread"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(created_order, vec!["world-creation".to_string(), "ops".to_string()], "active thread must move first and closed thread must not move eagerly");

    // Picture mirrored with exact same revision (idempotent LWW).
    let pic_req = seen.iter().find(|(_, p, _)| p == "/api/threads/picture").unwrap();
    assert_eq!(pic_req.2["picture"]["revision"], pic.meta.revision);

    // Both queued messages sent in order on Hub B with Hub B's thread_ref and re-uploaded attachment.
    let sends: Vec<serde_json::Value> = seen.iter().filter(|(_, p, _)| p == "/api/threads/send").map(|(_, _, b)| b.clone()).collect();
    assert_eq!(sends.len(), 2, "both queued messages must send on Hub B: {sends:?}");
    assert_eq!(sends[0]["id"], "m-world-1");
    assert_eq!(sends[1]["id"], "m-world-2");
    assert!(sends[0]["thread_ref"].as_str().is_some_and(|r| r.starts_with("b-world-creation-")));
    assert_eq!(sends[0]["thread_ref"], sends[1]["thread_ref"]);
    assert_eq!(sends[1]["attachments"], serde_json::json!(["att-b-1"]));
    assert!(seen.iter().any(|(_, p, _)| p == "/api/attachments"), "attachment must upload to Hub B");

    // Thread.of must remain constant and both hubs are recorded on the thread row.
    assert_eq!(store.thread_of(PAT, "world-creation").unwrap().as_deref(), Some(of_world.as_str()));
    let world_row = e.threads().unwrap().into_iter().find(|t| t.thread == "world-creation").unwrap();
    assert!(world_row.hubs.contains(&dead_a) && world_row.hubs.contains(&hub_b.url));

    // Lazy reopen of the closed thread while pinned to Hub B creates+opens it on Hub B.
    e.set_thread_open(PAT, "archived", true).unwrap();
    let reopened_on_b = wait_until(2000, || {
        hub_b.seen().iter().any(|(m, p, b)| m == "POST" && p == "/api/threads" && b["thread"] == "archived")
            && e.threads().unwrap().into_iter().any(|t| t.thread == "archived" && t.open && t.hubs.contains(&hub_b.url))
    })
    .await;
    assert!(reopened_on_b, "reopening a closed thread while pinned to Hub B must lazily create it on Hub B; seen={:?}", hub_b.seen());
    assert_eq!(store.thread_of(PAT, "archived").unwrap().as_deref(), Some(of_archived.as_str()));

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pin_switch_409_conflict_adopts_existing_thread_reopens_if_closed_and_drains_queued_message() {
    let dir = std::env::temp_dir().join(format!("hc-tmove-409-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();

    let dead_a = dead_hub_url();
    let hub_b = start_move_hub("Home", full_features(), vec![roster_entry(PAT, true)]).await;
    hub_b.state.lock().unwrap().create_plan.push_back(CreateBehavior::ConflictClosed {
        id: "tid-b-existing".into(),
        rev: 3,
        state_at: "2026-12-08T20:30:00.000Z".into(),
    });

    let (e, store, _) = new_engine(dir.clone());
    store.add_hub(&dead_a, "2026-12-08T18:00:00Z").unwrap();
    store.hub_ok(&dead_a, "Primordial", Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
    store.add_hub(&hub_b.url, "2026-12-08T18:00:00Z").unwrap();
    store.hub_ok(&hub_b.url, "Home", Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
    store.set_roster(&dead_a, &[roster_struct(PAT, true)]).unwrap();
    store.set_roster(&hub_b.url, &[roster_struct(PAT, true)]).unwrap();
    store.set_meta(&cursor_key(&hub_b.url), "c1").unwrap();
    store.set_meta(&crate::store::threads_cursor_key(&hub_b.url), "1").unwrap();

    let key = crate::chat::key(PAT, Some("design"));
    store.put_thread(&dead_a, &hub_thread_at(PAT, "design", "tid-a-1", "open", 1, "2026-12-08T19:00:00.000Z")).unwrap();
    let of_before = store.thread_of(PAT, "design").unwrap().unwrap();

    e.send(NewOutgoing {
        id: "m-409".into(),
        peer: key.clone(),
        body: "queued before 409 adopt".into(),
        kind: None,
        reply_to: None,
        attachments: vec![],
    })
    .await
    .unwrap();

    e.start().unwrap();
    assert!(wait_until(2000, || e.hub_statuses().into_iter().any(|h| h.url == hub_b.url && h.state == HubState::Connected)).await);

    e.set_send_hub(&key, Some(&hub_b.url)).unwrap();

    let sent = wait_until(3000, || {
        store.message("m-409").unwrap().is_some_and(|m| m.state == "sent" && m.hub.as_deref() == Some(hub_b.url.as_str()))
    })
    .await;
    let seen = hub_b.seen();
    assert!(sent, "409 Conflict must adopt existing thread, reopen it, and drain queued message; seen={seen:?}");

    let state_req = seen.iter().find(|(_, p, _)| p == "/api/threads/state").expect("closed 409 thread must be reopened");
    assert_eq!(state_req.2["state"], "open");
    assert_eq!(state_req.2["if_rev"], 3);
    assert_eq!(state_req.2["thread_ref"], "tid-b-existing");

    let send_req = seen.iter().find(|(_, p, _)| p == "/api/threads/send").unwrap();
    assert_eq!(send_req.2["thread_ref"], "tid-b-existing");

    let row = e.threads().unwrap().into_iter().find(|t| t.thread == "design").unwrap();
    assert!(row.open, "adopted+reopened thread must be open");
    assert_eq!(row.of, of_before, "409 adopt must preserve Thread.of");

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_hub_close_converges_by_latest_normalized_state_at_and_drains_to_connected_holding_hubs() {
    let dir = std::env::temp_dir().join(format!("hc-tmove-close-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();

    let hub_a = start_move_hub("Office", full_features(), vec![roster_entry(PAT, true)]).await;
    let hub_b = start_move_hub("Home", full_features(), vec![roster_entry(PAT, true)]).await;

    let (e, store, _) = new_engine(dir.clone());
    store.add_hub(&hub_a.url, "2026-12-08T18:00:00Z").unwrap();
    store.hub_ok(&hub_a.url, "Office", Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
    store.add_hub(&hub_b.url, "2026-12-08T18:00:00Z").unwrap();
    store.hub_ok(&hub_b.url, "Home", Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
    store.set_roster(&hub_a.url, &[roster_struct(PAT, true)]).unwrap();
    store.set_roster(&hub_b.url, &[roster_struct(PAT, true)]).unwrap();
    store.set_meta(&cursor_key(&hub_a.url), "c1").unwrap();
    store.set_meta(&cursor_key(&hub_b.url), "c1").unwrap();
    store.set_meta(&crate::store::threads_cursor_key(&hub_a.url), "1").unwrap();
    store.set_meta(&crate::store::threads_cursor_key(&hub_b.url), "1").unwrap();

    // Part 1: Offline Hub A open at 10:00:00Z with +60s clock skew (normalized 09:59:00Z),
    // Hub B closed at 09:59:30Z with 0 skew (normalized 09:59:30Z > 09:59:00Z) -> merged state must be CLOSED.
    store.set_meta(&format!("hub.clock_offset_ms.{}", hub_a.url), "60000").unwrap();
    store.set_meta(&format!("hub.clock_offset_ms.{}", hub_b.url), "0").unwrap();
    store.put_thread(&hub_a.url, &hub_thread_at(PAT, "release", "ta-1", "open", 1, "2026-12-08T10:00:00.000Z")).unwrap();
    store.put_thread(&hub_b.url, &hub_thread_at(PAT, "release", "tb-1", "closed", 2, "2026-12-08T09:59:30.000Z")).unwrap();
    let merged = store.threads().unwrap().into_iter().find(|t| t.thread == "release").unwrap();
    assert!(!merged.open, "newer normalized closed state_at on Hub B must override older open state_at on Hub A");

    // Reopen on Hub B at 10:02:00Z -> merged state becomes OPEN again.
    store.put_thread(&hub_b.url, &hub_thread_at(PAT, "release", "tb-1", "open", 3, "2026-12-08T10:02:00.000Z")).unwrap();
    assert!(store.threads().unwrap().into_iter().find(|t| t.thread == "release").unwrap().open);

    // Part 2: Explicit Close while pinned to Hub B converges on BOTH connected holding hubs,
    // while explicit Reopen stays strictly on pinned Hub B.
    e.start().unwrap();
    assert!(wait_until(2000, || {
        let st = e.hub_statuses();
        st.iter().any(|h| h.url == hub_a.url && h.state == HubState::Connected)
            && st.iter().any(|h| h.url == hub_b.url && h.state == HubState::Connected)
    })
    .await);
    e.set_send_hub(PAT, Some(&hub_b.url)).unwrap();
    hub_a.clear();
    hub_b.clear();

    e.set_thread_open(PAT, "release", false).unwrap();
    let both_closed = wait_until(2500, || {
        hub_a.seen().iter().any(|(_, p, b)| p == "/api/threads/state" && b["state"] == "closed")
            && hub_b.seen().iter().any(|(_, p, b)| p == "/api/threads/state" && b["state"] == "closed")
    })
    .await;
    assert!(
        both_closed,
        "explicit Close must converge across all connected holding hubs; hub_a={:?} hub_b={:?}",
        hub_a.seen(),
        hub_b.seen()
    );

    hub_a.clear();
    hub_b.clear();
    e.set_thread_open(PAT, "release", true).unwrap();
    let b_reopened = wait_until(2000, || {
        hub_b.seen().iter().any(|(_, p, b)| p == "/api/threads/state" && b["state"] == "open")
    })
    .await;
    assert!(b_reopened, "pinned Hub B must receive Reopen; hub_b={:?}", hub_b.seen());
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        !hub_a.seen().iter().any(|(_, p, b)| p == "/api/threads/state" && b["state"] == "open"),
        "off-pin Hub A must NOT receive Reopen: {:?}",
        hub_a.seen()
    );

    // Part 3: Reopened while Hub A still says open. A isn't told, and owes nothing: a later close there counts.
    store.put_thread(&hub_a.url, &hub_thread_at(PAT, "release", "ta-1", "open", 20, "2026-12-08T10:03:00.000Z")).unwrap();
    store.put_thread(&hub_b.url, &hub_thread_at(PAT, "release", "tb-1", "closed", 20, "2026-12-08T10:04:00.000Z")).unwrap();
    hub_b.clear();
    e.set_thread_open(PAT, "release", true).unwrap();
    assert!(wait_until(10_000, || hub_b.seen().iter().any(|(_, p, b)| p == "/api/threads/state" && b["state"] == "open")).await, "CONTROL: B is told");
    assert!(wait_until(10_000, || store.threads_owed(&hub_a.url).unwrap().is_empty()).await, "still owed to A: {:?}", store.threads_owed(&hub_a.url).unwrap());

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pin_switch_failure_modes_rate_limit_same_op_refusal_rapid_switch_and_dissolved_guard() {
    let dir = std::env::temp_dir().join(format!("hc-tmove-fail-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();

    let dead_a = dead_hub_url();
    let legacy = start_move_hub("Legacy", &["v2", "sync"], vec![roster_entry(PAT, true)]).await;
    let hub_b = start_move_hub("Home", full_features(), vec![roster_entry(PAT, true)]).await;
    let hub_c = start_move_hub("Work", full_features(), vec![roster_entry(PAT, true)]).await;

    // Hub B: first attempt 429 (retry_after=1), second attempt 500, third attempt 200 Ok.
    {
        let mut s = hub_b.state.lock().unwrap();
        s.create_plan.push_back(CreateBehavior::RateLimit { retry_after: 1, detail: "slow down".into() });
        s.create_plan.push_back(CreateBehavior::Status { code: 500, detail: "transient".into() });
        s.create_plan.push_back(CreateBehavior::Ok);
    }

    let (e, store, _) = new_engine(dir.clone());
    for (url, name) in [(&dead_a, "Primordial"), (&legacy.url, "Legacy"), (&hub_b.url, "Home"), (&hub_c.url, "Work")] {
        store.add_hub(url, "2026-12-08T18:00:00Z").unwrap();
        store.hub_ok(url, name, Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
        store.set_roster(url, &[roster_struct(PAT, true)]).unwrap();
        store.set_meta(&cursor_key(url), "c1").unwrap();
        store.set_meta(&crate::store::threads_cursor_key(url), "1").unwrap();
    }

    let key = crate::chat::key(PAT, Some("alpha"));
    store.put_thread(&dead_a, &hub_thread_at(PAT, "alpha", "ta-1", "open", 1, "2026-12-08T19:00:00.000Z")).unwrap();

    e.start().unwrap();
    assert!(wait_until(2000, || {
        let st = e.hub_statuses();
        st.iter().any(|h| h.url == legacy.url && h.state == HubState::Connected)
            && st.iter().any(|h| h.url == hub_b.url && h.state == HubState::Connected)
            && st.iter().any(|h| h.url == hub_c.url && h.state == HubState::Connected)
    })
    .await);

    // 1. Legacy hub without `threads` feature -> terminal refused in send_route.thread_move, zero POST /api/threads.
    e.set_send_hub(&key, Some(&legacy.url)).unwrap();
    let refused = wait_until(2000, || {
        let r = serde_json::to_value(e.send_route(&key).unwrap()).unwrap();
        r["thread_move"]["state"].as_str() == Some("refused")
    })
    .await;
    let route_legacy = serde_json::to_value(e.send_route(&key).unwrap()).unwrap();
    assert!(refused, "legacy hub lacking threads must expose thread_move.state='refused': {route_legacy}");
    assert!(
        route_legacy["thread_move"]["error"].as_str().unwrap_or("").to_ascii_lowercase().contains("support threads"),
        "refusal error must explain missing threads feature: {route_legacy}"
    );
    assert!(legacy.seen().is_empty(), "legacy hub must receive zero POST /api/threads");

    // 2. Switch to Hub B -> 429 (retry_after=1) -> 500 -> 200 Ok, reusing exact same `op` across retries.
    e.set_send_hub(&key, Some(&hub_b.url)).unwrap();
    let created_on_b = wait_until(5500, || {
        e.threads().unwrap().into_iter().any(|t| t.thread == "alpha" && t.hubs.contains(&hub_b.url))
    })
    .await;
    let b_creates: Vec<serde_json::Value> = hub_b
        .seen()
        .into_iter()
        .filter(|(m, p, _)| m == "POST" && p == "/api/threads")
        .map(|(_, _, b)| b)
        .collect();
    assert!(created_on_b && b_creates.len() == 3, "must retry 429 and 500 until 200; b_creates={b_creates:?}");
    assert_eq!(b_creates[0]["op"], b_creates[1]["op"], "429 retry must reuse exact same op");
    assert_eq!(b_creates[1]["op"], b_creates[2]["op"], "500 retry must reuse exact same op");

    // 3. Rapid switch to disabled Hub B then immediately to Hub C must cancel Hub B's pending move
    //    so when Hub B is re-enabled later, it receives zero POST /api/threads for `beta`.
    let key2 = crate::chat::key(PAT, Some("beta"));
    store.put_thread(&dead_a, &hub_thread_at(PAT, "beta", "ta-2", "open", 1, "2026-12-08T19:00:00.000Z")).unwrap();
    e.set_hub_enabled(&hub_b.url, false).unwrap();
    hub_b.clear();
    e.set_send_hub(&key2, Some(&hub_b.url)).unwrap();
    // Immediately switch to Hub C before Hub B ever comes back: Hub B's move must be cancelled.
    e.set_send_hub(&key2, Some(&hub_c.url)).unwrap();
    let beta_moved_c = wait_until(2000, || e.threads().unwrap().into_iter().any(|t| t.thread == "beta" && t.hubs.contains(&hub_c.url))).await;
    assert!(beta_moved_c, "switching to Hub C must move open thread beta to C");
    e.set_hub_enabled(&hub_b.url, true).unwrap();
    assert!(wait_until(2000, || e.hub_statuses().into_iter().any(|h| h.url == hub_b.url && h.state == HubState::Connected)).await);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !hub_b.seen().iter().any(|(_, p, b)| p == "/api/threads" && b["thread"] == "beta"),
        "rapid switch A->B->C must cancel Hub B's pending move: {:?}",
        hub_b.seen()
    );

    // 4. Dissolved-thread guard: thread removed from Hub A before Hub C comes up is never revived on Hub C.

    let key3 = crate::chat::key(PAT, Some("gamma"));
    store.put_thread(&dead_a, &hub_thread_at(PAT, "gamma", "ta-3", "open", 1, "2026-12-08T19:00:00.000Z")).unwrap();
    // Queue move targeting Hub C while Hub C is temporarily disabled, then dissolve gamma on dead_a, then re-enable Hub C.
    e.set_hub_enabled(&hub_c.url, false).unwrap();
    e.set_send_hub(&key3, Some(&hub_c.url)).unwrap();
    store
        .hear_threads(&dead_a, &[ThreadChange::Gone { id: "ta-3".into(), with: PAT.into(), thread: "gamma".into() }], false)
        .unwrap();
    hub_c.clear();
    e.set_hub_enabled(&hub_c.url, true).unwrap();
    assert!(wait_until(2000, || e.hub_statuses().into_iter().any(|h| h.url == hub_c.url && h.state == HubState::Connected)).await);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !hub_c.seen().iter().any(|(_, p, b)| p == "/api/threads" && b["thread"] == "gamma"),
        "dissolved thread must never be revived on target hub: {:?}",
        hub_c.seen()
    );

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn automatic_mode_follows_peers_latest_inbound_thread_hub() {
    let dir = std::env::temp_dir().join(format!("hc-tmove-auto-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();

    let h1 = start_move_hub("First", full_features(), vec![roster_entry(PAT, true)]).await;
    let h2 = start_move_hub("Second", full_features(), vec![roster_entry(PAT, true)]).await;
    let (first, second) = if h1.url < h2.url { (h1, h2) } else { (h2, h1) };

    let (e, store, _) = new_engine(dir.clone());
    for (url, name) in [(&first.url, "First"), (&second.url, "Second")] {
        store.add_hub(url, "2026-12-08T18:00:00Z").unwrap();
        store.hub_ok(url, name, Some(10_000_000), "2026-12-08T18:00:00Z").unwrap();
        store.set_roster(url, &[roster_struct(PAT, true)]).unwrap();
        store.set_meta(&cursor_key(url), "c1").unwrap();
        store.set_meta(&crate::store::threads_cursor_key(url), "1").unwrap();
        store.put_thread(url, &hub_thread_at(PAT, "design", &format!("t-{name}"), "open", 1, "2026-12-08T19:00:00.000Z")).unwrap();
    }

    e.start().unwrap();
    assert!(wait_until(2000, || {
        let st = e.hub_statuses();
        st.iter().any(|h| h.url == first.url && h.state == HubState::Connected)
            && st.iter().any(|h| h.url == second.url && h.state == HubState::Connected)
    })
    .await);

    let key = crate::chat::key(PAT, Some("design"));
    // Earlier outgoing message went through `first`: Automatic picks `first`.
    let old_out: SyncedMessage = serde_json::from_value(serde_json::json!({
        "id": "m-old-out",
        "from": e.me.address(),
        "to": PAT,
        "thread": "design",
        "body": "earlier on first",
        "received_at": "2026-12-08T19:00:00.000Z",
        "state": "sent"
    }))
    .unwrap();
    store.upsert_synced(&first.url, &e.me.address(), &old_out).unwrap();
    assert_eq!(e.send_route(&key).unwrap().next.as_deref(), Some(first.url.as_str()));

    // Peer switches to `second` and sends a newer incoming message on `second`.
    let new_in: SyncedMessage = serde_json::from_value(serde_json::json!({
        "id": "m-new-in",
        "from": PAT,
        "to": e.me.address(),
        "thread": "design",
        "body": "moved to second",
        "received_at": "2026-12-08T20:00:00.000Z",
        "state": "received"
    }))
    .unwrap();
    store.upsert_synced(&second.url, &e.me.address(), &new_in).unwrap();

    assert_eq!(
        e.send_route(&key).unwrap().next.as_deref(),
        Some(second.url.as_str()),
        "Automatic mode must follow the peer's newest inbound message onto second"
    );

    e.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

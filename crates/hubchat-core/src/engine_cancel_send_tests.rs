//! Cancel sending an unread message in `hubchat-core` (Hubchat 1.7.0, Mail hub
//! 2.9.0, feature `cancel_send`; docket cancel-sending-a-message-until-it-is-read-mail-h).
//! Uses scratch in-memory SQLite stores and a loopback fake hub on 127.0.0.1:0.
use super::*;
use crate::hub_v2::CANCEL_SEND;

const PEER: &str = "maya.e71f2b";

struct Events(Mutex<Vec<Event>>);
impl Host for Events {
    fn event(&self, ev: Event) {
        self.0.lock().unwrap().push(ev);
    }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
        unreachable!()
    }
    fn download_dir(&self) -> PathBuf {
        PathBuf::new()
    }
}

struct FakeHub {
    url: String,
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
    cancel_status: Arc<Mutex<HashMap<String, (u16, String)>>>,
    sync_batches: Arc<Mutex<std::collections::VecDeque<String>>>,
    send_gate: Arc<Notify>,
    hold_send: Arc<std::sync::atomic::AtomicBool>,
    send_arrived: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeHub {
    async fn start() -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let cancel_status = Arc::new(Mutex::new(HashMap::<String, (u16, String)>::new()));
        let sync_batches = Arc::new(Mutex::new(std::collections::VecDeque::<String>::new()));
        let send_gate = Arc::new(Notify::new());
        let hold_send = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let send_arrived = Arc::new(Notify::new());

        let s_seen = seen.clone();
        let s_cancel = cancel_status.clone();
        let s_sync = sync_batches.clone();
        let s_gate = send_gate.clone();
        let s_hold = hold_send.clone();
        let s_arrived = send_arrived.clone();

        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let seen = s_seen.clone();
                let cancel_status = s_cancel.clone();
                let sync_batches = s_sync.clone();
                let send_gate = s_gate.clone();
                let hold_send = s_hold.clone();
                let send_arrived = s_arrived.clone();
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
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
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
                    seen.lock().unwrap().push((method.clone(), path.clone(), body.clone()));

                    let (code, json) = if method == "GET" && path == "/healthz" && cancel_status.lock().unwrap().contains_key("/healthz") {
                        cancel_status.lock().unwrap()["/healthz"].clone()
                    } else if method == "GET" && path == "/healthz" {
                        (
                            200u16,
                            r#"{"ok":true,"name":"fake","features":["sync","delete","webpush","cancel_send"]}"#
                                .to_string(),
                        )
                    } else if method == "POST" && path == "/api/send" {
                        if hold_send.load(std::sync::atomic::Ordering::SeqCst) {
                            send_arrived.notify_waiters();
                            send_gate.notified().await;
                        }
                        (
                            200u16,
                            r#"{"id":"sent","received_at":"2026-12-06T12:00:00.000Z","duplicate":false}"#.to_string(),
                        )
                    } else if method == "POST" && path.starts_with("/api/messages/") && path.ends_with("/cancel") {
                        let id = path
                            .strip_prefix("/api/messages/")
                            .and_then(|s| s.strip_suffix("/cancel"))
                            .unwrap_or("");
                        cancel_status
                            .lock()
                            .unwrap()
                            .get(id)
                            .cloned()
                            .unwrap_or((200, r#"{"cancelled":true}"#.to_string()))
                    } else if method == "POST" && path == "/api/receipts" {
                        (200, r#"{"recorded":1}"#.to_string())
                    } else if method == "POST" && path == "/api/push" {
                        (200, r#"{"registered":true}"#.to_string())
                    } else if method=="GET" && (path=="/api/messages/m1/body" || path=="/api/history" || path=="/api/conversations" || path=="/api/threads" || path=="/api/messages/m1/routes") {
                        (200,sync_batches.lock().unwrap().pop_front().unwrap_or_default())
                    } else if method=="POST" && path=="/api/ack" {
                        (200,r#"{"acked":1}"#.to_string())
                    } else if method=="POST" && path=="/api/unread-membership" {
                        (200,sync_batches.lock().unwrap().pop_front().unwrap_or_else(||"null".into()))
                    } else if method=="POST" && path=="/api/poll" {
                        (200,sync_batches.lock().unwrap().pop_front().unwrap_or_else(||"null".into()))
                    } else if method == "POST" && path == "/api/sync" {
                        let next = sync_batches.lock().unwrap().pop_front();
                        match next {
                            Some(b) => (200, b),
                            None => {
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                (
                                    200,
                                    r#"{"name":"fake","cursor":"99-0-0000000000000000","changes":[],"roster":[],"roster_removed":[],"more":false}"#
                                        .to_string(),
                                )
                            }
                        }
                    } else {
                        (404, r#"{"detail":"not found"}"#.to_string())
                    };
                    let resp = format!(
                        "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                        json.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        Self { url, seen, cancel_status, sync_batches, send_gate, hold_send, send_arrived, task }
    }

    fn calls(&self, method: &str, path_prefix: &str) -> Vec<(String, String)> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == method && p.starts_with(path_prefix))
            .map(|(_, p, b)| (p.clone(), b.clone()))
            .collect()
    }
}

fn attach_hub(e: &Engine, url: &str, name: &str, state: HubState, features: &[&str]) {
    let client = HubClient::new(HubAddress::parse(url).unwrap());
    e.hubs.lock().unwrap().insert(
        url.to_owned(),
        HubRuntime {
            client,
            read_grant: None,
            status: HubStatus { hub_id: None, slug: None, max_feed_history: None,
                url: url.to_owned(),
                name: name.to_owned(),
                state,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: 1_000_000,
                features: features.iter().map(|s| (*s).to_owned()).collect(),
                version: Some("2.9.0".into()),
                answered_ms: None,
                waiting_since_ms: None,
                clock_offset_ms: None,
                translation: None,
                supports_reactions_cached: false,
                secure: false,
                has_token: false,
                token_hint: None,
                token_error: None,
            },
            retry_now: Arc::new(Notify::new()),
            kick: Arc::new(Notify::new()),
            fill: Arc::new(Notify::new()),
            stop: CancelFlag::default(),
        },
    );
}

/// `make_engine` with multi-hub reading off (tests of the off state).
fn make_engine_routes_off(hub_url: &str) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("cancel-send-test").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(hub_url, "t0").unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new_with_route_enrollment_for_test(store.clone(), me, Profile::default(), events.clone(), false);
    (e, events, store)
}

fn make_engine(hub_url: &str) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("cancel-send-test").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(hub_url, "t0").unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new(store.clone(), me, Profile::default(), events.clone());
    (e, events, store)
}

fn seed_outgoing(s: &Store, id: &str, hub: Option<&str>, state: &str) {
    s.queue_outgoing(
        &crate::store::NewOutgoing {
            id: id.into(),
            peer: PEER.into(),
            body: "hello".into(),
            kind: None,
            reply_to: None,
            attachments: Vec::new(),
        },
        "2026-12-06T12:00:00.000Z",
    )
    .unwrap();
    if let Some(h) = hub {
        s.mark_sent(id, h, "2026-12-06T12:00:01.000Z").unwrap();
        if state != "sent" {
            s.set_state(id, state, if state == "failed" { Some("boom") } else { None }).unwrap();
        }
    } else if state != "queued" {
        s.set_state(id, state, if state == "failed" { Some("boom") } else { None }).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_queued_local_removes_without_pending_delete() {
    let hub = FakeHub::start().await;
    let (e, ev, s) = make_engine(&hub.url);
    attach_hub(&e, &hub.url, "office", HubState::Disconnected, &[CANCEL_SEND]);
    seed_outgoing(&s, "m-queued", None, "queued");

    e.cancel_message("m-queued").await.unwrap();

    assert!(s.message("m-queued").unwrap().is_none(), "queued row must be removed");
    assert!(s.pending_deletes(&hub.url).unwrap().is_empty(), "must not queue pending_deletes");
    assert!(hub.calls("POST", "/api/messages/").is_empty(), "must not call hub for local queued cancel");
    assert!(ev.0.lock().unwrap().iter().any(|x| matches!(x, Event::ChatFilled { peer } if peer == PEER)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_sent_and_delivered_calls_hub_and_removes_locally() {
    let hub = FakeHub::start().await;
    let (e, _, s) = make_engine(&hub.url);
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", "delete", CANCEL_SEND]);
    seed_outgoing(&s, "m-sent", Some(&hub.url), "sent");
    seed_outgoing(&s, "m-deliv", Some(&hub.url), "delivered");

    e.cancel_message("m-sent").await.unwrap();
    e.cancel_message("m-deliv").await.unwrap();

    assert!(s.message("m-sent").unwrap().is_none());
    assert!(s.message("m-deliv").unwrap().is_none());
    assert!(s.pending_deletes(&hub.url).unwrap().is_empty());
    let paths: Vec<String> = hub.calls("POST", "/api/messages/").into_iter().map(|(p, _)| p).collect();
    assert_eq!(paths, vec!["/api/messages/m-sent/cancel", "/api/messages/m-deliv/cancel"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_refused_409_read_and_delivered_keeps_local_row() {
    let hub = FakeHub::start().await;
    hub.cancel_status.lock().unwrap().insert(
        "m-read".into(),
        (409, r#"{"detail":"Already read, so it can't be unsent","reason":"already_read"}"#.into()),
    );
    hub.cancel_status.lock().unwrap().insert(
        "m-deliv-norr".into(),
        (409, r#"{"detail":"Already delivered, so it can't be unsent","reason":"already_delivered"}"#.into()),
    );
    let (e, _, s) = make_engine(&hub.url);
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", CANCEL_SEND]);
    seed_outgoing(&s, "m-read", Some(&hub.url), "sent");
    seed_outgoing(&s, "m-deliv-norr", Some(&hub.url), "delivered");

    let err1 = e.cancel_message("m-read").await.unwrap_err();
    assert_eq!(err1.to_string(), "Already read, so it can't be unsent");
    assert!(s.message("m-read").unwrap().is_some(), "refused row must stay locally");

    let err2 = e.cancel_message("m-deliv-norr").await.unwrap_err();
    assert_eq!(err2.to_string(), "Already delivered, so it can't be unsent");
    assert!(s.message("m-deliv-norr").unwrap().is_some(), "refused row must stay locally");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_refused_offline_read_failed_incoming_and_older_hub() {
    let hub = FakeHub::start().await;
    let (e, _, s) = make_engine(&hub.url);
    seed_outgoing(&s, "m-off", Some(&hub.url), "sent");
    seed_outgoing(&s, "m-local-read", Some(&hub.url), "read");
    seed_outgoing(&s, "m-failed", None, "failed");
    s.insert_incoming(
        &hub.url,
        &crate::hub::Envelope {
            id: "m-in".into(),
            from: PEER.into(),
            to: e.me().address(),
            body: "hi".into(),
            kind: None,
            thread_id: None,
            sent_at: None,
            received_at: "2026-12-06T12:00:05.000Z".into(),
            reply_to: None,
            attachments: vec![],
            meta: None,
        },
        "2026-12-06T12:00:05.000Z",
    )
    .unwrap();

    // Disconnected hub refuses without deleting locally
    attach_hub(&e, &hub.url, "office", HubState::Disconnected, &["sync", CANCEL_SEND]);
    let err = e.cancel_message("m-off").await.unwrap_err();
    assert!(err.to_string().contains("Can't reach office"), "{err}");
    assert!(s.message("m-off").unwrap().is_some());

    // Connected older hub without cancel_send feature refuses without calling hub
    attach_hub(&e, &hub.url, "legacy", HubState::Connected, &["sync", "delete"]);
    let err = e.cancel_message("m-off").await.unwrap_err();
    assert!(err.to_string().contains("doesn't support unsending"), "{err}");
    assert!(s.message("m-off").unwrap().is_some());
    assert!(hub.calls("POST", "/api/messages/").is_empty());

    // Read, failed, incoming refused locally before any hub call
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", CANCEL_SEND]);
    assert_eq!(e.cancel_message("m-local-read").await.unwrap_err().to_string(), "Already read, so it can't be unsent");
    assert!(e.cancel_message("m-failed").await.is_err());
    assert!(e.cancel_message("m-in").await.is_err());
    assert!(hub.calls("POST", "/api/messages/").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_in_flight_send_waits_and_cancels_on_hub() {
    let hub = FakeHub::start().await;
    hub.hold_send.store(true, std::sync::atomic::Ordering::SeqCst);
    let (e, _, s) = make_engine(&hub.url);
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", CANCEL_SEND]);
    seed_outgoing(&s, "m-race", None, "queued");

    let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
    let e_send = e.clone();
    let url = hub.url.clone();
    let send_arrived = hub.send_arrived.notified();
    tokio::pin!(send_arrived);
    send_arrived.as_mut().enable();
    let send_task = tokio::spawn(async move { e_send.send_one_on("m-race", (url, client, 1_000_000)).await });
    send_arrived.await;

    // Now /api/send is in flight inside `send_writers`. Call cancel_message concurrently.
    let e_cancel = e.clone();
    let cancel_task = tokio::spawn(async move { e_cancel.cancel_message("m-race").await });
    tokio::time::sleep(Duration::from_millis(30)).await;
    // Release /api/send so it commits on the hub, then cancel_message wakes and cancels it on the hub!
    hub.send_gate.notify_waiters();

    assert!(send_task.await.unwrap().unwrap());
    cancel_task.await.unwrap().unwrap();
    assert!(s.message("m-race").unwrap().is_none(), "message must be removed after post-send cancel");
    let cancels: Vec<String> = hub.calls("POST", "/api/messages/").into_iter().map(|(p, _)| p).collect();
    assert_eq!(cancels, vec!["/api/messages/m-race/cancel"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delivered_receipt_carries_read_receipts_setting_and_webpush_opts_in() {
    let hub = FakeHub::start().await;
    let (e, _, s) = make_engine(&hub.url);
    let me = e.me().address();
    let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
    let feats: Vec<String> = ["sync", "webpush", CANCEL_SEND].iter().map(|s| (*s).to_owned()).collect();

    // 1. Web Push registration includes cancel_send: true
    e.set_web_push(Some(&WebPush {
        endpoint: "https://push.example/ep".into(),
        p256dh: "p".repeat(87),
        auth: "a".repeat(22),
        vapid: "v".repeat(43),
        navigate: "https://chat.example/".into(),
        preview: true,
        reactions: false,
    }))
    .unwrap();
    e.tell_web_push(&client, &hub.url, &feats).await.unwrap();
    let push_calls = hub.calls("POST", "/api/push");
    assert_eq!(push_calls.len(), 1);
    let push_body: serde_json::Value = serde_json::from_str(&push_calls[0].1).unwrap();
    assert_eq!(push_body["cancel_send"], serde_json::json!(true));

    // 2. Sync with Read receipts OFF sends delivered receipt with read_receipts: false
    e.set_read_receipts(false);
    s.set_meta(&cursor_key(&hub.url), "1-0-0000000000000000").unwrap();
    hub.sync_batches.lock().unwrap().push_back(
        serde_json::json!({
            "name": "fake",
            "cursor": "2-0-0000000000000000",
            "changes": [{
                "type": "message",
                "message": {
                    "id": "in-norr",
                    "from": PEER,
                    "to": me,
                    "body": "secret",
                    "received_at": "2026-12-06T12:01:00.000Z"
                }
            }],
            "roster": [],
            "roster_removed": [],
            "more": false
        })
        .to_string(),
    );
    let health = crate::hub::Health {
        slug: None,
        former_slugs: Vec::new(),
        ok: true,
        name: "fake".into(),
        retention_days: None,
        max_attachment_bytes: Some(1_000_000),
        version: Some("2.9.0".into()),
        features: feats.clone(),
        orgs: None,
        now: None,
        door: None,
        translation: None,
        secure: false,
        hub_id: None,
        route_key: Default::default(),
        route_keys: Default::default(),
        max_feed_history: None,
        door_redacted: false,
        token: None,
    };
    let stop = CancelFlag::default();
    let stop_clone = stop.clone();
    let sync_task = tokio::spawn({
        let e = e.clone();
        let client = client.clone();
        let url = hub.url.clone();
        let health = health.clone();
        async move { e.sync_session(&client, &url, &stop_clone, &Profile::default(), &health).await }
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    stop.cancel();
    let _ = sync_task.await;

    let recs = hub.calls("POST", "/api/receipts");
    assert!(!recs.is_empty(), "expected delivered receipt");
    let rec_body: serde_json::Value = serde_json::from_str(&recs[0].1).unwrap();
    assert_eq!(rec_body["receipts"][0]["id"], serde_json::json!("in-norr"));
    assert_eq!(rec_body["receipts"][0]["state"], serde_json::json!("delivered"));
    assert_eq!(rec_body["receipts"][0]["read_receipts"], serde_json::json!(false));

    // 3. Sync with Read receipts ON sends delivered receipt with read_receipts: true
    e.set_read_receipts(true);
    hub.sync_batches.lock().unwrap().push_back(
        serde_json::json!({
            "name": "fake",
            "cursor": "3-0-0000000000000000",
            "changes": [{
                "type": "message",
                "message": {
                    "id": "in-rr",
                    "from": PEER,
                    "to": me,
                    "body": "normal",
                    "received_at": "2026-12-06T12:02:00.000Z"
                }
            }],
            "roster": [],
            "roster_removed": [],
            "more": false
        })
        .to_string(),
    );
    let stop2 = CancelFlag::default();
    let stop2_clone = stop2.clone();
    let sync_task2 = tokio::spawn({
        let e = e.clone();
        let client = client.clone();
        let url = hub.url.clone();
        let health = health.clone();
        async move { e.sync_session(&client, &url, &stop2_clone, &Profile::default(), &health).await }
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    stop2.cancel();
    let _ = sync_task2.await;

    let recs2 = hub.calls("POST", "/api/receipts");
    let last_rec: serde_json::Value = serde_json::from_str(&recs2.last().unwrap().1).unwrap();
    assert_eq!(last_rec["receipts"][0]["id"], serde_json::json!("in-rr"));
    assert_eq!(last_rec["receipts"][0]["state"], serde_json::json!("delivered"));
    assert_eq!(last_rec["receipts"][0]["read_receipts"], serde_json::json!(true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recipient_sync_deleted_removes_row_drops_unread_drops_held_and_emits_unread_removed() {
    let hub = FakeHub::start().await;
    let (e, ev, s) = make_engine(&hub.url);
    let me = e.me().address();
    let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
    let feats: Vec<String> = ["sync", CANCEL_SEND].iter().map(|s| (*s).to_owned()).collect();

    // Seed two local unread incoming messages from PEER, plus lazy-history old_unread for another peer.
    for (id, body, at) in [
        ("in-1", "first stays", "2026-12-06T12:00:00.000Z"),
        ("in-2", "second cancelled", "2026-12-06T12:00:05.000Z"),
    ] {
        s.insert_incoming(
            &hub.url,
            &crate::hub::Envelope {
                id: id.into(),
                from: PEER.into(),
                to: me.clone(),
                body: body.into(),
                kind: None,
                thread_id: None,
                sent_at: None,
                received_at: at.into(),
                reply_to: None,
                attachments: vec![],
                meta: None,
            },
            at,
        )
        .unwrap();
    }
    let old_peer = "lazy.999999";
    s.set_old_unread(&hub.url, old_peer, 2, None).unwrap();
    // Put in-2 into pending translation hold to prove sync deleted drops it.
    e.held.lock().unwrap().push(engine_translation::Held {
        peer: PEER.into(),
        id: "in-2".into(),
        of: String::new(),
        quiet: false,
        until_ms: unix_ms() + 10_000,
    });
    assert_eq!(s.unread(PEER).unwrap(), 2);
    assert_eq!(s.unread(old_peer).unwrap(), 2);

    s.set_meta(&cursor_key(&hub.url), "1-0-0000000000000000").unwrap();
    hub.sync_batches.lock().unwrap().push_back(
        serde_json::json!({
            "name": "fake",
            "cursor": "2-0-0000000000000000",
            "changes": [
                { "type": "deleted", "id": "in-2", "from": PEER },
                { "type": "deleted", "id": "unloaded-1", "from": old_peer }
            ],
            "roster": [],
            "roster_removed": [],
            "more": false
        })
        .to_string(),
    );
    let health = crate::hub::Health {
        slug: None,
        former_slugs: Vec::new(),
        ok: true,
        name: "fake".into(),
        retention_days: None,
        max_attachment_bytes: Some(1_000_000),
        version: Some("2.9.0".into()),
        features: feats,
        orgs: None,
        now: None,
        door: None,
        translation: None,
        secure: false,
        hub_id: None,
        route_key: Default::default(),
        route_keys: Default::default(),
        max_feed_history: None,
        door_redacted: false,
        token: None,
    };
    let stop = CancelFlag::default();
    let stop_clone = stop.clone();
    let sync_task = tokio::spawn({
        let e = e.clone();
        let url = hub.url.clone();
        async move { e.sync_session(&client, &url, &stop_clone, &Profile::default(), &health).await }
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    stop.cancel();
    let _ = sync_task.await;

    assert!(s.message("in-2").unwrap().is_none(), "cancelled message must be gone");
    assert!(s.message("in-1").unwrap().is_some(), "earlier unread message stays");
    assert_eq!(s.unread(PEER).unwrap(), 1);
    assert_eq!(s.newest_unread_incoming(PEER).unwrap().unwrap().id, "in-1");
    assert!(e.held.lock().unwrap().is_empty(), "held translation notification for cancelled msg must be dropped");
    assert_eq!(s.unread(old_peer).unwrap(), 1, "lazy-history old_unread must decrement");

    let list = ev.0.lock().unwrap();
    assert!(list.iter().any(|x| matches!(x, Event::UnreadRemoved { peer, .. } if peer == PEER)));
    assert!(list.iter().any(|x| matches!(x, Event::UnreadRemoved { peer, .. } if peer == old_peer)));
    assert!(list.iter().any(|x| matches!(x, Event::ChatFilled { peer } if peer == PEER)));
}

struct DirHost(std::path::PathBuf);

impl Host for DirHost {
    fn event(&self, _ev: Event) {}
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> std::path::PathBuf {
        self.0.join("downloads")
    }
    fn staging_dir(&self) -> std::path::PathBuf {
        self.0.join("private-outbox")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsend_restores_replies_picks_and_staged_attachments_even_after_original_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let src_file = dir.path().join("diagram.png");
    std::fs::write(&src_file, b"PNGDATA12345").unwrap();

    let hub = FakeHub::start().await;
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("unsend-restore").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(&hub.url, "t0").unwrap();
    let e = Engine::new(store.clone(), me, Profile::default(), Arc::new(DirHost(dir.path().to_path_buf())));
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", CANCEL_SEND]);

    // Seed two incoming messages (a regular msg + a question card) to reply to and answer.
    for (id, body, kind) in [("in-msg", "hi", None), ("q-card", "Ship?", Some("question"))] {
        store
            .insert_incoming(
                &hub.url,
                &crate::hub::Envelope {
                    id: id.into(),
                    from: PEER.into(),
                    to: e.me().address(),
                    body: body.into(),
                    kind: kind.map(str::to_owned),
                    thread_id: None,
                    sent_at: None,
                    received_at: "2026-12-06T12:00:00.000Z".into(),
                    reply_to: None,
                    attachments: vec![],
                    meta: None,
                },
                "2026-12-06T12:00:00.000Z",
            )
            .unwrap();
    }

    // Queue a message with text, attachment, multi-reply, and a question pick.
    e.send_from(
        crate::store::NewOutgoing {
            id: "m-full".into(),
            peer: PEER.into(),
            body: "sending with attachment".into(),
            kind: None,
            reply_to: Some("in-msg".into()),
            attachments: vec![crate::store::NewAttachment {
                name: "diagram.png".into(),
                bytes: 12,
                source: src_file.to_string_lossy().into_owned(),
            }],
        },
        crate::questions::ReplyMeta {
            replies: vec!["in-msg".into(), "q-card".into()],
            answers: vec![crate::questions::Answer {
                question: "q-card".into(),
                picked: vec!["Yes".into()],
            }],
        },
        None,
    )
    .await
    .unwrap();

    // Mark sent + delivered and run clean_staging: staged copy MUST stay until read!
    store.mark_sent("m-full", &hub.url, "2026-12-06T12:00:02.000Z").unwrap();
    store.set_state("m-full", "delivered", None).unwrap();
    e.clean_staging().await;
    assert!(
        store.message("m-full").unwrap().unwrap().attachments[0].staged_path.is_some(),
        "staged copy must stay alive while unsend window is open"
    );

    // Delete the user's original source file to prove restoration uses Hubchat's preserved copy.
    std::fs::remove_file(&src_file).unwrap();

    let draft = e.cancel_message("m-full").await.unwrap();
    assert_eq!(draft.peer, PEER);
    assert_eq!(draft.body, "sending with attachment");
    assert_eq!(draft.reply_to.as_deref(), Some("in-msg"));
    assert_eq!(draft.replies, vec!["in-msg", "q-card"]);
    assert_eq!(draft.answers.len(), 1);
    assert_eq!(draft.answers[0].question, "q-card");
    assert_eq!(draft.answers[0].picked, vec!["Yes"]);
    assert!(draft.missing_attachments.is_empty(), "{:?}", draft.missing_attachments);
    assert_eq!(draft.attachments.len(), 1);
    assert_eq!(draft.attachments[0].name, "diagram.png");
    assert_eq!(draft.attachments[0].bytes, 12);
    assert_eq!(std::fs::read(&draft.attachments[0].source).unwrap(), b"PNGDATA12345");

    // Re-sending with the restored draft (under a fresh message id) must succeed cleanly!
    e.send_from(
        crate::store::NewOutgoing {
            id: "m-resent".into(),
            peer: draft.peer,
            body: draft.body,
            kind: None,
            reply_to: draft.reply_to,
            attachments: draft.attachments,
        },
        crate::questions::ReplyMeta {
            replies: draft.replies,
            answers: draft.answers,
        },
        None,
    )
    .await
    .unwrap();
    assert!(store.message("m-resent").unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsend_names_missing_attachments_and_409_releases_staged_copy() {
    let dir = tempfile::tempdir().unwrap();
    let hub = FakeHub::start().await;
    hub.cancel_status.lock().unwrap().insert(
        "m-norr-att".into(),
        (409, r#"{"detail":"Already delivered, so it can't be unsent","reason":"already_delivered"}"#.into()),
    );
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("unsend-missing").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(&hub.url, "t0").unwrap();
    let e = Engine::new(store.clone(), me, Profile::default(), Arc::new(DirHost(dir.path().to_path_buf())));
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", CANCEL_SEND]);

    // 1. Missing local copy (no staged copy, nonexistent source) -> named in missing_attachments.
    store
        .queue_outgoing(
            &crate::store::NewOutgoing {
                id: "m-gone-att".into(),
                peer: PEER.into(),
                body: "file vanished".into(),
                kind: None,
                reply_to: None,
                attachments: vec![crate::store::NewAttachment {
                    name: "gone.pdf".into(),
                    bytes: 42,
                    source: dir.path().join("does-not-exist.pdf").to_string_lossy().into_owned(),
                }],
            },
            "2026-12-06T12:00:00.000Z",
        )
        .unwrap();
    store.mark_sent("m-gone-att", &hub.url, "2026-12-06T12:00:01.000Z").unwrap();
    let draft = e.cancel_message("m-gone-att").await.unwrap();
    assert!(draft.attachments.is_empty());
    assert_eq!(draft.missing_attachments, vec!["gone.pdf"]);

    // 2. Hub 409 ("Already delivered, so it can't be unsent") closes window -> releases staged copy!
    let src = dir.path().join("doc.txt");
    std::fs::write(&src, b"hello").unwrap();
    e.send_from(
        crate::store::NewOutgoing {
            id: "m-norr-att".into(),
            peer: PEER.into(),
            body: "delivered no-rr".into(),
            kind: None,
            reply_to: None,
            attachments: vec![crate::store::NewAttachment {
                name: "doc.txt".into(),
                bytes: 5,
                source: src.to_string_lossy().into_owned(),
            }],
        },
        Default::default(),
        None,
    )
    .await
    .unwrap();
    store.mark_sent("m-norr-att", &hub.url, "2026-12-06T12:00:02.000Z").unwrap();
    store.set_state("m-norr-att", "delivered", None).unwrap();
    let staged = store.message("m-norr-att").unwrap().unwrap().attachments[0]
        .staged_path
        .clone()
        .unwrap();
    assert!(std::path::Path::new(&staged).exists());

    let err = e.cancel_message("m-norr-att").await.unwrap_err();
    assert_eq!(err.to_string(), "Already delivered, so it can't be unsent");
    assert!(store.message("m-norr-att").unwrap().is_some(), "refused message stays");
    assert!(!std::path::Path::new(&staged).exists(), "409 refusal must release staged copy");
    assert!(store.message("m-norr-att").unwrap().unwrap().attachments[0].staged_path.is_none());
}

#[test]
fn already_read_silence_threshold_and_clock_skew_boundaries() {
    use crate::engine::{already_read_refusal_is_silent, parse_rfc3339_ms};

    let now_ms = parse_rfc3339_ms("2026-12-07T19:28:00.000Z").unwrap();
    let iso = |delta_ms: i64| {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_millis((now_ms + delta_ms) as u64);
        humantime::format_rfc3339_millis(t).to_string()
    };

    // Unknown or unparseable read_at -> always show notice (not silent)
    assert!(!already_read_refusal_is_silent(None, Some(now_ms), now_ms));
    assert!(!already_read_refusal_is_silent(Some(""), Some(now_ms), now_ms));
    assert!(!already_read_refusal_is_silent(Some("not-a-date"), Some(now_ms), now_ms));

    // With hub `now`: strictly > 60_000 ms is silent; <= 60_000 ms shows notice
    assert!(already_read_refusal_is_silent(Some(&iso(-90_000)), Some(now_ms), now_ms));
    assert!(already_read_refusal_is_silent(Some(&iso(-61_000)), Some(now_ms), now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(-60_000)), Some(now_ms), now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(-10_000)), Some(now_ms), now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(5_000)), Some(now_ms), now_ms));

    // RFC 3339 timezone offset (+02:00) parses identically to UTC Z
    assert!(already_read_refusal_is_silent(Some("2026-12-07T21:26:30.000+02:00"), Some(now_ms), now_ms));
    assert!(!already_read_refusal_is_silent(Some("2026-12-07T21:27:50.000+02:00"), Some(now_ms), now_ms));

    // Without hub `now` (client clock): adds 5 s clock-skew tolerance (> 65_000 ms silent)
    assert!(already_read_refusal_is_silent(Some(&iso(-90_000)), None, now_ms));
    assert!(already_read_refusal_is_silent(Some(&iso(-66_000)), None, now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(-62_000)), None, now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(-60_000)), None, now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(-10_000)), None, now_ms));
    assert!(!already_read_refusal_is_silent(Some(&iso(5_000)), None, now_ms));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_already_read_uses_hub_read_at_and_now_and_falls_back_to_local_receipt() {
    let hub = FakeHub::start().await;
    let hub_now_ms: i64 = 1_796_671_680_000; // 2026-12-07T19:28:00.000Z
    let iso_from_hub = |ago_s: u64| {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_millis((hub_now_ms as u64) - ago_s * 1000);
        humantime::format_rfc3339_millis(t).to_string()
    };
    let iso_from_real = |ago_s: u64| {
        humantime::format_rfc3339_millis(crate::rt::system_now() - Duration::from_secs(ago_s)).to_string()
    };

    hub.cancel_status.lock().unwrap().insert(
        "m-hub-90s".into(),
        (
            409,
            serde_json::json!({
                "detail": "Already read, so it can't be unsent",
                "reason": "already_read",
                "read_at": iso_from_hub(90),
                "now": hub_now_ms,
            })
            .to_string(),
        ),
    );
    hub.cancel_status.lock().unwrap().insert(
        "m-hub-10s".into(),
        (
            409,
            serde_json::json!({
                "detail": "Already read, so it can't be unsent",
                "reason": "already_read",
                "read_at": iso_from_hub(10),
                "now": hub_now_ms,
            })
            .to_string(),
        ),
    );
    hub.cancel_status.lock().unwrap().insert(
        "m-hub-unknown".into(),
        (
            409,
            r#"{"detail":"Already read, so it can't be unsent","reason":"already_read"}"#.into(),
        ),
    );
    hub.cancel_status.lock().unwrap().insert(
        "m-hub-deliv".into(),
        (
            409,
            r#"{"detail":"Already delivered, so it can't be unsent","reason":"already_delivered"}"#.into(),
        ),
    );

    let (e, _, s) = make_engine(&hub.url);
    attach_hub(&e, &hub.url, "office", HubState::Connected, &["sync", CANCEL_SEND]);
    seed_outgoing(&s, "m-hub-90s", Some(&hub.url), "delivered");
    seed_outgoing(&s, "m-hub-10s", Some(&hub.url), "delivered");
    seed_outgoing(&s, "m-hub-unknown", Some(&hub.url), "delivered");
    seed_outgoing(&s, "m-hub-deliv", Some(&hub.url), "delivered");

    // 1. Hub 409 read 90 s before hub `now` -> silent = true, message stays
    match e.cancel_message_rpc("m-hub-90s").await.unwrap() {
        crate::engine::CancelMessageResult::AlreadyRead { refused, reason, silent, read_at, now, .. } => {
            assert!(refused);
            assert_eq!(reason, "already_read");
            assert!(silent, "read 90s ago must be silent");
            assert_eq!(read_at.as_deref(), Some(iso_from_hub(90).as_str()));
            assert_eq!(now, Some(hub_now_ms));
        }
        other => panic!("expected AlreadyRead refusal, got {other:?}"),
    }
    assert!(s.message("m-hub-90s").unwrap().is_some());

    // 2. Hub 409 read 10 s before hub `now` -> silent = false
    match e.cancel_message_rpc("m-hub-10s").await.unwrap() {
        crate::engine::CancelMessageResult::AlreadyRead { silent, .. } => {
            assert!(!silent, "read 10s ago must show notice");
        }
        other => panic!("expected AlreadyRead refusal, got {other:?}"),
    }

    // 3. Hub 409 without `read_at` and no local `read_at` -> silent = false (unknown read time)
    match e.cancel_message_rpc("m-hub-unknown").await.unwrap() {
        crate::engine::CancelMessageResult::AlreadyRead { silent, read_at, .. } => {
            assert!(!silent, "unknown read_at must show notice");
            assert!(read_at.is_none());
        }
        other => panic!("expected AlreadyRead refusal, got {other:?}"),
    }

    // 4. Local already-read fallback: 90 s ago -> silent, 10 s ago -> notice, unknown -> notice
    seed_outgoing(&s, "m-loc-90s", Some(&hub.url), "delivered");
    s.apply_receipt(&crate::hub::Receipt {
        id: "m-loc-90s".into(),
        state: "read".into(),
        fetched_at: None,
        delivered_at: None,
        read_at: Some(iso_from_real(90)),
    })
    .unwrap();
    match e.cancel_message_rpc("m-loc-90s").await.unwrap() {
        crate::engine::CancelMessageResult::AlreadyRead { silent, read_at, .. } => {
            assert!(silent, "local read 90s ago must be silent");
            assert!(read_at.is_some());
        }
        other => panic!("expected AlreadyRead refusal, got {other:?}"),
    }

    seed_outgoing(&s, "m-loc-10s", Some(&hub.url), "delivered");
    s.apply_receipt(&crate::hub::Receipt {
        id: "m-loc-10s".into(),
        state: "read".into(),
        fetched_at: None,
        delivered_at: None,
        read_at: Some(iso_from_real(10)),
    })
    .unwrap();
    match e.cancel_message_rpc("m-loc-10s").await.unwrap() {
        crate::engine::CancelMessageResult::AlreadyRead { silent, .. } => {
            assert!(!silent, "local read 10s ago must show notice");
        }
        other => panic!("expected AlreadyRead refusal, got {other:?}"),
    }

    seed_outgoing(&s, "m-loc-unk", Some(&hub.url), "read");
    match e.cancel_message_rpc("m-loc-unk").await.unwrap() {
        crate::engine::CancelMessageResult::AlreadyRead { silent, read_at, .. } => {
            assert!(!silent, "local read with unknown read_at must show notice");
            assert!(read_at.is_none());
        }
        other => panic!("expected AlreadyRead refusal, got {other:?}"),
    }

    // 5. Hub 409 already_delivered is NOT already_read -> returns Err(Refused), never silent
    let err = e.cancel_message_rpc("m-hub-deliv").await.unwrap_err();
    assert_eq!(err.to_string(), "Already delivered, so it can't be unsent");
}

#[path = "engine_routes_tests.rs"]
mod routes_tests;

// ---- One hub's confirmation is enough (user 2026-12-23 m45c0c25e3600, m8adb7aaa0ad0)

/// Sent through both hubs, which are connected or not.
async fn on_two_hubs(id: &str, states: [HubState; 2]) -> ([FakeHub; 2], Arc<Engine>, Arc<Store>) {
    let hubs = [FakeHub::start().await, FakeHub::start().await];
    let (e, _, s) = make_engine(&hubs[0].url);
    s.add_hub(&hubs[1].url, "t0").unwrap();
    seed_outgoing(&s, id, Some(&hubs[0].url), "delivered");
    s.with_for_test(|c| c.execute("INSERT INTO message_hubs(id,hub) VALUES(?,?)", [id, &hubs[1].url])).unwrap();
    for (h, (name, state)) in hubs.iter().zip([("office", states[0].clone()), ("home", states[1].clone())]) {
        attach_hub(&e, &h.url, name, state, &["sync", CANCEL_SEND]);
    }
    (hubs, e, s)
}

fn answers(h: &FakeHub, id: &str, code: u16, body: &str) {
    h.cancel_status.lock().unwrap().insert(id.into(), (code, body.into()));
}

const READ: &str = r#"{"detail":"Already read, so it can't be unsent","reason":"already_read","read_at":"2026-12-06T12:05:00.000Z"}"#;
const DELIVERED: &str = r#"{"detail":"Already delivered, so it can't be unsent","reason":"already_delivered"}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_hub_is_enough_to_unsend_and_the_other_is_asked_when_it_is_back() {
    for away in [0, 1] {
        let mut states = [HubState::Connected, HubState::Connected];
        states[away] = HubState::Disconnected;
        let (hubs, e, s) = on_two_hubs("m", states).await;
        assert_eq!(e.cancel_message("m").await.unwrap().body, "hello");
        assert!(s.message("m").unwrap().is_none());
        let asked = |h: &FakeHub| h.calls("POST", "/api/messages/m/cancel").len();
        assert_eq!((asked(&hubs[1 - away]), asked(&hubs[away])), (1, 0));
        // it is back: asked before its next sync, again after a failure, and once it has answered no more
        let client = HubClient::new(HubAddress::parse(&hubs[away].url).unwrap());
        let features = ["sync".to_owned(), CANCEL_SEND.to_owned()];
        let turn = |due| e.send_queued_deletes(&client, &hubs[away].url, &features, due, None);
        answers(&hubs[away], "m", 503, "{}");
        let _ = turn(u64::MAX).await;
        assert_eq!(asked(&hubs[away]), 1);
        answers(&hubs[away], "m", 200, r#"{"cancelled":true}"#);
        turn(0).await.unwrap();
        assert_eq!(asked(&hubs[away]), 1, "not at once again");
        turn(u64::MAX).await.unwrap();
        turn(u64::MAX).await.unwrap();
        assert_eq!(asked(&hubs[away]), 2);
        assert!(s.message("m").unwrap().is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_read_through_one_hub_stays_though_the_other_took_it_back() {
    for read in [0, 1] {
        let (hubs, e, s) = on_two_hubs("m", [HubState::Connected, HubState::Connected]).await;
        answers(&hubs[read], "m", 409, READ);
        match e.cancel_message_rpc("m").await.unwrap() {
            CancelMessageResult::AlreadyRead { read_at, .. } => assert_eq!(read_at.as_deref(), Some("2026-12-06T12:05:00.000Z")),
            other => panic!("{other:?}"),
        }
        // the news of the hub that took it back leaves it
        s.take_back_synced_copy(&hubs[1 - read].url, "m", None).unwrap();
        let m = s.message("m").unwrap().expect("it stays");
        assert_eq!((m.state.as_str(), s.message_hubs("m").unwrap()), ("read", vec![hubs[read].url.clone()]));
        // POSITIVE CONTROL: deleted there as well, it goes
        s.take_back_synced_copy(&hubs[read].url, "m", None).unwrap();
        assert!(s.message("m").unwrap().is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delivery_without_read_receipts_does_not_stop_an_unsend_another_hub_confirmed() {
    let (hubs, e, s) = on_two_hubs("m", [HubState::Connected, HubState::Connected]).await;
    answers(&hubs[0], "m", 409, DELIVERED);
    e.cancel_message("m").await.unwrap();
    assert!(s.message("m").unwrap().is_none());
    // no hub confirms: refused, and nothing is owed
    for (other, says) in [(HubState::Disconnected, "Already delivered"), (HubState::Connected, "Already delivered")] {
        let (hubs, e, s) = on_two_hubs("m", [HubState::Connected, other]).await;
        for h in &hubs {
            answers(h, "m", 409, DELIVERED);
        }
        assert!(e.cancel_message("m").await.unwrap_err().to_string().contains(says));
        assert!(s.message("m").unwrap().is_some());
    }
    let (_hubs, e, s) = on_two_hubs("m", [HubState::Disconnected, HubState::Disconnected]).await;
    assert!(e.cancel_message("m").await.unwrap_err().to_string().contains("Can't reach"));
    assert!(s.message("m").unwrap().is_some());
}

/// The first hub's news comes while the second is still being asked, which then says it was read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn news_of_the_unsend_waits_for_the_hub_still_being_asked() {
    for read in [true, false] {
        let (hubs, e, s) = on_two_hubs("m", [HubState::Connected, HubState::Connected]).await;
        let url = hubs[0].url.clone();
        s.set_meta(&cursor_key(&url), "1-0-0000000000000000").unwrap();
        hubs[0].sync_batches.lock().unwrap().push_back(
            serde_json::json!({"name": "fake", "cursor": "2-0-0000000000000000", "changes": [{"type": "deleted", "id": "m"}], "roster": [], "roster_removed": [], "more": false}).to_string(),
        );
        let health: crate::hub::Health = serde_json::from_value(serde_json::json!({"ok": true, "name": "fake", "version": "2.9.0", "features": ["sync", CANCEL_SEND]})).unwrap();
        e.cancelling.lock().unwrap().insert("m".into());
        let stop = CancelFlag::default();
        let session = tokio::spawn({
            let (e, url, stop, client) = (e.clone(), url.clone(), stop.clone(), HubClient::new(HubAddress::parse(&url).unwrap()));
            async move { e.sync_session(&client, &url, &stop, &Profile::default(), &health).await }
        });
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(s.message("m").unwrap().is_some(), "still being asked");
        if read {
            s.set_state("m", "read", None).unwrap();
        }
        e.cancelling.lock().unwrap().remove("m");
        tokio::time::sleep(Duration::from_millis(400)).await;
        stop.cancel();
        let _ = session.await;
        // POSITIVE CONTROL: without the read the news removes it
        assert_eq!(s.message("m").unwrap().is_some(), read);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn somebody_elses_unsend_under_our_messages_id_leaves_it_on_an_ordinary_hub_too() {
    let (hubs, _e, s) = on_two_hubs("m", [HubState::Connected, HubState::Connected]).await;
    s.take_back_synced_copy(&hubs[1].url, "m", Some(PEER)).unwrap();
    assert!(s.message("m").unwrap().is_some());
}

/// The first hub took it back but its answer was lost; its news still comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn already_read_stays_when_the_other_hubs_answer_was_lost() {
    let (hubs, e, s) = on_two_hubs("m", [HubState::Connected, HubState::Connected]).await;
    answers(&hubs[0], "m", 503, "{}");
    answers(&hubs[1], "m", 409, READ);
    assert!(matches!(e.cancel_message("m").await, Err(Error::CancelAlreadyRead { .. })));
    s.take_back_synced_copy(&hubs[0].url, "m", None).unwrap();
    assert_eq!(s.message("m").unwrap().expect("it stays").state, "read");
}

/// The second hub's sync says that it was read while that hub is being asked, and then it doesn't answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_heard_while_the_hubs_are_asked_stops_the_unsend() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let hub = FakeHub::start().await;
    let (e, _, s) = make_engine(&hub.url);
    s.add_hub(&url, "t0").unwrap();
    seed_outgoing(&s, "m", Some(&hub.url), "delivered");
    s.with_for_test(|c| c.execute("INSERT INTO message_hubs(id,hub) VALUES('m',?)", [&url])).unwrap();
    for u in [&hub.url, &url] {
        attach_hub(&e, u, "office", HubState::Connected, &["sync", CANCEL_SEND]);
    }
    let asking = tokio::spawn({
        let e = e.clone();
        async move { e.cancel_message("m").await }
    });
    tokio::time::sleep(Duration::from_millis(700)).await;
    s.set_state("m", "read", None).unwrap();
    assert!(matches!(asking.await.unwrap(), Err(Error::CancelAlreadyRead { .. })));
    assert!(s.message("m").unwrap().is_some());
}

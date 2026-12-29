//! Tests for `Engine::mark_read`, including chats whose unread count comes only
//! from `history_marks.old_unread` (unloaded hub history).
use super::*;

const HUB: &str = "http://127.0.0.1:7996";
const PEER: &str = "maya.e71f2b";

struct Events(Mutex<Vec<Event>>);
impl Host for Events {
    fn event(&self, ev: Event) { self.0.lock().unwrap().push(ev); }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> { unreachable!() }
    fn download_dir(&self) -> PathBuf { PathBuf::new() }
}

fn engine_with_store() -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("mark-read-proof").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(HUB, "t0").unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new(store.clone(), me, Profile::default(), events.clone());
    (e, events, store)
}

fn chat_events(ev: &Events, peer: &str) -> usize {
    ev.0.lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, Event::Chat { peer: p } if p == peer))
        .count()
}

#[tokio::test]
async fn mark_read_with_only_old_unread_clears_unread_and_emits_chat_event() {
    let (e, ev, s) = engine_with_store();
    s.set_old_unread(HUB, PEER, 3, None).unwrap();
    assert_eq!(s.unread(PEER).unwrap(), 3);

    e.mark_read(PEER).await.unwrap();

    assert_eq!(s.unread(PEER).unwrap(), 0, "old_unread must be cleared");
    assert_eq!(
        chat_events(&ev, PEER),
        1,
        "clearing old_unread must emit Event::Chat so badges, tray pip and OS notifications clear"
    );
}

#[tokio::test]
async fn mark_read_with_nothing_unread_emits_no_event() {
    let (e, ev, s) = engine_with_store();
    assert_eq!(s.unread(PEER).unwrap(), 0);

    e.mark_read(PEER).await.unwrap();

    assert_eq!(chat_events(&ev, PEER), 0);
}

#[tokio::test]
async fn mark_read_with_local_unseen_clears_unread_and_emits_chat_event() {
    let (e, ev, s) = engine_with_store();
    s.insert_incoming(
        HUB,
        &crate::hub::Envelope {
            id: "m1".into(),
            from: PEER.into(),
            to: "me.000000".into(),
            body: "hello".into(),
            kind: None,
            thread_id: None,
            sent_at: None,
            received_at: "2026-11-29T10:00:00.000Z".into(),
            reply_to: None,
            attachments: vec![],
            meta: None,
        },
        "2026-11-29T10:00:00.000Z",
    )
    .unwrap();
    assert_eq!(s.unread(PEER).unwrap(), 1);

    e.mark_read(PEER).await.unwrap();

    assert_eq!(s.unread(PEER).unwrap(), 0);
    assert_eq!(chat_events(&ev, PEER), 1);
}

/// A hub that holds one unread message `old` from before this device's start. While it is asked for its history, the
/// opened chat loads that message too (`load`). Returns its address and the receipts it is sent.
async fn hub_whose_message_loads_meanwhile(thread: Option<&'static str>, load: impl Fn() + Send + 'static) -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let receipts = Arc::new(Mutex::new(Vec::new()));
    let told = receipts.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = l.accept().await {
            let (mut bytes, mut buf) = (Vec::new(), [0u8; 8192]);
            let (head, len) = loop {
                let n = sock.read(&mut buf).await.unwrap();
                bytes.extend_from_slice(&buf[..n]);
                if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..at]).to_ascii_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    break (at + 4, len);
                }
            };
            while bytes.len() < head + len {
                let n = sock.read(&mut buf).await.unwrap();
                bytes.extend_from_slice(&buf[..n]);
            }
            let line = String::from_utf8_lossy(&bytes[..head]).lines().next().unwrap().to_owned();
            let answer = if line.contains("/api/history") {
                load();
                serde_json::json!({ "messages": [{ "id": "old", "from": PEER, "to": "me.000000", "body": "older", "received_at": "2026-11-29T09:00:00.000Z", "thread": thread }], "before": null })
            } else {
                told.lock().unwrap().push(serde_json::from_slice(&bytes[head..head + len]).unwrap());
                serde_json::json!({ "recorded": 1 })
            };
            let data = answer.to_string();
            sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len()).as_bytes()).await.unwrap();
        }
    });
    (url, receipts)
}

/// Opening a chat marks it read and loads its older messages at the same time (ticket
/// hubchat-an-unread-number-can-stay-although-every): one that is stored in between is read here, and the hub is told.
#[tokio::test]
async fn a_message_that_loads_while_the_chat_is_marked_read_is_read_too() {
    for thread in [None, Some("plan")] {
        let (e, _, s) = engine_with_store();
        let peer = thread.map_or(PEER.to_owned(), |t| format!("{PEER}/{t}"));
        let (s2, at) = (s.clone(), Arc::new(Mutex::new(String::new())));
        let (at2, peer2) = (at.clone(), peer.clone());
        let (url, receipts) = hub_whose_message_loads_meanwhile(thread, move || {
            s2.with_for_test(|c| {
                c.execute(
                    "INSERT INTO messages(id, peer, outgoing, hub, body, received_at, created_at, state) VALUES('old', ?, 0, ?, 'older', '2026-11-29T09:00:00.000Z', '2026-11-29T09:00:00.000Z', 'received')",
                    [&peer2, &*at2.lock().unwrap()],
                )
            })
            .unwrap();
        })
        .await;
        *at.lock().unwrap() = url.clone();
        s.add_hub(&url, "t0").unwrap();
        s.set_meta(&crate::store::start_key(&url), "1764500000000").unwrap();
        if let Some(t) = thread {
            s.with_for_test(|c| c.execute("INSERT INTO threads(hub, contact, thread, id, open) VALUES(?, ?, ?, 't1', 1)", [&url, PEER, t])).unwrap();
        }
        attach(&e, &url);
        s.set_old_unread(&url, &peer, 1, None).unwrap();

        e.mark_read(&peer).await.unwrap();

        assert_eq!(s.unread(&peer).unwrap(), 0, "{peer}: nothing unread stays here");
        let told = receipts.lock().unwrap().clone();
        assert_eq!(told.len(), 1, "{peer}: the hub is told once: {told:?}");
        assert_eq!((&told[0]["receipts"][0]["id"], &told[0]["receipts"][0]["state"]), (&"old".into(), &"read".into()), "{peer}");
    }
}

fn attach(e: &Engine, url: &str) {
    let stop = crate::hub::CancelFlag::default();
    e.hubs.lock().unwrap().insert(
        url.to_owned(),
        HubRuntime {
            client: HubClient::new(HubAddress::parse(url).unwrap()).bind_stop(stop.clone()),
            stop,
            read_grant: None,
            retry_now: Default::default(),
            kick: Default::default(),
            fill: Default::default(),
            status: HubStatus {
                hub_id: None, slug: None, max_feed_history: None, url: url.to_owned(), name: "Office".into(), state: HubState::Connected, error: None,
                retry_at_ms: None, max_attachment_bytes: 1_000_000, features: vec!["v2".into(), "threads".into()], version: Some("2.13.0".into()),
                answered_ms: None, waiting_since_ms: None, clock_offset_ms: None, translation: None, supports_reactions_cached: false,
                secure: false, has_token: false, token_hint: None, token_error: None,
            },
        },
    );
}

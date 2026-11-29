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

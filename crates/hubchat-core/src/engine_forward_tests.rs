//! Forwarding at the real admission, store and wire boundary (engine_forward.rs),
//! with files on disk and no network: no engine task is started, so a
//! download that would be needed fails and shows that nothing was queued.
use super::*;
use crate::forward::{who_of, HEAD};
use crate::store::NewAttachment;
use serde_json::json;

const ALICE: &str = "alice.1a2b3c";
const BOB: &str = "bob.222222";
const CAROL: &str = "carol.333333";
const HUB: &str = "http://127.0.0.1:9";

struct Disk(PathBuf);
impl Host for Disk {
    fn event(&self, _: Event) {}
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.0.join("downloads")
    }
}

struct Fixture {
    e: Arc<Engine>,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("me").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(HUB, "t0").unwrap();
    let e = Engine::new(store, me, Profile::default(), Arc::new(Disk(dir.path().to_path_buf())));
    Fixture { e, dir }
}

impl Fixture {
    fn me(&self) -> String {
        self.e.me.address()
    }
    /// A message from `from`, as a hub hands it over.
    fn incoming(&self, id: &str, from: &str, extra: serde_json::Value) {
        let mut v = json!({ "id": id, "from": from, "to": self.me(), "body": "Hello **there**",
            "sent_at": "2026-11-29T14:02:11.523Z", "received_at": "2026-11-29T14:02:12.000Z" });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        let env: crate::hub::Envelope = serde_json::from_value(v).unwrap();
        assert!(self.e.store.insert_incoming(HUB, &env, "2026-11-29T14:02:12.100Z").unwrap());
    }
    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.dir.path().join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_string_lossy().into_owned()
    }
    fn get(&self, id: &str) -> Message {
        self.e.store.message(id).unwrap().unwrap()
    }
    /// One of this device's own messages, sent.
    async fn sent(&self, id: &str, body: &str, attachments: Vec<NewAttachment>) {
        self.e.send(NewOutgoing { id: id.into(), peer: ALICE.into(), body: body.into(), kind: None, reply_to: None, attachments }).await.unwrap();
        assert!(self.e.store.mark_sent(id, HUB, "2026-11-29T14:05:00.000Z").unwrap());
    }
}

#[tokio::test]
async fn a_forward_is_built_from_the_stored_message() {
    let f = fixture();
    f.incoming("in1", ALICE, json!({}));
    f.e.forward("f1", BOB, "in1").await.unwrap();
    let m = f.get("f1");
    assert_eq!((m.peer.as_str(), m.outgoing, m.state.as_str()), (BOB, true, "queued"));
    assert_eq!(m.body, "Hello **there**", "the text as it is, markdown and all");
    assert_eq!((m.kind.clone(), m.reply_to.clone()), (None, None));
    let mark = m.qa.forward.clone().expect("it is kept as a forward");
    let salt = mark.salt.clone().unwrap();
    assert_eq!(mark.who, Some(who_of(&salt, ALICE)), "the author is who it was received from");
    assert_eq!(mark.at.as_deref(), Some("2026-11-29T14:02:11Z"), "when its sender wrote it");
    // what goes to a hub that carries meta, and to one that does not
    let (wire, meta) = f.e.wire_body(&m, true).unwrap();
    assert_eq!(wire, "Forwarded message:\nHello **there**");
    assert_eq!(meta.clone().unwrap(), json!({ "forward": { "v": 1, "salt": salt, "who": who_of(&salt, ALICE), "at": "2026-11-29T14:02:11Z", "head": HEAD.len() } }));
    assert!(!format!("{wire}{}", meta.unwrap()).contains("alice"), "her address does not travel");
    assert_eq!(f.e.wire_body(&m, false).unwrap(), ("Forwarded message:\nHello **there**".to_string(), None));
    // a second forward of the same message has its own salt
    f.e.forward("f2", CAROL, "in1").await.unwrap();
    assert_ne!(f.get("f2").qa.forward.unwrap().salt, Some(salt));
    // the original is untouched
    let o = f.get("in1");
    assert_eq!((o.body.as_str(), o.qa.is_empty()), ("Hello **there**", true));
}

#[tokio::test]
async fn my_own_message_names_me_and_an_unsent_one_is_refused() {
    let f = fixture();
    f.sent("mine", "My own words", vec![]).await;
    f.e.forward("f1", BOB, "mine").await.unwrap();
    let mark = f.get("f1").qa.forward.unwrap();
    assert_eq!(mark.who, Some(who_of(mark.salt.as_deref().unwrap(), &f.me())));
    assert_eq!(mark.from, Some(f.me()), "this device can always read its own address back");
    // still queued, or failed: nothing to forward yet
    f.e.send(NewOutgoing { id: "queued".into(), peer: ALICE.into(), body: "not out yet".into(), kind: None, reply_to: None, attachments: vec![] }).await.unwrap();
    let refused = f.e.forward("f2", BOB, "queued").await.unwrap_err().to_string();
    assert!(refused.contains("not sent"), "{refused}");
    f.e.store.set_state("queued", "failed", Some("refused")).unwrap();
    assert!(f.e.forward("f2", BOB, "queued").await.is_err());
    assert!(f.e.store.message("f2").unwrap().is_none(), "a refused forward queues nothing");
    // nor to oneself, nor of a message that is not here
    assert!(f.e.forward("f3", &f.me(), "mine").await.is_err());
    let gone = f.e.forward("f3", BOB, "no-such-message").await.unwrap_err().to_string();
    assert!(gone.contains("no longer here"), "{gone}");
    assert!(f.e.store.message("f3").unwrap().is_none());
    let check = f.e.forward_check(&["mine".into(), "queued".into(), "no-such-message".into()]).unwrap();
    assert_eq!(check.iter().map(|c| c.refused.is_some()).collect::<Vec<_>>(), vec![false, true, true]);
    assert_eq!(check[0].bytes, (HEAD.len() + "My own words".len()) as u64);
}

#[tokio::test]
async fn a_forward_of_a_forward_keeps_the_first_author() {
    let f = fixture();
    // bob forwarded something alice wrote; this device does not know alice
    let salt = "c2FsdHNhbHRzYWx0c2FsdA";
    f.incoming("fw", BOB, json!({ "body": "Forwarded message:\nSee the numbers",
        "meta": { "forward": { "v": 1, "salt": salt, "who": who_of(salt, ALICE), "at": "2026-11-20T08:00:00Z", "head": HEAD.len() } } }));
    assert_eq!(f.get("fw").qa.forward.unwrap().from, None);
    f.e.forward("f1", CAROL, "fw").await.unwrap();
    let m = f.get("f1");
    assert_eq!(m.body, "See the numbers", "one first line, not two");
    let mark = m.qa.forward.clone().unwrap();
    assert_eq!((mark.salt.as_deref(), mark.who.clone(), mark.at.as_deref()), (Some(salt), Some(who_of(salt, ALICE)), Some("2026-11-20T08:00:00Z")));
    let (wire, meta) = f.e.wire_body(&m, true).unwrap();
    assert_eq!(wire, "Forwarded message:\nSee the numbers");
    assert_eq!(meta.unwrap()["forward"]["who"], json!(who_of(salt, ALICE)), "carol can tell it was alice if she knows her; bob is not named");
}

#[tokio::test]
async fn a_question_card_is_forwarded_as_text_with_its_options() {
    let f = fixture();
    f.incoming("card", ALICE, json!({ "kind": "question", "body": "Which channel?\n\nPick one:\n1. Beta\n2. Stable",
        "meta": { "question": { "options": ["Beta", "Stable"] }, "fallback": [14, 43] } }));
    let card = f.get("card");
    assert_eq!((card.body.as_str(), card.qa.question.is_some()), ("Which channel?", true), "the fixture is a card");
    f.e.forward("f1", BOB, "card").await.unwrap();
    let m = f.get("f1");
    assert_eq!(m.body, "Which channel?\n\nPick one:\n1. Beta\n2. Stable");
    assert_eq!((m.kind.clone(), m.qa.question.clone()), (None, None), "nobody but the one asked can answer it");
    let (wire, meta) = f.e.wire_body(&m, true).unwrap();
    assert_eq!(wire, "Forwarded message:\nWhich channel?\n\nPick one:\n1. Beta\n2. Stable");
    assert!(meta.unwrap().get("question").is_none());
}

#[tokio::test]
async fn files_go_again_from_this_devices_copies() {
    let f = fixture();
    // a received file, downloaded: its copy is where the download put it
    f.incoming("in1", ALICE, json!({ "attachments": [{ "id": "h1", "name": "chart.png", "bytes": 5 }] }));
    let lid = f.get("in1").attachments[0].local_id.clone();
    let saved = f.file("chart.png", b"12345");
    f.e.store.set_attachment(&lid, "done", None, Some(&saved), None).unwrap();
    assert_eq!(f.e.forward_check(&["in1".into()]).unwrap()[0].files[0].state, "here");
    f.e.forward("f1", BOB, "in1").await.unwrap();
    let a = f.get("f1").attachments;
    assert_eq!((a.len(), a[0].name.as_str(), a[0].bytes, a[0].source.as_deref()), (1, "chart.png", 5, Some(saved.as_str())));
    assert_eq!(a[0].hub_id, None, "it is uploaded again: the hub's id of the original is not reused");
    assert_eq!(std::fs::read(a[0].staged_path.as_ref().unwrap()).unwrap(), b"12345", "its own private copy, as for any send");
    // a file this device sent itself: from where it was picked
    let picked = f.file("notes.txt", b"my notes");
    f.sent("mine", "", vec![NewAttachment { name: "notes.txt".into(), bytes: 8, source: picked.clone() }]).await;
    f.e.forward("f2", BOB, "mine").await.unwrap();
    let m = f.get("f2");
    assert_eq!((m.body.as_str(), m.attachments.len(), m.attachments[0].name.as_str()), ("", 1, "notes.txt"));
    assert_eq!(f.e.wire_body(&m, true).unwrap().0, "Forwarded message:\n", "files alone still say they are forwarded");
    // a copy that is no longer the file that was sent does not count
    std::fs::write(&saved, b"edited since").unwrap();
    assert_ne!(f.e.forward_check(&["in1".into()]).unwrap()[0].files[0].state, "here");
}

#[tokio::test]
async fn a_file_that_is_not_here_is_fetched_first_or_left_out() {
    let f = fixture();
    f.incoming("in1", ALICE, json!({ "attachments": [{ "id": "h1", "name": "chart.png", "bytes": 5 }, { "id": "h2", "name": "summary.pdf", "bytes": 9 }] }));
    let ids: Vec<String> = f.get("in1").attachments.iter().map(|a| a.local_id.clone()).collect();
    // neither is on this device: both would be downloaded first
    let check = &f.e.forward_check(&["in1".into()]).unwrap()[0];
    assert_eq!(check.files.iter().map(|x| x.state).collect::<Vec<_>>(), vec!["hub", "hub"]);
    assert_eq!((check.refused.clone(), check.bytes), (None, (HEAD.len() + "Hello **there**".len() + 14) as u64));
    // no hub is connected here, so the download fails: the forward says which file, and queues nothing
    let err = f.e.forward("f1", BOB, "in1").await.unwrap_err().to_string();
    assert!(err.contains("chart.png") && err.contains("could not be downloaded"), "{err}");
    assert!(f.e.store.message("f1").unwrap().is_none());
    // the hub no longer has summary.pdf; chart.png is here now
    let saved = f.file("chart.png", b"12345");
    f.e.store.set_attachment(&ids[0], "done", None, Some(&saved), None).unwrap();
    f.e.store.set_attachment(&ids[1], "expired", None, None, Some("no longer on the hub")).unwrap();
    let check = &f.e.forward_check(&["in1".into()]).unwrap()[0];
    assert_eq!(check.files.iter().map(|x| (x.name.as_str(), x.state)).collect::<Vec<_>>(), vec![("chart.png", "here"), ("summary.pdf", "gone")]);
    assert_eq!(check.bytes, (HEAD.len() + "Hello **there**".len() + 5) as u64, "what is left out is not counted");
    f.e.forward("f1", BOB, "in1").await.unwrap();
    let m = f.get("f1");
    assert_eq!(m.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["chart.png"]);
    // a message that is nothing but a file that is gone has nothing to forward
    f.incoming("in2", ALICE, json!({ "body": "", "attachments": [{ "id": "h3", "name": "old.zip", "bytes": 3 }] }));
    let lid = f.get("in2").attachments[0].local_id.clone();
    f.e.store.set_attachment(&lid, "expired", None, None, Some("no longer on the hub")).unwrap();
    assert!(f.e.forward_check(&["in2".into()]).unwrap()[0].refused.as_deref().is_some_and(|w| w.contains("Nothing of this message")));
    assert!(f.e.forward("f2", BOB, "in2").await.is_err());
    assert!(f.e.store.message("f2").unwrap().is_none());
}

#[tokio::test]
async fn a_long_message_that_is_not_all_here_is_not_forwarded() {
    use crate::hub_v2::SyncedMessage;
    let f = fixture();
    let env: crate::hub::Envelope = serde_json::from_value(json!({ "id": "long", "from": ALICE, "to": f.me(), "body": "the first part",
        "received_at": "2026-11-29T14:02:12.000Z" })).unwrap();
    f.e.store.upsert_synced(HUB, &f.me(), &SyncedMessage { env, fetched_at: None, delivered_at: None, read_at: None, seen_at: None, body_bytes: Some(40_000_000), translation: None, thread: None, conversation: None, thread_ref: None, content_digest: None, route_facts: serde_json::Value::Null, reactions: vec![] }).unwrap();
    let err = f.e.forward("f1", BOB, "long").await.unwrap_err().to_string();
    assert!(err.contains("Not all of this message"), "{err}");
    assert!(f.e.store.message("f1").unwrap().is_none());
    assert!(f.e.forward_check(&["long".into()]).unwrap()[0].refused.is_some());
    // once the whole text is here it goes
    assert!(f.e.store.finish_body("long", "the first part and the rest").unwrap());
    f.e.forward("f1", BOB, "long").await.unwrap();
    assert_eq!(f.get("f1").body, "the first part and the rest");
}

#[tokio::test]
async fn several_forwards_and_their_note_keep_their_order() {
    let f = fixture();
    for id in ["a", "b", "c", "d", "e", "g"] {
        f.incoming(id, ALICE, json!({ "body": id }));
    }
    // as the picker sends them: the messages in timeline order, then the note
    for id in ["a", "b", "c", "d", "e", "g"] {
        f.e.forward(&format!("f-{id}"), BOB, id).await.unwrap();
    }
    f.e.send(NewOutgoing { id: "note".into(), peer: BOB.into(), body: "For the release notes".into(), kind: None, reply_to: None, attachments: vec![] }).await.unwrap();
    let chat = f.e.store.chat(BOB, None, None, 50).unwrap();
    assert_eq!(chat.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c", "d", "e", "g", "For the release notes"]);
    let times: Vec<&str> = chat.iter().map(|m| m.created_at.as_str()).collect();
    assert!(times.windows(2).all(|w| w[0] < w[1]), "no two share a time, so the queue and the chat cannot swap them: {times:?}");
    let queued = f.e.store.queued().unwrap();
    assert_eq!(queued.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["f-a", "f-b", "f-c", "f-d", "f-e", "f-g", "note"]);
}

#[tokio::test]
async fn a_file_the_hub_copied_is_queued_as_uploaded_and_goes_through_that_hub() {
    let f = fixture();
    let picked = f.file("notes.txt", b"my notes");
    let msg = NewOutgoing { id: "q1".into(), peer: BOB.into(), body: "both".into(), kind: None, reply_to: None, attachments: vec![NewAttachment { name: "notes.txt".into(), bytes: 8, source: picked }] };
    let ready = [crate::store::ReadyFile { position: 0, name: "chart.png".into(), bytes: 5, hub_id: "copy-1".into(), hub: HUB.into() }];
    f.e.admit_with(msg, None, &ready).await.unwrap();
    let m = f.get("q1");
    assert_eq!(m.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["chart.png", "notes.txt"], "each file at its place");
    let copy = &m.attachments[0];
    assert_eq!((copy.state.as_str(), copy.hub_id.as_deref(), copy.hub.as_deref(), copy.upload_confirmed), ("uploaded", Some("copy-1"), Some(HUB), 5));
    assert_eq!((copy.source.clone(), copy.staged_path.clone()), (None, None), "nothing of it is on this device");
    assert!(m.attachments[1].staged_path.is_some(), "POSITIVE CONTROL: a picked file has its private copy, as for any send");
    // the copy exists on that hub only, so the message waits for it rather than go another way
    assert!(f.e.route_of(&m, &[]).unwrap().is_none());
    // no hub that could copy is connected here: asked first, the file would pass through this device
    f.incoming("in1", ALICE, json!({ "attachments": [{ "id": "h1", "name": "chart.png", "bytes": 5 }] }));
    assert_eq!(f.e.forward_check(&["in1".into()]).unwrap()[0].files[0].hub, None);
}

/// A hub at a real port that refuses every copy and would hand the file over
/// to anyone who asked: what it was asked, in order.
async fn refusing_hub() -> (String, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut b = [0];
                    if s.read_exact(&mut b).await.is_err() {
                        return;
                    }
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                let _ = s.read_exact(&mut body).await;
                let line = head.lines().next().unwrap_or_default().to_string();
                seen.lock().unwrap().push(line.clone());
                let answer = if line.starts_with("get /api/attachments/") {
                    "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\n12345".to_string()
                } else {
                    let why = r#"{"detail":"the copy failed"}"#;
                    format!("HTTP/1.1 500 Internal Server Error\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{why}", why.len())
                };
                let _ = s.write_all(answer.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    (url, asked)
}

/// The hub has the file, lists the chat and can copy, and the copy fails:
/// the forward fails and says so. The file is NOT fetched to this device
/// instead (USER 2026-11-29 17:44Z; integration review of d0753de).
#[tokio::test]
async fn a_copy_that_fails_does_not_bring_the_file_to_this_device() {
    let f = fixture();
    let (url, asked) = refusing_hub().await;
    f.e.store.add_hub(&url, "t0").unwrap();
    f.e.hubs.lock().unwrap().insert(
        url.clone(),
        HubRuntime {
            client: HubClient::new(HubAddress::parse(&url).unwrap()),
            read_grant: None,
            status: HubStatus { hub_id: None, slug: None, max_feed_history: None,
                url: url.clone(),
                name: "refusing".into(),
                state: HubState::Connected,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: 1_000_000,
                features: vec!["attachment-copy".into()],
                version: None,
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
            retry_now: Arc::new(Notify::new()),
            kick: Arc::new(Notify::new()),
            fill: Arc::new(Notify::new()),
            stop: CancelFlag::default(),
        },
    );
    let bob: crate::hub::RosterEntry = serde_json::from_value(json!({ "slug": BOB, "org_name": "Bob", "online": true })).unwrap();
    f.e.store.set_roster(&url, &[bob]).unwrap();
    assert!(f.e.store.hubs_reaching(BOB).unwrap().iter().any(|(u, _)| u == &url), "POSITIVE CONTROL: this hub lists the chat");
    let env: crate::hub::Envelope = serde_json::from_value(json!({ "id": "in1", "from": ALICE, "to": f.me(), "body": "Hello",
        "sent_at": "2026-11-29T14:02:11.523Z", "received_at": "2026-11-29T14:02:12.000Z",
        "attachments": [{ "id": "h1", "name": "chart.png", "bytes": 5 }] }))
    .unwrap();
    assert!(f.e.store.insert_incoming(&url, &env, "2026-11-29T14:02:12.100Z").unwrap());
    assert_eq!(f.e.forward_check(&["in1".into()]).unwrap()[0].files[0].hub.as_deref(), Some(url.as_str()), "POSITIVE CONTROL: asked first, this hub would copy the file");

    let err = f.e.forward("f1", BOB, "in1").await.unwrap_err().to_string();
    let asked = asked.lock().unwrap().clone();
    assert!(asked.iter().any(|l| l.starts_with("post /api/attachments/copy ")), "POSITIVE CONTROL: the hub was asked for the copy: {asked:?}");
    assert!(!asked.iter().any(|l| l.starts_with("get /api/attachments/")), "the file was fetched to this device instead: {asked:?}");
    assert!(err.contains("chart.png could not be copied"), "{err}");
    assert!(f.e.store.message("f1").unwrap().is_none(), "nothing is queued");
    assert_eq!(f.get("in1").attachments[0].local_path, None);
    let left: Vec<_> = std::fs::read_dir(f.e.host.staging_dir()).into_iter().flatten().flatten().map(|e| e.path()).collect();
    assert!(left.is_empty(), "nothing of the file is on this device: {left:?}");
}

// ------------------------------------------------------------ feeds (docs/feeds.md)

const HUB_ID: &str = "5b9ba8a9-39a9-4498-82d0-fb8dce805301";

impl Fixture {
    /// A feed of the hub on this device with `posts`: (id, who wrote it, its text, more fields).
    fn feed(&self, slug: &str, posts: &[(&str, &str, &str, serde_json::Value)]) -> String {
        self.e.store.set_hub_feeds(HUB, Some(HUB_ID), true, Some(256)).unwrap();
        let head = json!({ "id": slug, "state": { "mode": "off", "listed": true, "rev": "1", "read_rev": "0", "last_inspected_at": null, "last_seen_post": null } });
        let head: crate::hub_feeds::HubFeed = serde_json::from_value(head).unwrap();
        self.e.store.hear_feed(HUB, HUB_ID, &head).unwrap();
        let posts: Vec<crate::hub_feeds::HubFeedPost> = posts
            .iter()
            .enumerate()
            .map(|(n, (id, from, body, more))| {
                let mut p = json!({ "id": id, "feed_id": slug, "seq": (n + 1).to_string(), "from": from, "author_ref": "u", "at": "2026-12-23T08:01:02Z",
                    "body": body, "reply_to": null, "files": [], "reactions": [], "read": true });
                for (k, v) in more.as_object().unwrap() {
                    p[k] = v.clone();
                }
                serde_json::from_value(p).unwrap()
            })
            .collect();
        self.e.store.put_posts(HUB_ID, slug, &posts, crate::store::Came::Read, &self.me()).unwrap();
        format!("#{HUB_ID}/{slug}")
    }
    fn outbox(&self, id: &str) -> Option<crate::store::FeedOut> {
        self.e.store.feed_outbox_post(id).unwrap()
    }
}

#[tokio::test]
async fn a_post_goes_to_a_chat_as_a_message_would() {
    let f = fixture();
    let key = f.feed("build", &[("p1", ALICE, "From the *feed*", json!({}))]);
    let source = format!("{key}/p1");
    let check = &f.e.forward_check(std::slice::from_ref(&source)).unwrap()[0];
    assert_eq!((check.id.as_str(), check.refused.clone(), check.bytes), (source.as_str(), None, (HEAD.len() + 15) as u64));
    f.e.forward("f1", BOB, &source).await.unwrap();
    let m = f.get("f1");
    assert_eq!((m.peer.as_str(), m.body.as_str(), m.state.as_str()), (BOB, "From the *feed*", "queued"));
    let mark = m.qa.forward.unwrap();
    assert_eq!(mark.who, Some(who_of(mark.salt.as_deref().unwrap(), ALICE)), "who wrote the post, not the feed");
    assert_eq!(mark.at.as_deref(), Some("2026-12-23T08:01:02Z"));
}

#[tokio::test]
async fn a_message_and_a_post_go_to_a_feed_with_the_plain_first_line() {
    let f = fixture();
    let (from, to) = (f.feed("build", &[("p1", ALICE, "A post", json!({}))]), f.feed("news", &[]));
    f.incoming("in1", ALICE, json!({}));
    f.e.forward("f1", &to, "in1").await.unwrap();
    f.e.forward("f2", &to, &format!("{from}/p1")).await.unwrap();
    let (a, b) = (f.outbox("f1").unwrap(), f.outbox("f2").unwrap());
    assert_eq!((a.slug.as_str(), a.body.as_str(), a.reply_to), ("news", "Forwarded message:\nHello **there**", None));
    assert_eq!(b.body, "Forwarded message:\nA post");
    assert!(f.e.store.message("f1").unwrap().is_none(), "no chat gets it");
}

#[tokio::test]
async fn a_message_with_a_file_goes_to_a_feed_with_its_own_copy() {
    let f = fixture();
    let to = f.feed("news", &[]);
    let source = f.file("plan.txt", b"the plan");
    f.sent("mine", "", vec![NewAttachment { name: "plan.txt".into(), bytes: 8, source }]).await;
    f.e.forward("f1", &to, "mine").await.unwrap();
    assert_eq!(f.outbox("f1").unwrap().body, "Forwarded message:");
    let posts = f.e.feed_timeline(&to).unwrap().posts;
    assert_eq!((posts[0].files.len(), posts[0].files[0].name.as_str()), (1, "plan.txt"));
}

/// A post that was a forward itself carries the plain first line in its text.
#[tokio::test]
async fn a_forward_of_a_forwarded_post_says_so_once() {
    let f = fixture();
    let (from, to) = (f.feed("build", &[("text", ALICE, "Forwarded message:
Hello", json!({})), ("line", ALICE, "Forwarded message:", json!({}))]), f.feed("news", &[]));
    f.e.forward("a", &to, &format!("{from}/text")).await.unwrap();
    f.e.forward("b", BOB, &format!("{from}/text")).await.unwrap();
    assert_eq!(f.outbox("a").unwrap().body, "Forwarded message:
Hello");
    assert_eq!(f.get("b").body, "Hello", "a chat's message has its mark for it");
    // only that line, and nothing else: it is the text then
    f.e.forward("c", BOB, &format!("{from}/line")).await.unwrap();
    assert_eq!(f.get("c").body, "Forwarded message:");
    // with a file, the line alone was all the post said
    let source = f.file("plan.txt", b"the plan");
    f.sent("mine", "Forwarded message:", vec![NewAttachment { name: "plan.txt".into(), bytes: 8, source }]).await;
    f.e.forward("d", &to, "mine").await.unwrap();
    f.e.forward("e", BOB, "mine").await.unwrap();
    assert_eq!((f.outbox("d").unwrap().body.as_str(), f.get("e").body.as_str()), ("Forwarded message:", ""));
    assert_eq!(f.get("e").attachments.len(), 1);
}

#[tokio::test]
async fn a_post_that_is_gone_or_cant_come_whole_queues_nothing() {
    let f = fixture();
    let key = f.feed(
        "build",
        &[
            ("gone", ALICE, "Taken back", json!({})),
            ("long", ALICE, "The start", json!({ "body_bytes": "5000" })),
            ("file", ALICE, "With a file", json!({ "files": [{ "id": "x1", "name": "big.bin", "bytes": "700", "mime": null }] })),
        ],
    );
    assert!(f.e.store.remove_feed_post(HUB_ID, "build", "gone").unwrap());
    let of = |id: &str| format!("{key}/{id}");
    let check = f.e.forward_check(&[of("gone"), of("nope"), of("long"), of("file")]).unwrap();
    assert!(check[..2].iter().all(|c| c.refused.as_deref() == Some("This message is no longer here.")), "{check:?}");
    assert_eq!((check[2].bytes, &check[2].refused), ((HEAD.len() + 5000) as u64, &None), "a long post counts whole");
    assert_eq!((check[3].files[0].state, check[3].files[0].hub.clone()), ("hub", None), "its file comes through this device");
    // the hub isn't connected here: neither the rest of the text nor the file can come
    for id in ["gone", "nope", "long", "file"] {
        assert!(f.e.forward("f1", BOB, &of(id)).await.is_err(), "{id}");
        assert!(f.e.store.message("f1").unwrap().is_none(), "{id}: nothing is queued");
    }
}

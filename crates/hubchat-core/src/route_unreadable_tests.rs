//! A file of a message for two hubs that this device can't read when it sends it.
use super::*;
use crate::store::{Message, NewAttachment, NewOutgoing};
use std::io::{Error as IoError, ErrorKind};

/// Opens the private copy, or fails as told.
#[derive(Default)]
struct Files(Mutex<Option<ErrorKind>>, Mutex<Vec<String>>);
impl Host for Files {
    fn event(&self, e: Event) {
        if let Event::Chat { peer } = e {
            self.1.lock().unwrap().push(peer);
        }
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        match *self.0.lock().unwrap() {
            Some(kind) => Err(IoError::from(kind)),
            None => std::fs::File::open(source),
        }
    }
    fn download_dir(&self) -> std::path::PathBuf {
        Default::default()
    }
}

struct Fixture {
    e: Arc<Engine>,
    s: Arc<Store>,
    files: Arc<Files>,
    a: Auth2bHub,
    b: Auth2bHub,
    dir: tempfile::TempDir,
}

impl Fixture {
    /// One message with a file, planned for both hubs.
    async fn new() -> Fixture {
        let (a, b) = Auth2bHub::start_ordered_pair(json!({}), json!({})).await;
        let dir = tempfile::tempdir().unwrap();
        let s = Arc::new(Store::open(&dir.path().join("h.db")).unwrap());
        let me = crate::Identity::generate("unreadable").unwrap();
        s.set_meta("identity.address", &me.address()).unwrap();
        let slug = me.address();
        let files = Arc::new(Files::default());
        let e = Engine::new_with_route_enrollment_for_test(s.clone(), me, Profile::default(), files.clone(), true);
        let features = [&all_r1_features()[..], &[engine_enrollment::DEVICE_ROUTES_V1, "message_copies_v1", "push_ids_v1"]].concat();
        for (hub, id, seed) in [(&a, A_ID, 46), (&b, B_ID, 47)] {
            attach_secure_hub(&e, &hub.url, id, None, &features);
            seed_roster(&s, &hub.url, &slug);
            assert!(s.pin_route_key(&hub.url, id, "1", &pubkey_for_seed(seed)).unwrap());
            s.keep_people(id, &[("a".repeat(64), false), ("b".repeat(64), false)], crate::engine::unix_ms()).unwrap();
            hub.push("POST", "/api/attachments", 200, r#"{"id":"f1","bytes":5}"#);
            hub.push("POST", "/api/send", 200, r#"{"received_at":"2026-12-23T07:00:00.000Z"}"#);
        }
        e.restore_people().unwrap();
        let path = dir.path().join("note.txt");
        std::fs::write(&path, b"hello").unwrap();
        let path = path.to_string_lossy().into_owned();
        let file = NewAttachment { name: "note.txt".into(), bytes: 5, source: path.clone() };
        s.queue_outgoing(&NewOutgoing { id: "m".into(), peer: THEM.into(), body: "a file".into(), kind: None, reply_to: None, attachments: vec![file] }, &now()).unwrap();
        s.with_for_test(|c| c.execute("UPDATE attachments SET staged_path=?,source_sha256=?", [&path, &sha256(b"hello")])).unwrap();
        s.set_state("m", "sending", None).unwrap();
        let f = Fixture { e, s, files, a, b, dir };
        let usual = f.e.connected_hubs().into_iter().find(|h| h.0 == f.a.url).unwrap();
        assert!(matches!(f.e.plan_send(&f.message(), &usual).unwrap(), engine_legs::Plan::Several));
        f
    }
    fn message(&self) -> Message {
        self.s.message("m").unwrap().unwrap()
    }
    fn fail(&self, kind: Option<ErrorKind>) {
        *self.files.0.lock().unwrap() = kind;
    }
    /// The next try, as if its time had come.
    async fn go(&self, only: Option<&str>) -> bool {
        self.s.with_for_test(|c| c.execute("UPDATE send_legs SET retry_at=0", [])).unwrap();
        self.e.send_legs(&self.message(), only).await.unwrap()
    }
    /// (hubs waited for, some devices may miss it, because of the file)
    fn told(&self) -> (usize, bool, bool) {
        let d = serde_json::to_value(self.message().delivery).unwrap();
        (d["waiting"].as_array().map_or(0, |w| w.len()), d["short"] == true, d["unreadable"] == true)
    }
}

/// One hub has the message; the file can't be read when the other's turn comes, and later it can.
#[tokio::test]
async fn a_file_that_cant_be_read_for_a_moment_still_goes_to_the_other_hub() {
    let f = Fixture::new().await;
    assert!(f.go(Some(&f.a.url)).await);
    f.fail(Some(ErrorKind::PermissionDenied));
    for n in 1..8 {
        f.go(Some(&f.b.url)).await;
        assert_eq!(f.told(), (1, false, false), "try {n}");
        assert!(f.s.due_legs("m", crate::engine::unix_ms()).unwrap().is_empty(), "not again at once");
    }
    // what is owed, and how often it was tried, is on the disk
    let again = Store::open(&f.dir.path().join("h.db")).unwrap();
    assert_eq!(again.due_legs("m", u64::MAX / 4).unwrap()[0].request["unreadable"], 7);
    drop(again);
    f.fail(None);
    f.go(Some(&f.b.url)).await;
    assert_eq!(f.told(), (0, false, false));
    let sent = f.b.calls("POST", "/api/send");
    let sent: Value = serde_json::from_str(&sent[0].body).unwrap();
    assert_eq!((&sent["attachments"], sent.get("unreadable")), (&json!(["f1"]), None), "the hub gets the plain request");
}

/// The file is gone for good: a few tries, then Message info says so.
#[tokio::test]
async fn a_file_that_is_gone_is_given_up_and_the_sender_is_told() {
    let f = Fixture::new().await;
    assert!(f.go(Some(&f.a.url)).await);
    std::fs::remove_file(f.dir.path().join("note.txt")).unwrap();
    for n in 1..4 {
        f.go(Some(&f.b.url)).await;
        assert_eq!(f.told(), (1, false, false), "try {n}");
    }
    f.files.1.lock().unwrap().clear();
    f.go(Some(&f.b.url)).await;
    assert_eq!(f.told(), (0, true, true));
    assert_eq!(*f.files.1.lock().unwrap(), [THEM], "an open Message info reads it again");
    assert!(f.b.calls("POST", "/api/").is_empty());
    assert_eq!(f.message().state, "sent");
}

/// A file that is there but stays locked is given up after more tries.
#[tokio::test]
async fn a_file_that_stays_locked_is_given_up_too() {
    let f = Fixture::new().await;
    assert!(f.go(Some(&f.a.url)).await);
    f.fail(Some(ErrorKind::PermissionDenied));
    for _ in 0..8 {
        assert!(!f.told().1);
        f.go(Some(&f.b.url)).await;
    }
    assert_eq!(f.told(), (0, true, true));
}

/// No hub has the message yet: a few tries, then the ordinary send says that the file can't be read.
#[tokio::test]
async fn a_message_no_hub_has_fails_when_its_file_stays_unreadable() {
    let f = Fixture::new().await;
    f.fail(Some(ErrorKind::PermissionDenied));
    for n in 1..4 {
        assert!(!f.go(None).await);
        assert_eq!(f.s.legs_of("m").unwrap(), (true, true), "try {n}");
    }
    assert!(!f.go(None).await);
    assert_eq!(f.s.legs_of("m").unwrap(), (false, true));
    let usual = f.e.connected_hubs().into_iter().find(|h| h.0 == f.a.url).unwrap();
    assert!(f.e.send_one_on("m", usual).await.unwrap());
    let m = f.message();
    assert_eq!(m.state, "failed");
    assert!(m.error.unwrap().contains("can't read note.txt"));
}

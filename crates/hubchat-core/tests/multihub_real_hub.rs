//! One message through two REAL Mail hubs (`HUB_MULTIHUB=1`), read by the
//! engine the apps run (`Engine::new`): it announces itself, shows the message
//! once, alerts once, and tells both hubs. The sender is scripted over the
//! hubs' own API. Then the engine sends: to a person whose two devices are on
//! different hubs. Needs a hub built with the `multihub` feature:
//! `HUBCHAT_TEST_MAILHUB` and `HUBCHAT_TEST_PG` as in feeds_real_hub.rs.
//! Ignored by default, since a shipped hub lacks that feature: run with
//! `--ignored`.

#[path = "common/real_hub.rs"]
mod real_hub;
use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::Profile;
use hubchat_core::store::{NewOutgoing, Store};
use hubchat_core::Identity;
use orgtree_mailhub_routing::wire::{sha256, Content, FileDigest};
use real_hub::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ON: &[(&str, &str)] = &[("HUB_MULTIHUB", "1")];

#[derive(Default)]
struct Seen(Mutex<Vec<Event>>, PathBuf);
impl Host for Seen {
    fn event(&self, ev: Event) {
        self.0.lock().unwrap().push(ev);
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.1.clone()
    }
}
impl Seen {
    fn alerts(&self, id: &str) -> usize {
        self.0.lock().unwrap().iter().filter(|e| matches!(e, Event::Incoming { id: i, .. } if i == id)).count()
    }
}

struct Person {
    engine: Arc<Engine>,
    host: Arc<Seen>,
    slug: String,
    _dir: tempfile::TempDir,
}

fn person() -> Person {
    device(Identity::generate("reader").unwrap(), "reader-pc")
}

/// One of a person's devices: its own store, their one identity.
fn device(id: Identity, name: &str) -> Person {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(Seen(Mutex::default(), dir.path().to_owned()));
    let store = Arc::new(Store::open(&dir.path().join("reader.db")).unwrap());
    store.set_meta("identity.address", &id.address()).unwrap();
    let profile = Profile { kind: "person".into(), org_name: "Reader".into(), username: "reader".into(), blurb: String::new() };
    let slug = id.address();
    let engine = Engine::new(store, id, profile, host.clone());
    engine.set_device(name, name);
    engine.start().unwrap();
    Person { engine, host, slug, _dir: dir }
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(40), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The other person, straight over the hubs' API.
struct Sender {
    slug: String,
    auth: String,
    http: reqwest::Client,
}

impl Sender {
    fn new() -> Sender {
        let secret = uuid::Uuid::new_v4().simple().to_string();
        let slug = format!("sender.{}", &sha256(secret.as_bytes())[..6]);
        Sender { auth: format!("{slug}:{secret}"), slug, http: reqwest::Client::new() }
    }
    async fn post(&self, hub: &RealHub, path: &str, body: Value) -> Value {
        let r = self.http.post(format!("http://{}{path}", hub.addr)).header("X-Org-Auth", &self.auth).json(&body).send().await.unwrap();
        let (code, text) = (r.status(), r.text().await.unwrap());
        assert!(code.is_success(), "{path}: {code} {text}\n{}", hub.tail());
        serde_json::from_str(&text).unwrap()
    }
    async fn register(&self, hub: &RealHub) {
        self.post(hub, "/api/register", json!({"slug": self.slug, "kind": "person", "username": "sender", "org_name": "Sender"})).await;
    }
    /// What this hub says about the reader: its row's owner and device aliases.
    async fn sees(&self, hub: &RealHub, reader: &str) -> Value {
        let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 86_400;
        let v = self
            .post(hub, "/api/sync", json!({"device_id":"s","wait":0,"receiver_dedup_v1":true,"routes":{"want":true,"epoch":epoch}}))
            .await;
        let rows = v["routes"]["peers"].as_array().unwrap_or_else(|| panic!("{v}")).clone();
        rows.into_iter().find(|p| p["address"] == reader).unwrap_or_default()
    }
    async fn owners(&self, hub: &RealHub, reader: &str) -> (String, String) {
        let v = self.post(hub, "/api/sync", json!({"device_id":"s2","wait":0})).await;
        let of = |slug: &str| {
            v["roster"].as_array().unwrap().iter().find(|r| r["slug"] == slug).unwrap()["picture_owner"].as_str().unwrap().to_owned()
        };
        (of(&self.slug), of(reader))
    }
    async fn send(&self, on: &[&RealHub], owners: &(String, String), to: &str, id: &str, body: &str) {
        self.send_file(on, owners, to, id, body, None).await
    }
    async fn send_file(&self, on: &[&RealHub], owners: &(String, String), to: &str, id: &str, body: &str, file: Option<(&str, &[u8])>) {
        let sent_at = "2026-12-20T10:26:00.000Z";
        let hash = file.map_or_else(String::new, |(_, b)| sha256(b));
        let digest = Content {
            from_owner: &owners.0,
            to_owner: &owners.1,
            conversation: "main",
            id,
            kind: None,
            sent_at,
            thread_id: None,
            reply_to: None,
            meta: &Value::Null,
            body_sha256: &sha256(body.as_bytes()),
            files: &file.iter().map(|(name, b)| FileDigest { name, bytes: b.len() as u64, sha256: hash.as_str() }).collect::<Vec<_>>(),
        }
        .digest()
        .unwrap();
        let mut copy = json!({"v":1,"conversation":"main","from_owner":owners.0,"to_owner":owners.1,"generation":"1",
            "intended_legs":on.len(),"content_digest":digest});
        if on.len() > 1 {
            copy["push_selectors"] = json!({"to":[],"from":[]});
        }
        for hub in on {
            let mut files = vec![];
            if let Some((name, bytes)) = file {
                let up = self.http.post(format!("http://{}/api/attachments?name={name}", hub.addr)).header("X-Org-Auth", &self.auth).body(bytes.to_vec()).send().await.unwrap();
                files.push(up.json::<Value>().await.unwrap()["id"].clone());
            }
            self.post(hub, "/api/send", json!({"id":id,"to":to,"sent_at":sent_at,"body":body,"copy":copy,"attachments":files})).await;
        }
    }
    /// The receipt states this hub reports for `id`.
    async fn receipts(&self, hub: &RealHub, id: &str) -> Vec<String> {
        let v = self.post(hub, "/api/poll?wait=0", json!({})).await;
        v["receipts"].as_array().into_iter().flatten().filter(|r| r["id"] == id).filter_map(|r| r["state"].as_str().map(str::to_owned)).collect()
    }
}

fn connected(p: &Person) -> usize {
    p.engine.hub_statuses().iter().filter(|h| h.state == HubState::Connected).count()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_message_through_two_hubs_shows_once_and_survives_one_hub_stopping() {
    let pg = Pg::start("mh");
    let mut a = RealHub::start_with(&pg, "mha", ON).await;
    let b = RealHub::start_with(&pg, "mhb", ON).await;
    let (p, s) = (person(), Sender::new());
    for hub in [&a, &b] {
        s.register(hub).await;
        p.engine.add_hub(&hub.addr).unwrap();
    }
    until("both hubs", || connected(&p) == 2).await;

    // The device is announced on both, under one name, and needs no setting.
    let mut names = vec![];
    for hub in [&a, &b] {
        let t0 = Instant::now();
        let row = loop {
            let row = s.sees(hub, &p.slug).await;
            if row["devices"].as_array().is_some_and(|d| !d.is_empty()) {
                break row;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "never announced: {row}\n{}", hub.tail());
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        assert_eq!(row["devices"].as_array().unwrap().len(), 1, "{row}");
        assert_eq!(row["all_duplicate_safe"], true, "{row}");
        names.push(row["devices"][0]["alias"].clone());
    }
    assert_eq!(names[0], names[1]);

    let owners = s.owners(&a, &p.slug).await;
    assert_eq!(owners, s.owners(&b, &p.slug).await);
    let store = p.engine.store();
    let holders = |id: &str| store.route_evidence(id).unwrap().len();
    s.send(&[&a, &b], &owners, &p.slug, "both-1", "through both").await;
    until("both copies", || holders("both-1") == 2).await;
    assert_eq!(store.message("both-1").unwrap().unwrap().body, "through both");
    until("its alert", || p.host.alerts("both-1") == 1).await;

    // Read once here: each hub's sender hears it.
    p.engine.mark_read(&s.slug).await.unwrap();
    for hub in [&a, &b] {
        let (t0, mut heard) = (Instant::now(), vec![]);
        while !heard.iter().any(|x| x == "read") {
            assert!(t0.elapsed() < Duration::from_secs(20), "no read receipt: {heard:?}\n{}", hub.tail());
            heard.extend(s.receipts(hub, "both-1").await);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    // One hub stops: mail goes on over the other, and it rejoins with its saved key.
    a.stop();
    s.send(&[&b], &owners, &p.slug, "one-hub", "while one is down").await;
    until("the single-hub message", || store.message("one-hub").unwrap().is_some()).await;
    a.restart().await;
    until("both hubs again", || connected(&p) == 2).await;
    s.send(&[&a, &b], &owners, &p.slug, "both-2", "both again").await;
    until("both copies again", || holders("both-2") == 2).await;
    for id in ["both-1", "one-hub", "both-2"] {
        until("its alert", || p.host.alerts(id) == 1).await;
    }
    p.engine.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_hub_with_the_switch_off_is_used_as_today() {
    let pg = Pg::start("off");
    let hub = RealHub::start(&pg, "off").await;
    let (p, s) = (person(), Sender::new());
    s.register(&hub).await;
    p.engine.add_hub(&hub.addr).unwrap();
    until("the hub", || connected(&p) == 1).await;
    // mail that is there before the first receive is history, without an alert
    let first = format!("sync.cursor.http://{}", hub.addr);
    until("its first receive", || p.engine.store().meta(&first).unwrap().is_some()).await;
    s.post(&hub, "/api/send", json!({"id":"plain","to":p.slug,"body":"ordinary"})).await;
    let store = p.engine.store();
    until("the message", || store.message("plain").unwrap().is_some()).await;
    until("its alert", || p.host.alerts("plain") == 1).await;
    assert!(store.route_evidence("plain").unwrap().is_empty());
    assert!(!hubchat_core::HubClient::new(hubchat_core::HubAddress::parse(&hub.addr).unwrap()).healthz().await.unwrap().supports("device_routes_v1"));
    p.engine.shutdown();
}

fn text(to: &str, id: &str, body: &str) -> NewOutgoing {
    NewOutgoing { id: id.into(), peer: to.into(), body: body.into(), kind: None, reply_to: None, attachments: vec![] }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn our_message_reaches_devices_on_different_hubs_and_can_be_unsent() {
    let pg = Pg::start("snd");
    let a = RealHub::start_with(&pg, "snda", ON).await;
    let mut b = RealHub::start_with(&pg, "sndb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    // the hubs tell us about the two devices on our next receives
    tokio::time::sleep(Duration::from_secs(4)).await;

    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    me.engine.send(text(&desk.slug, "to-both", "hello, both of you")).await.unwrap();
    until("both devices", || got(&desk, "to-both").is_some() && got(&phone, "to-both").is_some()).await;
    until("both hubs noted", || me.engine.store().message_hubs("to-both").unwrap().len() == 2).await;
    for p in [&desk, &phone] {
        assert_eq!(got(p, "to-both").unwrap().body, "hello, both of you");
        until("its alert", || p.host.alerts("to-both") == 1).await;
        // told the final list: this device knows the hub it isn't on
        until("the full hub list", || got(p, "to-both").unwrap().delivery.is_some_and(|d| d.complete && d.routes.len() == 2)).await;
    }

    // Taken back: gone from both.
    me.engine.cancel_message("to-both").await.unwrap();
    until("gone from both", || got(&desk, "to-both").is_none() && got(&phone, "to-both").is_none()).await;

    // One hub stops as we send: sent through the other, and the rest follows when it is back.
    b.stop();
    me.engine.send(text(&desk.slug, "late", "one hub is down")).await.unwrap();
    until("the desk", || got(&desk, "late").is_some()).await;
    let t0 = Instant::now();
    until("sent, though one hub is down", || !["queued", "sending"].contains(&got(&me, "late").unwrap().state.as_str())).await;
    assert!(t0.elapsed() < Duration::from_millis(1500), "waited for the hub that is down");
    b.restart().await;
    until("the phone, once its hub is back", || got(&phone, "late").is_some()).await;
    for p in [&desk, &phone] {
        until("its alert", || p.host.alerts("late") == 1).await;
    }
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_priority_hub_goes_first_and_others_help_or_stand_in() {
    let pg = Pg::start("pri");
    let mut a = RealHub::start_with(&pg, "pria", ON).await;
    let b = RealHub::start_with(&pg, "prib", ON).await;
    let url = |h: &RealHub| format!("http://{}", h.addr);
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    for p in [&me, &desk] {
        p.engine.add_hub(&a.addr).unwrap();
        p.engine.add_hub(&b.addr).unwrap();
    }
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 2 && connected(&phone) == 1).await;
    // the hubs tell us about the devices on our next receives
    let settle = || tokio::time::sleep(Duration::from_secs(4));
    settle().await;
    me.engine.set_send_hub(&desk.slug, Some(&url(&a))).unwrap();
    let next = || me.engine.send_route(&desk.slug).unwrap().next;
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let on = |id: &str| {
        let mut hubs = me.engine.store().message_hubs(id).unwrap();
        hubs.sort();
        hubs
    };
    let mut both = vec![url(&a), url(&b)];
    both.sort();
    // sent, and on both of their devices with one alert each; the hubs that took it
    let send = |id: &'static str| {
        let (me, desk, phone) = (&me, &desk, &phone);
        async move {
            me.engine.send(text(&desk.slug, id, id)).await.unwrap();
            for p in [desk, phone] {
                until(id, || got(p, id).is_some()).await;
                until("its alert", || p.host.alerts(id) == 1).await;
            }
            until("sent", || got(me, id).unwrap().state != "sending").await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!((desk.host.alerts(id), phone.host.alerts(id)), (1, 1), "{id}");
        }
    };

    // it reaches only one of the two devices: used, with the other hub
    send("some").await;
    assert_eq!(on("some"), both);
    // it reaches them all: used alone
    phone.engine.add_hub(&a.addr).unwrap();
    until("the phone on both", || connected(&phone) == 2).await;
    settle().await;
    send("all").await;
    assert_eq!(on("all"), [url(&a)]);

    // it is down, the other one reaches everyone: that one alone, at once, and only once
    a.stop();
    let t0 = Instant::now();
    send("down").await;
    assert!(t0.elapsed() < Duration::from_secs(10), "waited for the hub that is down");
    assert_eq!(on("down"), [url(&b)]);
    assert_eq!(next(), Some(url(&b)));
    a.restart().await;
    until("everyone again", || connected(&me) == 2 && connected(&desk) == 2 && connected(&phone) == 2).await;
    until("the priority hub again", || next() == Some(url(&a))).await;
    settle().await;
    assert_eq!(on("down"), [url(&b)], "sent once more");
    assert_eq!((desk.host.alerts("down"), phone.host.alerts("down")), (1, 1));

    // it lists them, but none of their devices is there any more
    for p in [&desk, &phone] {
        p.engine.remove_hub(&url(&a), false).await.unwrap();
    }
    let t0 = Instant::now();
    while next() != Some(url(&b)) {
        assert!(t0.elapsed() < Duration::from_secs(150), "still on a hub without their devices");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    send("none").await;
    assert_eq!(on("none"), [url(&b)]);
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_new_thread_is_on_every_shared_hub_and_a_hub_that_was_down_catches_up() {
    let pg = Pg::start("thr");
    let a = RealHub::start_with(&pg, "thra", ON).await;
    let mut b = RealHub::start_with(&pg, "thrb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let them = desk.slug.clone();
    // what each hub last said of the thread here
    let on = |p: &Person, with: &str, name: &str| -> Vec<bool> { p.engine.store().thread_hubs(with, name).unwrap().iter().map(|h| h.open).collect() };

    let made = me.engine.create_thread(&them, "plan").await.unwrap();
    assert!(!made.existed);
    until("the copy", || on(&me, &them, "plan") == [true, true]).await;
    until("both devices see it", || on(&desk, &me.slug, "plan") == [true] && on(&phone, &me.slug, "plan") == [true]).await;
    assert_eq!(me.engine.threads().unwrap().len(), 1, "one thread");

    let key = hubchat_core::chat::key(&them, Some("plan"));
    let mine = hubchat_core::chat::key(&me.slug, Some("plan"));
    me.engine.send(text(&key, "in-plan", "for both of you")).await.unwrap();
    for p in [&desk, &phone] {
        until("the thread's message", || p.engine.store().message("in-plan").unwrap().is_some_and(|m| m.peer == mine)).await;
        until("its alert", || p.host.alerts("in-plan") == 1).await;
    }

    // closed, and another thread made, while one hub is down
    b.stop();
    me.engine.send(text(&key, "late", "written before the close")).await.unwrap();
    until("the message before the close", || desk.engine.store().message("late").unwrap().is_some()).await;
    me.engine.set_thread_open(&them, "plan", false).unwrap();
    until("closed on the other", || on(&desk, &me.slug, "plan") == [false]).await;
    until("one hub away", || connected(&me) == 1).await;
    me.engine.create_thread(&them, "later").await.unwrap();
    assert_eq!(on(&me, &them, "later"), [true]);
    b.restart().await;
    until("closed there too", || on(&phone, &me.slug, "plan") == [false]).await;
    until("made there too", || on(&phone, &me.slug, "later") == [true] && on(&me, &them, "later") == [true, true]).await;
    // that message arrives after the close, and is older than it
    until("the late message", || phone.engine.store().message("late").unwrap().is_some()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(on(&phone, &me.slug, "plan"), [false], "a late message doesn't reopen the thread");
    assert_eq!(on(&me, &them, "plan"), [false, false]);
    me.engine.set_thread_open(&them, "plan", true).unwrap();
    until("open again on both", || on(&desk, &me.slug, "plan") == [true] && on(&phone, &me.slug, "plan") == [true]).await;
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_file_comes_from_the_hub_that_has_it() {
    let pg = Pg::start("fil");
    let mut hubs = [RealHub::start_with(&pg, "fila", ON).await, RealHub::start_with(&pg, "filb", ON).await];
    let (p, s) = (person(), Sender::new());
    for hub in &hubs {
        s.register(hub).await;
        p.engine.add_hub(&hub.addr).unwrap();
    }
    until("both hubs", || connected(&p) == 2).await;
    let owners = s.owners(&hubs[0], &p.slug).await;
    let store = p.engine.store();
    let bytes: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let file = |id: &str| {
        let m = store.message(id).unwrap().unwrap();
        assert_eq!(m.attachments.len(), 1, "one message, one file");
        m.attachments[0].clone()
    };
    for id in ["away", "lost"] {
        s.send_file(&[&hubs[0], &hubs[1]], &owners, &p.slug, id, "look", Some(("one.bin", &bytes))).await;
        until("both copies", || store.route_evidence(id).unwrap().len() == 2).await;
    }

    let from = |id: &str, hubs: &[RealHub]| hubs.iter().position(|h| file(id).hub.unwrap().ends_with(&h.addr)).unwrap();

    // the hub it would be read from is down
    let first = from("away", &hubs);
    hubs[first].stop();
    until("one hub away", || connected(&p) == 1).await;
    p.engine.queue_download("away", &file("away").local_id).unwrap();
    until("the file from the hub that is up", || file("away").state == "done").await;
    assert_eq!(std::fs::read(file("away").local_path.unwrap()).unwrap(), bytes);
    hubs[first].restart().await;
    until("both hubs again", || connected(&p) == 2).await;

    // the hub it would be read from no longer has it: the other one is asked
    let first = from("lost", &hubs);
    assert!(hubs[first].lose_files() > 0);
    p.engine.queue_download("lost", &file("lost").local_id).unwrap();
    until("the file from the other hub", || file("lost").state == "done").await;
    assert_eq!(std::fs::read(file("lost").local_path.unwrap()).unwrap(), bytes);
    assert_eq!(from("lost", &hubs), 1 - first);
    p.engine.shutdown();
}

/// A device that is only on one hub gets every message, whatever that hub does.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_device_whose_only_hub_was_down_misses_nothing() {
    let pg = Pg::start("lost");
    let mut a = RealHub::start_with(&pg, "losta", ON).await;
    let mut b = RealHub::start_with(&pg, "lostb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let sent = |id: &str| !["queued", "sending"].contains(&got(&me, id).unwrap().state.as_str());

    // well after the app has seen that the hub is down
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    me.engine.send(text(&desk.slug, "while-down", "one hub is down")).await.unwrap();
    until("the desk", || got(&desk, "while-down").is_some()).await;
    until("sent", || sent("while-down")).await;
    assert_eq!(got(&me, "while-down").unwrap().delivery.unwrap().waiting.len(), 1, "Message info names the other hub");
    // and in the first moments after it is back, before their phone has found it again
    b.restart().await;
    let t0 = Instant::now();
    until("both hubs again", || connected(&me) == 2).await;
    let mut ids = vec!["while-down".to_owned()];
    for n in 0..8 {
        let id = format!("back-{n}");
        me.engine.send(text(&desk.slug, &id, "just back")).await.unwrap();
        ids.push(id);
        tokio::time::sleep(Duration::from_millis(1_500)).await;
    }
    for id in &ids {
        for p in [&desk, &phone] {
            until(id, || got(p, id).is_some()).await;
            until("its alert", || p.host.alerts(id) == 1).await;
        }
    }
    println!("all there {} s after the hub was back", t0.elapsed().as_secs());
    until("nothing waits", || got(&me, "while-down").unwrap().delivery.unwrap().waiting.is_empty()).await;

    // our own connection was gone, and one hub is back first
    a.stop();
    b.stop();
    until("no hub", || connected(&me) == 0).await;
    me.engine.send(text(&desk.slug, "offline", "written offline")).await.unwrap();
    a.restart().await;
    until("the desk", || got(&desk, "offline").is_some()).await;
    assert!(got(&phone, "offline").is_none());
    b.restart().await;
    until("the phone", || got(&phone, "offline").is_some()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    for p in [&desk, &phone] {
        assert_eq!(p.host.alerts("offline"), 1);
    }

    // taken back before the other hub had it: it never arrives there
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    me.engine.send(text(&desk.slug, "regret", "never mind")).await.unwrap();
    until("the desk", || got(&desk, "regret").is_some()).await;
    until("sent", || sent("regret")).await;
    me.engine.cancel_message("regret").await.unwrap();
    until("gone from the desk", || got(&desk, "regret").is_none()).await;
    b.restart().await;
    me.engine.send(text(&desk.slug, "after", "the next one")).await.unwrap();
    until("the next one", || got(&phone, "after").is_some()).await;
    assert!(got(&phone, "regret").is_none());
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

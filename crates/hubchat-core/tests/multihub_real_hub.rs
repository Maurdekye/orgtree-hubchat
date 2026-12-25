//! One message through two REAL Mail hubs (`HUB_MULTIHUB=1` for a hub before 2.13), read by the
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
use hubchat_core::store::{NewAttachment, NewOutgoing, Store};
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
    open(tempfile::tempdir().unwrap(), id, name)
}

/// The same with what it had stored before.
fn open(dir: tempfile::TempDir, id: Identity, name: &str) -> Person {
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

/// A way to `hub` that holds each thread message back for 3 seconds while the switch is on:
/// a request under way for longer than the time between two things a person did.
async fn slow_way(hub: &RealHub) -> (String, Arc<std::sync::atomic::AtomicBool>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (listener, to, slow) = (tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(), hub.addr.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let (addr, on) = (listener.local_addr().unwrap().to_string(), slow.clone());
    tokio::spawn(async move {
        while let Ok((inbound, _)) = listener.accept().await {
            let (to, on) = (to.clone(), on.clone());
            tokio::spawn(async move {
                let Ok(out) = tokio::net::TcpStream::connect(&to).await else { return };
                let ((mut ir, mut iw), (mut or, mut ow)) = (inbound.into_split(), out.into_split());
                let up = async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    while let Ok(n) = ir.read(&mut buf).await {
                        if on.load(std::sync::atomic::Ordering::Relaxed) && buf[..n].starts_with(b"POST /api/threads/send ") {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                        }
                        if n == 0 || ow.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                };
                tokio::select! {
                    _ = up => {}
                    _ = tokio::io::copy(&mut or, &mut iw) => {}
                }
            });
        }
    });
    (addr, slow)
}

fn ms(at: &str) -> u128 {
    humantime::parse_rfc3339(at).unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()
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
#[ignore = "needs a Mail hub 2.12 (HUBCHAT_TEST_MAILHUB_212); later hubs have no switch"]
async fn a_hub_with_the_switch_off_is_used_as_today() {
    let pg = Pg::start("off");
    let hub = RealHub::start_single(&pg, "off").await;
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

/// The app is ended without a word (`kill`) again and again while it takes in 1,200 messages, each time at another
/// moment, and started again on the same database: in the end every message is there once, in order, and unread.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub"]
async fn an_app_killed_during_its_sync_loses_and_doubles_nothing() {
    // the app: this very test, started again below as a process of its own
    if let Ok(dir) = std::env::var("HC_KILLED_APP") {
        let dir = PathBuf::from(dir);
        let store = Arc::new(Store::open(&dir.join("reader.db")).unwrap());
        let key = std::fs::read_to_string(dir.join("key")).unwrap();
        let (name, secret) = key.split_once(' ').unwrap();
        let id = Identity::from_parts(name, secret).unwrap();
        let profile = Profile { kind: "person".into(), org_name: "Reader".into(), username: "reader".into(), blurb: String::new() };
        let engine = Engine::new(store, id, profile, Arc::new(Seen(Mutex::default(), dir)));
        engine.set_device("reader-pc", "reader-pc");
        engine.start().unwrap();
        tokio::time::sleep(Duration::from_secs(120)).await;
        return;
    }
    const MANY: usize = 1200;
    let pg = Pg::start("kil");
    let hub = RealHub::start_with(&pg, "kil", &[]).await;
    let s = Sender::new();
    s.register(&hub).await;
    let id = Identity::generate("reader").unwrap();
    let key = format!("{} {}", id.id(), id.secret());
    let Person { engine, slug, _dir, .. } = device(id, "reader-pc");
    engine.add_hub(&hub.addr).unwrap();
    let cursor = format!("sync.cursor.http://{}", hub.addr);
    until("its first receive", || engine.store().meta(&cursor).unwrap().is_some()).await;
    engine.shutdown();
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(engine);
    std::fs::write(_dir.path().join("key"), key).unwrap();
    let ids: Vec<String> = (0..MANY).map(|i| format!("k{i:05}")).collect();
    for id in &ids {
        s.post(&hub, "/api/send", json!({"id": id, "to": slug, "body": format!("message {id}")})).await;
    }
    let path = _dir.path().join("reader.db");
    let stored = || Store::open(&path).unwrap().chat(&s.slug, None, None, 5000).unwrap().len();
    let (mut kills, mut midway) = (0, 0);
    let mut last = 0;
    while last < MANY {
        assert!(kills < 200, "{last} after {kills} starts");
        let mut app = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "an_app_killed_during_its_sync_loses_and_doubles_nothing"])
            .env("HC_KILLED_APP", _dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // a little later each time, so it ends in every stage of the sync
        tokio::time::sleep(Duration::from_millis(250 + 37 * kills)).await;
        app.kill().unwrap();
        app.wait().unwrap();
        let now = stored();
        assert!(now >= last, "nothing that was stored goes");
        midway += usize::from(now > last && now < MANY);
        last = now;
        kills += 1;
    }
    println!("killed {kills} times, {midway} of them midway");
    assert!(midway >= 2, "it was ended during the sync");
    let store = Store::open(&path).unwrap();
    let shown: Vec<String> = store.chat(&s.slug, None, None, 5000).unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(shown, ids, "each once, in order");
    assert_eq!(store.unread(&s.slug).unwrap(), MANY as u64);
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
    until("the app sees it", || connected(&me) == 1).await;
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
    let (to_b, slow) = slow_way(&b).await;
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&to_b).unwrap();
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
    // its request is under way for longer than the message is older than the close
    slow.store(true, std::sync::atomic::Ordering::Relaxed);
    let back = ms(&humantime::format_rfc3339_millis(std::time::SystemTime::now()).to_string());
    b.restart().await;
    until("closed there too", || on(&phone, &me.slug, "plan") == [false]).await;
    until("made there too", || on(&phone, &me.slug, "later") == [true] && on(&me, &them, "later") == [true, true]).await;
    // that message arrives after the close, and is older than it
    until("the late message", || phone.engine.store().message("late").unwrap().is_some()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(on(&phone, &me.slug, "plan"), [false], "a late message doesn't reopen the thread");
    assert_eq!(on(&me, &them, "plan"), [false, false]);
    // the age counts for the thread's state alone: the message has its own time, came when it came, and stands where it was written
    let late = |p: &Person| p.engine.store().message("late").unwrap().unwrap();
    assert!(late(&phone).sent_at.is_some() && late(&phone).sent_at == late(&desk).sent_at && late(&phone).sent_at == late(&me).sent_at);
    assert!(ms(late(&phone).received_at.as_deref().unwrap()) >= back, "{:?}", late(&phone).received_at);
    // one written after the close does, however slow its request
    me.engine.send(text(&key, "after", "written after the close")).await.unwrap();
    until("open again on both", || on(&desk, &me.slug, "plan") == [true] && on(&phone, &me.slug, "plan") == [true]).await;
    for (p, key) in [(&me, &key), (&desk, &mine), (&phone, &mine)] {
        until("the last message", || p.engine.store().message("after").unwrap().is_some()).await;
        let order: Vec<String> = p.engine.store().chat(key, None, None, 50).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(order, ["in-plan", "late", "after"], "the same order for everyone");
    }
    for open in [false, true] {
        me.engine.set_thread_open(&them, "plan", open).unwrap();
        until("closed and opened by hand", || on(&desk, &me.slug, "plan") == [open] && on(&phone, &me.slug, "plan") == [open]).await;
    }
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

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn our_file_reaches_devices_on_different_hubs() {
    let pg = Pg::start("fsn");
    let a = RealHub::start_with(&pg, "fsna", ON).await;
    let mut b = RealHub::start_with(&pg, "fsnb", ON).await;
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
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, len: u32| {
        let bytes: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(31) >> 3) as u8).collect();
        let path = dir.path().join(name);
        std::fs::write(&path, &bytes).unwrap();
        (NewAttachment { name: name.into(), bytes: len as u64, source: path.to_string_lossy().into_owned() }, bytes)
    };
    let (small, small_bytes) = make("small one.bin", 300_000);
    let (big, big_bytes) = make("big.bin", 10_000_000);
    let send = |id: &str, files: Vec<NewAttachment>| {
        let mut m = text(&desk.slug, id, "with files");
        m.attachments = files;
        me.engine.send(m)
    };
    // whole on that device, from its own hub, once
    let whole = |p: &'static str, who: &Person, id: &'static str, want: Vec<Vec<u8>>| {
        let (engine, host) = (who.engine.clone(), who.host.clone());
        async move {
            until(p, || engine.store().message(id).unwrap().is_some()).await;
            let files = engine.store().message(id).unwrap().unwrap().attachments;
            assert_eq!(files.len(), want.len());
            for f in &files {
                engine.queue_download(id, &f.local_id).unwrap();
            }
            let now = || engine.store().message(id).unwrap().unwrap().attachments;
            until("its files", || now().iter().all(|f| f.state == "done")).await;
            for (f, want) in now().iter().zip(&want) {
                assert!(std::fs::read(f.local_path.as_ref().unwrap()).unwrap() == *want, "{p}: other bytes");
            }
            until("its alert", || host.alerts(id) == 1).await;
        }
    };
    let sent = |id: &str| !["queued", "sending"].contains(&got(&me, id).unwrap().state.as_str());

    send("two-small", vec![small.clone(), small.clone()]).await.unwrap();
    whole("the desk", &desk, "two-small", vec![small_bytes.clone(), small_bytes.clone()]).await;
    whole("the phone", &phone, "two-small", vec![small_bytes.clone(), small_bytes.clone()]).await;
    send("one-big", vec![big.clone()]).await.unwrap();
    whole("the desk", &desk, "one-big", vec![big_bytes.clone()]).await;
    whole("the phone", &phone, "one-big", vec![big_bytes.clone()]).await;
    for id in ["two-small", "one-big"] {
        until("both hubs", || got(&me, id).unwrap().delivery.unwrap().waiting.is_empty()).await;
        let m = got(&me, id).unwrap();
        assert_eq!((m.delivery.unwrap().routes.len(), m.attachments[0].state.as_str()), (2, "uploaded"), "{id}");
    }

    // taken back: gone from both
    me.engine.cancel_message("one-big").await.unwrap();
    until("gone from both", || got(&desk, "one-big").is_none() && got(&phone, "one-big").is_none()).await;

    // one hub is down: sent at once, and the file follows from our own copy when it is back
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    send("file-later", vec![big]).await.unwrap();
    until("sent", || sent("file-later")).await;
    whole("the desk", &desk, "file-later", vec![big_bytes.clone()]).await;
    std::fs::remove_file(dir.path().join("big.bin")).unwrap();
    b.restart().await;
    whole("the phone", &phone, "file-later", vec![big_bytes]).await;

    // taken back before the other hub had it
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    send("file-regret", vec![small]).await.unwrap();
    until("sent", || sent("file-regret")).await;
    let draft = me.engine.cancel_message("file-regret").await.unwrap();
    assert_eq!((draft.attachments.len(), draft.missing_attachments.len()), (1, 0), "the file is back in the box");
    b.restart().await;
    me.engine.send(text(&desk.slug, "after", "the next one")).await.unwrap();
    until("the next one", || got(&phone, "after").is_some()).await;
    assert!(got(&phone, "file-regret").is_none());
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// A way to `hub` that breaks or stalls: what `limit` lets through goes on, then `Cut` drops the
/// connection (once), `Stall` keeps it and moves nothing more.
struct Relay {
    addr: String,
    limit: Arc<std::sync::atomic::AtomicU64>,
    moved: Arc<std::sync::atomic::AtomicU64>,
    cut: Arc<std::sync::atomic::AtomicBool>,
}
impl Relay {
    async fn to(hub: &RealHub) -> Relay {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let r = Relay {
            addr: l.local_addr().unwrap().to_string(),
            limit: Arc::new(AtomicU64::new(u64::MAX)),
            moved: Arc::default(),
            cut: Arc::new(AtomicBool::new(false)),
        };
        let (there, limit, moved, cut) = (hub.addr.clone(), r.limit.clone(), r.moved.clone(), r.cut.clone());
        tokio::spawn(async move {
            while let Ok((c, _)) = l.accept().await {
                let Ok(h) = tokio::net::TcpStream::connect(&there).await else { continue };
                let (mut cr, mut cw) = c.into_split();
                let (mut hr, mut hw) = h.into_split();
                let (limit, moved, cut) = (limit.clone(), moved.clone(), cut.clone());
                let back = tokio::spawn(async move { let _ = tokio::io::copy(&mut hr, &mut cw).await; });
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    while let Ok(n) = cr.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        if moved.fetch_add(n as u64, SeqCst) > limit.load(SeqCst) {
                            if cut.load(SeqCst) {
                                limit.store(u64::MAX, SeqCst);
                                back.abort();
                                return;
                            }
                            while moved.load(SeqCst) > limit.load(SeqCst) {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        }
                        if hw.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        r
    }
    fn after(&self, bytes: u64, cut: bool) {
        use std::sync::atomic::Ordering::SeqCst;
        self.cut.store(cut, SeqCst);
        self.moved.store(0, SeqCst);
        self.limit.store(bytes, SeqCst);
    }
    fn moved(&self) -> u64 {
        self.moved.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_file_goes_on_where_it_broke_off_and_a_hub_too_small_for_it_is_left_out() {
    let pg = Pg::start("brk");
    let a = RealHub::start_with(&pg, "brka", ON).await;
    let b = RealHub::start_with(&pg, "brkb", ON).await;
    let small = RealHub::start_with(&pg, "brkc", &[("HUB_MULTIHUB", "1"), ("HUB_MAX_FILE_BYTES", "1000000")]).await;
    let relay = Relay::to(&b).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them.clone(), "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&relay.addr).unwrap();
    me.engine.add_hub(&small.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 3 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..30_000_000u32).map(|i| (i.wrapping_mul(31) >> 3) as u8).collect();
    let path = dir.path().join("big.bin");
    std::fs::write(&path, &bytes).unwrap();
    let send = |id: &str| {
        let mut m = text(&desk.slug, id, "a big one");
        m.attachments = vec![NewAttachment { name: "big.bin".into(), bytes: bytes.len() as u64, source: path.to_string_lossy().into_owned() }];
        me.engine.send(m)
    };
    let state = |id: &str| got(&me, id).unwrap().state;

    relay.after(18_000_000, true);
    send("broke").await.unwrap();
    until("sent", || !["queued", "sending"].contains(&state("broke").as_str())).await;
    until("the desk", || got(&desk, "broke").is_some()).await;
    until("the phone", || got(&phone, "broke").is_some()).await;
    let lid = got(&phone, "broke").unwrap().attachments[0].local_id.clone();
    phone.engine.queue_download("broke", &lid).unwrap();
    until("the whole file", || got(&phone, "broke").unwrap().attachments[0].state == "done").await;
    assert!(std::fs::read(got(&phone, "broke").unwrap().attachments[0].local_path.as_ref().unwrap()).unwrap() == bytes);
    assert!(relay.moved() < 45_000_000, "sent from the start again: {}", relay.moved());
    assert!(!got(&me, "broke").unwrap().delivery.unwrap().short);

    // taken back while the other hub is still getting the file
    relay.after(12_000_000, false);
    send("regret").await.unwrap();
    until("sent", || !["queued", "sending"].contains(&state("regret").as_str())).await;
    until("the other upload is under way", || relay.moved() > 12_000_000).await;
    let t0 = Instant::now();
    me.engine.cancel_message("regret").await.unwrap();
    println!("taken back in {} ms", t0.elapsed().as_millis());
    assert!(t0.elapsed() < Duration::from_secs(10));
    relay.after(u64::MAX, false);
    until("gone from the desk", || got(&desk, "regret").is_none()).await;
    me.engine.send(text(&desk.slug, "after", "the next one")).await.unwrap();
    until("the next one", || got(&phone, "after").is_some()).await;
    assert!(got(&phone, "regret").is_none());

    // their third device is only on a hub that doesn't take files this big
    let tablet = device(them, "friend-tablet");
    tablet.engine.add_hub(&small.addr).unwrap();
    until("the tablet", || connected(&tablet) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    send("too-big").await.unwrap();
    until("the desk", || got(&desk, "too-big").is_some()).await;
    until("the phone", || got(&phone, "too-big").is_some()).await;
    until("no more to do", || got(&me, "too-big").unwrap().delivery.unwrap().waiting.is_empty()).await;
    assert!(got(&me, "too-big").unwrap().delivery.unwrap().short, "Message info says a device may not get it");
    assert!(got(&tablet, "too-big").is_none());
    me.engine.send(text(&desk.slug, "text", "words fit")).await.unwrap();
    until("the tablet's text", || got(&tablet, "text").is_some()).await;
    assert!(!got(&me, "text").unwrap().delivery.unwrap().short);
    for p in [&me, &desk, &phone, &tablet] {
        p.engine.shutdown();
    }
}

/// A way to `hub` that goes silent when a message is sent: `Lost` lets the message through and
/// keeps the answer back, `Never` keeps the message itself back.
#[derive(Clone, Copy, PartialEq)]
enum Quiet {
    No,
    Lost,
    Never,
}
struct Silent {
    addr: String,
    how: Arc<Mutex<Quiet>>,
}
impl Silent {
    async fn to(hub: &RealHub) -> Silent {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let s = Silent { addr: l.local_addr().unwrap().to_string(), how: Arc::new(Mutex::new(Quiet::No)) };
        let (there, how) = (hub.addr.clone(), s.how.clone());
        tokio::spawn(async move {
            while let Ok((c, _)) = l.accept().await {
                let Ok(h) = tokio::net::TcpStream::connect(&there).await else { continue };
                let (mut cr, mut cw) = c.into_split();
                let (mut hr, mut hw) = h.into_split();
                let how = how.clone();
                // set once a message went by on this connection
                let mute = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let (held, now) = (mute.clone(), how.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    while let Ok(n @ 1..) = hr.read(&mut buf).await {
                        if held.load(std::sync::atomic::Ordering::SeqCst) && *now.lock().unwrap() != Quiet::No {
                            continue;
                        }
                        if cw.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    while let Ok(n @ 1..) = cr.read(&mut buf).await {
                        let head = String::from_utf8_lossy(&buf[..n]);
                        if head.contains("POST /api/send") || head.contains("POST /api/threads/send") {
                            mute.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        let q = *how.lock().unwrap();
                        if q == Quiet::Never && mute.load(std::sync::atomic::Ordering::SeqCst) {
                            continue;
                        }
                        if hw.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        s
    }
    fn go(&self, how: Quiet) {
        *self.how.lock().unwrap() = how;
    }
}

/// A way to `hub` that, while it is `shut`, breaks every second /healthz request: a session starts,
/// and the check of the hub's key after it fails.
struct Checked {
    addr: String,
    shut: Arc<std::sync::atomic::AtomicBool>,
    drop: tokio::sync::broadcast::Sender<()>,
}
impl Checked {
    async fn to(hub: &RealHub) -> Checked {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let s = Checked { addr: l.local_addr().unwrap().to_string(), shut: Arc::new(AtomicBool::new(false)), drop: tokio::sync::broadcast::channel(4).0 };
        let (there, shut, drop, asked) = (hub.addr.clone(), s.shut.clone(), s.drop.clone(), Arc::new(AtomicUsize::new(0)));
        tokio::spawn(async move {
            while let Ok((c, _)) = l.accept().await {
                let Ok(h) = tokio::net::TcpStream::connect(&there).await else { continue };
                let (shut, mut end, asked) = (shut.clone(), drop.subscribe(), asked.clone());
                tokio::spawn(async move {
                    let (mut cr, mut cw) = c.into_split();
                    let (mut hr, mut hw) = h.into_split();
                    let (mut up, mut down) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
                    loop {
                        tokio::select! {
                            _ = end.recv() => return,
                            n = cr.read(&mut up) => {
                                let Ok(n @ 1..) = n else { return };
                                if up[..n].starts_with(b"GET /healthz") && shut.load(SeqCst) && asked.fetch_add(1, SeqCst) % 2 == 1 {
                                    return;
                                }
                                if hw.write_all(&up[..n]).await.is_err() { return }
                            }
                            n = hr.read(&mut down) => {
                                let Ok(n @ 1..) = n else { return };
                                if cw.write_all(&down[..n]).await.is_err() { return }
                            }
                        }
                    }
                });
            }
        });
        s
    }
}

/// One of my hubs is connected, but the check of its key fails for a while. A message still gets to
/// the devices that are only there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_message_reaches_a_hub_whose_key_is_being_checked_again() {
    let pg = Pg::start("chk");
    let a = RealHub::start_with(&pg, "chka", ON).await;
    let mut b = RealHub::start_with(&pg, "chkb", ON).await;
    let way = Checked::to(&a).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&way.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let slug = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    me.engine.send(text(&slug, "before", "to both")).await.unwrap();
    until("both devices", || got(&desk, "before").is_some() && got(&phone, "before").is_some()).await;

    way.shut.store(true, std::sync::atomic::Ordering::SeqCst);
    way.drop.send(()).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(connected(&me), 2, "connected all the while");
    let t0 = Instant::now();
    me.engine.send(text(&slug, "meanwhile", "to both again")).await.unwrap();
    until("both devices", || got(&desk, "meanwhile").is_some() && got(&phone, "meanwhile").is_some()).await;
    println!("meanwhile: there after {} ms", t0.elapsed().as_millis());
    // and with the other hub off as well: it is owed its copy
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    me.engine.send(text(&slug, "both-odd", "one is off, one is being checked")).await.unwrap();
    until("the desk", || got(&desk, "both-odd").is_some()).await;
    b.restart().await;
    until("the phone", || got(&phone, "both-odd").is_some()).await;
    way.shut.store(false, std::sync::atomic::Ordering::SeqCst);
    for p in [&desk, &phone] {
        until("the final list of hubs", || got(p, "meanwhile").unwrap().delivery.is_some_and(|d| d.complete && d.routes.len() == 2)).await;
        assert_eq!(p.host.alerts("meanwhile"), 1);
    }
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// A hub takes connections and never answers while many messages to somebody on it are under way.
/// Mail to other people goes on, and copies for a third hub too.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_silent_hub_holds_up_nobody_elses_mail() {
    let pg = Pg::start("hol");
    let a = RealHub::start_with(&pg, "hola", ON).await;
    let b = RealHub::start_with(&pg, "holb", ON).await;
    let way = Silent::to(&b).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    let (rob, only) = (device(Identity::generate("rob").unwrap(), "rob-desk"), device(Identity::generate("only").unwrap(), "only-desk"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&way.addr).unwrap();
    for p in [&desk, &rob] {
        p.engine.add_hub(&a.addr).unwrap();
    }
    for p in [&phone, &only] {
        p.engine.add_hub(&b.addr).unwrap();
    }
    until("everyone", || connected(&me) == 2 && [&desk, &phone, &rob, &only].iter().all(|p| connected(p) == 1)).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    way.go(Quiet::Never);
    // somebody who is only on the silent hub, and somebody who is on both
    for n in 0..10 {
        me.engine.send(text(&only.slug, &format!("only-{n}"), "waits")).await.unwrap();
    }
    for n in 0..40 {
        me.engine.send(text(&desk.slug, &format!("pat-{n}"), "one of many")).await.unwrap();
    }
    for n in 0..5 {
        let (t0, id) = (Instant::now(), format!("rob-{n}"));
        me.engine.send(text(&rob.slug, &id, "for somebody else")).await.unwrap();
        until("the other person", || got(&rob, &id).is_some()).await;
        println!("{id}: there after {} ms", t0.elapsed().as_millis());
        assert!(t0.elapsed() < Duration::from_secs(4), "{id}: {:?}", t0.elapsed());
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let t0 = Instant::now();
    while !(0..40).all(|n| got(&desk, &format!("pat-{n}")).is_some()) {
        assert!(t0.elapsed() < Duration::from_secs(60), "the desk is on a hub that answers");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("the desk has all after {} ms more", t0.elapsed().as_millis());
    way.go(Quiet::No);
    let t0 = Instant::now();
    while !(0..40).all(|n| got(&phone, &format!("pat-{n}")).is_some()) || !(0..10).all(|n| got(&only, &format!("only-{n}")).is_some()) {
        assert!(t0.elapsed() < Duration::from_secs(120), "everything once the hub answers again");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    println!("the phone has all after {} ms", t0.elapsed().as_millis());
    tokio::time::sleep(Duration::from_secs(2)).await;
    for n in 0..40 {
        let id = format!("pat-{n}");
        assert_eq!((desk.host.alerts(&id), phone.host.alerts(&id)), (1, 1), "{id}");
    }
    for p in [&me, &desk, &phone, &rob, &only] {
        p.engine.shutdown();
    }
}

/// One hub is enough, and goes silent just as it is handed the message (user 2026-12-20: a hub
/// that is down doesn't hold a message up).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_message_does_not_wait_for_its_only_hub_when_that_goes_silent() {
    let pg = Pg::start("sil");
    let mut a = RealHub::start_with(&pg, "sila", ON).await;
    let b = RealHub::start_with(&pg, "silb", ON).await;
    let way = Silent::to(&a).await;
    let id = Identity::generate("writer").unwrap();
    let (me, laptop) = (device(id.clone(), "writer-pc"), device(id, "writer-laptop"));
    let pat = device(Identity::generate("friend").unwrap(), "friend-desk");
    me.engine.add_hub(&way.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    pat.engine.add_hub(&a.addr).unwrap();
    pat.engine.add_hub(&b.addr).unwrap();
    laptop.engine.add_hub(&a.addr).unwrap();
    laptop.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&pat) == 2 && connected(&laptop) == 2).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let first = format!("http://{}", way.addr);
    me.engine.set_send_hub(&pat.slug, Some(&first)).unwrap();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let sent = |id: &str| !["queued", "sending"].contains(&got(&me, id).unwrap().state.as_str());
    let hubs = |id: &str| me.engine.store().message_hubs(id).unwrap().len();

    // it answers: that hub alone, and the message is closed
    me.engine.send(text(&pat.slug, "plain", "through one")).await.unwrap();
    until("the first", || got(&pat, "plain").is_some() && sent("plain")).await;
    until("its list of hubs is final", || got(&pat, "plain").unwrap().delivery.is_some_and(|d| d.complete && d.routes.len() == 1)).await;
    assert_eq!((hubs("plain"), pat.host.alerts("plain")), (1, 1));
    // and can be taken back on another device of mine
    until("my other device has it", || got(&laptop, "plain").and_then(|m| m.delivery).is_some_and(|d| d.complete)).await;
    laptop.engine.cancel_message("plain").await.unwrap();
    until("gone everywhere", || got(&pat, "plain").is_none() && got(&me, "plain").is_none()).await;

    for (id, how) in [("never-got-it", Quiet::Never), ("took-it", Quiet::Lost)] {
        way.go(how);
        let t0 = Instant::now();
        me.engine.send(text(&pat.slug, id, id)).await.unwrap();
        until(id, || got(&pat, id).is_some()).await;
        until("sent", || sent(id)).await;
        println!("{id}: sent after {} ms", t0.elapsed().as_millis());
        assert!(t0.elapsed() < Duration::from_secs(20), "{id}: waited for the silent hub");
        // the hub speaks again: it has the message too, and nobody notices
        way.go(Quiet::No);
        until("both hubs", || hubs(id) == 2).await;
        until("nothing waits", || got(&me, id).unwrap().delivery.unwrap().waiting.is_empty()).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(pat.host.alerts(id), 1, "{id}");
        until("both hubs again", || connected(&me) == 2).await;
        tokio::time::sleep(Duration::from_secs(4)).await;
    }

    // in a thread too
    me.engine.create_thread(&pat.slug, "plan").await.unwrap();
    until("the thread on both", || me.engine.store().thread_hubs(&pat.slug, "plan").unwrap().len() == 2).await;
    let key = hubchat_core::chat::key(&pat.slug, Some("plan"));
    way.go(Quiet::Never);
    me.engine.send(text(&key, "in-a-thread", "to the plan")).await.unwrap();
    until("the thread's message", || got(&pat, "in-a-thread").is_some_and(|m| m.peer.ends_with("plan"))).await;
    way.go(Quiet::No);
    until("both hubs", || hubs("in-a-thread") == 2).await;
    until("both hubs again", || connected(&me) == 2).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(pat.host.alerts("in-a-thread"), 1);

    // the hub ends just as it is handed the message: no ten seconds then
    a.stop();
    let t0 = Instant::now();
    me.engine.send(text(&pat.slug, "it-ended", "at once")).await.unwrap();
    until("the message", || got(&pat, "it-ended").is_some()).await;
    println!("it-ended: there after {} ms", t0.elapsed().as_millis());
    assert!(t0.elapsed() < Duration::from_secs(8));
    a.restart().await;
    until("both hubs again", || connected(&me) == 2 && connected(&pat) == 2 && connected(&laptop) == 2).await;
    until("nothing waits", || got(&me, "it-ended").unwrap().delivery.unwrap().waiting.is_empty()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(pat.host.alerts("it-ended"), 1);

    // taken back: gone, on every hub
    me.engine.cancel_message("took-it").await.unwrap();
    until("gone", || got(&pat, "took-it").is_none() && got(&laptop, "took-it").is_none()).await;
    for p in [&me, &pat, &laptop] {
        p.engine.shutdown();
    }
}

/// A thread from before spreads to the other shared hubs with the next message (user 2026-12-22).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn an_old_thread_spreads_with_the_next_message() {
    let pg = Pg::start("old");
    let a = RealHub::start_with(&pg, "olda", ON).await;
    let mut b = RealHub::start_with(&pg, "oldb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    until("the first hub", || connected(&me) == 1 && connected(&desk) == 1).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let them = desk.slug.clone();
    let on = |p: &Person, with: &str, name: &str| -> Vec<bool> { p.engine.store().thread_hubs(with, name).unwrap().iter().map(|h| h.open).collect() };
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let key = |name: &str| hubchat_core::chat::key(&them, Some(name));
    let mine = |name: &str| hubchat_core::chat::key(&me.slug, Some(name));
    for name in ["plan", "slow", "shut", "both"] {
        me.engine.create_thread(&them, name).await.unwrap();
        me.engine.send(text(&key(name), &format!("old-{name}"), "before")).await.unwrap();
        until("the old message", || got(&desk, &format!("old-{name}")).is_some()).await;
    }
    me.engine.set_thread_open(&them, "shut", false).unwrap();
    until("closed", || on(&desk, &me.slug, "shut") == [false]).await;

    // then both of us get a second hub, and their phone is only there
    me.engine.add_hub(&b.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(on(&me, &them, "plan"), [true], "nothing moves by itself");

    // the next message brings the thread there, and reaches the phone in it
    let t0 = Instant::now();
    me.engine.send(text(&key("plan"), "next", "with the thread")).await.unwrap();
    for p in [&desk, &phone] {
        until("the message in the thread", || got(p, "next").is_some_and(|m| m.peer == mine("plan"))).await;
        until("its alert", || p.host.alerts("next") == 1).await;
    }
    println!("next: there after {} ms", t0.elapsed().as_millis());
    assert_eq!(on(&me, &them, "plan"), [true, true]);
    assert_eq!(me.engine.threads().unwrap().iter().filter(|t| t.thread == "plan").count(), 1);
    assert!(got(&phone, "old-plan").is_none(), "older messages stay");
    assert_eq!((on(&me, &them, "shut"), on(&me, &them, "slow")), (vec![false], vec![true]), "only the thread that was written in");

    // written in by both at once: still one thread
    desk.engine.add_hub(&b.addr).unwrap();
    until("the desk on both", || connected(&desk) == 2).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let (x, y) = tokio::join!(me.engine.send(text(&key("both"), "mine", "at once")), desk.engine.send(text(&mine("both"), "theirs", "at once")));
    x.unwrap();
    y.unwrap();
    until("both messages", || got(&desk, "mine").is_some() && got(&phone, "mine").is_some() && got(&me, "theirs").is_some()).await;
    for p in [&me, &desk] {
        let with = if p.slug == me.slug { &them } else { &me.slug };
        until("one thread on both hubs", || on(p, with, "both") == [true, true]).await;
        assert_eq!(p.engine.threads().unwrap().iter().filter(|t| t.thread == "both").count(), 1);
    }

    // the other hub is down: the message doesn't wait, and the thread follows
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    let t0 = Instant::now();
    me.engine.send(text(&key("slow"), "now", "right away")).await.unwrap();
    until("the desk", || got(&desk, "now").is_some()).await;
    println!("now: there after {} ms", t0.elapsed().as_millis());
    assert!(t0.elapsed() < Duration::from_secs(2));
    // and in a new thread
    me.engine.create_thread(&them, "fresh").await.unwrap();
    me.engine.send(text(&key("fresh"), "first", "in a new thread")).await.unwrap();
    until("the desk", || got(&desk, "first").is_some()).await;
    until("sent", || got(&me, "first").unwrap().state != "sending").await;
    assert_eq!(got(&me, "first").unwrap().delivery.unwrap().waiting.len(), 1, "Message info names the hub it waits for");
    b.restart().await;
    until("the thread there too", || on(&me, &them, "slow") == [true, true] && on(&phone, &me.slug, "slow") == [true]).await;
    // the phone is only there: it misses neither
    for (id, name) in [("now", "slow"), ("first", "fresh")] {
        until("the phone", || got(&phone, id).is_some_and(|m| m.peer == mine(name))).await;
        until("nothing waits", || got(&me, id).unwrap().delivery.unwrap().waiting.is_empty()).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!((desk.host.alerts(id), phone.host.alerts(id)), (1, 1), "{id}");
        assert!(!got(&me, id).unwrap().delivery.unwrap().short);
    }
    // closed, it wasn't copied; reopened and written in, it is
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(on(&me, &them, "shut"), [false]);
    me.engine.set_thread_open(&them, "shut", true).unwrap();
    until("open again", || on(&desk, &me.slug, "shut") == [true]).await;
    me.engine.send(text(&key("shut"), "again", "open again")).await.unwrap();
    until("the phone", || got(&phone, "again").is_some_and(|m| m.peer == mine("shut"))).await;
    assert_eq!(on(&me, &them, "shut"), [true, true]);
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// What an old thread keeps on its way to another hub, and what keeps it off: its picture goes along, an address
/// that is somebody else there never gets it, and a hub that takes only so many a minute gets the rest later.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn an_old_thread_keeps_its_picture_its_owner_and_a_hubs_limit() {
    let pg = Pg::start("keep");
    let a = RealHub::start_with(&pg, "keepa", ON).await;
    let b = RealHub::start_with(&pg, "keepb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    until("the first hub", || connected(&me) == 1 && connected(&desk) == 1).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let them = desk.slug.clone();
    let hubs = |p: &Person, with: &str, name: &str| p.engine.store().thread_hubs(with, name).unwrap().len();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let key = |name: &str| hubchat_core::chat::key(&them, Some(name));
    let many: Vec<String> = (0..34).map(|n| format!("many-{n}")).collect();
    for name in ["pic", "owned"].into_iter().chain(many.iter().map(String::as_str)) {
        let t0 = Instant::now();
        while let Err(e) = me.engine.create_thread(&them, name).await {
            assert!(t0.elapsed() < Duration::from_secs(90), "{name}: {e}");
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[30, 144, 255, 255]).unwrap();
    }
    let pic = me.engine.set_thread_picture(&them, "pic", None, Some((png, 1))).await.unwrap();

    me.engine.add_hub(&b.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(5)).await;

    // somebody else has the address on the second hub: the thread stays off it
    let second = me.engine.hub_statuses().into_iter().map(|h| h.url).find(|u| u.contains(&b.addr)).unwrap();
    let owner = format!("picture.peer.{second}\n{them}");
    let real = me.engine.store().meta(&owner).unwrap().expect("the owner is known there");
    me.engine.store().set_meta(&owner, &"f".repeat(64)).unwrap();
    me.engine.send(text(&key("owned"), "stranger", "not for them")).await.unwrap();
    until("the desk", || got(&desk, "stranger").is_some()).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(me.engine.store().meta(&owner).unwrap().unwrap(), "f".repeat(64), "still somebody else");
    assert_eq!((hubs(&me, &them, "owned"), hubs(&phone, &me.slug, "owned")), (1, 0));
    assert!(got(&phone, "stranger").is_none());
    me.engine.store().set_meta(&owner, &real).unwrap();
    me.engine.send(text(&key("owned"), "same", "the same person after all")).await.unwrap();
    until("the phone", || got(&phone, "same").is_some()).await;
    assert_eq!(hubs(&me, &them, "owned"), 2);

    // the picture goes along
    me.engine.send(text(&key("pic"), "pic", "with a picture")).await.unwrap();
    until("the phone", || got(&phone, "pic").is_some()).await;
    let t0 = Instant::now();
    let there = loop {
        if let Some(p) = phone.engine.thread_picture(&me.slug, "pic").await.unwrap() {
            break p;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "no picture");
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    assert_eq!((there.meta.sha256, there.meta.revision), (pic.meta.sha256, pic.meta.revision));

    // more at once than the hub takes in a minute: none waits for that, and all get there
    let t0 = Instant::now();
    for name in &many {
        me.engine.send(text(&key(name), &format!("m-{name}"), "one of many")).await.unwrap();
    }
    let all = |p: &Person| many.iter().filter(|n| got(p, &format!("m-{n}")).is_some()).count();
    until("the desk has them all", || all(&desk) == many.len()).await;
    println!("many: at the desk after {} ms; {} on the phone then", t0.elapsed().as_millis(), all(&phone));
    let desk_ms = t0.elapsed();
    while all(&phone) < many.len() {
        assert!(t0.elapsed() < Duration::from_secs(150), "{} of {} on the phone", all(&phone), many.len());
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    println!("many: on the phone after {} ms", t0.elapsed().as_millis());
    assert!(desk_ms < Duration::from_secs(15), "{desk_ms:?}");
    for name in &many {
        assert_eq!(hubs(&me, &them, name), 2, "{name}");
        assert_eq!((desk.host.alerts(&format!("m-{name}")), phone.host.alerts(&format!("m-{name}"))), (1, 1), "{name}");
    }
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// A message that went through two hubs shows as delivered and read like any other.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn our_message_through_two_hubs_shows_as_delivered_and_read() {
    let pg = Pg::start("mrk");
    let mut a = RealHub::start_with(&pg, "mrka", ON).await;
    let b = RealHub::start_with(&pg, "mrkb", ON).await;
    let id = Identity::generate("writer").unwrap();
    let me = device(id.clone(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let them = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let state = |id: &str| got(&me, id).unwrap().state;
    for p in [&desk, &phone] {
        p.engine.set_read_receipts(true);
    }
    // read on one hub's device, then on the other's
    for (id, reader) in [("on-a", &desk), ("on-b", &phone)] {
        me.engine.send(text(&them, id, "through both")).await.unwrap();
        until("both devices", || got(&desk, id).is_some() && got(&phone, id).is_some()).await;
        assert_eq!(me.engine.store().message_hubs(id).unwrap().len(), 2);
        until("delivered", || state(id) == "delivered").await;
        reader.engine.mark_read(&me.slug).await.unwrap();
        until("read", || state(id) == "read").await;
    }
    // the reader keeps it private: delivered, and no more
    for p in [&desk, &phone] {
        p.engine.set_read_receipts(false);
    }
    me.engine.send(text(&them, "private", "through both")).await.unwrap();
    until("delivered", || state("private") == "delivered").await;
    until("both devices", || got(&desk, "private").is_some() && got(&phone, "private").is_some()).await;
    desk.engine.mark_read(&me.slug).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(state("private"), "delivered");
    for p in [&desk, &phone] {
        p.engine.set_read_receipts(true);
    }

    // one hub is down while it is sent and read
    a.stop();
    until("one hub away", || connected(&me) == 1).await;
    me.engine.send(text(&them, "half", "one hub is down")).await.unwrap();
    until("the phone", || got(&phone, "half").is_some()).await;
    until("delivered", || state("half") == "delivered").await;
    phone.engine.mark_read(&me.slug).await.unwrap();
    until("read", || state("half") == "read").await;
    a.restart().await;
    until("the desk", || got(&desk, "half").is_some()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(state("half"), "read", "never back");

    // left on "Sent" by an older version: right again after the update
    until("everyone again", || connected(&me) == 2).await;
    let all = ["on-a", "on-b", "private", "half"];
    let before = all.map(state);
    me.engine.shutdown();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let file = me._dir.path().join("reader.db");
    let db = rusqlite::Connection::open(&file).unwrap();
    assert_eq!(db.execute("UPDATE messages SET state='sent',fetched_at=NULL,delivered_at=NULL,read_at=NULL WHERE outgoing=1", []).unwrap(), 4);
    db.execute("DELETE FROM meta WHERE key LIKE 'marks.caught_up.%'", []).unwrap();
    drop(db);
    let me = open(me._dir, id, "writer-pc");
    let engine = &me.engine;
    let now = |id: &str| engine.store().message(id).unwrap().unwrap().state;
    until("caught up", || all.map(now) == before).await;
    engine.shutdown();
    for p in [&desk, &phone] {
        p.engine.shutdown();
    }
}

/// A phone that is closed, on a hub none of its owner's open devices use, has everything when it is opened again.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_closed_device_misses_nothing() {
    let pg = Pg::start("cls");
    let a = RealHub::start_with(&pg, "clsa", ON).await;
    let b = RealHub::start_with(&pg, "clsb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them.clone(), "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let slug = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    me.engine.create_thread(&slug, "plan").await.unwrap();
    until("the thread on both hubs", || me.engine.store().thread_hubs(&slug, "plan").unwrap().len() == 2).await;

    // closed for longer than any hub still shows it as open
    phone.engine.shutdown();
    let dir = phone._dir;
    tokio::time::sleep(Duration::from_secs(150)).await;
    let big = std::iter::repeat_n(b'x', 9 << 20).collect::<Vec<_>>();
    let file = me._dir.path().join("big.bin");
    std::fs::write(&file, &big).unwrap();
    let source = file.to_string_lossy().into_owned();
    me.engine.send(text(&slug, "main", "while the phone is closed")).await.unwrap();
    me.engine.send(text(&hubchat_core::chat::key(&slug, Some("plan")), "thread", "in a thread")).await.unwrap();
    me.engine
        .send(NewOutgoing { attachments: vec![NewAttachment { name: "big.bin".into(), bytes: big.len() as u64, source }], ..text(&slug, "file", "a large file") })
        .await
        .unwrap();
    let ids = ["main", "thread", "file"];
    until("the open device", || ids.iter().all(|i| got(&desk, i).is_some())).await;
    // the hub of the closed one has them too, without anything left to wait for
    until("both hubs", || ids.iter().all(|i| me.engine.store().message_hubs(i).unwrap().len() == 2)).await;
    assert!(ids.iter().all(|i| { let d = got(&me, i).unwrap().delivery.unwrap(); d.waiting.is_empty() && !d.short }));

    let phone = open(dir, them, "friend-phone");
    until("the phone", || ids.iter().all(|i| got(&phone, i).is_some())).await;
    for p in [&desk, &phone] {
        assert_eq!(p.engine.store().chat(&me.slug, None, None, 50).unwrap().iter().filter(|m| m.id == "main").count(), 1);
    }
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// The app restarts while a hub is off, with messages still queued: the device that is only on that hub
/// gets every one of them later, once.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_restart_while_a_hub_is_off_forgets_nobody() {
    let pg = Pg::start("rst");
    let a = RealHub::start_with(&pg, "rsta", ON).await;
    let mut b = RealHub::start_with(&pg, "rstb", ON).await;
    let id = Identity::generate("writer").unwrap();
    let me = device(id.clone(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them, "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let slug = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    b.stop();
    until("one hub away", || connected(&me) == 1).await;
    let ids: Vec<String> = (0..30).map(|n| format!("rst-{n:02}")).collect();
    for id in &ids[..20] {
        me.engine.send(text(&slug, id, "before the restart")).await.unwrap();
    }
    me.engine.shutdown();
    let dir = me._dir;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let me = open(dir, id, "writer-pc");
    println!("queued at the restart: {}", ids[..20].iter().filter(|id| ["queued", "sending"].contains(&got(&me, id).unwrap().state.as_str())).count());
    for id in &ids[20..] {
        me.engine.send(text(&slug, id, "after the restart")).await.unwrap();
    }
    let t0 = Instant::now();
    until("the desk", || ids.iter().all(|id| got(&desk, id).is_some())).await;
    println!("the desk has all after {} ms", t0.elapsed().as_millis());
    b.restart().await;
    let t0 = Instant::now();
    while !ids.iter().all(|id| got(&phone, id).is_some()) {
        let missing: Vec<&String> = ids.iter().filter(|id| got(&phone, id).is_none()).collect();
        assert!(t0.elapsed() < Duration::from_secs(90), "never on the phone: {missing:?}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    for id in &ids {
        assert_eq!((desk.host.alerts(id), phone.host.alerts(id)), (1, 1), "{id}");
    }
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// A phone that was closed catches up at once: what was unsent meanwhile is gone, and every new message is
/// there, in order.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_closed_device_catches_up_at_once_and_drops_what_was_unsent() {
    let pg = Pg::start("off");
    let a = RealHub::start_with(&pg, "offa", ON).await;
    let b = RealHub::start_with(&pg, "offb", ON).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them.clone(), "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&b.addr).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&b.addr).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let slug = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let hubs = |id: &str| me.engine.store().message_hubs(id).unwrap().len();
    for id in ["kept", "unsent"] {
        me.engine.send(text(&slug, id, "before the phone was closed")).await.unwrap();
        until("both devices", || got(&desk, id).is_some() && got(&phone, id).is_some() && hubs(id) == 2).await;
    }
    phone.engine.shutdown();
    let dir = phone._dir;
    tokio::time::sleep(Duration::from_secs(3)).await;
    me.engine.cancel_message("unsent").await.unwrap();
    // named against the alphabet, so an order by id shows
    let many: Vec<String> = (0..30).map(|n| format!("late-{:02}", 99 - n)).collect();
    for id in &many {
        me.engine.send(text(&slug, id, "while the phone was closed")).await.unwrap();
    }
    let t0 = Instant::now();
    while !many.iter().all(|id| hubs(id) == 2) {
        assert!(t0.elapsed() < Duration::from_secs(60), "not on both hubs: {:?}", many.iter().map(|id| { let m = got(&me, id).unwrap(); (id.clone(), hubs(id), m.state, m.delivery.map(|d| (d.routes.len(), d.waiting.len(), d.complete, d.short))) }).collect::<Vec<_>>());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("on both hubs after {} ms", t0.elapsed().as_millis());
    until("gone from the desk", || got(&desk, "unsent").is_none()).await;

    let phone = open(dir, them, "friend-phone");
    let t0 = Instant::now();
    until("the phone", || many.iter().all(|id| got(&phone, id).is_some())).await;
    println!("caught up after {} ms", t0.elapsed().as_millis());
    assert!(t0.elapsed() < Duration::from_secs(8), "{:?}", t0.elapsed());
    until("unsent there too", || got(&phone, "unsent").is_none()).await;
    assert!(got(&phone, "kept").is_some());
    until("the alerts", || many.iter().all(|id| phone.host.alerts(id) == 1)).await;
    let order: Vec<String> = phone.host.0.lock().unwrap().iter().filter_map(|e| match e { Event::Incoming { id, .. } => Some(id.clone()), _ => None }).collect();
    assert_eq!(order, many, "in the order they were sent");
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// One hub's confirmation is enough: a message is unsent while the other hub, which has it, is away.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn a_message_unsent_while_one_hub_is_away_is_gone_everywhere() {
    let pg = Pg::start("uns");
    let a = RealHub::start_with(&pg, "unsa", ON).await;
    let mut b = RealHub::start_with(&pg, "unsb", ON).await;
    let (writer, friend) = (Identity::generate("writer").unwrap(), Identity::generate("friend").unwrap());
    let (me, mine) = (device(writer.clone(), "writer-pc"), device(writer, "writer-phone"));
    let (desk, phone, both) = (device(friend.clone(), "friend-desk"), device(friend.clone(), "friend-phone"), device(friend, "friend-both"));
    for p in [&me, &mine, &desk, &both] {
        p.engine.add_hub(&a.addr).unwrap();
    }
    for p in [&me, &mine, &phone, &both] {
        p.engine.add_hub(&b.addr).unwrap();
    }
    let on_both = [&me, &mine, &both];
    until("everyone", || on_both.iter().all(|p| connected(p) == 2) && connected(&desk) == 1 && connected(&phone) == 1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    for id in ["unsent", "stays"] {
        me.engine.send(text(&desk.slug, id, id)).await.unwrap();
        until("all devices", || [&desk, &phone, &mine, &both].iter().all(|p| got(p, id).is_some())).await;
        until("both hubs noted", || on_both.iter().all(|p| p.engine.store().message_hubs(id).unwrap().len() == 2)).await;
    }
    b.stop();
    until("one hub away", || on_both.iter().all(|p| connected(p) == 1)).await;
    assert_eq!(me.engine.cancel_message("unsent").await.unwrap().body, "unsent");
    until("gone on every device that reaches the first hub", || [&me, &mine, &desk, &both].iter().all(|p| got(p, "unsent").is_none())).await;
    assert!(got(&phone, "unsent").is_some(), "this one reaches only the hub that is away");
    b.restart().await;
    until("the phone too, once its hub is back", || got(&phone, "unsent").is_none()).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    for p in [&me, &mine, &desk, &phone, &both] {
        assert!(got(p, "unsent").is_none(), "it comes back nowhere");
        assert!(got(p, "stays").is_some());
    }

    // read on the hub we can't reach just now: it stays for the reader and comes back here as read
    both.engine.shutdown();
    mine.engine.shutdown();
    me.engine.send(text(&desk.slug, "was-read", "was-read")).await.unwrap();
    until("both devices", || got(&desk, "was-read").is_some() && got(&phone, "was-read").is_some()).await;
    until("both hubs noted", || me.engine.store().message_hubs("was-read").unwrap().len() == 2).await;
    me.engine.set_hub_enabled(&b.addr, false).unwrap();
    until("off that hub", || connected(&me) == 1).await;
    phone.engine.mark_read(&me.slug).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    me.engine.cancel_message("was-read").await.unwrap();
    until("gone where nobody read it", || got(&desk, "was-read").is_none() && got(&me, "was-read").is_none()).await;
    me.engine.set_hub_enabled(&b.addr, true).unwrap();
    until("back as read", || got(&me, "was-read").is_some_and(|m| m.state == "read")).await;
    assert!(got(&phone, "was-read").is_some(), "its reader keeps it");
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}

/// The user's case (2026-12-24 maf2c32124b93): both hubs reach the friend, but our second device is only on one.
/// Alphabetically the other one comes first, so it was the usual hub.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature"]
async fn our_message_goes_through_the_hub_our_other_device_is_on() {
    let pg = Pg::start("own");
    let mut hubs = [RealHub::start_with(&pg, "owna", ON).await, RealHub::start_with(&pg, "ownb", ON).await];
    hubs.sort_by_key(|h| h.addr.clone());
    let [public, home] = &hubs;
    let mine = Identity::generate("writer").unwrap();
    let friend = device(Identity::generate("friend").unwrap(), "friend-pc");
    let steam = device(mine.clone(), "steam");
    steam.engine.add_hub(&home.addr).unwrap();
    friend.engine.add_hub(&public.addr).unwrap();
    friend.engine.add_hub(&home.addr).unwrap();
    until("the others", || connected(&steam) == 1 && connected(&friend) == 2).await;
    // a hub lists a device from its first receive, and the desktop reads that list only as it connects
    let first = format!("sync.cursor.http://{}", home.addr);
    until("the other device's first receive", || steam.engine.store().meta(&first).unwrap().is_some()).await;
    let desk = device(mine, "desk");
    desk.engine.add_hub(&public.addr).unwrap();
    desk.engine.add_hub(&home.addr).unwrap();
    until("the desktop", || connected(&desk) == 2).await;
    // each hub names the friend's device and lists ours
    tokio::time::sleep(Duration::from_secs(4)).await;

    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    let info = |id: &str| got(&desk, id).unwrap().delivery.unwrap();
    desk.engine.send(text(&friend.slug, "m1", "seen on every device of ours")).await.unwrap();
    until("the friend, and our other device", || got(&friend, "m1").is_some() && got(&steam, "m1").is_some()).await;
    assert_eq!(desk.engine.store().message_hubs("m1").unwrap(), [format!("http://{}", home.addr)], "the public hub isn't needed");
    assert!(!info("m1").own_short && !info("m1").short);

    // a priority hub has the say, and the message tells what that costs
    desk.engine.store().set_send_hub(&friend.slug, Some(&format!("http://{}", public.addr))).unwrap();
    desk.engine.send(text(&friend.slug, "m2", "through the priority hub")).await.unwrap();
    until("the friend", || got(&friend, "m2").is_some()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(got(&steam, "m2").is_none());
    assert!(info("m2").own_short && !info("m2").short);
    for p in [&desk, &steam, &friend] {
        p.engine.shutdown();
    }
}
/// A way to `hub` that can be cut like a tunnel: while the switch is on, every connection through it
/// ends and no new one is made. The hub itself runs on and hears nothing.
async fn tunnel(hub: &RealHub) -> (String, tokio::sync::watch::Sender<bool>) {
    let (listener, to) = (tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(), hub.addr.clone());
    let (cut, is_cut) = tokio::sync::watch::channel(false);
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((mut inbound, _)) = listener.accept().await {
            let (to, mut is_cut) = (to.clone(), is_cut.clone());
            if *is_cut.borrow() {
                continue;
            }
            tokio::spawn(async move {
                let Ok(mut out) = tokio::net::TcpStream::connect(&to).await else { return };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut inbound, &mut out) => {}
                    _ = is_cut.wait_for(|cut| *cut) => {}
                }
            });
        }
    });
    (addr, cut)
}

/// How long a hub has to have listened before its first answer is believed at once
/// (`listening_ms`, docs/multi-hub-v1.md section 3 rule 0), and a little more.
const LISTENED: Duration = Duration::from_secs(310);

/// The app is opened again long after its hubs started: its first message goes only through the hub
/// the contact's device is on, not also through one the device left while the app was closed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature that says listening_ms; takes 6 minutes"]
async fn the_first_message_after_a_start_takes_only_the_hub_it_needs() {
    let before = Instant::now();
    let pg = Pg::start("lsn");
    let a = RealHub::start_with(&pg, "lsna", ON).await;
    let b = RealHub::start_with(&pg, "lsnb", ON).await;
    // both hubs listen from here on, however long a busy PC took to start them
    let started = Instant::now();
    println!("hubs up after {} ms", before.elapsed().as_millis());
    let id = Identity::generate("writer").unwrap();
    let me = device(id.clone(), "writer-pc");
    let desk = device(Identity::generate("friend").unwrap(), "friend-desk");
    for p in [&me, &desk] {
        p.engine.add_hub(&a.addr).unwrap();
        p.engine.add_hub(&b.addr).unwrap();
    }
    until("everyone", || connected(&me) == 2 && connected(&desk) == 2).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let slug = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    me.engine.send(text(&slug, "both", "while the desk is on both")).await.unwrap();
    until("the desk", || got(&desk, "both").is_some()).await;
    // the friend stops using b; the writer's app is closed and knows nothing of it
    me.engine.shutdown();
    let dir = me._dir;
    desk.engine.remove_hub(&format!("http://{}", b.addr), false).await.unwrap();
    tokio::time::sleep(LISTENED.saturating_sub(started.elapsed())).await;

    let me = open(dir, id, "writer-pc");
    until("both hubs again", || connected(&me) == 2).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    me.engine.send(text(&slug, "first", "the first one after the start")).await.unwrap();
    until("the desk", || got(&desk, "first").is_some()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let hubs = me.engine.store().message_hubs("first").unwrap();
    assert_eq!(hubs.len(), 1, "it went through {hubs:?}");
    let d = got(&me, "first").unwrap().delivery.unwrap();
    assert!(d.waiting.is_empty() && !d.short, "nothing is owed");
    assert_eq!(desk.host.alerts("first"), 1);
    for p in [&me, &desk] {
        p.engine.shutdown();
    }
}

/// A hub ran on while its tunnel was down for longer than it shows any device as open. It has
/// listened for a long time and its first answer is believed at once: the phone that is only on
/// that hub, and closed when the tunnel is back, still gets the message.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mail hub built with the multihub feature that says listening_ms; takes 6 minutes"]
async fn a_hub_whose_tunnel_was_down_still_gets_the_copy_for_its_closed_device() {
    let pg = Pg::start("tun");
    let a = RealHub::start_with(&pg, "tuna", ON).await;
    let b = RealHub::start_with(&pg, "tunb", ON).await;
    let started = Instant::now();
    let (to_b, cut) = tunnel(&b).await;
    let me = device(Identity::generate("writer").unwrap(), "writer-pc");
    let them = Identity::generate("friend").unwrap();
    let (desk, phone) = (device(them.clone(), "friend-desk"), device(them.clone(), "friend-phone"));
    me.engine.add_hub(&a.addr).unwrap();
    me.engine.add_hub(&to_b).unwrap();
    desk.engine.add_hub(&a.addr).unwrap();
    phone.engine.add_hub(&to_b).unwrap();
    until("everyone", || connected(&me) == 2 && connected(&desk) == 1 && connected(&phone) == 1).await;
    // as in the tests above: until each hub has listed its device to the writer
    tokio::time::sleep(Duration::from_secs(5)).await;
    let slug = desk.slug.clone();
    let got = |p: &Person, id: &str| p.engine.store().message(id).unwrap();
    me.engine.send(text(&slug, "open", "while everyone is open")).await.unwrap();
    until("both devices", || got(&desk, "open").is_some() && got(&phone, "open").is_some()).await;

    // the tunnel goes down for 100 seconds, and the hub has listened long enough when it is back
    tokio::time::sleep((LISTENED - Duration::from_secs(100)).saturating_sub(started.elapsed())).await;
    cut.send(true).unwrap();
    until("the hub out of reach", || connected(&me) == 1 && connected(&phone) == 0).await;
    phone.engine.shutdown();
    let dir = phone._dir;
    tokio::time::sleep(Duration::from_secs(100)).await;
    cut.send(false).unwrap();
    until("the hub in reach again", || connected(&me) == 2).await;
    // sent at once, and again a little later
    me.engine.send(text(&slug, "back-0", "the tunnel is back")).await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    me.engine.send(text(&slug, "back-1", "a little later")).await.unwrap();
    let ids = ["back-0", "back-1"];
    until("the desk", || ids.iter().all(|i| got(&desk, i).is_some())).await;
    until("both hubs", || ids.iter().all(|i| me.engine.store().message_hubs(i).unwrap().len() == 2)).await;

    let phone = open(dir, them, "friend-phone");
    until("the phone", || ids.iter().all(|i| got(&phone, i).is_some())).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    for i in ids {
        assert_eq!((desk.host.alerts(i), phone.host.alerts(i)), (1, 1), "{i}");
    }
    for p in [&me, &desk, &phone] {
        p.engine.shutdown();
    }
}
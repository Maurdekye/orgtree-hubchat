//! One message through two REAL Mail hubs (`HUB_MULTIHUB=1`), read by the
//! engine the apps run (`Engine::new`): it announces itself, shows the message
//! once, alerts once, and tells both hubs. The sender is scripted over the
//! hubs' own API. Needs a hub built with the `multihub` feature:
//! `HUBCHAT_TEST_MAILHUB` and `HUBCHAT_TEST_PG` as in feeds_real_hub.rs.
//! Ignored by default, since a shipped hub lacks that feature: run with
//! `--ignored`.

#[path = "common/real_hub.rs"]
mod real_hub;
use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::Profile;
use hubchat_core::store::Store;
use hubchat_core::Identity;
use orgtree_mailhub_routing::wire::{sha256, Content};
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
    let dir = tempfile::tempdir().unwrap();
    let id = Identity::generate("reader").unwrap();
    let host = Arc::new(Seen(Mutex::default(), dir.path().to_owned()));
    let store = Arc::new(Store::open(&dir.path().join("reader.db")).unwrap());
    store.set_meta("identity.address", &id.address()).unwrap();
    let profile = Profile { kind: "person".into(), org_name: "Reader".into(), username: "reader".into(), blurb: String::new() };
    let slug = id.address();
    let engine = Engine::new(store, id, profile, host.clone());
    engine.set_device("reader-pc", "PC");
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
        let sent_at = "2026-12-20T10:26:00.000Z";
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
            files: &[],
        }
        .digest()
        .unwrap();
        let mut copy = json!({"v":1,"conversation":"main","from_owner":owners.0,"to_owner":owners.1,"generation":"1",
            "intended_legs":on.len(),"content_digest":digest});
        if on.len() > 1 {
            copy["push_selectors"] = json!({"to":[],"from":[]});
        }
        for hub in on {
            self.post(hub, "/api/send", json!({"id":id,"to":to,"sent_at":sent_at,"body":body,"copy":copy})).await;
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
    assert_eq!(p.host.alerts("both-1"), 1);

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
        assert_eq!(p.host.alerts(id), 1, "{id} alerted once");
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
    s.post(&hub, "/api/send", json!({"id":"plain","to":p.slug,"body":"ordinary"})).await;
    let store = p.engine.store();
    until("the message", || store.message("plain").unwrap().is_some()).await;
    assert_eq!(p.host.alerts("plain"), 1);
    assert!(store.route_evidence("plain").unwrap().is_empty());
    assert!(!hubchat_core::HubClient::new(hubchat_core::HubAddress::parse(&hub.addr).unwrap()).healthz().await.unwrap().supports("device_routes_v1"));
    p.engine.shutdown();
}

//! Read on one device is read on all (Mail hub G1; docs/mark-read.md): when
//! one of an address's devices reads a chat, or marks it read, its other
//! devices stop counting it as unread. Main conversations and threads alike,
//! and also for a device that started from now (lazy history), whose unread
//! count of older mail comes from the hub's chat list (`old_unread`), not
//! from stored messages. Docket hubchat-dismissing-unread-read-state-no-longer-s
//! (USER 2026-12-05 "dismissing read indicators doesnt seem to propogate to my
//! other devices anymore").
//!
//! With Read receipts off (USER 2026-12-05, ruling b: "your own devices always
//! sync read state; Read receipts off only hides reads from the other person"),
//! the same holds through the hub's private read mark (Mail hub 2.8.0, feature
//! `private_read`), and the sender is told nothing.
//!
//! Set HUBCHAT_V2_HUB to a scratch mail hub with the `threads` feature (2.7.0
//! or later; skipped when unset). The Read-receipts-off cases need
//! `private_read` (2.8.0) there and fail on an older hub (a positive control).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::{Outgoing, Profile};
use hubchat_core::store::Store;
use hubchat_core::{chat, HubAddress, HubClient, Identity};
use serde_json::{json, Value};

struct Quiet;

impl Host for Quiet {
    fn event(&self, _ev: Event) {}
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
}

fn profile(name: &str) -> Profile {
    Profile { kind: "person".into(), org_name: name.into(), username: name.into(), blurb: String::new() }
}

fn device(me: &Identity, id: &str) -> Arc<Engine> {
    let e = Engine::new(Arc::new(Store::open_in_memory().unwrap()), me.clone(), profile(me.id()), Arc::new(Quiet));
    e.set_device(id, id);
    e.start().unwrap();
    e
}

async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn uid(p: &str) -> String {
    format!("{p}{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

fn connected(e: &Engine, u: &str) -> bool {
    e.hub_statuses().iter().any(|s| s.url == u && s.state == HubState::Connected && s.answered_ms.is_some())
}

fn unread(e: &Engine, key: &str) -> u64 {
    e.store().chats().unwrap().into_iter().find(|c| c.peer == key).map_or(0, |c| c.unread)
}

async fn hub() -> Option<String> {
    hub_with(&["threads"]).await
}

async fn hub_with(features: &[&str]) -> Option<String> {
    let Ok(addr) = std::env::var("HUBCHAT_V2_HUB") else {
        eprintln!("SKIPPED: set HUBCHAT_V2_HUB to a scratch mail hub with the threads feature (2.7.0 or later)");
        return None;
    };
    let hub = HubAddress::parse(&addr).unwrap().to_string();
    let health: Value = reqwest::get(format!("{hub}/healthz")).await.unwrap().json().await.unwrap();
    for f in features {
        assert!(health["features"].as_array().is_some_and(|l| l.contains(&json!(f))), "the scratch hub must have {f}: {health}");
    }
    Some(hub)
}

async fn raw(hub: &str, me: &Identity, name: &str) -> HubClient {
    let c = HubClient::new(HubAddress::parse(hub).unwrap());
    c.register(me, &profile(name)).await.unwrap();
    c
}

/// `n` messages from `from` to `to`, in `thread` when named, one at a time.
async fn send(c: &HubClient, from: &Identity, to: &str, thread: Option<&str>, n: usize) -> Vec<String> {
    let mut ids = Vec::new();
    for i in 0..n {
        let mut out = Outgoing::new(to, &format!("message {i}"));
        out.id = uuid::Uuid::new_v4().simple().to_string();
        match thread {
            Some(t) => {
                out.thread_id = Some(t.into());
                c.send_in_thread(from, &out).await.unwrap();
            }
            None => {
                c.send(from, &out).await.unwrap();
            }
        }
        ids.push(out.id);
    }
    ids
}

/// alex writes to bob; bob has `pc` and `phone`, both connected before the mail came:
/// reading on either clears the other.
async fn both_live(thread: Option<&str>) {
    both_live_with(thread, true).await;
}

/// With `receipts` false, both of bob's devices have Read receipts off.
async fn both_live_with(thread: Option<&str>, receipts: bool) {
    let Some(hub) = (if receipts { hub().await } else { hub_with(&["threads", "private_read"]).await }) else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let ac = raw(&hub, &alex, "alex").await;
    raw(&hub, &bob, "bob").await;
    if let Some(t) = thread {
        ac.create_thread(&alex, &bob.address(), t, &uid("op"), None).await.map_err(|_| "create").unwrap();
    }
    let key = chat::key(&alex.address(), thread);
    let (pc, phone) = (device(&bob, &uid("pc-")), device(&bob, &uid("phone-")));
    for d in [&pc, &phone] {
        d.set_read_receipts(receipts);
        d.add_hub(&hub).unwrap();
    }
    until("both connected", 60, || connected(&pc, &hub) && connected(&phone, &hub)).await;
    // pc reads the first message; phone reads the next two
    let mut sent = send(&ac, &alex, &bob.address(), thread, 1).await;
    until("both count 1 unread", 30, || unread(&pc, &key) == 1 && unread(&phone, &key) == 1).await;
    pc.mark_read(&key).await.unwrap();
    assert_eq!(unread(&pc, &key), 0);
    until("the phone hears the pc read it", 20, || unread(&phone, &key) == 0).await;
    sent.extend(send(&ac, &alex, &bob.address(), thread, 2).await);
    until("both count 2 unread", 30, || unread(&pc, &key) == 2 && unread(&phone, &key) == 2).await;
    phone.mark_read(&key).await.unwrap();
    until("the pc hears the phone read them", 20, || unread(&pc, &key) == 0).await;
    if !receipts {
        sender_told_nothing(&hub, &alex, &bob.address(), &sent).await;
    }
    pc.shutdown();
    phone.shutdown();
}

/// What the sender's own history says of `ids`: none read, and no private mark.
async fn sender_told_nothing(hub: &str, sender: &Identity, with: &str, ids: &[String]) {
    // a moment for anything that would reach the sender
    tokio::time::sleep(Duration::from_millis(500)).await;
    let url = format!("{hub}/api/history?with={with}&threads=1&limit=200");
    let r = reqwest::Client::new().get(&url).header("X-Org-Auth", format!("{}:{}", sender.address(), sender.secret())).send().await.unwrap();
    assert!(r.status().is_success(), "{}", r.status());
    let page: Value = r.json().await.unwrap();
    let msgs = page["messages"].as_array().unwrap();
    for id in ids {
        let m = msgs.iter().find(|m| m["id"] == json!(id)).unwrap_or_else(|| panic!("{id} not in the sender's history: {page}"));
        assert_eq!(m["read_at"], Value::Null, "the sender was told of a read: {m}");
        assert!(m.get("seen_at").is_none(), "the sender sees the private mark: {m}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reading_a_main_chat_on_one_device_clears_it_on_the_other() {
    both_live(None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reading_a_thread_on_one_device_clears_it_on_the_other() {
    both_live(Some("notes")).await;
}

/// bob's pc was there when 5 messages came; his phone is new and started
/// from now, so it counts them from the hub's chat list without holding them.
async fn one_from_now(thread: Option<&str>, phone_reads: bool) {
    one_from_now_with(thread, phone_reads, true).await;
}

async fn one_from_now_with(thread: Option<&str>, phone_reads: bool, receipts: bool) {
    let Some(hub) = (if receipts { hub().await } else { hub_with(&["threads", "private_read"]).await }) else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let ac = raw(&hub, &alex, "alex").await;
    raw(&hub, &bob, "bob").await;
    if let Some(t) = thread {
        ac.create_thread(&alex, &bob.address(), t, &uid("op"), None).await.map_err(|_| "create").unwrap();
    }
    let key = chat::key(&alex.address(), thread);
    let pc = device(&bob, &uid("pc-"));
    pc.set_read_receipts(receipts);
    pc.add_hub(&hub).unwrap();
    until("the pc connected", 60, || connected(&pc, &hub)).await;
    let sent = send(&ac, &alex, &bob.address(), thread, 5).await;
    until("the pc counts 5 unread", 30, || unread(&pc, &key) == 5).await;
    let phone = device(&bob, &uid("phone-"));
    phone.set_read_receipts(receipts);
    phone.add_hub(&hub).unwrap();
    until("the phone connected", 60, || connected(&phone, &hub)).await;
    until("the phone's chat list counts 5 unread", 30, || unread(&phone, &key) == 5).await;
    if phone_reads {
        phone.mark_read(&key).await.unwrap();
        assert_eq!(unread(&phone, &key), 0);
        until("the pc hears the phone read all 5", 20, || unread(&pc, &key) == 0).await;
    } else {
        pc.mark_read(&key).await.unwrap();
        until("the phone hears the pc read all 5", 20, || unread(&phone, &key) == 0).await;
    }
    if !receipts {
        sender_told_nothing(&hub, &alex, &bob.address(), &sent).await;
    }
    pc.shutdown();
    phone.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_started_from_now_hears_a_main_chat_read_elsewhere() {
    one_from_now(None, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_main_chat_read_on_a_device_that_started_from_now_is_read_elsewhere() {
    one_from_now(None, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_started_from_now_hears_a_thread_read_elsewhere() {
    one_from_now(Some("notes"), false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_read_on_a_device_that_started_from_now_is_read_elsewhere() {
    one_from_now(Some("notes"), true).await;
}

// Read receipts off: your own devices still agree, and the sender is told nothing.

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receipts_off_a_main_chat_read_on_one_device_clears_the_other_and_not_the_sender() {
    both_live_with(None, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receipts_off_a_thread_read_on_one_device_clears_the_other_and_not_the_sender() {
    both_live_with(Some("notes"), false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receipts_off_a_device_that_started_from_now_hears_a_read_elsewhere() {
    one_from_now_with(None, false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receipts_off_a_read_on_a_device_that_started_from_now_is_read_elsewhere() {
    one_from_now_with(Some("notes"), true, false).await;
}

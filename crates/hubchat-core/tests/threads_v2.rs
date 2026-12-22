//! Threads (Mail hub 2.7.0, feature `threads`; docs/threads.md; Orgtree
//! docket implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o): several
//! conversations at once with one contact. A thread is its own chat
//! (`<contact>/<thread>`) with its own messages, unread count, typing and
//! notifications; either side makes, closes and reopens it; a new message
//! reopens a closed one; every thread of a contact is known here, closed
//! ones too, so the window can search them; and a device that stored thread
//! mail flat (an older build) sorts it into its threads once, notifying
//! nothing again.
//!
//! Set HUBCHAT_V2_HUB to a scratch mail hub WITH the `threads` feature
//! (2.7.0 or later; skipped when unset). With HUBCHAT_V2_HUB2, another such
//! hub with its own database, the last test covers one thread on two hubs.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::{Outgoing, Profile};
use hubchat_core::store::{NewOutgoing, Store};
use hubchat_core::{chat, HubAddress, HubClient, Identity};
use serde_json::{json, Value};

/// The events as the window gets them.
#[derive(Default)]
struct Window {
    events: Mutex<Vec<Value>>,
}

impl Host for Window {
    fn event(&self, ev: Event) {
        self.events.lock().unwrap().push(serde_json::to_value(&ev).unwrap());
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
}

impl Window {
    fn of(&self, kind: &str) -> Vec<Value> {
        self.events.lock().unwrap().iter().filter(|e| e["type"] == kind).cloned().collect()
    }
    fn peers(&self, kind: &str) -> Vec<String> {
        self.of(kind).iter().map(|e| e["peer"].as_str().unwrap_or_default().to_owned()).collect()
    }
}

fn profile(name: &str) -> Profile {
    Profile { kind: "person".into(), org_name: name.into(), username: name.into(), blurb: String::new() }
}

fn engine_on(store: Arc<Store>, me: &Identity, device: &str, host: Arc<dyn Host>) -> Arc<Engine> {
    let e = Engine::new(store, me.clone(), profile(me.id()), host);
    e.set_device(device, device);
    e.start().unwrap();
    e
}

fn engine_with(me: &Identity, device: &str, host: Arc<dyn Host>) -> Arc<Engine> {
    engine_on(Arc::new(Store::open_in_memory().unwrap()), me, device, host)
}

async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn connected(e: &Engine, u: &str) -> bool {
    e.hub_statuses().iter().any(|s| s.url == u && s.state == HubState::Connected && s.answered_ms.is_some())
}

fn uid(p: &str) -> String {
    format!("{p}{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

/// The hub's address, when it has threads (the test is skipped without it,
/// and fails on a hub that lacks the feature: a positive control).
async fn hub_with_threads(var: &str) -> Option<String> {
    let Ok(addr) = std::env::var(var) else {
        eprintln!("SKIPPED: set {var} to a scratch mail hub with the threads feature (2.7.0 or later)");
        return None;
    };
    let hub = HubAddress::parse(&addr).unwrap().to_string();
    let health: Value = reqwest::get(format!("{hub}/healthz")).await.unwrap().json().await.unwrap();
    assert!(health["features"].as_array().is_some_and(|f| f.contains(&json!("threads"))), "the scratch hub must have threads: {health}");
    Some(hub)
}

fn text(peer: &str, body: &str) -> NewOutgoing {
    NewOutgoing { id: uuid::Uuid::new_v4().simple().to_string(), peer: peer.into(), body: body.into(), kind: None, reply_to: None, attachments: vec![] }
}

fn bodies(e: &Engine, key: &str) -> Vec<String> {
    e.chat(key, None, None, 100).unwrap().into_iter().map(|m| m.body).collect()
}

fn unread(e: &Engine, key: &str) -> u64 {
    e.store().chats().unwrap().into_iter().find(|c| c.peer == key).map_or(0, |c| c.unread)
}

fn thread_open(e: &Engine, contact: &str, name: &str) -> Option<bool> {
    e.threads().unwrap().into_iter().find(|t| t.contact == contact && t.thread == name).map(|t| t.open)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_is_its_own_chat_and_both_sides_hear_of_it() {
    let Some(hub) = hub_with_threads("HUBCHAT_V2_HUB").await else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let (aw, bw) = (Arc::new(Window::default()), Arc::new(Window::default()));
    let a = engine_with(&alex, "alex-pc", aw.clone());
    let b = engine_with(&bob, "bob-pc", bw.clone());
    a.add_hub(&hub).unwrap();
    b.add_hub(&hub).unwrap();
    until("both connected", 30, || connected(&a, &hub) && connected(&b, &hub)).await;
    let (alex_at, bob_at) = (alex.address(), bob.address());
    // each lists the other once the hub's directory came
    until("the directory", 30, || a.send_route(&bob_at).is_ok_and(|r| !r.hubs.is_empty()) && b.send_route(&alex_at).is_ok_and(|r| !r.hubs.is_empty())).await;

    // a name the hub would refuse never leaves this device
    assert!(a.create_thread(&bob_at, "Release Notes").await.is_err());
    assert!(a.threads().unwrap().is_empty());

    // alex makes the thread: here at once, and bob hears of it without doing anything
    let made = a.create_thread(&bob_at, "release-notes").await.unwrap();
    assert!(!made.existed);
    assert_eq!((made.thread.key.as_str(), made.thread.open, made.thread.hubs.len()), (chat::key(&bob_at, Some("release-notes")).as_str(), true, 1));
    until("bob hears of the thread", 30, || thread_open(&b, &alex_at, "release-notes") == Some(true)).await;
    assert!(!bw.of("threads").is_empty(), "bob's window is told the threads changed");
    // making it again makes nothing: the window offers to open it
    let again = a.create_thread(&bob_at, "release-notes").await.unwrap();
    assert!(again.existed);
    assert_eq!(a.threads().unwrap().len(), 1);
    // and so when the other side asks for the same name
    assert!(b.create_thread(&alex_at, "release-notes").await.unwrap().existed);

    // one message in the thread, one in the main conversation
    let (a_key, b_key) = (chat::key(&bob_at, Some("release-notes")), chat::key(&alex_at, Some("release-notes")));
    a.send(text(&a_key, "in the thread")).await.unwrap();
    a.send(text(&bob_at, "in the main conversation")).await.unwrap();
    until("bob has both", 30, || bodies(&b, &b_key).len() == 1 && bodies(&b, &alex_at).len() == 1).await;
    assert_eq!(bodies(&b, &b_key), ["in the thread"]);
    assert_eq!(bodies(&b, &alex_at), ["in the main conversation"]);
    // each chat counts its own unread mail, and each message was notified in its own chat
    assert_eq!((unread(&b, &b_key), unread(&b, &alex_at)), (1, 1));
    let mut told = bw.peers("incoming");
    told.sort();
    let mut want = vec![alex_at.clone(), b_key.clone()];
    want.sort();
    assert_eq!(told, want, "one notification per chat, the thread's naming the thread");
    // reading the thread leaves the main conversation unread
    b.mark_read(&b_key).await.unwrap();
    assert_eq!((unread(&b, &b_key), unread(&b, &alex_at)), (0, 1));

    // bob answers in the thread: it comes to alex's thread, not to the main conversation
    b.send(text(&b_key, "an answer there")).await.unwrap();
    until("alex has the answer", 30, || bodies(&a, &a_key).len() == 2).await;
    assert_eq!(bodies(&a, &a_key), ["in the thread", "an answer there"]);
    assert_eq!(bodies(&a, &bob_at), ["in the main conversation"]);

    // a message for a thread no hub of ours has is refused here, never sent as a plain one
    assert!(a.send(text(&chat::key(&bob_at, Some("no-such-thread")), "lost?")).await.is_err());
    assert_eq!(bodies(&a, &bob_at).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_is_for_both_sides_and_a_new_message_reopens() {
    let Some(hub) = hub_with_threads("HUBCHAT_V2_HUB").await else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let a = engine_with(&alex, "alex-pc", Arc::new(Window::default()));
    let b = engine_with(&bob, "bob-pc", Arc::new(Window::default()));
    a.add_hub(&hub).unwrap();
    b.add_hub(&hub).unwrap();
    until("both connected", 30, || connected(&a, &hub) && connected(&b, &hub)).await;
    let (alex_at, bob_at) = (alex.address(), bob.address());
    until("the directory", 30, || a.send_route(&bob_at).is_ok_and(|r| !r.hubs.is_empty()) && b.send_route(&alex_at).is_ok_and(|r| !r.hubs.is_empty())).await;
    a.create_thread(&bob_at, "billing").await.unwrap();
    until("bob hears of the thread", 30, || thread_open(&b, &alex_at, "billing") == Some(true)).await;
    let (a_key, b_key) = (chat::key(&bob_at, Some("billing")), chat::key(&alex_at, Some("billing")));
    a.send(text(&a_key, "first")).await.unwrap();
    until("bob has it", 30, || bodies(&b, &b_key).len() == 1).await;

    // bob closes it: closed here at once, and for alex once the hub said so
    b.set_thread_open(&alex_at, "billing", false).unwrap();
    assert_eq!(thread_open(&b, &alex_at, "billing"), Some(false), "closed for the window before the hub took it");
    until("alex sees it closed", 30, || thread_open(&a, &bob_at, "billing") == Some(false)).await;
    // nothing was deleted or marked read
    assert_eq!(bodies(&a, &a_key), ["first"]);
    assert_eq!(unread(&b, &b_key), 1);

    // a new message in it reopens it for both
    a.send(text(&a_key, "one more thing")).await.unwrap();
    until("reopened for both", 30, || thread_open(&a, &bob_at, "billing") == Some(true) && thread_open(&b, &alex_at, "billing") == Some(true)).await;
    until("bob has the message", 30, || bodies(&b, &b_key).len() == 2).await;

    // and either side reopens a closed one by hand
    a.set_thread_open(&bob_at, "billing", false).unwrap();
    until("closed for both", 30, || thread_open(&b, &alex_at, "billing") == Some(false)).await;
    b.set_thread_open(&alex_at, "billing", true).unwrap();
    until("open for both", 30, || thread_open(&a, &bob_at, "billing") == Some(true)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn typing_in_a_thread_shows_in_that_thread_only() {
    let Some(hub) = hub_with_threads("HUBCHAT_V2_HUB").await else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let window = Arc::new(Window::default());
    let a = engine_with(&alex, "alex-pc", window.clone());
    let b = engine_with(&bob, "bob-pc", Arc::new(Window::default()));
    a.add_hub(&hub).unwrap();
    b.add_hub(&hub).unwrap();
    until("both connected", 30, || connected(&a, &hub) && connected(&b, &hub)).await;
    let (alex_at, bob_at) = (alex.address(), bob.address());
    until("the directory", 30, || a.send_route(&bob_at).is_ok_and(|r| !r.hubs.is_empty()) && b.send_route(&alex_at).is_ok_and(|r| !r.hubs.is_empty())).await;
    a.create_thread(&bob_at, "release-notes").await.unwrap();
    until("bob hears of the thread", 30, || thread_open(&b, &alex_at, "release-notes") == Some(true)).await;
    // alex's window is in use: the hub relays heartbeats to it at once
    a.set_active(true);
    tokio::time::sleep(Duration::from_secs(2)).await;

    // bob writes in the thread for two seconds
    let b_key = chat::key(&alex_at, Some("release-notes"));
    for _ in 0..4 {
        b.composing(&b_key, true);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    b.composing(&b_key, false);
    let a_key = chat::key(&bob_at, Some("release-notes"));
    until("alex sees bob typing in the thread", 10, || window.peers("typing").contains(&a_key)).await;
    assert!(!window.peers("typing").contains(&bob_at), "the main conversation shows no typing: {:?}", window.peers("typing"));
}

/// A raw client for `me` on `hub` (registered), as a device that is no Hubchat.
async fn raw(hub: &str, me: &Identity, name: &str) -> HubClient {
    let c = HubClient::new(HubAddress::parse(hub).unwrap());
    c.register(me, &profile(name)).await.unwrap();
    c
}

async fn send_plain(c: &HubClient, from: &Identity, to: &str, body: &str) -> String {
    let mut out = Outgoing::new(to, body);
    out.id = uuid::Uuid::new_v4().simple().to_string();
    c.send(from, &out).await.unwrap();
    out.id
}

async fn send_in(c: &HubClient, from: &Identity, to: &str, thread: &str, body: &str) -> String {
    let mut out = Outgoing::new(to, body);
    out.id = uuid::Uuid::new_v4().simple().to_string();
    out.thread_id = Some(thread.into());
    c.send_in_thread(from, &out).await.unwrap();
    out.id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_that_kept_thread_mail_flat_sorts_it_into_its_threads_once() {
    let Some(hub) = hub_with_threads("HUBCHAT_V2_HUB").await else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let (alex_at, bob_at) = (alex.address(), bob.address());
    let ac = raw(&hub, &alex, "alex").await;
    let bc = raw(&hub, &bob, "bob").await;
    // a thread with mail both ways, and mail in the main conversation
    bc.create_thread(&bob, &alex_at, "release-notes", &uid("op"), None).await.map_err(|_| "create").unwrap();
    send_plain(&bc, &bob, &alex_at, "main one").await;
    send_in(&bc, &bob, &alex_at, "release-notes", "thread one").await;
    send_in(&ac, &alex, &bob_at, "release-notes", "thread two").await;
    send_in(&bc, &bob, &alex_at, "release-notes", "thread three").await;

    // alex's device as a build before threads left it: everything it synced
    // is in bob's one chat, and its sync stands at the hub's newest change
    let store = Arc::new(Store::open_in_memory().unwrap());
    store.add_hub(&hub, "2026-12-03T10:00:00.000Z").unwrap();
    let device = uid("old-");
    let mut cursor: Option<String> = None;
    loop {
        let r = ac.sync(&alex, &device, "old build", cursor.as_deref(), false, 0, None).await.unwrap();
        for ch in &r.changes {
            if let hubchat_core::hub_v2::Change::Message(m) = ch {
                assert!(m.thread.is_none(), "a sync that did not ask names no thread");
                store.upsert_live_synced_at(&hub, &alex_at, m, 0).unwrap();
            }
        }
        cursor = Some(r.cursor);
        if !r.more {
            break;
        }
    }
    // (the meta keys the core keeps: its sync position, and what migration 26
    // sets for every hub saved before it)
    store.set_meta(&format!("sync.cursor.{hub}"), cursor.as_deref().unwrap()).unwrap();
    store.set_meta(&format!("threads.refile_due.{hub}"), "yes").unwrap();
    assert_eq!(store.chat(&bob_at, None, None, 100).unwrap().len(), 4, "flat: all four in bob's one chat");
    let unread_before = store.unread(&bob_at).unwrap();
    assert_eq!(unread_before, 3);

    // the new build starts on that store
    let window = Arc::new(Window::default());
    let a = engine_on(store, &alex, &device, window.clone());
    let key = chat::key(&bob_at, Some("release-notes"));
    until("the thread's mail moved into the thread", 90, || bodies(&a, &key).len() == 3).await;
    assert_eq!(bodies(&a, &key), ["thread one", "thread two", "thread three"]);
    assert_eq!(bodies(&a, &bob_at), ["main one"]);
    // unread stays with each message, and nothing was notified again
    assert_eq!((unread(&a, &bob_at), unread(&a, &key)), (1, 2));
    assert!(window.of("incoming").is_empty(), "sorting is no news: {:?}", window.of("incoming"));
    // once: the hub is owed nothing any more
    until("the sorting is done", 60, || a.store().meta(&format!("threads.refile_due.{hub}")).unwrap().is_none()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_device_knows_every_thread_closed_ones_too_and_pages_each_by_itself() {
    let Some(hub) = hub_with_threads("HUBCHAT_V2_HUB").await else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let (alex_at, bob_at) = (alex.address(), bob.address());
    let ac = raw(&hub, &alex, "alex").await;
    let bc = raw(&hub, &bob, "bob").await;
    bc.create_thread(&bob, &alex_at, "open-one", &uid("op"), None).await.map_err(|_| "create").unwrap();
    bc.create_thread(&bob, &alex_at, "closed-one", &uid("op"), None).await.map_err(|_| "create").unwrap();
    for i in 0..60 {
        send_in(&bc, &bob, &alex_at, "open-one", &format!("open {i:02}")).await;
    }
    send_in(&bc, &bob, &alex_at, "closed-one", "said before it closed").await;
    send_plain(&bc, &bob, &alex_at, "main").await;
    bc.set_thread_state(&bob, &alex_at, "closed-one", false, None, None, None).await.unwrap();
    let _ = ac;

    // a device new to the hub: it starts from now (lazy history), yet knows
    // both threads, the closed one too, with each one's count and newest message
    let a = engine_with(&alex, &uid("new-"), Arc::new(Window::default()));
    a.add_hub(&hub).unwrap();
    until("its first sync", 60, || connected(&a, &hub)).await;
    until("both threads are known", 30, || a.threads().unwrap().len() == 2).await;
    let known: Vec<(String, bool)> = a.threads().unwrap().into_iter().map(|t| (t.thread, t.open)).collect();
    assert_eq!(known, [("closed-one".to_owned(), false), ("open-one".to_owned(), true)]);
    let (open_key, closed_key) = (chat::key(&bob_at, Some("open-one")), chat::key(&bob_at, Some("closed-one")));
    until("the chat list came", 30, || unread(&a, &open_key) == 60).await;
    assert_eq!((unread(&a, &open_key), unread(&a, &closed_key), unread(&a, &bob_at)), (60, 1, 1));
    // only its newest message is here yet (the list shows it; the chat pages the rest in)
    let newest = a.store().chats().unwrap().into_iter().find(|c| c.peer == open_key).map(|c| c.last.body);
    assert_eq!(newest.as_deref(), Some("open 59"));
    assert_eq!(a.store().chat(&open_key, None, None, 100).unwrap().len(), 1);

    // scrolling back in the thread pages that thread, not the pair
    let page = a.load_older(&open_key).await.unwrap();
    assert!(page.added >= 49, "a page of the thread's own older messages: {page:?}");
    assert!(bodies(&a, &open_key).iter().all(|b| b.starts_with("open ")));
    // the main conversation pages by itself too (a new device shows a chat's
    // messages once it has paged them), and none of the thread's mail is in it
    a.load_older(&bob_at).await.unwrap();
    assert_eq!(bodies(&a, &bob_at), ["main"], "the main conversation got none of them");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_thread_on_two_hubs_is_one_row_and_a_close_goes_to_both() {
    let Some(one) = hub_with_threads("HUBCHAT_V2_HUB").await else { return };
    let Ok(_) = std::env::var("HUBCHAT_V2_HUB2") else {
        eprintln!("SKIPPED: needs HUBCHAT_V2_HUB2, a second hub with threads");
        return;
    };
    let Some(two) = hub_with_threads("HUBCHAT_V2_HUB2").await else { return };
    let alex = Identity::generate("alex").unwrap();
    let bob = Identity::generate("bob").unwrap();
    let (alex_at, bob_at) = (alex.address(), bob.address());
    let a = engine_with(&alex, "alex-pc", Arc::new(Window::default()));
    a.add_hub(&one).unwrap();
    a.add_hub(&two).unwrap();
    // bob is on both hubs, as a client that is no Hubchat
    let b1 = raw(&one, &bob, "bob").await;
    let b2 = raw(&two, &bob, "bob").await;
    until("both connected", 30, || connected(&a, &one) && connected(&a, &two)).await;
    until("the directory", 30, || a.send_route(&bob_at).is_ok_and(|r| r.hubs.len() == 2)).await;

    b1.create_thread(&bob, &alex_at, "release-notes", &uid("op"), None).await.map_err(|_| "create").unwrap();
    b2.create_thread(&bob, &alex_at, "release-notes", &uid("op"), None).await.map_err(|_| "create").unwrap();
    until("one row, two hubs", 30, || a.threads().unwrap().first().is_some_and(|t| t.hubs.len() == 2)).await;
    assert_eq!(a.threads().unwrap().len(), 1);
    assert_eq!(thread_open(&a, &bob_at, "release-notes"), Some(true));

    // closed on hub one at a strictly newer state_at: newest-state convergence
    // closes the merged row even while hub two still holds an older open copy
    // (user 2026-12-08 ruling #3)
    tokio::time::sleep(Duration::from_secs(1)).await;
    b1.set_thread_state(&bob, &alex_at, "release-notes", false, None, None, None).await.unwrap();
    until("hub one's newer close wins", 30, || thread_open(&a, &bob_at, "release-notes") == Some(false)).await;

    // a newer reopen on hub two overrides hub one's older close: hub two is
    // still open (so a bare state="open" is a no-op leaving its old state_at),
    // so transition hub two closed -> open to stamp an observably newer state_at
    b2.set_thread_state(&bob, &alex_at, "release-notes", false, None, None, None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    b2.set_thread_state(&bob, &alex_at, "release-notes", true, None, None, None).await.unwrap();
    until("hub two's newer reopen wins", 30, || thread_open(&a, &bob_at, "release-notes") == Some(true)).await;

    // reopen hub one too so both hubs hold the thread open before testing that
    // a local close goes out to both hubs
    b1.set_thread_state(&bob, &alex_at, "release-notes", true, None, None, None).await.unwrap();
    until("both hubs open in store", 30, || {
        let hubs = a.store().thread_hubs(&bob_at, "release-notes").unwrap();
        hubs.len() == 2 && hubs.iter().all(|h| h.open)
    })
    .await;

    // closing it here goes to every hub that holds it
    a.set_thread_open(&bob_at, "release-notes", false).unwrap();
    assert_eq!(thread_open(&a, &bob_at, "release-notes"), Some(false));
    let closed_on = |c: HubClient| {
        let bob = bob.clone();
        async move { c.threads(&bob, None, 50).await.unwrap().0.iter().all(|t| !t.thread.open()) }
    };
    let t0 = Instant::now();
    while !(closed_on(b1.clone()).await && closed_on(b2.clone()).await) {
        assert!(t0.elapsed() < Duration::from_secs(30), "both hubs take the close");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

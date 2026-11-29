//! A person's profile on all their devices, end to end against a running
//! scratch mail hub 2.6.1 (Orgtree docket
//! hubchat-contacts-display-names-keep-resetting-to; user 2026-11-29 16:05Z:
//! "ill see them set their name, and then itll return to just mimicking their
//! id"; 16:08Z: "the most recently set name for a given identity propogates
//! to all other devices hosting it over the mailhub"). Set HUBCHAT_V2_HUB to
//! the hub's address; skipped when unset.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::Profile;
use hubchat_core::store::Store;
use hubchat_core::{HubAddress, HubClient, Identity};

struct TestHost {
    events: Mutex<Vec<Event>>,
    downloads: PathBuf,
}

impl Host for TestHost {
    fn event(&self, ev: Event) {
        self.events.lock().unwrap().push(ev);
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.downloads.clone()
    }
}

/// A device of `me` that last knew `name` and `about` (an older install,
/// or one linked before the person renamed).
fn device(me: &Identity, device_id: &str, dir: &std::path::Path, name: &str, about: &str) -> (Arc<Engine>, Arc<TestHost>) {
    let host = Arc::new(TestHost { events: Mutex::new(Vec::new()), downloads: dir.join(device_id) });
    let store = Arc::new(Store::open_in_memory().unwrap());
    store.set_meta("profile.name", name).unwrap();
    store.set_meta("profile.about", about).unwrap();
    let profile = Profile { kind: "person".into(), org_name: name.into(), username: me.id().into(), blurb: about.into() };
    let e = Engine::new(store, me.clone(), profile, host.clone());
    e.set_device(device_id, device_id);
    (e, host)
}

async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

async fn connected(e: &Arc<Engine>) {
    until("connected and synced", 30, || {
        e.hub_statuses().iter().any(|s| s.state == HubState::Connected && s.answered_ms.is_some())
    })
    .await;
}

/// Our entry as the hub has it, read with the identity's own credentials.
async fn on_hub(hub: &str, me: &Identity) -> (String, String) {
    let client = HubClient::new(HubAddress::parse(hub).unwrap());
    let roster = client.roster(me).await.unwrap();
    let e = roster.into_iter().find(|e| e.slug == me.address()).expect("our entry on the hub");
    (e.org_name, e.blurb)
}

/// Wait until the hub has this name and about line.
async fn hub_has(hub: &str, me: &Identity, name: &str, about: &str) {
    let t0 = Instant::now();
    loop {
        let now = on_hub(hub, me).await;
        if now == (name.to_string(), about.to_string()) {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(15), "the hub has {now:?}, not ({name:?}, {about:?})");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_name_set_last_reaches_every_device_and_an_old_one_never_comes_back() {
    let Ok(hub) = std::env::var("HUBCHAT_V2_HUB") else {
        eprintln!("SKIPPED: set HUBCHAT_V2_HUB to a scratch mail hub 2.6.1");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let ann = Identity::generate("ann").unwrap();

    // the pc renames Ann
    let (pc, _) = device(&ann, "ann-pc", dir.path(), "Ann", "");
    pc.start().unwrap();
    pc.add_hub(&hub).unwrap();
    connected(&pc).await;
    pc.set_profile("Ann Smith", "climber").await.unwrap();
    hub_has(&hub, &ann, "Ann Smith", "climber").await;

    // the phone, which still knows "Ann", comes back: the new name stays and the phone takes it
    let (phone, _) = device(&ann, "ann-phone", dir.path(), "Ann", "");
    phone.start().unwrap();
    phone.add_hub(&hub).unwrap();
    connected(&phone).await;
    until("the phone takes the name set on the pc", 15, || phone.profile().org_name == "Ann Smith").await;
    assert_eq!(phone.profile().blurb, "climber");
    assert_eq!(phone.store().meta("profile.name").unwrap().as_deref(), Some("Ann Smith"), "kept as the phone's own");
    assert_eq!(on_hub(&hub, &ann).await.0, "Ann Smith", "the phone's old name came back");

    // a device with no name at all comes back: still Ann Smith, and it takes it too
    let (tablet, _) = device(&ann, "ann-tablet", dir.path(), "", "");
    tablet.start().unwrap();
    tablet.add_hub(&hub).unwrap();
    connected(&tablet).await;
    until("the tablet takes the name", 15, || tablet.profile().org_name == "Ann Smith").await;
    assert_eq!(on_hub(&hub, &ann).await.0, "Ann Smith", "an empty name blanked it");

    // the phone changes only the about line: the name survives, and the pc hears the about line
    phone.set_profile("Ann Smith", "hiker").await.unwrap();
    until("the pc takes the about line set on the phone", 15, || pc.profile().blurb == "hiker").await;
    assert_eq!(pc.profile().org_name, "Ann Smith");
    assert_eq!(on_hub(&hub, &ann).await, ("Ann Smith".to_string(), "hiker".to_string()));

    for e in [&pc, &phone, &tablet] {
        e.shutdown();
    }
}

/// The same device again after a restart, on its own store.
fn reopened(me: &Identity, device_id: &str, dir: &std::path::Path, store: Arc<Store>) -> Arc<Engine> {
    let host = Arc::new(TestHost { events: Mutex::new(Vec::new()), downloads: dir.join(device_id) });
    let name = store.meta("profile.name").unwrap().unwrap_or_default();
    let about = store.meta("profile.about").unwrap().unwrap_or_default();
    let profile = Profile { kind: "person".into(), org_name: name, username: me.id().into(), blurb: about };
    let e = Engine::new(store, me.clone(), profile, host);
    e.set_device(device_id, device_id);
    e
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleared_about_line_reaches_every_device_online_and_from_offline() {
    let Ok(hub) = std::env::var("HUBCHAT_V2_HUB") else {
        eprintln!("SKIPPED: set HUBCHAT_V2_HUB to a scratch mail hub 2.6.1");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let ann = Identity::generate("ann").unwrap();
    let (pc, _) = device(&ann, "ann-pc", dir.path(), "Ann", "");
    pc.start().unwrap();
    pc.add_hub(&hub).unwrap();
    connected(&pc).await;
    pc.set_profile("Ann", "climber").await.unwrap();
    let phone_store = Arc::new(Store::open_in_memory().unwrap());
    phone_store.set_meta("profile.name", "Ann").unwrap();
    let phone = reopened(&ann, "ann-phone", dir.path(), phone_store.clone());
    phone.start().unwrap();
    phone.add_hub(&hub).unwrap();
    connected(&phone).await;
    until("the phone takes the about line", 15, || phone.profile().blurb == "climber").await;

    // online: the phone clears the about line, the pc hears the clear
    phone.set_profile("Ann", "").await.unwrap();
    hub_has(&hub, &ann, "Ann", "").await;
    until("the pc takes the clear made on the phone", 15, || pc.profile().blurb.is_empty()).await;
    assert_eq!(pc.store().meta("profile.about").unwrap().as_deref(), Some(""), "kept as the pc's own");

    // offline: the pc sets one again; the phone, shut, clears it and comes back
    pc.set_profile("Ann", "hiker").await.unwrap();
    until("the phone takes the new about line", 15, || phone.profile().blurb == "hiker").await;
    phone.shutdown();
    let phone = reopened(&ann, "ann-phone", dir.path(), phone_store);
    phone.set_profile("Ann", "").await.unwrap();
    phone.start().unwrap();
    connected(&phone).await;
    hub_has(&hub, &ann, "Ann", "").await;
    until("the pc takes the clear made offline", 15, || pc.profile().blurb.is_empty()).await;
    assert_eq!(phone.profile().blurb, "", "the phone's clear stands");

    // a device that never synced renames offline (its about line unknown,
    // empty): the name reaches the hub, the about line set elsewhere stays
    pc.set_profile("Ann", "climber").await.unwrap();
    hub_has(&hub, &ann, "Ann", "climber").await;
    let tablet_store = Arc::new(Store::open_in_memory().unwrap());
    tablet_store.set_meta("profile.name", "Ann").unwrap();
    // the hub is saved (the edit is owed to it), the tablet not yet synced
    tablet_store.add_hub(HubAddress::parse(&hub).unwrap().as_str(), "2026-11-29T00:00:00Z").unwrap();
    let tablet = reopened(&ann, "ann-tablet", dir.path(), tablet_store);
    tablet.set_profile("Ann Smith", "").await.unwrap();
    tablet.start().unwrap();
    connected(&tablet).await;
    hub_has(&hub, &ann, "Ann Smith", "climber").await;
    until("the tablet takes the about line", 15, || tablet.profile().blurb == "climber").await;
    until("the pc takes the name", 15, || pc.profile().org_name == "Ann Smith").await;
    assert_eq!(pc.profile().blurb, "climber", "a name-only edit blanked the about line");

    for e in [&pc, &phone, &tablet] {
        e.shutdown();
    }
}

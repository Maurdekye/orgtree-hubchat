//! Scratch stores and cancelled/suspended clients; never a real hub.
use super::*;

const A: &str = "http://127.0.0.1:7997";
const B: &str = "http://127.0.0.1:7998";
const PEER: &str = "pat.abcdef";
struct SilentHost;
impl Host for SilentHost {
    fn event(&self, _: Event) {}
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> { unreachable!() }
    fn download_dir(&self) -> PathBuf { PathBuf::new() }
}
fn engine() -> Arc<Engine> {
    let s = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("hub-toggle-proof").unwrap();
    s.set_meta("identity.address", &me.address()).unwrap();
    s.add_hub(A, "t0").unwrap();
    s.add_hub(B, "t1").unwrap();
    let e = Engine::new(s, me, Profile::default(), Arc::new(SilentHost));
    e.set_suspended(true);
    e
}
fn attach(e: &Engine, url: &str) -> (HubClient, CancelFlag) {
    let stop = CancelFlag::default();
    let client = HubClient::new(HubAddress::parse(url).unwrap()).bind_stop(stop.clone());
    e.hubs.lock().unwrap().insert(url.into(), HubRuntime {
        client: client.clone(), stop: stop.clone(), read_grant: None, retry_now: Arc::new(Notify::new()), kick: Arc::new(Notify::new()), fill: Arc::new(Notify::new()),
        status: HubStatus { hub_id: None, slug: None, max_feed_history: None, url: url.into(), name: "scratch".into(), state: HubState::Connected,
            error: None, retry_at_ms: None, max_attachment_bytes: 1_000_000, features: vec![],
            version: None, answered_ms: None, waiting_since_ms: None, translation: None, clock_offset_ms: None, supports_reactions_cached: false, secure: false, has_token: false, token_hint: None, token_error: None },
    });
    (client, stop)
}

struct DiscoveryHub {
    url: String,
    requests: Arc<std::sync::atomic::AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for DiscoveryHub { fn drop(&mut self) { self.task.abort(); } }
async fn discovery_hub() -> DiscoveryHub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let copy = requests.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = [0u8; 2048];
            if stream.read(&mut buffer).await.unwrap_or(0) == 0 { continue; }
            copy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let body = r#"{"ok":true,"name":"discovery-proof","orgs":0,"features":["door"]}"#;
            let response = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(response.as_bytes()).await;
        }
    });
    DiscoveryHub { url, requests, task }
}
fn discovery(e: &Arc<Engine>) -> crate::link::Discovery {
    let e = e.clone();
    crate::link::Discovery::new(move |address| crate::link::start_client(&e.store, address, || Some(e.clone())))
}
async fn disabled_preflight() {
    let hub = discovery_hub().await;
    let e = engine();
    e.store.add_hub(&hub.url, "scratch").unwrap();
    e.store.set_hub_enabled(&hub.url, false).unwrap();
    let result = discovery(&e).health(HubAddress::parse(&hub.url).unwrap()).await;
    assert!(result.is_err(), "saved disabled preflight must refuse");
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn discovery_preflight_saved_disabled_refuses() { disabled_preflight().await; }
#[tokio::test]
async fn discovery_setup_saved_disabled_refuses() { disabled_preflight().await; }

#[tokio::test]
async fn discovery_enabled_saved_preflight_cancels_delayed_request() {
    let hub = discovery_hub().await;
    let e = engine();
    e.store.add_hub(&hub.url, "scratch").unwrap();
    attach(&e, &hub.url);
    let requests = discovery(&e);
    let request = requests.health(HubAddress::parse(&hub.url).unwrap());
    e.set_hub_enabled(&hub.url, false).unwrap();
    assert!(request.await.is_err());
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn discovery_positive_enabled_and_unsaved_preflight() {
    let hub = discovery_hub().await;
    let e = engine();
    let requests = discovery(&e);
    assert!(requests.health(HubAddress::parse(&hub.url).unwrap()).await.unwrap().ok);
    e.store.add_hub(&hub.url, "scratch").unwrap();
    attach(&e, &hub.url);
    assert!(requests.health(HubAddress::parse(&hub.url).unwrap()).await.unwrap().ok);
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[tokio::test]
async fn discovery_positive_door_enabled_destination_and_unsaved_alias() {
    let hub = discovery_hub().await;
    let e = engine();
    let (origin, _) = attach(&e, A);
    let requests = discovery(&e).with_origin(crate::link::Reception::new(origin, CancelFlag::default()));
    assert!(requests.door_health(HubAddress::parse(&hub.url).unwrap()).await.unwrap().ok);
    e.store.add_hub(&hub.url, "scratch").unwrap();
    attach(&e, &hub.url);
    assert!(requests.door_health(HubAddress::parse(&hub.url).unwrap()).await.unwrap().ok);
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[tokio::test]
async fn discovery_delayed_door_child_stops_after_origin_cancel() {
    let hub = discovery_hub().await;
    let e = engine();
    let (client, _) = attach(&e, A);
    let requests = discovery(&e).with_origin(crate::link::Reception::new(client, CancelFlag::default()));
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let address = HubAddress::parse(&hub.url).unwrap();
    // A queued discovery child whose parent has not yet processed cancellation.
    let child = tokio::spawn(async move {
        gate.notified().await;
        requests.door_health(address).await
    });
    e.set_hub_enabled(A, false).unwrap();
    release.notify_one();
    assert!(tokio::time::timeout(Duration::from_secs(1), child).await.unwrap().unwrap().is_err());
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn discovery_door_saved_disabled_destination_refuses() {
    let hub = discovery_hub().await;
    let e = engine();
    let (client, _) = attach(&e, A);
    e.store.add_hub(&hub.url, "scratch").unwrap();
    e.store.set_hub_enabled(&hub.url, false).unwrap();
    let requests = discovery(&e).with_origin(crate::link::Reception::new(client, CancelFlag::default()));
    assert!(requests.door_health(HubAddress::parse(&hub.url).unwrap()).await.is_err());
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn discovery_direct_door_and_qr_refuse_disabled_origin() {
    let hub = discovery_hub().await;
    let e = engine();
    e.store.add_hub(&hub.url, "scratch").unwrap();
    let (client, _) = attach(&e, &hub.url);
    let requests = discovery(&e).with_origin(crate::link::Reception::new(client, CancelFlag::default()));
    e.set_hub_enabled(&hub.url, false).unwrap();
    let door = crate::door::find_door(&hub.url, &[], &[], Duration::from_secs(1), &requests).await;
    let _ = crate::door::qr_hubs(&hub.url, None, &[], &door, Duration::from_secs(1), &requests).await;
    assert_eq!(hub.requests.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn link_start_cold_retained_disabled_refuses_before_engine_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retained.sqlite");
    {
        let s = Store::open(&path).unwrap();
        s.add_hub(A, "saved").unwrap();
        s.set_hub_enabled(A, false).unwrap();
    }
    let s = Store::open(&path).unwrap();
    let looked_up = std::cell::Cell::new(false);
    let result = crate::link::start_client(&s, HubAddress::parse(A).unwrap(), || {
        looked_up.set(true);
        None // Missing/unreadable key: retained store, no engine.
    });
    assert!(result.is_err(), "a retained disabled hub must not get an unbound client");
    assert!(!looked_up.get(), "saved policy must be resolved before engine availability");
    assert_eq!(s.hubs().unwrap().len(), 1);
    assert!(!s.hub_enabled(A).unwrap());
}

#[test]
fn link_start_saved_enabled_without_runtime_refuses() {
    // An identity runs here but this saved hub has no runtime: refused. With
    // no identity at all see relink_lost_key_saved_enabled_gets_a_fresh_client.
    let e = engine();
    assert!(crate::link::start_client(&e.store, HubAddress::parse(A).unwrap(), || Some(e.clone())).is_err());
    assert!(e.store.hub_enabled(A).unwrap());
}

/// What a device keeps when its key is lost (the lost-key screen): its noted
/// address and saved hubs (`enabled` per hub), reopened with no engine.
fn lost_key_store(dir: &std::path::Path, hubs: &[(&str, bool)]) -> Store {
    let path = dir.join("retained.sqlite");
    {
        let s = Store::open(&path).unwrap();
        s.set_meta("identity.address", "alex.abcdef").unwrap();
        for (url, enabled) in hubs {
            s.add_hub(url, "saved").unwrap();
            s.set_hub_enabled(url, *enabled).unwrap();
        }
    }
    Store::open(&path).unwrap()
}

// Coordinator ruling 2026-10-14 (Orgtree docket
// phone-linking-says-existing-hubs-are-invalid-whe): with no identity running,
// an enabled saved hub is reached as setup reaches it. Refusing it showed the
// user's working hubs as "invalid input: This saved hub is unavailable" while
// relinking from the lost-key screen.
#[test]
fn relink_lost_key_saved_enabled_gets_a_fresh_client() {
    let dir = tempfile::tempdir().unwrap();
    let s = lost_key_store(dir.path(), &[(A, true)]);
    let looked_up = std::cell::Cell::new(false);
    let client = crate::link::start_client(&s, HubAddress::parse(A).unwrap(), || {
        looked_up.set(true);
        None // Missing/unreadable key: retained store, no engine.
    })
    .unwrap_or_else(|e| panic!("a lost-key device must reach its enabled saved hub: {e}"));
    assert!(!client.session_cancelled());
    assert!(looked_up.get(), "an enabled saved hub looks for the running identity first");
    assert_eq!(s.hubs().unwrap().len(), 1);
    assert!(s.hub_enabled(A).unwrap());
}

/// The relink review on the lost-key screen (src-tauri link.rs `arrived`):
/// each hub the identity brings is checked through the link's reception and
/// resolved by `link::start_client` with no engine. The saved enabled hubs
/// answer the check themselves; one disabled on this device stays refused
/// without a request.
#[tokio::test]
async fn relink_lost_key_review_reaches_saved_hubs() {
    use std::sync::atomic::Ordering::SeqCst;
    let (pendragon, star, off) = (discovery_hub().await, discovery_hub().await, discovery_hub().await);
    let dir = tempfile::tempdir().unwrap();
    let saved = [(pendragon.url.as_str(), true), (star.url.as_str(), true), (off.url.as_str(), false)];
    let store = Arc::new(lost_key_store(dir.path(), &saved));
    // the link went through an address this device hasn't saved (the user's: a door)
    let via = HubClient::new(HubAddress::parse("http://127.0.0.1:7999").unwrap());
    let resolver = store.clone();
    let review = crate::link::Discovery::new(move |address| crate::link::start_client(&resolver, address, || None))
        .with_origin(crate::link::Reception::new(via, CancelFlag::default()));
    assert!(review.health(HubAddress::parse(&off.url).unwrap()).await.is_err(), "a hub disabled here stays refused");
    assert_eq!(off.requests.load(SeqCst), 0);
    for hub in [&pendragon, &star] {
        let health = review.health(HubAddress::parse(&hub.url).unwrap()).await
            .unwrap_or_else(|e| panic!("the saved hub {} was refused: {e}", hub.url));
        assert!(health.ok);
        assert_eq!(health.name, "discovery-proof");
        assert_eq!(hub.requests.load(SeqCst), 1, "{} answered the check itself", hub.url);
    }
    assert!(store.hubs().unwrap().iter().all(|h| h.enabled == (h.url != off.url)));
}

#[test]
fn link_start_unsaved_cold_setup_does_not_require_engine() {
    let e = engine();
    let url = "http://127.0.0.1:7999";
    let looked_up = std::cell::Cell::new(false);
    let client = crate::link::start_client(&e.store, HubAddress::parse(url).unwrap(), || {
        looked_up.set(true);
        None
    }).unwrap();
    assert!(!client.session_cancelled());
    assert!(!looked_up.get(), "genuinely unsaved setup needs no engine");
    assert_eq!(e.store.hubs().unwrap().len(), 2);
}

async fn received_link_cancel_schedule(discovery_barrier: bool, replace_listener: bool) {
    let e = engine();
    let (client, _) = attach(&e, A);
    let stop = CancelFlag::default();
    let reception = crate::link::Reception::new(client, stop.clone());
    let incoming = Identity::generate("received-link-proof").unwrap();
    assert_ne!(incoming.address(), e.me.address());
    let bundle = crate::link::Bundle { id: incoming.id().into(), secret: incoming.secret().into(),
        name: "scratch".into(), about: String::new(), hubs: vec![A.into()], recovery_saved: false };
    let started = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let discoveries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let events = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let pending = Arc::new(Mutex::new(None::<crate::link::Bundle>));
    let (started2, resume2, discoveries2, events2, pending2) =
        (started.clone(), resume.clone(), discoveries.clone(), events.clone(), pending.clone());
    let task = tokio::spawn(async move {
        let cleanup = async {
            if !discovery_barrier {
                // Controlled acknowledgement/delete boundary after a valid bundle.
                started2.notify_one();
                resume2.notified().await;
                return Err(Error::FilePaused);
            }
            Ok(())
        };
        let review = async {
            discoveries2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if discovery_barrier {
                started2.notify_one();
                resume2.notified().await;
            }
            Ok(bundle)
        };
        reception.complete(cleanup, review, |bundle| {
            *pending2.lock().unwrap() = Some(bundle);
            events2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }).await
    });
    started.notified().await;
    if replace_listener { stop.cancel(); } else { e.set_hub_enabled(A, false).unwrap(); }
    resume.notify_one();
    let result = tokio::time::timeout(Duration::from_secs(1), task).await.unwrap().unwrap();
    assert_eq!(discoveries.load(std::sync::atomic::Ordering::SeqCst), usize::from(discovery_barrier),
        "cancelled acknowledgement must not begin discovery");
    assert!(pending.lock().unwrap().is_none(), "cancelled reception must not replace PENDING");
    assert_eq!(events.load(std::sync::atomic::Ordering::SeqCst), 0, "no late Review event");
    assert!(result.is_err());
}

#[tokio::test]
async fn received_link_disable_during_ack_stops_discovery_and_publication() {
    received_link_cancel_schedule(false, false).await;
}

#[tokio::test]
async fn received_link_disable_during_discovery_stops_publication() {
    received_link_cancel_schedule(true, false).await;
}

#[tokio::test]
async fn received_link_replaced_listener_stops_publication() {
    received_link_cancel_schedule(true, true).await;
}

#[tokio::test]
async fn received_link_unsaved_uncancelled_setup_publishes_once() {
    let client = HubClient::new(HubAddress::parse("http://127.0.0.1:7999").unwrap());
    let reception = crate::link::Reception::new(client, CancelFlag::default());
    let me = Identity::generate("positive-link-proof").unwrap();
    let address = me.address();
    let bundle = crate::link::Bundle { id: me.id().into(), secret: me.secret().into(), name: String::new(),
        about: String::new(), hubs: vec![A.into()], recovery_saved: false };
    let mut pending = None;
    let mut events = 0;
    // Non-cancellation cleanup failure still permits a legitimate review.
    reception.complete(async { Err(Error::Unreachable("synthetic cleanup".into())) }, async { Ok(bundle) }, |b| {
        pending = Some(b); events += 1;
    }).await.unwrap();
    assert_eq!(pending.unwrap().identity().unwrap().address(), address);
    assert_eq!(events, 1);
}

#[tokio::test]
async fn received_link_spawned_discovery_and_commit_refuse_cancelled_generations() {
    for replace_listener in [false, true] {
        let e = engine();
        let (client, _) = attach(&e, A);
        let stop = CancelFlag::default();
        let reception = crate::link::Reception::new(client, stop.clone());
        let child = reception.clone();
        if replace_listener { stop.cancel(); } else { e.set_hub_enabled(A, false).unwrap(); }
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let copy = requests.clone();
        // Same production guard used inside EACH spawned probe's request,
        // even if its parent JoinSet has not yet polled cancellation.
        assert!(tokio::spawn(async move { child.work(async {
            copy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }).await }).await.unwrap().is_err());
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 0);
        let mut published = false;
        assert!(reception.commit(|| { published = true; }).is_none());
        assert!(!published);
    }
}

#[tokio::test]
async fn link_start_saved_client_retains_runtime_cancellation() {
    let e = engine();
    let (_, stop) = attach(&e, A);
    let client = crate::link::start_client(&e.store, HubAddress::parse(A).unwrap(), || Some(e.clone())).unwrap();
    assert!(!client.session_cancelled());
    stop.cancel();
    assert!(client.session_cancelled(), "linking must use the originating runtime token");
    assert!(matches!(client.register(&e.me, &Profile::default()).await, Err(Error::FilePaused)));
    assert!(crate::link::start_client(&e.store, HubAddress::parse(A).unwrap(), || Some(e.clone())).is_err(),
        "an already canceled runtime must not be selected");
}

#[test]
fn saved_policy_defaults_enabled_preserves_data_and_does_not_reenable_on_add() {
    let e = engine();
    e.store.set_draft(PEER, "draft").unwrap();
    e.store.set_send_hub(PEER, Some(A)).unwrap();
    e.store.set_meta("history.floor.pat.abcdef", "all").unwrap();
    assert!(e.store.hubs().unwrap().iter().all(|h| h.enabled));
    e.set_hub_enabled(A, false).unwrap();
    e.store.add_hub(A, "again").unwrap();
    assert!(!e.store.hub_enabled(A).unwrap());
    assert!(e.store.hub_enabled(B).unwrap());
    assert_eq!(e.store.draft(PEER).unwrap().as_deref(), Some("draft"));
    assert_eq!(e.store.send_hub(PEER).unwrap().as_deref(), Some(A));
    assert_eq!(e.store.meta("history.floor.pat.abcdef").unwrap().as_deref(), Some("all"));
    assert_eq!(e.hub_statuses()[0].state, HubState::Disabled);
    assert!(e.set_hub_enabled("http://127.0.0.1:7999", false).is_err());
    e.store.remove_hub(A).unwrap();
    e.store.add_hub(A, "new").unwrap();
    assert!(e.store.hub_enabled(A).unwrap());
    e.store.wipe().unwrap();
    assert!(e.store.meta(&format!("hub.disabled.{A}")).unwrap().is_none());
}

#[tokio::test]
async fn disabled_saved_hub_is_not_spawned_and_reenable_uses_new_generation() {
    let e = engine();
    let (old, stop) = attach(&e, A);
    e.set_hub_enabled(A, false).unwrap();
    assert!(old.session_cancelled());
    e.spawn_hub(HubAddress::parse(A).unwrap(), "stale start".into(), None);
    assert!(e.hub_client(A).is_none());
    e.set_hub_enabled(A, true).unwrap();
    let fresh = e.hub_client(A).unwrap();
    assert!(!fresh.session_cancelled());
    e.set_status_for(A, &stop, |s| s.state = HubState::Refused);
    e.mark_for(A, &stop, |s| s.answered_ms = Some(99));
    let h = e.hub_statuses().into_iter().find(|h| h.url == A).unwrap();
    assert_eq!(h.state, HubState::Connecting);
    assert!(h.answered_ms.is_none());
    assert!(matches!(old.healthz().await, Err(Error::FilePaused)));
    e.shutdown();
    tokio::task::yield_now().await;
}

#[tokio::test]
async fn ordinary_and_notification_admission_keep_waiting_without_route() {
    let e = engine();
    attach(&e, A);
    e.set_hub_enabled(A, false).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    e.send(NewOutgoing { id: id.clone(), peer: PEER.into(), body: "queued".into(), kind: None, reply_to: None, attachments: vec![] }).await.unwrap();
    assert_eq!(e.store.message(&id).unwrap().unwrap().state, "queued");
    assert!(e.send_route(PEER).unwrap().next.is_none());
    let reply = uuid::Uuid::new_v4().to_string();
    assert!(e.queue_notification_reply(&e.me.address(), &reply, PEER, "reply").unwrap());
    assert!(!e.queue_notification_reply(&e.me.address(), &reply, PEER, "reply").unwrap());
    assert_eq!(e.store.queued().unwrap().len(), 2);
    assert_eq!(e.chat(PEER, None, None, 20).unwrap().len(), 2);
}

#[tokio::test]
async fn copied_control_clients_are_barred_after_disable_and_do_not_dispatch() {
    let e = engine();
    let (client, _) = attach(&e, A);
    e.set_hub_enabled(A, false).unwrap();
    assert!(matches!(client.roster(&e.me).await, Err(Error::FilePaused)));
    assert!(matches!(client.poll(&e.me, 0).await, Err(Error::FilePaused)));
    assert!(matches!(client.register(&e.me, &Profile::default()).await, Err(Error::FilePaused)));
    assert!(matches!(client.unregister(&e.me).await, Err(Error::FilePaused)));
    assert!(matches!(client.register_push(&e.me, "device", "invalid", "key", "auth").await, Err(Error::FilePaused)));
    assert!(matches!(client.message_body(&e.me, "id", 1).await, Err(Error::FilePaused)));
}

#[tokio::test]
async fn inflight_generation_guard_drops_work_and_returns_resumable_pause() {
    let e = engine();
    let (client, _) = attach(&e, A);
    let begun = Arc::new(Notify::new());
    let copy = begun.clone();
    let task = tokio::spawn(async move { client.session_work(async {
        copy.notify_one();
        std::future::pending::<Result<()>>().await
    }).await });
    begun.notified().await;
    e.set_hub_enabled(A, false).unwrap();
    assert!(matches!(tokio::time::timeout(Duration::from_secs(1), task).await.unwrap().unwrap(), Err(Error::FilePaused)));
}

#[test]
fn local_toggle_survives_reopen_without_changing_other_device() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scratch.sqlite");
    {
        let s = Store::open(&path).unwrap();
        s.add_hub(A, "t0").unwrap();
        s.add_hub(B, "t1").unwrap();
        s.hub_ok(A, "Office", Some(12345), "ok").unwrap();
        s.set_hub_enabled(A, false).unwrap();
    }
    let reopened = Store::open(&path).unwrap();
    let h = reopened.hubs().unwrap();
    assert!(!h[0].enabled);
    assert_eq!(h[0].name, "Office");
    assert_eq!(h[0].max_attachment_bytes, Some(12345));
    assert_eq!(h[0].last_ok_at.as_deref(), Some("ok"));
    assert!(h[1].enabled);
    let other_device = Store::open_in_memory().unwrap();
    other_device.add_hub(A, "same identity, other installation").unwrap();
    assert!(other_device.hub_enabled(A).unwrap());
}

#[test]
fn disabled_pin_waits_but_automatic_uses_enabled_alternative() {
    let e = engine();
    for url in [A, B] {
        let entry = serde_json::from_value::<crate::hub::RosterEntry>(serde_json::json!({ "slug": PEER, "online": true })).unwrap();
        e.store.set_roster(url, &[entry]).unwrap();
        attach(&e, url);
    }
    e.set_send_hub(PEER, Some(A)).unwrap();
    e.set_hub_enabled(A, false).unwrap();
    let r = e.send_route(PEER).unwrap();
    assert_eq!(r.pinned.as_deref(), Some(A));
    assert!(r.next.is_none());
    assert_eq!(r.automatic.as_deref(), Some(B));
    assert_eq!(r.hubs.len(), 2, "roster knowledge is retained");
    e.set_send_hub(PEER, None).unwrap();
    assert_eq!(e.send_route(PEER).unwrap().next.as_deref(), Some(B));
}

#[tokio::test]
async fn previously_selected_send_route_cannot_turn_waiting_into_failure() {
    let e = engine();
    let (client, _) = attach(&e, A);
    let id = uuid::Uuid::new_v4().to_string();
    e.send(NewOutgoing { id: id.clone(), peer: PEER.into(), body: "still waiting".into(), kind: None, reply_to: None, attachments: vec![] }).await.unwrap();
    e.set_hub_enabled(A, false).unwrap();
    assert!(!e.send_one_on(&id, (A.into(), client, 1_000_000)).await.unwrap());
    let row = e.store.message(&id).unwrap().unwrap();
    assert_eq!(row.state, "queued");
    assert!(row.error.is_none());
}

#[tokio::test]
async fn retired_generation_cannot_change_replacement_clock_or_policy() {
    let e = engine();
    let (_, stop) = attach(&e, A);
    e.set_hub_enabled(A, false).unwrap();
    e.set_hub_enabled(A, true).unwrap();
    e.store.set_meta(&clock_key(A), "7").unwrap();
    assert!(matches!(e.clock_reading(A, &stop, Some(100), 0, 0), Err(Error::FilePaused)));
    assert_eq!(e.store.meta(&clock_key(A)).unwrap().as_deref(), Some("7"));
    e.store.set_meta("identity.address", "other-owner").unwrap();
    assert!(e.set_hub_enabled(A, false).is_err());
    assert!(e.store.hub_enabled(A).unwrap());
    e.shutdown();
    assert!(matches!(e.set_hub_enabled(A, false), Err(Error::Cancelled)));
    tokio::task::yield_now().await;
}

// What the normal log may say about a hub's state (docs/logging.md): the transition and the
// hub as a tag. What the hub reports about itself is outside text, never repeated.
#[derive(Clone, Default)]
struct Captured(Arc<std::sync::Mutex<Vec<String>>>);
struct Fields(String);
impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
        use std::fmt::Write as _;
        let _ = write!(self.0, "{}={:?} ", f.name(), v);
    }
}
impl tracing::Subscriber for Captured {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool { true }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id { tracing::span::Id::from_u64(1) }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, e: &tracing::Event<'_>) {
        let mut v = Fields(String::new());
        e.record(&mut v);
        self.0.lock().unwrap().push(format!("{} {}", e.metadata().target(), v.0));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test]
async fn a_hub_state_change_reaches_the_log_without_what_the_hub_said_about_itself() {
    let poison = "2.0 pw=hunter2 user@private.lan https://u:p@hub.office.lan:7370/x?token=s3cr3t\nsecond line";
    let e = engine();
    let (_client, stop) = attach(&e, A);
    let was = crate::diag::verbose();
    for verbose in [false, true] {
        crate::diag::set_verbose(verbose);
        let seen = Captured::default();
        tracing::subscriber::with_default(seen.clone(), || {
            // a hub that answers with a hostile version and error text, then recovers
            e.set_status_for(A, &stop, |s| {
                s.state = HubState::Connecting;
                s.version = Some(poison.into());
                s.error = Some(poison.into());
            });
            e.set_status_for(A, &stop, |s| {
                s.state = HubState::Connected;
                s.version = Some(poison.into());
            });
        });
        let all = seen.0.lock().unwrap().join("\n");
        for leak in ["hunter2", "private", "s3cr3t", "office", "second line", "2.0", "software", "token", "u:p"] {
            assert!(!all.contains(leak), "verbose={verbose}: {leak} reached the log:\n{all}");
        }
        assert_eq!(seen.0.lock().unwrap().len(), 2, "one line per state change:\n{all}");
        assert!(all.contains("Connected -> Connecting") && all.contains("Connecting -> Connected"), "{all}");
        assert!(all.contains("hub hub:"), "the hub shows as a tag:\n{all}");
        // the UI still has what the hub said
        let status = e.hubs.lock().unwrap().get(A).unwrap().status.clone();
        assert_eq!(status.version.as_deref(), Some(poison));
    }
    crate::diag::set_verbose(was);
}

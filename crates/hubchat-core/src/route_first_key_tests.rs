//! A hub's key is remembered on the first signed-in connection
//! (@coordinator-opus m06cf7f968db6). Open hubs, no comparison fixture.
use super::*;
use crate::store::store_routes_tests::manifest::signed;

const FEATURES: [&str; 2] = ["sync", RETAINED_COPY_READS_V1];

fn wire() -> Value {
    serde_json::from_str(include_str!("../tests/routing-wire-v1.json")).unwrap()
}
fn answer(uuid: &str, keys: Value) -> Value {
    let last = keys.as_array().unwrap().last().unwrap();
    let key = json!({"version": last["version"], "public_key": last["public_key"]});
    json!({"ok": true, "name": "fake", "hub_id": uuid, "secure": false,
        "route_key": key, "route_keys": keys, "features": FEATURES})
}
fn one(pk: &str) -> Value {
    json!([{"version": "1", "public_key": pk}])
}
/// The fixture's version 1 key and its signed change to version 2.
fn rotated() -> (String, Value) {
    let r = wire()["rotation"].clone();
    let pk = r["public_key"].as_str().unwrap().to_owned();
    let two = json!({"version": "2", "public_key": r["input"][4], "previous": "1", "endorsement": r["signature"]});
    (pk.clone(), json!([{"version": "1", "public_key": pk}, two]))
}
fn serve(hub: &FakeHub, h: &Value) -> crate::hub::Health {
    hub.cancel_status
        .lock()
        .unwrap()
        .insert("/healthz".into(), (200, h.to_string()));
    serde_json::from_value(h.clone()).unwrap()
}
fn attach(e: &Arc<Engine>, hub: &FakeHub) -> (HubClient, CancelFlag) {
    let _ = e.store.add_hub(&hub.url, "fake");
    e.store.set_hub_feeds(&hub.url, Some(A_ID), false, None).unwrap();
    attach_hub(e, &hub.url, "fake", HubState::Connected, &FEATURES);
    let mut hubs = e.hubs.lock().unwrap();
    let rt = hubs.get_mut(&hub.url).unwrap();
    rt.status.hub_id = Some(A_ID.into());
    rt.client = rt.client.clone().bind_stop(rt.stop.clone());
    (rt.client.clone(), rt.stop.clone())
}
/// The production engine: no open-hub fixture opt-out.
fn engine(url: &str) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let made = make_route_engine(url);
    made.0.set_device("first-key", "fixture");
    made
}
async fn mint(e: &Arc<Engine>, hub: &FakeHub, stop: &CancelFlag, h: &Value) -> bool {
    let health = serve(hub, h);
    e.try_mint_read_grant(&hub.url, stop, &health).await.unwrap().is_some()
}
fn status(e: &Engine, hub: &FakeHub) -> &'static str {
    e.route_verification(&hub.url).unwrap().status
}

#[tokio::test]
async fn first_key_is_remembered_and_only_a_signed_change_replaces_it() {
    let hub = FakeHub::start().await;
    let (e, _, s) = engine(&hub.url);
    let (_, stop) = attach(&e, &hub);
    let (pk, chain) = rotated();

    // Seeing the key on health alone, before the signed-in probe, saves nothing.
    let first = answer(A_ID, one(&pk));
    assert!(!s.observe_route_keys(&hub.url, &serve(&hub, &first)).unwrap());
    assert_ne!(status(&e, &hub), "verified");

    assert!(mint(&e, &hub, &stop, &first).await, "first connection");
    assert_eq!(status(&e, &hub), "verified");
    let source = s.meta(&format!("route.pin_source.{A_ID}")).unwrap().unwrap();
    assert!(source.starts_with("first_connection "), "{source}");

    // A change the old key signed is followed.
    assert!(mint(&e, &hub, &stop, &answer(A_ID, chain.clone())).await, "signed change");

    // Another key, or a rollback, is refused; the saved keys stay.
    for bad in [one(&signed(B).1), one(&pk)] {
        assert!(!mint(&e, &hub, &stop, &answer(A_ID, bad)).await);
        assert_eq!(status(&e, &hub), "suspended");
        assert!(s.route_single_hub(&hub.url).unwrap());
    }
    // The remembered key is back: multi-hub again, without anyone's help.
    assert!(mint(&e, &hub, &stop, &answer(A_ID, chain)).await, "restored");
    assert_eq!(status(&e, &hub), "verified");
    assert!(!s.route_single_hub(&hub.url).unwrap());
}

#[tokio::test]
async fn another_address_of_the_hub_needs_the_same_key_and_cannot_harm_it() {
    let hub = FakeHub::start().await;
    let alias = FakeHub::start().await;
    let (e, _, _) = engine(&hub.url);
    let (_, stop) = attach(&e, &hub);
    let (_, alias_stop) = attach(&e, &alias);
    let good = answer(A_ID, one(&signed(A).1));
    assert!(mint(&e, &hub, &stop, &good).await);
    assert!(!mint(&e, &alias, &alias_stop, &answer(A_ID, one(&signed(B).1))).await);
    assert_eq!(status(&e, &hub), "verified", "a stranger claiming the id changes nothing");
    assert!(mint(&e, &alias, &alias_stop, &good).await);
}

#[tokio::test]
async fn removing_the_last_connection_forgets_the_key() {
    let hub = FakeHub::start().await;
    let alias = FakeHub::start().await;
    let (e, _, _) = engine(&hub.url);
    let (_, stop) = attach(&e, &hub);
    let (_, alias_stop) = attach(&e, &alias);
    let old = answer(A_ID, one(&signed(A).1));
    let new = answer(A_ID, one(&signed(B).1));
    assert!(mint(&e, &hub, &stop, &old).await);
    assert!(mint(&e, &alias, &alias_stop, &old).await);

    e.remove_hub(&hub.url, false).await.unwrap();
    let (_, stop) = attach(&e, &hub);
    assert!(!mint(&e, &hub, &stop, &new).await, "the other address still remembers it");

    e.remove_hub(&hub.url, false).await.unwrap();
    e.remove_hub(&alias.url, false).await.unwrap();
    let (_, stop) = attach(&e, &hub);
    assert!(mint(&e, &hub, &stop, &new).await, "added again, a new first connection");
}

#[tokio::test]
async fn mail_keeps_flowing_from_a_hub_whose_key_changed_unsigned() {
    let hub = FakeHub::start().await;
    let (e, events, s) = engine(&hub.url);
    let (client, stop) = attach(&e, &hub);
    let me = e.me().address();
    assert!(mint(&e, &hub, &stop, &answer(A_ID, one(&signed(A).1))).await);

    // Held back while the hub's identity was in doubt, then released.
    let mut held = copy(A);
    held["to"] = json!(me);
    let delivery = crate::store::Delivery {
        at: "t0",
        public_reads: false,
        latch_unread: false,
        notify: true,
        quiet: false,
    };
    let held_copy = serde_json::from_value(held.clone()).unwrap();
    assert!(!s.upsert_live_synced_at_outcome(&hub.url, &me, &held_copy, 0, delivery).unwrap().accepted);
    assert!(s.message("m1").unwrap().is_none());

    let health = serve(&hub, &answer(A_ID, one(&signed(B).1)));
    let mut live = held;
    live["id"] = json!("m2");
    s.set_meta(&cursor_key(&hub.url), "1-0-0000000000000000").unwrap();
    let batch = json!({"name":"fake","cursor":"2-0-0000000000000000",
        "changes":[{"type":"message","message":live}],
        "roster":[{"slug":THEM,"kind":"person","picture_owner":"b".repeat(64)},
                  {"slug":me,"kind":"person","picture_owner":"a".repeat(64)}],
        "more":false});
    hub.sync_batches.lock().unwrap().extend([batch.to_string(), "null".into()]);
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        e.sync_session(&client, &hub.url, &stop, &Profile::default(), &health),
    )
    .await
    .unwrap();

    assert_eq!(status(&e, &hub), "suspended");
    for id in ["m1", "m2"] {
        assert!(s.message(id).unwrap().is_some(), "{id} shown");
        assert!(s.route_evidence(id).unwrap().is_empty(), "{id} claims no verified route");
        let notices = events.0.lock().unwrap().iter()
            .filter(|ev| matches!(ev, Event::Incoming { id: i, .. } if i == id)).count();
        assert_eq!(notices, 1, "{id} notified once");
    }
}

/// One session against `hub`; the sync request bodies it sent.
async fn session(e: &Arc<Engine>, hub: &FakeHub, h: &Value) -> Vec<Value> {
    let (client, stop) = attach(e, hub);
    let health = serve(hub, h);
    let before = hub.calls("POST", "/api/sync").len();
    e.store.set_meta(&cursor_key(&hub.url), "1-0-0000000000000000").unwrap();
    let page = json!({"name":"fake","cursor":"2-0-0000000000000000","changes":[],"roster":[],"more":false});
    hub.sync_batches.lock().unwrap().extend([page.to_string(), "null".into()]);
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        e.sync_session(&client, &hub.url, &stop, &Profile::default(), &health),
    )
    .await
    .unwrap();
    hub.calls("POST", "/api/sync")[before..]
        .iter()
        .map(|(_, b)| serde_json::from_str(b).unwrap())
        .collect()
}

#[tokio::test]
async fn a_device_announces_itself_only_where_the_hub_offers_it_and_its_key_holds() {
    let hub = FakeHub::start().await;
    let other = FakeHub::start().await;
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("announce").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    // What the apps build: no flag, no setting.
    let e = Engine::new(store, me, Profile::default(), Arc::new(Events(Mutex::new(Vec::new()))));
    e.set_device("announce", "fixture");
    let mut offers = answer(A_ID, one(&signed(A).1));
    offers["features"] = json!(["sync", RETAINED_COPY_READS_V1, "device_routes_v1"]);

    let first = session(&e, &hub, &offers).await;
    assert!(!first.is_empty() && first.iter().all(|b| b["receiver_dedup_v1"] == true), "{first:?}");
    let nonce = first[0]["routes"]["advertise"].clone();
    let generation = |b: &Value| b["routes"]["generation"].as_str().unwrap().parse::<u64>().unwrap();

    assert_eq!(first[0]["wait"], 0, "a hub counts a device when a receive finishes");

    let again = session(&e, &hub, &offers).await;
    assert_eq!(again[0]["routes"]["advertise"], nonce, "the same installation");
    assert!(generation(&again[0]) > generation(&first[0]), "a newer connection");

    let quiet = |all: &[Value]| all.iter().all(|b| b.get("routes").is_none() && b.get("receiver_dedup_v1").is_none());
    // The hub's switch is off: today's request, unchanged.
    let mut off = offers.clone();
    off["features"] = json!(["sync"]);
    let plain = session(&e, &other, &off).await;
    assert!(!plain.is_empty() && quiet(&plain));
    // Its key changed unsigned: one hub, not announced.
    let mut bad = offers;
    bad["route_key"]["public_key"] = json!(signed(B).1);
    bad["route_keys"][0]["public_key"] = json!(signed(B).1);
    let refused = session(&e, &hub, &bad).await;
    assert!(!refused.is_empty() && quiet(&refused));
}

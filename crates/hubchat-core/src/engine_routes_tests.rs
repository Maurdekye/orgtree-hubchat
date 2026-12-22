use super::*;
#[path = "engine_continuity_tests.rs"]
mod continuity;
#[path = "engine_enrollment_tests.rs"]
mod enrollment;
#[path = "route_enrollment_2a_tests.rs"]
mod enrollment_2a;
#[path = "route_enrollment_f1_neg_tests.rs"]
mod enrollment_f1_neg;
#[path = "route_auth_2b_tests.rs"]
mod auth_2b;
#[path = "route_first_key_tests.rs"]
mod first_key;
#[path = "engine_membership_tests.rs"]
mod membership;
use crate::store::store_routes_tests::{copy, A, A_ID, B, B_ID, THEM};
use serde_json::{json, Value};

pub(super) fn make_route_engine(hub_url: &str) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("routes-test").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(hub_url, "t0").unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new_with_route_enrollment_for_test(
        store.clone(),
        me,
        Profile::default(),
        events.clone(),
        true,
    );
    (e, events, store)
}

pub(super) fn make_route_engine_open_fixture(
    hub_url: &str,
) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("routes-test").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(hub_url, "t0").unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new_with_route_enrollment_open_fixture_for_test(
        store.clone(),
        me,
        Profile::default(),
        events.clone(),
        true,
    );
    (e, events, store)
}

pub(super) fn attach_open_route_hub(
    e: &Arc<Engine>,
    hub: &FakeHub,
    uuid: &str,
    pk: &str,
    features: &[&str],
) -> (HubClient, CancelFlag, crate::hub::Health) {
    let url = &hub.url;
    let _ = e.store.add_hub(url, "fake");
    e.store.set_hub_feeds(url, Some(uuid), false, None).unwrap();
    let _ = e.store.pin_route_key(url, uuid, "1", pk).unwrap();
    let k = json!({"version": "1", "public_key": pk});
    let health_json = json!({
        "ok": true,
        "name": "fake",
        "hub_id": uuid,
        "secure": false,
        "route_key": k,
        "route_keys": [k],
        "features": features,
    });
    hub.cancel_status
        .lock()
        .unwrap()
        .insert("/healthz".into(), (200, health_json.to_string()));
    attach_hub(e, url, "fake", HubState::Connected, features);
    let (client, stop) = {
        let mut hubs = e.hubs.lock().unwrap();
        let rt = hubs.get_mut(url).unwrap();
        rt.status.hub_id = Some(uuid.into());
        rt.client = rt.client.clone().bind_stop(rt.stop.clone());
        (rt.client.clone(), rt.stop.clone())
    };
    let health = serde_json::from_value(health_json).unwrap();
    (client, stop, health)
}

async fn page(e: &Arc<Engine>, hub: &FakeHub, template: &str, uuid: &str) {
    let url = &hub.url;
    let me = e.me().address();
    let pk = crate::store::store_routes_tests::manifest::signed(template).1;
    let features = [
        "sync",
        "message_copies_v1",
        "device_routes_v1",
        "route_facts_v1",
        RETAINED_COPY_READS_V1,
    ];
    let (client, stop, health) = attach_open_route_hub(e, hub, uuid, &pk, &features);
    e.store
        .set_meta(&cursor_key(url), "1-0-0000000000000000")
        .unwrap();
    let mut m = copy(template);
    m["to"] = json!(me);
    let batch = json!({"name":"fake","cursor":"2-0-0000000000000000",
        "changes":[{"type":"message","message":m}],
        "roster":[{"slug":THEM,"kind":"person","picture_owner":"b".repeat(64)},
                  {"slug":me,"kind":"person","picture_owner":"a".repeat(64)}],
        "more":false});
    // Stop the session on a deliberately undecodable second page. Verify
    // the first page made it through the durable cursor boundary.
    hub.sync_batches
        .lock()
        .unwrap()
        .extend([batch.to_string(), "null".into()]);
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        e.sync_session(&client, url, &stop, &Profile::default(), &health),
    )
    .await
    .unwrap();
    assert_eq!(
        e.store.meta(&cursor_key(url)).unwrap().as_deref(),
        Some("2-0-0000000000000000")
    );
    let requests = hub.calls("POST", "/api/sync");
    assert_eq!(requests.len(), 2);
    for (_, body) in requests {
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["receiver_dedup_v1"], true);
        assert_eq!(body["routes"]["advertise"].as_str().unwrap().len(), 22);
        assert!(body["routes"]["generation"].as_str().unwrap().parse::<u64>().unwrap() > 0);
        assert!(body["routes"].get("want").is_none() && body.get("push_dedup").is_none());
    }
    let ack = hub.calls("POST", "/api/receipts");
    assert_eq!(ack.len(), 1);
    let body: Value = serde_json::from_str(&ack[0].1).unwrap();
    assert_eq!(body["receipts"][0]["id"], "m1");
    assert_eq!(body["receipts"][0]["state"], "delivered");
}

#[tokio::test]
async fn routes_two_live_syncs_one_notice_two_receipts() {
    for order in 0..3 {
        let a = FakeHub::start().await;
        let b = FakeHub::start().await;
        assert_ne!(a.url, b.url);
        let (e, events, s) = make_route_engine_open_fixture(&a.url);
        let first = page(&e, &a, A, A_ID);
        let second = page(&e, &b, B, B_ID);
        match order {
            0 => {
                first.await;
                second.await;
            }
            1 => {
                second.await;
                first.await;
            }
            _ => {
                tokio::join!(first, second);
            }
        }
        assert_eq!(s.chats().unwrap().len(), 1);
        assert_eq!(s.unread(THEM).unwrap(), 1);
        assert_eq!(s.message_hubs("m1").unwrap().len(), 2);
        assert_eq!(
            events
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|x| matches!(x,Event::Incoming{id,..} if id=="m1"))
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn routes_poll_collision_ack_only_and_replacement_holds_delete() {
    let a = FakeHub::start().await;
    let b = FakeHub::start().await;
    let (e, events, s) = make_route_engine_open_fixture(&a.url);
    page(&e, &a, A, A_ID).await;
    s.add_hub(&b.url, "t").unwrap();
    let client = HubClient::new(HubAddress::parse(&b.url).unwrap());
    let health = serde_json::from_value(json!({"ok":true,"name":"legacy"})).unwrap();
    for hidden in [false, true] {
        if hidden {
            s.forget_message("m1", &[], "t").unwrap();
        }
        let poll = json!({"name":"legacy","messages":[
            {"id":"m1","from":THEM,"to":e.me().address(),"body":"collision","received_at":"t"},
            {"id":"legacy","from":THEM,"to":e.me().address(),"body":"ok","received_at":"t"}]});
        b.sync_batches.lock().unwrap().push_back(poll.to_string());
        let _ = e
            .mail_session(
                &client,
                &b.url,
                &CancelFlag::default(),
                &Profile::default(),
                &health,
            )
            .await;
        let ack = b.calls("POST", "/api/ack");
        assert_eq!(
            serde_json::from_str::<Value>(&ack.last().unwrap().1).unwrap()["ids"],
            json!(["m1", "legacy"])
        );
        let sent = b.calls("POST", "/api/receipts");
        let r = serde_json::from_str::<Value>(&sent.last().unwrap().1).unwrap();
        assert_eq!(r["receipts"].as_array().unwrap().len(), 1);
        assert_eq!(r["receipts"][0]["id"], "legacy");
    }
    assert_eq!(b.calls("POST", "/api/receipts").len(), 2);
    assert_eq!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|x| matches!(x, Event::Incoming { .. }))
            .count(),
        2
    );
    let client = HubClient::new(HubAddress::parse(&a.url).unwrap());
    assert_eq!(
        s.delete_instance(&a.url, "m1").unwrap().as_deref(),
        Some(A_ID)
    );
    // A fresh health response without identity holds the obligation.
    e.send_queued_deletes(&client, &a.url, &["delete".into()], u64::MAX, None)
        .await
        .unwrap();
    s.set_hub_feeds(&a.url, Some(B_ID), false, None).unwrap();
    s.queue_deletes(&a.url, &["legacy".into()], "later")
        .unwrap();
    e.send_queued_deletes(&client, &a.url, &["delete".into()], u64::MAX, None)
        .await
        .unwrap();
    assert_eq!(s.pending_deletes(&a.url).unwrap(), ["m1"]);
    assert_eq!(a.calls("DELETE", "/api/messages/legacy").len(), 1);
    assert!(a.calls("DELETE", "/api/messages/m1").is_empty());
}

#[tokio::test]
async fn routes_late_roster_replays_once_after_cursor_advance() {
    let a = FakeHub::start().await;
    let url = &a.url;
    let (e, events, s) = make_route_engine_open_fixture(url);
    let me = e.me().address();
    let pk = crate::store::store_routes_tests::manifest::signed(A).1;
    let (client, stop, health) =
        attach_open_route_hub(&e, &a, A_ID, &pk, &["sync", RETAINED_COPY_READS_V1]);
    s.set_meta(&cursor_key(url), "1-0-0000000000000000")
        .unwrap();
    let mut m = copy(A);
    m["to"] = json!(me);
    let first = json!({"name":"fake","cursor":"2-0-0000000000000000","changes":[{"type":"message","message":m}],
        "roster":[{"slug":me,"kind":"person","picture_owner":"a".repeat(64)}],"more":false});
    let later = json!({"name":"fake","cursor":"3-0-0000000000000000","changes":[],
        "roster":[{"slug":THEM,"kind":"person","picture_owner":"b".repeat(64)}],"more":false});
    let route_refresh = json!({"route_facts": m["route_facts"]}).to_string();
    for (i, batch) in [first, later.clone(), later].iter().enumerate() {
        {
            let mut batches = a.sync_batches.lock().unwrap();
            batches.push_back(batch.to_string());
            // Pass 1 promotes `m1` out of `route_pending` on an enrolled hub,
            // setting `route_copies.refresh_due = 0` so the next loop iteration
            // issues `GET /api/messages/m1/routes` before the terminating sync.
            if i == 1 {
                batches.push_back(route_refresh.clone());
            }
            batches.push_back("null".into());
        }
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
        )
        .await
        .unwrap_or_else(|_| {
            panic!(
                "routes_late_roster_replays_once_after_cursor_advance sync_session timed out on pass {i}"
            )
        });
        assert!(
            result.is_err(),
            "invalid synthetic terminator should end sync_session on pass {i}"
        );
        assert!(
            a.sync_batches.lock().unwrap().is_empty(),
            "pass {i} left unconsumed FakeHub responses"
        );
        assert_eq!(
            s.meta(&cursor_key(url)).unwrap().as_deref(),
            batch["cursor"].as_str()
        );
        let count = usize::from(i > 0);
        assert_eq!(a.calls("POST", "/api/sync").len(), (i + 1) * 2);
        assert_eq!(a.calls("GET", "/api/messages/m1/routes").len(), count);
        assert_eq!(
            s.pending_copies(url, i64::MAX as u64).unwrap().len(),
            1 - count
        );
        assert_eq!(s.unread(THEM).unwrap(), count as u64);
        assert_eq!(a.calls("POST", "/api/receipts").len(), count);
        assert_eq!(
            events
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|x| matches!(x, Event::Incoming { .. }))
                .count(),
            count
        );
    }
}

#[tokio::test]
async fn routes_full_body_requires_exact_bytes_before_notice_and_ack() {
    let a = FakeHub::start().await;
    let (e, events, s) = make_route_engine_open_fixture(&a.url);
    let me = e.me().address();
    let url = &a.url;
    let pk = crate::store::store_routes_tests::manifest::signed(A).1;
    let (client, stop, health) =
        attach_open_route_hub(&e, &a, A_ID, &pk, &["sync", RETAINED_COPY_READS_V1]);
    let grant = e
        .try_mint_read_grant(url, &stop, &health)
        .await
        .unwrap()
        .unwrap();
    let mut m = copy(A);
    m["to"] = json!(me);
    let body = m["body"].as_str().unwrap().to_owned();
    m["body_bytes"] = json!(body.len());
    m["body"] = json!("Hello ");
    let m = serde_json::from_value(m).unwrap();
    s.set_roster(
        url,
        &[(THEM, "b"), (&me, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    let delivery = crate::store::Delivery {
        at: "arrival",
        public_reads: false,
        latch_unread: false,
        notify: true,
        quiet: false,
    };
    assert!(
        !s.upsert_live_synced_at_outcome(url, &me, &m, 0, delivery)
            .unwrap()
            .accepted
    );
    let original = s.due_copies(url, 0, true).unwrap().pop().unwrap().token;
    s.set_meta(&cursor_key(url), "2-0-0000000000000000")
        .unwrap();
    for (i, response) in ["Hello xyz".to_owned(), body.clone()]
        .into_iter()
        .enumerate()
    {
        assert_eq!(body.len(), response.len());
        assert!(s.message("m1").unwrap().is_none());
        assert!(s.owed_deliveries(url).unwrap().is_empty());
        let pending = s.due_copies(url, 0, true).unwrap().pop().unwrap();
        assert_eq!(pending.token, original);
        assert!(s.body_candidate(url, &me, &pending).unwrap());
        a.sync_batches.lock().unwrap().push_back(response);
        e.fetch_route_body(url, client.clone(), stop.clone(), grant.clone(), pending)
            .await;
        assert_eq!(
            events
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|x| matches!(x, Event::Incoming { .. }))
                .count(),
            i
        );
        assert_eq!(s.unread(THEM).unwrap(), i as u64);
        assert_eq!(s.owed_deliveries(url).unwrap().len(), i);
    }
    assert_eq!(s.message("m1").unwrap().unwrap().body, body);
    assert_eq!(a.calls("GET", "/api/messages/m1/body").len(), 2);
}

#[tokio::test]
async fn routes_sealed_link_collision_with_pending_id_is_ack_only() {
    let hub = FakeHub::start().await;
    let (e, _, s) = make_route_engine(&hub.url);
    let me = e.me().address();
    let mut m = copy(A);
    m["to"] = json!(me);
    s.upsert_synced(&hub.url, &me, &serde_json::from_value(m).unwrap())
        .unwrap();
    assert!(s.routed_or_pending("m1").unwrap());
    let poll = json!({"name":"legacy","messages":[{"id":"m1","from":THEM,"to":me,"received_at":"t","body":crate::link::LINK_MESSAGE_PREFIX}]});
    hub.sync_batches.lock().unwrap().push_back(poll.to_string());
    let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
    let health = serde_json::from_value(json!({"ok":true,"name":"legacy"})).unwrap();
    let _ = e
        .mail_session(
            &client,
            &hub.url,
            &CancelFlag::default(),
            &Profile::default(),
            &health,
        )
        .await;
    assert_eq!(hub.calls("POST", "/api/ack").len(), 1);
    assert!(hub.calls("POST", "/api/receipts").is_empty());
}

#[tokio::test]
async fn routes_worker_verifies_a_body_larger_than_the_preview() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use orgtree_mailhub_routing::wire::{canonical, sha256};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let hub = FakeHub::start().await;
    let url = &hub.url;
    let (e, events, s) = make_route_engine_open_fixture(url);
    let me = e.me().address();
    let pair = Ed25519KeyPair::from_seed_unchecked(&[11; 32]).unwrap();
    let pk = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
    let (_, stop, health) =
        attach_open_route_hub(&e, &hub, A_ID, &pk, &["sync", RETAINED_COPY_READS_V1]);
    s.set_roster(
        url,
        &[(THEM, "b"), (&me, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    let _grant = e
        .try_mint_read_grant(url, &stop, &health)
        .await
        .unwrap()
        .unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("../tests/routing-wire-v1.json")).unwrap();
    let mut input = fixture["input"].clone();
    let preview = "a".repeat(20_000);
    let body = preview.clone() + &"\u{2603}".repeat(18_000);
    input[10] = json!(sha256(body.as_bytes()));
    let digest = sha256(&canonical(&input).unwrap());
    let mut m = copy(A);
    m["to"] = json!(me);
    m["body"] = json!(preview);
    m["body_bytes"] = json!(body.len());
    m["content_digest"] = json!(digest);
    {
        let f = &mut m["route_facts"]["facts"][0];
        f["content_digest"] = json!(digest);
        let fact_input = json!([
            "mailhub/fact/v1",
            f["hub_id"],
            f["name"],
            f["id"],
            f["from_owner"],
            f["to_owner"],
            f["content_digest"],
            f["accepted_at"],
            f["key_version"]
        ]);
        f["signature"] =
            json!(URL_SAFE_NO_PAD.encode(pair.sign(&canonical(&fact_input).unwrap()).as_ref()));
    }
    let delivery = crate::store::Delivery {
        at: "arrival",
        public_reads: false,
        latch_unread: false,
        notify: true,
        quiet: false,
    };
    let m = serde_json::from_value(m).unwrap();
    assert!(
        !s.upsert_live_synced_at_outcome(url, &me, &m, 0, delivery)
            .unwrap()
            .accepted
    );
    assert_eq!(s.unread(THEM).unwrap(), 0);
    hub.sync_batches.lock().unwrap().push_back(body.clone());
    let wake = e.status_wake.notified();
    tokio::pin!(wake);
    wake.as_mut().enable();
    let work = tokio::spawn(e.clone().body_loop());
    let completed = tokio::time::timeout(Duration::from_secs(5), wake).await;
    e.stopped.store(true, std::sync::atomic::Ordering::Relaxed);
    e.body_changed.notify_one();
    work.await.unwrap();
    completed.unwrap();
    assert_eq!(s.message("m1").unwrap().unwrap().body, body);
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(s.owed_deliveries(url).unwrap().len(), 1);
    assert_eq!(hub.calls("GET", "/api/messages/m1/body").len(), 1);
    assert_eq!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|x| matches!(x, Event::Incoming { .. }))
            .count(),
        1
    );
}

#[tokio::test]
async fn routes_history_finishes_original_live_delivery_once() {
    let a = FakeHub::start().await;
    let (e, events, s) = make_route_engine_open_fixture(&a.url);
    let me = e.me().address();
    let url = &a.url;
    let pk = crate::store::store_routes_tests::manifest::signed(A).1;
    let (client, stop, health) =
        attach_open_route_hub(&e, &a, A_ID, &pk, &["sync", RETAINED_COPY_READS_V1]);
    let _grant = e
        .try_mint_read_grant(url, &stop, &health)
        .await
        .unwrap()
        .unwrap();
    let mut m = copy(A);
    m["to"] = json!(me);
    let mut incomplete = m.clone();
    incomplete["attachments"][0]["sha256"] = Value::Null;
    s.set_roster(
        url,
        &[(THEM, "b"), (&me, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    let delivery = crate::store::Delivery {
        at: "first",
        public_reads: false,
        latch_unread: true,
        notify: true,
        quiet: false,
    };
    assert!(
        !s.upsert_live_synced_at_outcome(
            url,
            &me,
            &serde_json::from_value(incomplete).unwrap(),
            0,
            delivery
        )
        .unwrap()
        .accepted
    );
    a.sync_batches
        .lock()
        .unwrap()
        .push_back(json!({"messages":[m]}).to_string());
    let step = e
        .history_page(url, &client, THEM, 0, &Default::default(), 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(step.added, 1);
    assert_eq!(
        s.owed_deliveries(url).unwrap(),
        vec![("m1".into(), "delivered", "first".into(), Some(false))]
    );
    let replay = crate::store::Delivery {
        at: "second",
        public_reads: true,
        latch_unread: false,
        notify: true,
        quiet: false,
    };
    assert!(
        !s.upsert_live_synced_at_outcome(url, &me, &serde_json::from_value(m).unwrap(), 0, replay)
            .unwrap()
            .fresh_unread
    );
    let owed = s.owed_deliveries(url).unwrap();
    client.receipts_with_flags(&e.me, &owed).await.unwrap();
    s.finish_deliveries(url, &owed).unwrap();
    assert!(s.owed_deliveries(url).unwrap().is_empty());
    assert_eq!(a.calls("POST", "/api/receipts").len(), 1);
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|ev| matches!(ev, Event::Incoming { .. }))
            .count(),
        1
    );
}

#[tokio::test]
async fn routes_authenticated_reset_get_then_more_without_another_notice() {
    let hub = FakeHub::start().await;
    let (e, events, s) = make_route_engine_open_fixture(&hub.url);
    let url = &hub.url;
    let me = e.me().address();
    let (mut m, pk) = crate::store::store_routes_tests::manifest::signed(A);
    m["to"] = json!(me);
    let (client, stop, health) =
        attach_open_route_hub(&e, &hub, A_ID, &pk, &["sync", RETAINED_COPY_READS_V1]);
    s.set_meta(&cursor_key(url), "1-0-0000000000000000")
        .unwrap();
    s.set_roster(
        url,
        &[(THEM, "b"), (me.as_str(), "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"kind":"person","slug":slug,"picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    let first = json!({"name":"fake","cursor":"2-0-0000000000000000",
        "changes":[{"type":"message","message":m}],
        "route_updates":{"cursor":"high","reset":true,"changes":[],"more":false}});
    let idle = json!({"name":"fake","cursor":"2-0-0000000000000000"});
    let mut next = idle.clone();
    next["route_updates"] = json!({"cursor":"past","changes":[],"reset":false,"more":true});
    hub.sync_batches.lock().unwrap().extend([
        first.to_string(),
        json!({"route_facts":m["route_facts"]}).to_string(),
        idle.to_string(),
        next.to_string(),
        "null".into(),
    ]);
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        e.sync_session(&client, url, &stop, &Profile::default(), &health),
    )
    .await
    .unwrap();
    assert_eq!(hub.calls("GET", "/api/messages/m1/routes").len(), 1);
    let calls = hub.calls("POST", "/api/sync");
    assert_eq!(calls.len(), 4);
    for ((_, raw), expected) in
        calls
            .iter()
            .zip([json!(""), Value::Null, json!("high"), json!("past")])
    {
        let body: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(body["route_updates"], expected);
        assert!(body.get("receiver_dedup_v1").is_none() && body.get("routes").is_none());
    }
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|ev| matches!(ev, Event::Incoming { .. }))
            .count(),
        1
    );
}
async fn named_list_after_disconnect(initial: bool) {
    let hub = FakeHub::start().await;
    let url = &hub.url;
    let (e, events, s) = make_route_engine_open_fixture(url);
    let me = e.me().address();
    let pk = crate::store::store_routes_tests::manifest::signed(A).1;
    let features = ["sync", "threads", CANCEL_SEND, RETAINED_COPY_READS_V1];
    let (client, stop, health) = attach_open_route_hub(&e, &hub, A_ID, &pk, &features);
    if !initial {
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();
        e.start_from(url, Some(1)).unwrap();
    }
    let mut m = crate::store::store_routes_tests::named(A, "42");
    m["to"] = json!(me);
    m["thread_id"] = json!("review");
    let mut incomplete = m.clone();
    incomplete["attachments"][0]["sha256"] = Value::Null;
    let row =
        json!({"with":THEM,"thread":"review","id":"42","state":"open","peer_owner":"b".repeat(64)});
    s.put_thread(url, &serde_json::from_value(row.clone()).unwrap())
        .unwrap();
    let mut listed = row;
    listed["unread"] = json!(1);
    listed["last"] = m.clone();
    let list = json!({"threads":[listed]});
    let first = json!({"name":"fake","cursor":"2-0-0000000000000000","start":"now","now":1,
        "changes":[{"type":"message","message":incomplete}],
        "roster":[{"slug":THEM,"kind":"person","picture_owner":"b".repeat(64)},
                  {"slug":me,"kind":"person","picture_owner":"a".repeat(64)}],"more":false});
    let second = json!({"name":"fake","cursor":"3-0-0000000000000000","changes":[],"more":false});
    let replay = json!({"name":"fake","cursor":"4-0-0000000000000000","changes":[{"type":"message","message":m}],"more":false});
    let route_refresh = json!({"route_facts": m["route_facts"]}).to_string();
    let run = |step: &'static str| {
        let (e, client, url, stop, health) = (&e, &client, url.as_str(), &stop, &health);
        async move {
            let result = tokio::time::timeout(
                Duration::from_secs(5),
                e.sync_session(client, url, stop, &Profile::default(), health),
            )
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "named_list_after_disconnect(initial={initial}) sync_session timed out at {step}"
                )
            });
            assert!(
                result.is_err(),
                "invalid synthetic response should end the session at {step}"
            );
        }
    };
    // A failed thread list leaves the mail cursor committed and the list owed.
    e.set_read_receipts(false);
    hub.sync_batches
        .lock()
        .unwrap()
        .extend([first.to_string(), "{}".into(), "null".into()]);
    run("failed_thread_list").await;
    assert!(hub.sync_batches.lock().unwrap().is_empty());
    assert_eq!(hub.calls("POST", "/api/sync").len(), 1);
    assert_eq!(hub.calls("GET", "/api/messages/m1/routes").len(), 0);
    assert_eq!(
        s.meta(&cursor_key(url)).unwrap().as_deref(),
        first["cursor"].as_str()
    );
    assert!(s.meta(&chats_key(url)).unwrap().is_some());
    assert_eq!(hub.calls("GET", "/api/threads").len(), 1);
    assert!(s.message("m1").unwrap().is_none());
    assert!(hub.calls("POST", "/api/receipts").is_empty());
    let p = s
        .pending_copies(url, i64::MAX as u64)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(p.notify, !initial);
    assert!(!p.public_reads);
    let at = p.at.unwrap();

    // The complete list wins after reconnect, with the original decision.
    // Promoting `m1` out of `route_pending` during `take_thread_list` sets
    // `route_copies.refresh_due = 0`, so the next sync loop iteration issues
    // `GET /api/messages/m1/routes` before the terminating `POST /api/sync`.
    e.set_read_receipts(true);
    hub.sync_batches.lock().unwrap().extend([
        second.to_string(),
        "{}".into(),
        list.to_string(),
        route_refresh,
        "null".into(),
    ]);
    run("reconnect_list_and_route_refresh").await;
    assert!(hub.sync_batches.lock().unwrap().is_empty());
    assert_eq!(hub.calls("POST", "/api/sync").len(), 3);
    assert_eq!(hub.calls("GET", "/api/messages/m1/routes").len(), 1);
    assert!(s.meta(&chats_key(url)).unwrap().is_none());
    assert_eq!(
        s.owed_deliveries(url).unwrap(),
        vec![("m1".into(), "delivered", at.clone(), Some(false))]
    );
    hub.sync_batches
        .lock()
        .unwrap()
        .extend([list.to_string(), replay.to_string(), "null".into()]);
    let grant = e
        .try_mint_read_grant(url, &stop, &health)
        .await
        .unwrap()
        .unwrap();
    e.take_thread_list(&client, url, Some(&grant)).await.unwrap();
    e.clear_read_grant(url, grant.grant_seq);
    run("replay_receipt_drain").await;
    assert!(hub.sync_batches.lock().unwrap().is_empty());
    assert_eq!(hub.calls("POST", "/api/sync").len(), 5);
    assert_eq!(hub.calls("GET", "/api/messages/m1/routes").len(), 1);
    assert_eq!(
        s.meta(&cursor_key(url)).unwrap().as_deref(),
        replay["cursor"].as_str()
    );
    assert_eq!(hub.calls("GET", "/api/threads").len(), 3);
    let ack = hub.calls("POST", "/api/receipts");
    assert_eq!(ack.len(), 1);
    let body: Value = serde_json::from_str(&ack[0].1).unwrap();
    assert_eq!(
        body["receipts"],
        json!([{"id":"m1","state":"delivered","at":at,"read_receipts":false}])
    );
    assert!(s.owed_deliveries(url).unwrap().is_empty());
    assert_eq!(s.unread(&format!("{THEM}/review")).unwrap(), 1);
    assert_eq!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|x| matches!(x, Event::Incoming { .. }))
            .count(),
        usize::from(!initial)
    );
}

#[tokio::test]
async fn routes_named_list_reconnect_completes_live_once() {
    named_list_after_disconnect(false).await;
}

#[tokio::test]
async fn routes_named_list_initial_catchup_stays_quiet() {
    named_list_after_disconnect(true).await;
}

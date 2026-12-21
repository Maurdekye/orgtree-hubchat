use super::*;
use crate::store::store_routes_tests::{held_manifest, manifest::signed};

#[tokio::test]
async fn routes_delete_reprobes_same_instance_signing_key() {
    let hub = FakeHub::start().await;
    let url = &hub.url;
    let (e, _, s) = make_route_engine(url);
    let me = e.me().address();
    let (mut m, pk) = signed(A);
    m["to"] = json!(me);
    s.set_hub_feeds(url, Some(A_ID), false, None).unwrap();
    roster(&s, url, &me);
    assert!(s.pin_route_key(url, A_ID, "1", &pk).unwrap());
    assert!(s
        .upsert_synced_at(url, &me, &serde_json::from_value(m).unwrap(), 0)
        .unwrap());
    s.forget_message("m1", &[], "later").unwrap();
    let client = HubClient::new(HubAddress::parse(url).unwrap());
    for (i, key) in [signed(B).1, pk.clone(), pk.clone()]
        .into_iter()
        .enumerate()
    {
        if i == 2 {
            assert!(s.pin_route_key(url, A_ID, "1", &pk).unwrap());
        }
        let k = json!({"version":"1","public_key":key});
        hub.cancel_status.lock().unwrap().insert("/healthz".into(),(200,json!({"ok":true,"name":"fake","features":["delete","route_facts_v1"],"hub_id":A_ID,"route_keys":[k],"route_key":k}).to_string()));
        e.send_queued_deletes(&client, url, &["delete".into()], u64::MAX)
            .await
            .unwrap();
        assert_eq!(
            hub.calls("DELETE", "/api/messages/m1").len(),
            usize::from(i == 2)
        );
        assert_eq!(s.pending_deletes(url).unwrap().len(), usize::from(i < 2));
    }
}

fn roster(s: &Store, url: &str, me: &str) {
    s.set_roster(
        url,
        &[(THEM, "b"), (me, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
}

async fn recover(reset: bool) {
    let hub = FakeHub::start().await;
    let url = &hub.url;
    let client = HubClient::new(HubAddress::parse(url).unwrap());
    let identity = Identity::generate("pending").unwrap();
    let me = identity.address();
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("pending.db");
    let (mut m, pk) = signed(A);
    m["to"] = json!(me);
    let body = m["body"].as_str().unwrap().to_string();
    m["body_bytes"] = json!(body.len());
    m["body"] = json!("Hello ");
    let mut sealed = m["route_facts"].clone();
    sealed["settled"] = json!(true);
    sealed["outcomes"] = json!([{"hub_id":A_ID,"state":"cancelled"}]);
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    {
        let s = Arc::new(Store::open(&db).unwrap());
        s.set_meta("identity.address", &me).unwrap();
        s.add_hub(url, "t").unwrap();
        s.set_hub_feeds(url, Some(A_ID), false, None).unwrap();
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();
        roster(&s, url, &me);
        assert!(s.pin_route_key(url, A_ID, "1", &pk).unwrap());
        let e = Engine::new_with_route_enrollment_for_test(
            s.clone(),
            identity.clone(),
            Profile::default(),
            events.clone(),
            true,
        );
        let d = e.device().0;
        let page = || s.route_page(url, A_ID, &me, &d).unwrap().unwrap();
        let start = json!({"cursor":"high","reset":true,"changes":[],"more":false});
        let preview = serde_json::from_value(m).unwrap();
        let decision = crate::store::Delivery {
            at: "first",
            public_reads: false,
            latch_unread: true,
            notify: true,
            quiet: false,
        };
        assert!(
            !s.upsert_live_synced_at_outcome(url, &me, &preview, 0, decision)
                .unwrap()
                .accepted
        );
        assert!(s.apply_route_page(&page(), &start).unwrap());
        assert!(s.finish_reset_id(&page(), None, None).unwrap());
        if !reset {
            let update = json!({"cursor":"later","reset":false,"more":false,"changes":[{"id":"m1","route_facts":sealed}]});
            s.apply_route_page(&page(), &update).unwrap();
            assert_eq!(page().request(), Some("later"));
        }
        assert!(s.owed_deliveries(url).unwrap().is_empty());
        assert!(s.message("m1").unwrap().is_none());
    }
    let s = Arc::new(Store::open(&db).unwrap());
    let e = Engine::new_with_route_enrollment_for_test(
        s.clone(),
        identity,
        Profile::default(),
        events.clone(),
        true,
    );
    let pending = s.due_copies(url, 0, true).unwrap().pop().unwrap();
    hub.sync_batches.lock().unwrap().push_back(body);
    e.fetch_route_body(url, client.clone(), CancelFlag::default(), pending)
        .await;
    assert_eq!(s.owed_deliveries(url).unwrap().len(), 1);
    let key = json!({"version":"1","public_key":pk});
    let health=serde_json::from_value(json!({"ok":true,"name":"fake","hub_id":A_ID,"features":["sync",RETAINED_COPY_READS_V1],"route_key":key,"route_keys":[key]})).unwrap();
    hub.sync_batches.lock().unwrap().extend([
        json!({"route_facts":sealed}).to_string(),
        json!({"name":"fake","cursor":"2-0-0000000000000000","changes":[]}).to_string(),
        "null".into(),
    ]);
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        e.sync_session(
            &client,
            url,
            &CancelFlag::default(),
            &Profile::default(),
            &health,
        ),
    )
    .await
    .unwrap();
    assert_eq!(hub.calls("GET", "/api/messages/m1/routes").len(), 1);
    assert_eq!(hub.calls("POST", "/api/receipts").len(), 1);
    assert_eq!(held_manifest(&s, url), sealed);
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
async fn routes_pending_reset_recovery_after_restart() {
    recover(true).await;
}
#[tokio::test]
async fn routes_pending_incremental_recovery_after_restart() {
    recover(false).await;
}

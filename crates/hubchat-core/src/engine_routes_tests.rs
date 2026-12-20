use super::*;
use crate::store::store_routes_tests::{copy, A, A_ID, B, B_ID, THEM};
use serde_json::{json, Value};

async fn page(e: &Arc<Engine>, hub: &FakeHub, template: &str, uuid: &str) {
    let url = &hub.url;
    let me = e.me().address();
    e.store.add_hub(url, "t").unwrap();
    e.store.set_hub_feeds(url, Some(uuid), false, None).unwrap();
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
    let client = HubClient::new(HubAddress::parse(url).unwrap());
    let health = serde_json::from_value(json!({"ok":true,"name":"fake","hub_id":uuid,
        "features":["sync","message_copies_v1","device_routes_v1","route_facts_v1"]}))
    .unwrap();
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
    assert_eq!(
        e.store.meta(&cursor_key(url)).unwrap().as_deref(),
        Some("2-0-0000000000000000")
    );
    let requests = hub.calls("POST", "/api/sync");
    assert_eq!(requests.len(), 2);
    for (_, body) in requests {
        let body: Value = serde_json::from_str(&body).unwrap();
        for key in ["receiver_dedup_v1", "routes", "push_dedup", "route_updates"] {
            assert!(body.get(key).is_none());
        }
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
        let (e, events, s) = make_engine(&a.url);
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

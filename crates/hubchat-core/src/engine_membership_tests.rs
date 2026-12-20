use super::*;
use crate::store::store_routes_tests::manifest::signed;

#[tokio::test]
async fn routes_membership_counts_one_union_without_custody_or_receipts() {
    let a = FakeHub::start().await;
    let b = FakeHub::start().await;
    let (e, events, s) = make_engine(&a.url);
    let me = e.me().address();
    let key = format!("{THEM}/review");
    let fixture: Value =
        serde_json::from_str(include_str!("../tests/unread-membership-v1.json")).unwrap();
    for (hub, uuid, reference, template, pages, count) in
        [(&a, A_ID, "42", A, 0..2, 3), (&b, B_ID, "91", B, 2..3, 2)]
    {
        let url = &hub.url;
        s.add_hub(url, "fake").unwrap();
        s.set_hub_feeds(url, Some(uuid), false, None).unwrap();
        let (m, pk) = signed(template);
        s.set_roster(
            url,
            &[(THEM, "b"), (me.as_str(), "a")].map(|(slug, c)| {
                serde_json::from_value(
                    json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
                )
                .unwrap()
            }),
        )
        .unwrap();
        let row=serde_json::from_value(json!({"with":THEM,"thread":"review","id":reference,"state":"open","peer_owner":"b".repeat(64)})).unwrap();
        s.put_thread(url, &row).unwrap();
        s.set_old_unread(url, &key, count, None).unwrap();
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();
        assert!(s.pin_route_key(url, uuid, "1", &pk).unwrap());
        assert_eq!(m["route_facts"]["facts"][0]["hub_id"], uuid);
        let k = json!({"public_key":pk,"version":"1"});
        let health = serde_json::from_value(json!({"ok":true,"name":"fake","hub_id":uuid,
            "route_key":k,"route_keys":[k],"features":["sync","threads","unread_membership_v1"]}))
        .unwrap();
        let cursor = &fixture["pages"][pages.start]["request"]["sync_cursor"];
        let batch = json!({"name":"fake","cursor":cursor,"changes":[],"more":false});
        hub.sync_batches
            .lock()
            .unwrap()
            .push_back(batch.to_string());
        for i in pages.clone() {
            let mut answer = fixture["pages"][i]["answer"].clone();
            answer["slug"] = json!(me);
            hub.sync_batches
                .lock()
                .unwrap()
                .push_back(answer.to_string());
        }
        hub.sync_batches.lock().unwrap().push_back("null".into());
        let client = HubClient::new(HubAddress::parse(url).unwrap());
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
            s.meta(&cursor_key(url)).unwrap().as_deref(),
            cursor.as_str()
        );
        assert_eq!(hub.calls("POST", "/api/receipts").len(), 0);
    }
    assert_eq!(s.unread(&key).unwrap(), 4);
    assert_eq!(s.taskbar_counts().unwrap().0, 4);
    assert!(s.tray_overview().unwrap().1);
    assert_eq!(a.calls("POST", "/api/unread-membership").len(), 2);
    assert_eq!(b.calls("POST", "/api/unread-membership").len(), 1);
    assert!(s.message("msg_b").unwrap().is_none());
    assert!(s.route_evidence("msg_b").unwrap().is_empty());
    assert!(events
        .0
        .lock()
        .unwrap()
        .iter()
        .all(|ev| !matches!(ev, Event::Incoming { .. })));
    s.mark_seen(&key, "now").unwrap();
    assert_eq!(s.unread(&key).unwrap(), 0);
    assert_eq!(s.taskbar_counts().unwrap().0, 0);
    assert!(!s.tray_overview().unwrap().1);
}

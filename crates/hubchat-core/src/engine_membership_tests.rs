use super::*;
use crate::store::store_routes_tests::manifest::signed;

#[tokio::test]
async fn routes_membership_counts_one_union_without_custody_or_receipts() {
    let a = FakeHub::start().await;
    let b = FakeHub::start().await;
    let (e, events, s) = make_route_engine_open_fixture(&a.url);
    let me = e.me().address();
    let key = format!("{THEM}/review");
    let fixture: Value =
        serde_json::from_str(include_str!("../tests/unread-membership-v1.json")).unwrap();
    for (hub, uuid, reference, template, pages, count) in
        [(&a, A_ID, "42", A, 0..2, 3), (&b, B_ID, "91", B, 2..3, 2)]
    {
        let url = &hub.url;
        let (m, pk) = signed(template);
        let (client, stop, health) = attach_open_route_hub(
            &e,
            hub,
            uuid,
            &pk,
            &[
                "sync",
                "threads",
                RETAINED_COPY_READS_V1,
                "unread_membership_v1",
            ],
        );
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
        assert_eq!(m["route_facts"]["facts"][0]["hub_id"], uuid);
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
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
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
    // Reconnect before the 120-second timer, lose the feature without
    // a reset, then recover on the same cursor. No metadata-only receipt.
    let url = &a.url;
    let (client, stop) = {
        let hubs = e.hubs.lock().unwrap();
        (hubs[url].client.clone(), hubs[url].stop.clone())
    };
    let pk = signed(A).1;
    let k = json!({"public_key":pk,"version":"1"});
    let cursor = &fixture["pages"][0]["request"]["sync_cursor"];
    let mut last_health = None;
    for (enabled, calls, total) in [(true, 4, 4), (false, 4, 2), (true, 6, 4)] {
        let mut features = vec!["sync", "threads", RETAINED_COPY_READS_V1];
        if enabled {
            features.push("unread_membership_v1");
        }
        let health_json = json!({
            "ok": true,
            "name": "fake",
            "hub_id": A_ID,
            "secure": false,
            "route_key": k,
            "route_keys": [k],
            "features": features
        });
        a.cancel_status
            .lock()
            .unwrap()
            .insert("/healthz".into(), (200, health_json.to_string()));
        e.hubs.lock().unwrap().get_mut(url).unwrap().status.features =
            features.iter().map(|s| (*s).to_owned()).collect();
        let health: crate::hub::Health = serde_json::from_value(health_json).unwrap();
        {
            let mut batches = a.sync_batches.lock().unwrap();
            batches.push_back(
                json!({"name":"fake","cursor":cursor,"changes":[],"more":false}).to_string(),
            );
            if enabled {
                for i in 0..2 {
                    let mut answer = fixture["pages"][i]["answer"].clone();
                    answer["slug"] = json!(me);
                    batches.push_back(answer.to_string());
                }
            }
            batches.push_back("null".into());
        }
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
        )
        .await
        .unwrap();
        assert_eq!(a.calls("POST", "/api/unread-membership").len(), calls);
        assert_eq!(s.unread(&key).unwrap(), total);
        if !enabled {
            assert_eq!(s.unread_coverage(&key).unwrap(), "incomplete");
            assert!(!s.uncount_read_elsewhere(url, &key, "msg_b").unwrap());
        }
        assert!(a.calls("POST", "/api/receipts").is_empty());
        last_health = Some(health);
    }
    let grant = e
        .try_mint_read_grant(url, &stop, last_health.as_ref().unwrap())
        .await
        .unwrap()
        .unwrap();
    let mut stale = crate::store::store_routes_tests::named(A, "42");
    stale["to"] = json!(me);
    stale["id"] = json!("msg_b");
    stale["read_at"] = json!("2026-12-20T00:00:01Z");
    stale["content_digest"] = json!("f".repeat(64));
    assert!(e
        .read_elsewhere(
            url,
            &me,
            &serde_json::from_value(stale.clone()).unwrap(),
            Some(&grant)
        )
        .unwrap()
        .is_none());
    assert_eq!(s.unread(&key).unwrap(), 4);
    stale["content_digest"] = json!("2".repeat(64));
    stale["thread_ref"] = json!("94");
    assert!(e
        .read_elsewhere(
            url,
            &me,
            &serde_json::from_value(stale.clone()).unwrap(),
            Some(&grant)
        )
        .unwrap()
        .is_none());
    stale["thread_ref"] = json!("42");
    assert_eq!(
        e.read_elsewhere(
            url,
            &me,
            &serde_json::from_value(stale).unwrap(),
            Some(&grant)
        )
        .unwrap(),
        Some(key.clone())
    );
    assert_eq!(s.unread(&key).unwrap(), 3);
    assert!(a.calls("POST", "/api/receipts").is_empty());
    s.mark_seen(&key, "now").unwrap();
    assert_eq!(s.unread(&key).unwrap(), 0);
    assert_eq!(s.taskbar_counts().unwrap().0, 0);
    assert!(!s.tray_overview().unwrap().1);
}

#[tokio::test]
async fn routes_membership_deferred_newest_main_and_thread_lists() {
    for (named, read) in [
        (false, 0),
        (true, 0),
        (false, 1),
        (true, 1),
        (false, 2),
        (true, 2),
    ] {
        let h = FakeHub::start().await;
        let url = &h.url;
        let (e, events, s) = make_route_engine_open_fixture(url);
        let me = e.me().address();
        let key = if named {
            format!("{THEM}/review")
        } else {
            THEM.to_owned()
        };
        let pk = signed(A).1;
        let features: &[&str] = if named {
            &["sync", "threads", RETAINED_COPY_READS_V1]
        } else {
            &["sync", RETAINED_COPY_READS_V1]
        };
        let (client, stop, health) = attach_open_route_hub(&e, &h, A_ID, &pk, features);
        let grant = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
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
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();
        let mut full = if named {
            crate::store::store_routes_tests::named(A, "42")
        } else {
            copy(A)
        };
        full["to"] = json!(me);
        let mut previous = json!({"id":"prior","body":"prior","to":me,"from":THEM,"received_at":"2026-12-19T00:00:00Z","sent_at":"2026-12-19T00:00:00Z","read_at":"2026-12-19T00:00:01Z"});
        if named {
            previous["thread"] = json!("review");
        }
        s.upsert_synced_at(url, &me, &serde_json::from_value(previous).unwrap(), 0)
            .unwrap();
        assert_eq!(s.unread(&key).unwrap(), 0);
        let mut preview = full.clone();
        preview["body_bytes"] = json!(full["body"].as_str().unwrap().len());
        preview["body"] = json!("Hello ");
        let list = if named {
            json!({"threads":[{"with":THEM,"thread":"review","id":"42","state":"open","peer_owner":"b".repeat(64),"unread":1,"last":preview}]})
        } else {
            json!({"conversations":[{"with":THEM,"unread":1,"last":preview}]})
        };
        h.sync_batches.lock().unwrap().push_back(list.to_string());
        if named {
            e.take_thread_list(&client, url, Some(&grant)).await.unwrap();
        } else {
            e.take_chat_list(&client, url, Some(&grant)).await.unwrap();
        }
        assert!(s.message("m1").unwrap().is_none());
        assert_eq!(s.due_copies(url, i64::MAX as u64, true).unwrap().len(), 1);
        let row = s
            .chats()
            .unwrap()
            .into_iter()
            .find(|c| c.peer == key)
            .unwrap();
        assert_eq!(row.unread, 1);
        assert_eq!(row.unread_coverage, "incomplete");
        s.membership_session(url, false).unwrap();
        assert_eq!(
            s.unread(&key).unwrap(),
            1,
            "preview belongs to the ordinary list"
        );
        assert_eq!(s.unread_coverage(&key).unwrap(), "incomplete");
        if read == 1 {
            s.mark_seen(&key, "now").unwrap();
        } else if read == 2 {
            let mut remote = full.clone();
            remote["seen_at"] = json!("2026-12-20T00:00:01Z");
            for (field, value) in [
                ("content_digest", json!("f".repeat(64))),
                ("to", json!("other.aaaaaa")),
                ("thread_ref", json!("99")),
            ] {
                let mut bad = remote.clone();
                bad[field] = value;
                assert_eq!(
                    e.read_elsewhere(
                        url,
                        &me,
                        &serde_json::from_value(bad).unwrap(),
                        Some(&grant)
                    )
                    .unwrap(),
                    None
                );
                assert_eq!(s.unread(&key).unwrap(), 1);
            }
            let change = serde_json::from_value(remote).unwrap();
            assert_eq!(
                e.read_elsewhere(url, &me, &change, Some(&grant)).unwrap(),
                Some(key.clone())
            );
            assert_eq!(
                e.read_elsewhere(url, &me, &change, Some(&grant)).unwrap(),
                None
            );
        }
        assert_eq!(s.unread(&key).unwrap(), u64::from(read == 0));
        assert!(s.message("m1").unwrap().is_none());
        assert!(s.owed_route_reads(url, false).unwrap().is_empty());
        let row = serde_json::from_value(full).unwrap();
        e.history_copy(url, &me, &row, 0, Some(&grant)).unwrap();
        e.history_copy(url, &me, &row, 0, Some(&grant)).unwrap();
        assert_eq!(
            s.unread(&key).unwrap(),
            u64::from(read == 0),
            "named={named} read={read}"
        );
        assert_eq!(s.message("m1").unwrap().unwrap().seen, read != 0);
        assert!(s.owed_route_reads(url, false).unwrap().is_empty());
        assert_eq!(s.unread_coverage(&key).unwrap(), "exact");
        assert!(s.owed_deliveries(url).unwrap().is_empty());
        assert!(h.calls("POST", "/api/receipts").is_empty());
        assert!(events
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|e| !matches!(e, Event::Incoming { .. })));
    }
}

// Both gates stay off outside tests. The two synthetic origins present
// distinct signing keys. Only the second pass offers membership pages.
#[tokio::test]
async fn routes_composed_pair_one_notice_and_one_unread_union() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use sha2::{Digest, Sha256};

    let a = FakeHub::start().await;
    let b = FakeHub::start().await;
    assert_ne!(a.url, b.url);
    let (e, events, s) = make_route_engine_open_fixture(&a.url);
    e.set_device("pair", "fixture");
    let me = e.me().address();
    for snapshot in [false, true] {
        for (hub, template, uuid) in [(&a, A, A_ID), (&b, B, B_ID)] {
            let url = &hub.url;
            let (mut message, public) = signed(template);
            message["to"] = json!(me);
            let key = json!({"version":"1","public_key":public});
            let mut answer = json!({"ok":true,"name":"Test","hub_id":uuid,"secure":false,
                "route_key":key,"route_keys":[key],"features":["sync",RETAINED_COPY_READS_V1]});
            let seq = if snapshot { "3" } else { "2" };
            let cursor = format!("{seq}-0-0000000000000000-0");
            if !snapshot {
                s.add_hub(url, "t").unwrap();
                s.set_hub_feeds(url, Some(uuid), false, None).unwrap();
                s.set_meta(&cursor_key(url), "1-0-0000000000000000-0")
                    .unwrap();
                attach_hub(&e, url, "Test", HubState::Connected, &["sync", RETAINED_COPY_READS_V1]);
                {
                    let mut hubs = e.hubs.lock().unwrap();
                    let rt = hubs.get_mut(url).unwrap();
                    rt.status.hub_id = Some(uuid.into());
                    rt.client = rt.client.clone().bind_stop(rt.stop.clone());
                }
                let health = serde_json::from_value(answer.clone()).unwrap();
                assert!(!s.observe_route_keys(url, &health).unwrap());
                hub.cancel_status
                    .lock()
                    .unwrap()
                    .insert("/healthz".into(), (200, answer.to_string()));
                let token = e.begin_comparison(url).unwrap();
                let mut choices = e.comparison_choices(&token).await.unwrap();
                assert_eq!(choices.len(), 1);
                let choice = choices.pop().unwrap();
                // Compare against the fixture signer, independently of the HTTP response.
                let digest = Sha256::digest(URL_SAFE_NO_PAD.decode(&public).unwrap());
                assert_eq!(choice.fingerprint, format!("ed25519-sha256:{digest:x}"));
                assert_eq!(choice.hub_id, uuid);
                assert_eq!(choice.role, "current");
                assert_eq!(choice.version, "1");
                e.confirm_comparison(&token, choice).await.unwrap();
                // The sync carrier can run its own ordinary health probe later.
                assert_eq!(hub.calls("GET", "/healthz").len(), 2);
                assert_eq!(e.route_verification(url).unwrap().status, "verified");
            } else {
                // Replay m1 and reconcile the same unloaded older ID from both hubs.
                s.set_old_unread(url, THEM, 1, Some("m1")).unwrap();
                answer["features"] =
                    json!(["sync", RETAINED_COPY_READS_V1, "unread_membership_v1"]);
                hub.cancel_status
                    .lock()
                    .unwrap()
                    .insert("/healthz".into(), (200, answer.to_string()));
                e.hubs.lock().unwrap().get_mut(url).unwrap().status.features = vec![
                    "sync".into(),
                    RETAINED_COPY_READS_V1.into(),
                    "unread_membership_v1".into(),
                ];
            }
            let batch = json!({"name":"Test","cursor":cursor,"more":false,
                "changes":[{"type":"message","message":message}],
                "roster":[{"slug":THEM,"kind":"person","picture_owner":"b".repeat(64)},
                          {"slug":me,"kind":"person","picture_owner":"a".repeat(64)}]});
            {
                let mut q = hub.sync_batches.lock().unwrap();
                q.push_back(batch.to_string());
                if snapshot {
                    q.push_back(
                        json!({"hub_id":uuid,"slug":me,"with":THEM,"thread":null,
                        "thread_ref":null,"sync_cursor":cursor,"mail_seq":seq,"retention_epoch":"0",
                        "from_owner":"b".repeat(64),"to_owner":"a".repeat(64),
                        "routed":[{"id":"m1","content_digest":message["content_digest"]},
                                  {"id":"older","content_digest":"1".repeat(64)}],
                        "legacy_ids":[],"after":null})
                        .to_string(),
                    );
                }
                // As in page(), stop the session on the next undecodable response.
                q.push_back("null".into());
            }
            let (client, stop) = {
                let hubs = e.hubs.lock().unwrap();
                let rt = &hubs[url];
                (rt.client.clone(), rt.stop.clone())
            };
            let health = serde_json::from_value(answer).unwrap();
            let end = tokio::time::timeout(
                Duration::from_secs(5),
                e.sync_session(&client, url, &stop, &Profile::default(), &health),
            )
            .await
            .unwrap();
            assert_eq!(
                s.meta(&cursor_key(url)).unwrap().as_deref(),
                Some(cursor.as_str())
            );
            assert!(end.is_err());
            assert!(hub.sync_batches.lock().unwrap().is_empty());
            let receipts = hub.calls("POST", "/api/receipts");
            assert_eq!(receipts.len(), 1);
            let body: Value = serde_json::from_str(&receipts[0].1).unwrap();
            let rows = body["receipts"].as_array().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["id"], "m1");
            assert_eq!(rows[0]["state"], "delivered");
        }
        let rows = s.chat(THEM, None, None, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "m1");
        assert_eq!(s.message_hubs("m1").unwrap().len(), 2);
        let evidence = s.route_evidence("m1").unwrap();
        assert_eq!(evidence.len(), 2);
        for uuid in [A_ID, B_ID] {
            assert!(evidence.iter().any(|r| r.hub_id == uuid && !r.removed));
        }
        let expected = if snapshot { 2 } else { 1 };
        assert_eq!(s.unread(THEM).unwrap(), expected);
        assert_eq!(s.taskbar_counts().unwrap().0, expected);
        assert_eq!(s.unread_coverage(THEM).unwrap(), "exact");
        assert!(s.message("older").unwrap().is_none());
        assert!(s.route_evidence("older").unwrap().is_empty());
        assert!(s.queued().unwrap().is_empty());
        let log = events.0.lock().unwrap();
        let mut incoming = log.iter().filter(|ev| matches!(ev, Event::Incoming { .. }));
        assert!(matches!(incoming.next(),Some(Event::Incoming{id,..}) if id=="m1"));
        assert!(incoming.next().is_none());
    }
    for hub in [&a, &b] {
        assert_eq!(hub.calls("POST", "/api/unread-membership").len(), 1);
        assert_eq!(hub.calls("POST", "/api/sync").len(), 4);
        for (method, path, body) in hub.seen.lock().unwrap().iter() {
            match (method.as_str(), path.as_str()) {
                ("GET", "/healthz") | ("POST", "/api/receipts" | "/api/unread-membership") => {}
                ("POST", "/api/sync") => {
                    let request: Value = serde_json::from_str(body).unwrap();
                    for key in request.as_object().unwrap().keys() {
                        assert!(
                            matches!(
                                key.as_str(),
                                "device_id"
                                    | "device_name"
                                    | "cursor"
                                    | "wait"
                                    | "client_kinds"
                                    | "route_updates"
                            ),
                            "unexpected sync field {key}"
                        );
                    }
                }
                _ => panic!("unexpected receiver request {method} {path}"),
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "engine_receiver_pair.rs"]
mod receiver_pair;

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires the isolated two-hub copy-test parent and private pipes"]
fn disposable_receiver_pair() {
    receiver_pair::check();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires the isolated schema 34 route journal parent and private pipes"]
fn disposable_route_updates() {
    receiver_pair::check_updates();
}

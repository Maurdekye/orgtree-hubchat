//! Focused Slice 2A controls for dormant v45 comparison, explicit endpoint
//! removal, multi-alias suspension, wipe/reopen, strict R1 probes, and
//! default-false engine-instance `shell AND core` grant eligibility.

use super::*;
use crate::engine::engine_enrollment::{
    route_enrollment_conjunction, CORE_ROUTE_ENROLLMENT_COMPILED,
};
use crate::hub::Health;
use crate::store::store_routes_tests::manifest::signed;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{Ed25519KeyPair, KeyPair};
use rusqlite::{Connection, OpenFlags};

fn signed_with_id(hub: &str, id: &str) -> (Value, String) {
    use orgtree_mailhub_routing::wire::{canonical, sha256, Content, FileDigest};
    let (mut m, _) = signed(hub);
    let pair = Ed25519KeyPair::from_seed_unchecked(&[if hub == A { 11 } else { 12 }; 32]).unwrap();
    let at = "2026-12-20T00:00:00.000Z";
    m["id"] = json!(id);
    m["received_at"] = json!(at);
    let body_sha = sha256(m["body"].as_str().unwrap().as_bytes());
    let files: Vec<FileDigest<'_>> = m["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| FileDigest {
            name: a["name"].as_str().unwrap(),
            bytes: a["bytes"].as_u64().unwrap(),
            sha256: a["sha256"].as_str().unwrap(),
        })
        .collect();
    let digest = Content {
        from_owner: m["route_facts"]["facts"][0]["from_owner"].as_str().unwrap(),
        to_owner: m["route_facts"]["facts"][0]["to_owner"].as_str().unwrap(),
        conversation: m["conversation"].as_str().unwrap(),
        id,
        kind: m.get("kind").and_then(Value::as_str),
        sent_at: m["sent_at"].as_str().unwrap(),
        thread_id: m.get("thread_id").and_then(Value::as_str),
        reply_to: m.get("reply_to").and_then(Value::as_str),
        meta: m.get("meta").unwrap_or(&Value::Null),
        body_sha256: &body_sha,
        files: &files,
    }
    .digest()
    .unwrap();
    m["content_digest"] = json!(digest);
    let f = &mut m["route_facts"]["facts"][0];
    f["id"] = json!(id);
    f["content_digest"] = json!(digest);
    f["accepted_at"] = json!(at);
    let input = json!([
        "mailhub/fact/v1",
        f["hub_id"],
        f["name"],
        f["id"],
        f["from_owner"],
        f["to_owner"],
        f["content_digest"],
        at,
        "1"
    ]);
    f["signature"] = json!(URL_SAFE_NO_PAD.encode(pair.sign(&canonical(&input).unwrap()).as_ref()));
    (m, URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()))
}

fn r1_health(uuid: &str, pk: &str, secure: bool, features: &[&str]) -> Value {
    let key = json!({"version": "1", "public_key": pk});
    let mut h = json!({
        "ok": true,
        "name": "r1-hub",
        "secure": secure,
        "hub_id": uuid,
        "features": features,
        "route_key": key,
        "route_keys": [key],
    });
    if secure {
        h["token"] = json!({"kind": "member", "valid": true, "id": "tok-r1-member-1"});
    }
    h
}

fn serve_health(hub: &FakeHub, body: String) {
    hub.cancel_status
        .lock()
        .unwrap()
        .insert("/healthz".into(), (200, body));
}

fn attach_r1(e: &Arc<Engine>, hub: &FakeHub, uuid: &str, secure: bool, features: &[&str]) {
    let url = &hub.url;
    e.store.add_hub(url, "t0").unwrap();
    e.store.set_hub_feeds(url, Some(uuid), false, None).unwrap();
    attach_hub(e, url, "r1-hub", HubState::Connected, features);
    {
        let mut hubs = e.hubs.lock().unwrap();
        let rt = hubs.get_mut(url).unwrap();
        rt.client = rt.client.clone().bind_stop(rt.stop.clone());
        rt.status.hub_id = Some(uuid.into());
        rt.status.secure = secure;
    }
    if secure {
        e.set_hub_token(url, Some("member-token".into())).unwrap();
    }
}

fn seed_roster(s: &Store, url: &str, me: &str) {
    s.set_roster(
        url,
        &[(THEM, "b"), (me, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug": slug, "kind": "person", "picture_owner": c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
}

fn ordinary_sync_change(id: &str, to: &str, body: &str) -> Value {
    json!({
        "type": "message",
        "message": {
            "id": id,
            "from": THEM,
            "to": to,
            "body": body,
            "received_at": "2026-12-20T00:00:05.000Z",
            "attachments": []
        }
    })
}

async fn run_ordinary_sync_once(
    e: &Arc<Engine>,
    s: &Arc<Store>,
    hub: &FakeHub,
    health: &Health,
    initial_cursor: &str,
    next_cursor: &str,
    ordinary_id: &str,
) {
    let url = &hub.url;
    let me = e.me().address();
    let stop = CancelFlag::default();
    let client = e.hub_client(url).unwrap().bind_stop(stop.clone());
    s.set_meta(&cursor_key(url), initial_cursor).unwrap();
    let prior_receipts = hub.calls("POST", "/api/receipts").len();
    hub.sync_batches.lock().unwrap().push_back(
        json!({
            "name": "r1-hub",
            "cursor": next_cursor,
            "changes": [ordinary_sync_change(ordinary_id, &me, "hello ordinary")],
            "more": false
        })
        .to_string(),
    );

    let e_run = e.clone();
    let c_run = client.clone();
    let u_run = url.clone();
    let stop_run = stop.clone();
    let h_run = health.clone();
    let handle = tokio::spawn(async move {
        e_run
            .sync_session(&c_run, &u_run, &stop_run, &Profile::default(), &h_run)
            .await
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let cursor_advanced = s
            .meta(&cursor_key(url))
            .unwrap()
            .is_some_and(|c| c != initial_cursor);
        let receipt_sent = hub.calls("POST", "/api/receipts").len() > prior_receipts;
        if cursor_advanced && receipt_sent && s.message(ordinary_id).unwrap().is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for ordinary sync receipt and cursor progress"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    stop.cancel();
    let res = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("sync_session must join promptly after cancel")
        .expect("sync_session task must not panic");
    assert!(
        matches!(res, Ok(SessionEnd::Stopped) | Err(Error::FilePaused)),
        "expected clean cancellation result from sync_session, got: {res:?}"
    );

    let all_receipts = hub.calls("POST", "/api/receipts");
    let new_receipts = &all_receipts[prior_receipts..];
    assert_eq!(
        new_receipts.len(),
        1,
        "expected exactly one ordinary receipt POST for {ordinary_id}: {new_receipts:?}"
    );
    let rec_body: Value = serde_json::from_str(&new_receipts[0].1).unwrap();
    let rec_ids: Vec<&str> = rec_body["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        rec_ids,
        vec![ordinary_id],
        "expected exact ordinary receipt ID {ordinary_id}, got: {rec_ids:?}"
    );
}

#[tokio::test]
async fn routes_2a_default_false_shell_with_feature_unified_core_and_pre_pinned_db_refuses_grants_and_keeps_ordinary_sync(
) {
    // 1. Conjunction truth table: BOTH core compiled AND shell opt-in must be true.
    assert!(!route_enrollment_conjunction(false, false));
    assert!(!route_enrollment_conjunction(false, true));
    assert!(!route_enrollment_conjunction(true, false));
    assert!(route_enrollment_conjunction(true, true));
    // Under test / feature-unified core, CORE_ROUTE_ENROLLMENT_COMPILED is true,
    // yet a non-opted-in shell constructing `Engine::new` MUST still evaluate false.
    assert!(CORE_ROUTE_ENROLLMENT_COMPILED);

    let hub = FakeHub::start().await;
    let url = &hub.url;
    // Plain `Engine::new` models a non-opted-in shell (e.g. Tauri/Web without
    // opt-in) running in a Cargo workspace where feature unification enabled
    // `hubchat-core/route-enrollment`.
    let (e, _events, s) = make_engine(url);
    assert!(!e.route_enrollment_eligible());
    e.set_device("non-opted-shell", "fixture");
    let me = e.me().address();

    let (mut m1, pk) = signed(A);
    m1["to"] = json!(me);
    let r1_features = [
        "sync",
        "delete",
        RETAINED_COPY_READS_V1,
        "unread_membership_v1",
    ];
    let h_val = r1_health(A_ID, &pk, false, &r1_features);
    let health: Health = serde_json::from_value(h_val.clone()).unwrap();
    serve_health(&hub, h_val.to_string());

    attach_r1(&e, &hub, A_ID, false, &r1_features);
    seed_roster(&s, url, &me);
    s.set_meta(&cursor_key(url), "1-0-0000000000000000")
        .unwrap();
    s.set_old_unread(url, THEM, 2, None).unwrap();

    // Pre-pin the SQLite database (simulating an already-verified DB opened by
    // a default-off / non-opted-in shell).
    assert!(s.pin_route_key(url, A_ID, "1", &pk).unwrap());
    s.set_meta(&format!("route.verified.{A_ID}.{url}"), "1700000000000")
        .unwrap();
    assert!(s.observe_route_keys(url, &health).unwrap());

    // Seed an accepted routed copy with owed delivery & read debt, a queued
    // routed delete, plus both an inline and a long-body `route_pending` row.
    let m1_synced: crate::hub_v2::SyncedMessage = serde_json::from_value(m1.clone()).unwrap();
    let delivery = || crate::store::Delivery {
        at: "t-deliv",
        public_reads: true,
        latch_unread: false,
        notify: false,
        quiet: true,
    };
    assert!(
        s.upsert_live_synced_at_outcome(url, &me, &m1_synced, 0, delivery())
            .unwrap()
            .accepted
    );
    s.mark_seen_for_routes(THEM, "t-read", true).unwrap();
    assert_eq!(s.owed_deliveries(url).unwrap().len(), 1);
    assert_eq!(s.owed_route_reads(url, true).unwrap().len(), 1);

    // Seed a signed pending long-body copy (`m-long`) and an inline pending copy (`m-inline`).
    let (mut m_long, pk_long) = signed_with_id(A, "m-long");
    assert_eq!(pk_long, pk);
    m_long["to"] = json!(me);
    let full_body = m_long["body"].as_str().unwrap().to_owned();
    m_long["body_bytes"] = json!(full_body.len());
    m_long["body"] = json!("Hello ");
    assert!(
        !s.upsert_live_synced_at_outcome(
            url,
            &me,
            &serde_json::from_value(m_long).unwrap(),
            0,
            delivery(),
        )
        .unwrap()
        .accepted
    );
    let pending_long = s
        .due_copies(url, i64::MAX as u64, true)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(pending_long.message.env.id, "m-long");

    let mut m_inline = m1.clone();
    m_inline["id"] = json!("m-inline");
    m_inline["route_facts"]["facts"][0]["hub_id"] = json!(B_ID);
    assert!(
        !s.upsert_live_synced_at_outcome(
            url,
            &me,
            &serde_json::from_value(m_inline).unwrap(),
            0,
            delivery(),
        )
        .unwrap()
        .accepted
    );
    assert_eq!(s.pending_copies(url, i64::MAX as u64).unwrap().len(), 1);

    // Queue a routed delete for `m1` on this hub.
    s.queue_deletes(url, &["m1".into()], "t-del").unwrap();

    // A. IPC refusal (even with pre-pinned DB + R1 hub).
    let v = e.route_verification(url).unwrap();
    assert_eq!(v.status, "inactive");
    assert!(v.confirmed_ms.is_none());
    assert!(matches!(e.begin_comparison(url), Err(Error::Cancelled)));
    assert!(matches!(
        e.comparison_choices("nonexistent").await,
        Err(Error::Cancelled)
    ));
    let dummy_choice = crate::store::Comparison {
        hub_id: A_ID.into(),
        version: "1".into(),
        role: "current".into(),
        fingerprint: "ed25519-sha256:0".into(),
    };
    assert!(matches!(
        e.confirm_comparison("nonexistent", dummy_choice).await,
        Err(Error::Cancelled)
    ));

    // B. Automatic grant refusal in `sync_session` alongside positive ordinary
    //    sync receipt and cursor progress (inherited pre-2B protected sync
    //    custody in `upsert_live_synced_at_outcome`/`remove_synced_copy` stays
    //    held for 2B and is not claimed fenced here): zero `route_updates`
    //    param, zero `GET /api/messages/*/routes`, zero `POST /api/unread-membership`,
    //    zero routed receipts, zero routed `DELETE /api/messages/m1`.
    let client = e.hub_client(url).unwrap();
    run_ordinary_sync_once(
        &e,
        &s,
        &hub,
        &health,
        "1-0-0000000000000000",
        "2-0-0000000000000000",
        "m-ord-sync",
    )
    .await;
    let sync_calls = hub.calls("POST", "/api/sync");
    assert!(!sync_calls.is_empty());
    let first_sync_req: Value = serde_json::from_str(&sync_calls[0].1).unwrap();
    assert_eq!(first_sync_req["cursor"], "1-0-0000000000000000");
    for (_, raw) in &sync_calls {
        let req: Value = serde_json::from_str(raw).unwrap();
        assert!(
            req.get("route_updates").is_none(),
            "non-opted-in shell must never request route_updates: {req}"
        );
    }
    let post_cursor = s.meta(&cursor_key(url)).unwrap();
    assert!(
        matches!(
            post_cursor.as_deref(),
            Some("2-0-0000000000000000") | Some("99-0-0000000000000000")
        ),
        "ordinary sync cursor must advance past initial cursor, got: {post_cursor:?}"
    );
    assert!(s.message("m-ord-sync").unwrap().is_some());
    let receipt_calls = hub.calls("POST", "/api/receipts");
    assert_eq!(
        receipt_calls.len(),
        1,
        "expected exactly one ordinary receipt call: {receipt_calls:?}"
    );
    let rec_body: Value = serde_json::from_str(&receipt_calls[0].1).unwrap();
    let rec_ids: Vec<&str> = rec_body["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        rec_ids,
        vec!["m-ord-sync"],
        "only the unrelated ordinary delivery receipt may be sent (never routed m1 debt)"
    );
    assert!(hub.calls("GET", "/api/messages/").is_empty());
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());
    assert!(hub.calls("DELETE", "/api/messages/m1").is_empty());
    assert_eq!(s.pending_deletes(url).unwrap(), vec!["m1".to_owned()]);

    // Direct calls to read flush and membership refresh stay inert too,
    // even if a synthetic ReadGrant is constructed against a default-off shell.
    let forged_grant = engine_enrollment::ReadGrant {
        grant_seq: 999,
        url: url.to_owned(),
        hub_id: A_ID.to_owned(),
        account: me.clone(),
        device: "non-opted-shell".to_owned(),
        binding: (0, 0),
        stop: CancelFlag::default(),
        secure: false,
        member_token_id: None,
        features: engine_enrollment::ReadGrantFeatures {
            unread_membership: true,
            private_read: true,
            delete: true,
        },
    };
    assert!(!e
        .flush_route_reads(&client, url, true, &forged_grant)
        .await
        .unwrap());
    e.refresh_membership(&client, url, None).await.unwrap();
    e.refresh_membership(&client, url, Some(&forged_grant))
        .await
        .unwrap();
    assert_eq!(hub.calls("POST", "/api/receipts").len(), 1);
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());

    // C. Retry refusal: inline retries, body worker pick, and body fetch all no-op.
    assert!(!e.retry_inline_copies(url, &forged_grant).unwrap());
    assert!(e.next_route_body().is_none());
    hub.sync_batches.lock().unwrap().push_back(full_body);
    e.fetch_route_body(
        url,
        client.clone(),
        CancelFlag::default(),
        forged_grant,
        pending_long,
    )
    .await;
    assert!(hub.calls("GET", "/api/messages/").is_empty());
    assert!(s.message("m-long").unwrap().is_none());
    assert_eq!(s.pending_copies(url, i64::MAX as u64).unwrap().len(), 1);
    assert_eq!(s.due_copies(url, i64::MAX as u64, true).unwrap().len(), 1);

    // D. Existing pins and unsent debt remain preserved untouched in SQLite.
    assert_eq!(
        s.meta(&format!("route.verified.{A_ID}.{url}"))
            .unwrap()
            .as_deref(),
        Some("1700000000000")
    );
    assert_eq!(s.owed_deliveries(url).unwrap().len(), 1);
    assert_eq!(s.owed_route_reads(url, true).unwrap().len(), 1);
}

#[tokio::test]
async fn routes_2a_default_false_shell_preserves_passive_keys_required_downgrade_latch_and_parks_unpinned_copy(
) {
    // Focused boundary control: even when `Engine::new` leaves shell opt-in
    // false under a feature-unified core, observing `/healthz` signing
    // material in `sync_session` MUST still latch `route.keys_required.<url>`
    // so the endpoint cannot later downgrade to unpinned direct admission,
    // while ordinary sync still advances and delivers ordinary receipts and
    // all enrollment IPC / R1 grants stay refused.
    // (Protected sync/history custody for pre-pinned databases remains held
    // for 2B and is outside this 2A boundary.)
    let hub = FakeHub::start().await;
    let url = &hub.url;
    let (e, _events, s) = make_engine(url);
    assert!(CORE_ROUTE_ENROLLMENT_COMPILED);
    assert!(!e.route_enrollment_eligible());
    e.set_device("non-opted-latch", "fixture");
    let me = e.me().address();

    let (mut signed_copy, pk) = signed(A);
    signed_copy["to"] = json!(me);
    let r1_features = [
        "sync",
        "delete",
        RETAINED_COPY_READS_V1,
        "unread_membership_v1",
    ];
    let h_val = r1_health(A_ID, &pk, false, &r1_features);
    let health: Health = serde_json::from_value(h_val.clone()).unwrap();
    serve_health(&hub, h_val.to_string());

    attach_r1(&e, &hub, A_ID, false, &r1_features);
    seed_roster(&s, url, &me);
    assert_eq!(
        s.meta(&format!("route.keys_required.{url}")).unwrap(),
        None,
        "latch must start absent before observing signing material"
    );

    run_ordinary_sync_once(
        &e,
        &s,
        &hub,
        &health,
        "1-0-0000000000000000",
        "2-0-0000000000000000",
        "m-ord-latch",
    )
    .await;

    // 1. Passive downgrade latch is now durably set despite `!route_enrollment_eligible()`.
    assert_eq!(
        s.meta(&format!("route.keys_required.{url}"))
            .unwrap()
            .as_deref(),
        Some("1"),
        "default-off instance must still set route.keys_required.<url> on advertised signing keys"
    );

    // 2. Ordinary sync succeeded while R1 grant paths and comparison IPC stayed off.
    assert!(s.message("m-ord-latch").unwrap().is_some());
    let rec_calls = hub.calls("POST", "/api/receipts");
    assert_eq!(rec_calls.len(), 1);
    let rec_body: Value = serde_json::from_str(&rec_calls[0].1).unwrap();
    assert_eq!(rec_body["receipts"][0]["id"], "m-ord-latch");
    for (_, raw) in hub.calls("POST", "/api/sync") {
        let req: Value = serde_json::from_str(&raw).unwrap();
        assert!(req.get("route_updates").is_none());
    }
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());
    assert!(hub.calls("GET", "/api/messages/").is_empty());
    assert_eq!(e.route_verification(url).unwrap().status, "inactive");
    assert!(matches!(e.begin_comparison(url), Err(Error::Cancelled)));

    // 3. Even if the hub later drops `route_key`/`route_keys` from `/healthz`,
    //    the downgrade latch persists and unpinned signed copies are refused
    //    direct admission (parked in `route_pending`, never visible via `!requires_pin`).
    let keyless_health: Health = serde_json::from_value(json!({
        "ok": true,
        "name": "r1-hub",
        "secure": false,
        "hub_id": A_ID,
        "features": ["sync"]
    }))
    .unwrap();
    assert!(!s.observe_route_keys(url, &keyless_health).unwrap());
    assert_eq!(
        s.meta(&format!("route.keys_required.{url}"))
            .unwrap()
            .as_deref(),
        Some("1")
    );
    let delivery = crate::store::Delivery {
        at: "t-boundary",
        public_reads: true,
        latch_unread: false,
        notify: false,
        quiet: true,
    };
    let outcome = s
        .upsert_live_synced_at_outcome(
            url,
            &me,
            &serde_json::from_value(signed_copy).unwrap(),
            0,
            delivery,
        )
        .unwrap();
    assert!(
        !outcome.accepted,
        "latched unpinned hub must refuse direct admission rather than downgrading via !requires_pin"
    );
    assert!(s.message("m1").unwrap().is_none());
    // Retry queues stay empty while the endpoint is unpinned (`!trust::enrolled`),
    // while the signed copy itself remains durably parked in `route_pending`.
    assert!(
        s.pending_copies(url, i64::MAX as u64).unwrap().is_empty(),
        "unpinned latched hub must not dequeue inline retries"
    );
    assert!(
        s.due_copies(url, i64::MAX as u64, true).unwrap().is_empty(),
        "unpinned latched hub must not dequeue long-body retries"
    );
    assert!(s.routed_or_pending("m1").unwrap());
    let parked_ids: Vec<String> = s
        .with_for_test(|c| {
            let mut st = c.prepare("SELECT id FROM route_pending WHERE hub=? ORDER BY id")?;
            let ids = st
                .query_map([url], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(ids)
        })
        .unwrap();
    assert_eq!(
        parked_ids,
        vec!["m1".to_owned()],
        "latched unpinned signed copy must remain parked in route_pending"
    );
}

#[tokio::test]
async fn routes_2a_strict_r1_probes_reject_missing_capability_duplicate_keys_redacted_and_invalid_open_token(
) {
    let hub = FakeHub::start().await;
    let url = &hub.url;
    let (e, _events, s) = make_route_engine_open_fixture(url);
    assert!(e.route_enrollment_eligible());
    e.set_device("r1-probe-test", "fixture");
    let (_, pk) = signed(A);

    // 1. Old write-contract features WITHOUT `retained_copy_reads_v1`:
    //    unpinned hub shows `unavailable` and refuses `begin_comparison`.
    let old_features = [
        "sync",
        "route_facts_v1",
        "message_copies_v1",
        "device_routes_v1",
        "push_ids_v1",
        "unread_membership_v1",
    ];
    attach_r1(&e, &hub, A_ID, false, &old_features);
    let old_h = r1_health(A_ID, &pk, false, &old_features);
    assert!(!s
        .observe_route_keys(url, &serde_json::from_value(old_h.clone()).unwrap())
        .unwrap());
    serve_health(&hub, old_h.to_string());
    assert_eq!(e.route_verification(url).unwrap().status, "unavailable");
    assert!(e.begin_comparison(url).is_err());

    // 2. Grant `retained_copy_reads_v1` on runtime, then test strict probe 1 & 2 rejections.
    let r1_features = ["sync", RETAINED_COPY_READS_V1];
    {
        let mut hubs = e.hubs.lock().unwrap();
        hubs.get_mut(url).unwrap().status.features =
            r1_features.iter().map(|s| (*s).into()).collect();
    }
    let good_h = r1_health(A_ID, &pk, false, &r1_features);
    let mut bad_redacted = good_h.clone();
    bad_redacted["door_redacted"] = json!(true);
    let mut bad_open_token = good_h.clone();
    bad_open_token["token"] = json!({"valid": false, "code": "hub_token_revoked"});
    let dup_secure_json = format!(
        r#"{{"ok":true,"name":"r1-hub","secure":true,"secure":false,"hub_id":"{A_ID}","features":["{RETAINED_COPY_READS_V1}"],"route_key":{{"version":"1","public_key":"{pk}"}},"route_keys":[{{"version":"1","public_key":"{pk}"}}]}}"#
    );

    for (label, bad_body) in [
        ("missing_r1_feature", old_h.to_string()),
        ("door_redacted", bad_redacted.to_string()),
        ("invalid_open_token", bad_open_token.to_string()),
        ("duplicate_json_key", dup_secure_json),
    ] {
        // Probe 1 refusal.
        serve_health(&hub, bad_body.clone());
        let t = e.begin_comparison(url).unwrap();
        assert!(
            e.comparison_choices(&t).await.is_err(),
            "probe 1 must reject {label}"
        );
        // Probe 2 refusal (good probe 1 -> bad probe 2).
        serve_health(&hub, good_h.to_string());
        let t = e.begin_comparison(url).unwrap();
        let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        serve_health(&hub, bad_body);
        assert!(
            e.confirm_comparison(&t, choice).await.is_err(),
            "probe 2 must reject {label}"
        );
        assert_eq!(e.route_verification(url).unwrap().status, "unverified");
    }

    // 2b. Invalid UTF-8 bytes on `/healthz` are rejected directly by `comparison_health`.
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bad_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            if let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let payload = b"{\"ok\":true,\"name\":\"bad-\xff\",\"secure\":false,\"features\":[\"retained_copy_reads_v1\"]}";
                let mut resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    payload.len()
                )
                .into_bytes();
                resp.extend_from_slice(payload);
                let _ = s.write_all(&resp).await;
            }
        });
        let raw_client = HubClient::new(HubAddress::parse(&bad_url).unwrap());
        assert!(raw_client
            .comparison_health_open_fixture_for_test()
            .await
            .is_err());
        srv.abort();
    }

    // 3. Valid R1 open comparison succeeds once and refuses replay; then losing
    //    `retained_copy_reads_v1` preserves `"verified"` + `confirmed_ms` while
    //    blocking new comparison AND blocking `route_updates` / `unread-membership`
    //    / routed receipts in `sync_session`.
    serve_health(&hub, good_h.to_string());
    let t = e.begin_comparison(url).unwrap();
    let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
    e.confirm_comparison(&t, choice.clone()).await.unwrap();
    assert!(e.confirm_comparison(&t, choice).await.is_err());
    let verified = e.route_verification(url).unwrap();
    assert_eq!(verified.status, "verified");
    let confirmed_ms = verified.confirmed_ms.expect("confirmed_ms set");

    {
        let mut hubs = e.hubs.lock().unwrap();
        hubs.get_mut(url).unwrap().status.features =
            old_features.iter().map(|s| (*s).into()).collect();
    }
    let preserved = e.route_verification(url).unwrap();
    assert_eq!(preserved.status, "verified");
    assert_eq!(preserved.confirmed_ms, Some(confirmed_ms));
    assert!(e.begin_comparison(url).is_err());

    s.set_old_unread(url, THEM, 1, None).unwrap();
    let old_health: Health = serde_json::from_value(old_h).unwrap();
    run_ordinary_sync_once(
        &e,
        &s,
        &hub,
        &old_health,
        "1-0-0000000000000000",
        "2-0-0000000000000000",
        "m-ord-post-r1",
    )
    .await;
    assert!(s.message("m-ord-post-r1").unwrap().is_some());
    for (_, raw) in hub.calls("POST", "/api/sync") {
        let req: Value = serde_json::from_str(&raw).unwrap();
        assert!(
            req.get("route_updates").is_none(),
            "old route_facts_v1 without retained_copy_reads_v1 must not request route_updates"
        );
    }
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());
}

#[tokio::test]
async fn routes_2a_remove_hub_cleans_exact_endpoint_cursor_pending_and_verified_key_across_reopen()
{
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("remove-reopen.sqlite");
    let hub = FakeHub::start().await;
    let url = hub.url.clone();
    // Wildcard-trap URLs: `removed_like_url` contains SQL LIKE metacharacters
    // `_` and `%`, while `sibling_url` matches the SQL LIKE pattern if `LIKE`
    // were used instead of exact key equality.
    let removed_like_url = "https://hub_1.example.test/a%20b";
    let sibling_url = "https://hubX1.example.test/aZZZb";

    let identity = Identity::generate("remove-reopen").unwrap();
    let me = identity.address();
    let (mut m, pk) = signed(A);
    m["to"] = json!(me);
    let r1_features = ["sync", RETAINED_COPY_READS_V1];
    let h_val = r1_health(A_ID, &pk, false, &r1_features);
    let health: Health = serde_json::from_value(h_val.clone()).unwrap();
    serve_health(&hub, h_val.to_string());

    let delivery = || crate::store::Delivery {
        at: "t0",
        public_reads: false,
        latch_unread: false,
        notify: false,
        quiet: true,
    };

    {
        let s = Arc::new(Store::open(&db).unwrap());
        s.set_meta("identity.address", &me).unwrap();
        let events = Arc::new(Events(Mutex::new(Vec::new())));
        let e = Engine::new_with_route_enrollment_open_fixture_for_test(
            s.clone(),
            identity.clone(),
            Profile::default(),
            events,
            true,
        );
        e.set_device("dev-1", "fixture");
        attach_r1(&e, &hub, A_ID, false, &r1_features);
        seed_roster(&s, &url, &me);
        assert!(!s.observe_route_keys(&url, &health).unwrap());

        // Enroll live hub through the real 120s two-probe operator comparison.
        let t = e.begin_comparison(&url).unwrap();
        let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        e.confirm_comparison(&t, choice).await.unwrap();
        assert_eq!(e.route_verification(&url).unwrap().status, "verified");
        assert!(e.route_verification(&url).unwrap().confirmed_ms.is_some());

        // Seed route_cursors and route_pending for `url`.
        let page = s.route_page(&url, A_ID, &me, "dev-1").unwrap().unwrap();
        assert!(s
            .apply_route_page(
                &page,
                &json!({"cursor": "c-old", "reset": true, "more": false, "changes": []})
            )
            .unwrap());
        let mut pend = m.clone();
        pend["id"] = json!("m-pend-hub");
        pend["route_facts"]["facts"][0]["hub_id"] = json!(B_ID);
        assert!(
            !s.upsert_live_synced_at_outcome(
                &url,
                &me,
                &serde_json::from_value(pend.clone()).unwrap(),
                0,
                delivery()
            )
            .unwrap()
            .accepted
        );

        // Seed wildcard-trap pair (`removed_like_url` + `sibling_url`) on same UUID.
        for (pid, u) in [
            ("m-pend-like", removed_like_url),
            ("m-pend-sib", sibling_url),
        ] {
            s.add_hub(u, "t0").unwrap();
            s.set_hub_feeds(u, Some(A_ID), false, None).unwrap();
            seed_roster(&s, u, &me);
            assert!(s.pin_route_key(u, A_ID, "1", &pk).unwrap());
            s.set_meta(&format!("route.verified.{A_ID}.{u}"), "1700000000999")
                .unwrap();
            s.set_meta(&format!("route.keys_required.{u}"), "1")
                .unwrap();
            let p = s.route_page(u, A_ID, &me, "dev-1").unwrap().unwrap();
            assert!(s
                .apply_route_page(
                    &p,
                    &json!({"cursor": "c-w", "reset": true, "more": false, "changes": []})
                )
                .unwrap());
            let mut wp = pend.clone();
            wp["id"] = json!(pid);
            assert!(
                !s.upsert_live_synced_at_outcome(
                    u,
                    &me,
                    &serde_json::from_value(wp).unwrap(),
                    0,
                    delivery()
                )
                .unwrap()
                .accepted
            );
        }

        // Remove `url` and `removed_like_url`.
        e.remove_hub(&url, false).await.unwrap();
        s.remove_hub(removed_like_url).unwrap();
    }

    // Reopen SQLite from disk and verify exact cleanup + preserved history + no auto-confirm.
    let ro = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for removed in [url.as_str(), removed_like_url] {
        let ep_count: i64 = ro
            .query_row(
                "SELECT count(*) FROM route_endpoints WHERE hub=?",
                [removed],
                |r| r.get(0),
            )
            .unwrap();
        let cur_count: i64 = ro
            .query_row(
                "SELECT count(*) FROM route_cursors WHERE hub=?",
                [removed],
                |r| r.get(0),
            )
            .unwrap();
        let pend_count: i64 = ro
            .query_row(
                "SELECT count(*) FROM route_pending WHERE hub=?",
                [removed],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ep_count, 0, "route_endpoints must be removed for {removed}");
        assert_eq!(cur_count, 0, "route_cursors must be removed for {removed}");
        assert_eq!(
            pend_count, 0,
            "route_pending must cascade on hub removal for {removed}"
        );
    }
    let sib_pend: i64 = ro
        .query_row(
            "SELECT count(*) FROM route_pending WHERE hub=?",
            [sibling_url],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sib_pend, 1);
    let trust_count: i64 = ro
        .query_row(
            "SELECT count(*) FROM route_trust WHERE uuid=?",
            [A_ID],
            |r| r.get(0),
        )
        .unwrap();
    let key_count: i64 = ro
        .query_row(
            "SELECT count(*) FROM route_keys WHERE uuid=?",
            [A_ID],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(trust_count, 1);
    assert_eq!(key_count, 1);
    drop(ro);

    let s = Arc::new(Store::open(&db).unwrap());
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new_with_route_enrollment_open_fixture_for_test(
        s.clone(),
        identity,
        Profile::default(),
        events,
        true,
    );
    e.set_device("dev-1", "fixture");

    for removed in [url.as_str(), removed_like_url] {
        assert_eq!(
            s.meta(&format!("route.verified.{A_ID}.{removed}")).unwrap(),
            None,
            "exact route.verified key must be removed for {removed}"
        );
        // Anti-downgrade latch preserved.
        assert_eq!(
            s.meta(&format!("route.keys_required.{removed}"))
                .unwrap()
                .as_deref(),
            Some("1"),
            "route.keys_required must be preserved for {removed}"
        );
    }

    // Sibling URL that matched the SQL LIKE pattern stays completely untouched.
    assert_eq!(
        s.meta(&format!("route.verified.{A_ID}.{sibling_url}"))
            .unwrap()
            .as_deref(),
        Some("1700000000999")
    );
    assert!(s.observe_route_keys(sibling_url, &health).unwrap());

    // Re-add removed live URL with IDENTICAL keys: must NOT passively auto-confirm.
    attach_r1(&e, &hub, A_ID, false, &r1_features);
    assert!(
        !s.observe_route_keys(&url, &health).unwrap(),
        "re-added URL with identical keys must not passively auto-confirm"
    );
    let after_readd = e.route_verification(&url).unwrap();
    assert_eq!(after_readd.status, "unverified");
    assert!(after_readd.confirmed_ms.is_none());

    // Fresh two-probe operator comparison restores verified status.
    let t = e.begin_comparison(&url).unwrap();
    let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
    e.confirm_comparison(&t, choice).await.unwrap();
    assert_eq!(e.route_verification(&url).unwrap().status, "verified");
    assert!(e.route_verification(&url).unwrap().confirmed_ms.is_some());
}

#[tokio::test]
async fn routes_2a_multi_alias_removal_and_suspension_require_independent_comparison() {
    let hub_a = FakeHub::start().await;
    let hub_b = FakeHub::start().await;
    let (e, _events, s) = make_route_engine_open_fixture(&hub_a.url);
    e.set_device("alias-dev", "fixture");
    let (_, pk) = signed(A);
    let r1_features = ["sync", RETAINED_COPY_READS_V1];
    let good_val = r1_health(A_ID, &pk, false, &r1_features);
    let good_health: Health = serde_json::from_value(good_val.clone()).unwrap();
    let bad_val = r1_health(A_ID, &signed(B).1, false, &r1_features);
    let bad_health: Health = serde_json::from_value(bad_val).unwrap();

    for hub in [&hub_a, &hub_b] {
        attach_r1(&e, hub, A_ID, false, &r1_features);
        serve_health(hub, good_val.to_string());
        assert!(!s.observe_route_keys(&hub.url, &good_health).unwrap());
        let t = e.begin_comparison(&hub.url).unwrap();
        let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        e.confirm_comparison(&t, choice).await.unwrap();
        assert_eq!(e.route_verification(&hub.url).unwrap().status, "verified");
    }

    // 1. Remove Alias 1 (`hub_a`): Alias 2 (`hub_b`) stays verified; re-adding
    //    Alias 1 with identical keys requires fresh operator comparison.
    let b_confirmed = e.route_verification(&hub_b.url).unwrap().confirmed_ms;
    assert!(b_confirmed.is_some());
    e.remove_hub(&hub_a.url, false).await.unwrap();
    assert_eq!(e.route_verification(&hub_b.url).unwrap().status, "verified");
    assert_eq!(
        e.route_verification(&hub_b.url).unwrap().confirmed_ms,
        b_confirmed
    );
    attach_r1(&e, &hub_a, A_ID, false, &r1_features);
    assert!(!s.observe_route_keys(&hub_a.url, &good_health).unwrap());
    assert_eq!(
        e.route_verification(&hub_a.url).unwrap().status,
        "unverified"
    );
    assert!(e
        .route_verification(&hub_a.url)
        .unwrap()
        .confirmed_ms
        .is_none());
    let t = e.begin_comparison(&hub_a.url).unwrap();
    let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
    e.confirm_comparison(&t, choice).await.unwrap();
    assert_eq!(e.route_verification(&hub_a.url).unwrap().status, "verified");

    // 2. Suspend the shared UUID: both aliases become `suspended` (`confirmed=0`).
    //    Reconfirm ONLY Alias 1 (`hub_a`) -> clears `route_trust.suspended = 0`.
    //    Observing matching health on Alias 2 (`hub_b`) MUST NOT passively
    //    auto-confirm Alias 2 (`route_trust.rs` `AND confirmed=1`).
    assert!(!s.observe_route_keys(&hub_a.url, &bad_health).unwrap());
    assert_eq!(
        e.route_verification(&hub_a.url).unwrap().status,
        "suspended"
    );
    assert_eq!(
        e.route_verification(&hub_b.url).unwrap().status,
        "suspended"
    );
    let t = e.begin_comparison(&hub_a.url).unwrap();
    let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
    e.confirm_comparison(&t, choice).await.unwrap();
    assert_eq!(e.route_verification(&hub_a.url).unwrap().status, "verified");
    assert_eq!(
        e.route_verification(&hub_b.url).unwrap().status,
        "unverified"
    );

    // Passive health observation on unconfirmed Alias 2 with matching keys MUST stay false!
    assert!(
        !s.observe_route_keys(&hub_b.url, &good_health).unwrap(),
        "unconfirmed alias must never passively auto-confirm after sibling reconfirmation"
    );
    assert_eq!(
        e.route_verification(&hub_b.url).unwrap().status,
        "unverified"
    );

    // Independent operator comparison on Alias 2 restores its verified state.
    let t = e.begin_comparison(&hub_b.url).unwrap();
    let choice = e.comparison_choices(&t).await.unwrap().pop().unwrap();
    e.confirm_comparison(&t, choice).await.unwrap();
    assert_eq!(e.route_verification(&hub_b.url).unwrap().status, "verified");
    assert!(s.observe_route_keys(&hub_b.url, &good_health).unwrap());
}

#[test]
fn routes_2a_wipe_cascades_route_pending_and_clears_all_route_tables_across_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("wipe-reopen.sqlite");
    let me = "me.000000";
    let (mut m, pk) = signed(A);
    m["to"] = json!(me);
    let delivery = || crate::store::Delivery {
        at: "t0",
        public_reads: false,
        latch_unread: false,
        notify: false,
        quiet: true,
    };

    {
        let s = Store::open(&db).unwrap();
        s.set_meta("identity.address", me).unwrap();
        s.add_hub(A, "t0").unwrap();
        s.set_hub_feeds(A, Some(A_ID), false, None).unwrap();
        seed_roster(&s, A, me);
        assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
        s.set_meta(&format!("route.verified.{A_ID}.{A}"), "1700000000000")
            .unwrap();
        s.set_meta(&format!("route.keys_required.{A}"), "1")
            .unwrap();
        let page = s.route_page(A, A_ID, me, "dev").unwrap().unwrap();
        assert!(s
            .apply_route_page(
                &page,
                &json!({"cursor": "c1", "reset": true, "more": false, "changes": []})
            )
            .unwrap());
        assert!(
            s.upsert_live_synced_at_outcome(
                A,
                me,
                &serde_json::from_value(m.clone()).unwrap(),
                0,
                delivery()
            )
            .unwrap()
            .accepted
        );
        let mut pend = m.clone();
        pend["id"] = json!("m-pend");
        pend["route_facts"]["facts"][0]["hub_id"] = json!(B_ID);
        assert!(
            !s.upsert_live_synced_at_outcome(
                A,
                me,
                &serde_json::from_value(pend).unwrap(),
                0,
                delivery()
            )
            .unwrap()
            .accepted
        );
        let mut retired = m.clone();
        retired["id"] = json!("m-retired");
        retired["route_facts"]["facts"][0]["hub_id"] = json!(B_ID);
        retired["body_bytes"] = json!(crate::engine::LONG_BODY_FETCH_MAX + 1);
        assert!(
            !s.upsert_live_synced_at_outcome(
                A,
                me,
                &serde_json::from_value(retired).unwrap(),
                0,
                delivery()
            )
            .unwrap()
            .accepted
        );
        s.remove_synced_copy(A, "m1").unwrap();
    }

    // Seed one `membership_reads` row using its exact schema `(id, identity_key, digest)`.
    {
        let rw = Connection::open(&db).unwrap();
        rw.execute(
            "INSERT INTO membership_reads(id,identity_key,digest) VALUES('m-mem','key-1','d')",
            [],
        )
        .unwrap();
        for table in [
            "route_pending",
            "route_endpoints",
            "route_keys",
            "route_trust",
            "route_cursors",
            "routed_mail",
            "route_removed",
            "route_retired",
            "membership_reads",
            "meta",
        ] {
            let n: i64 = rw
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert!(n > 0, "expected {table} to be seeded before wipe");
        }
    }

    // Reopen Store, execute `wipe()`, and close.
    {
        let s = Store::open(&db).unwrap();
        s.wipe().unwrap();
    }

    // Reopen read-only from disk: `route_pending` (via ON DELETE CASCADE) and
    // every other route/meta table MUST be empty.
    let ro = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for table in [
        "route_pending",
        "route_endpoints",
        "route_keys",
        "route_trust",
        "route_cursors",
        "routed_mail",
        "route_removed",
        "route_retired",
        "membership_reads",
        "meta",
    ] {
        let n: i64 = ro
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{table} must be empty after wipe and reopen");
    }
}

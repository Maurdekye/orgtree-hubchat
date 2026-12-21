//! Focused store and reactive-update tests for Message Info delivery-hub
//! projection (`store_route_info.rs`, `route_updates.rs`).
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{Ed25519KeyPair, KeyPair};

const A_ALIAS: &str = "https://a-alias.invalid";
const C_ID: &str = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
const LEGACY_A: &str = "https://legacy-a.invalid";
const LEGACY_B: &str = "https://legacy-b.invalid";

fn signed_fact(uuid: &str, name: &str, at: &str, seed: u8) -> (Value, String) {
    let base = copy(A);
    let mut fact = base["route_facts"]["facts"][0].clone();
    let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
    fact["hub_id"] = json!(uuid);
    fact["name"] = json!(name);
    fact["accepted_at"] = json!(at);
    fact["key_version"] = json!("1");
    let input = json!([
        "mailhub/fact/v1",
        fact["hub_id"],
        fact["name"],
        fact["id"],
        fact["from_owner"],
        fact["to_owner"],
        fact["content_digest"],
        at,
        "1"
    ]);
    fact["signature"] = json!(URL_SAFE_NO_PAD.encode(
        pair.sign(&orgtree_mailhub_routing::wire::canonical(&input).unwrap())
            .as_ref()
    ));
    (fact, URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()))
}

fn signed_envelope(
    hub: &str,
    uuid: &str,
    name: &str,
    at: &str,
    seed: u8,
) -> (Value, Value, String) {
    let mut env = copy(hub);
    let (fact, pk) = signed_fact(uuid, name, at, seed);
    env["received_at"] = json!(at);
    env["route_facts"] = json!({
        "generation": "1",
        "settled": false,
        "facts": [fact.clone()]
    });
    (env, fact, pk)
}

#[test]
fn routes_info_subset_device_merges_carried_fact_updates_live_and_verifies_on_pin() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.hub_ok(A, "My Public", None, "t").unwrap();
    s.hub_ok(B, "Local Office", None, "t").unwrap();
    let (env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Public Default", "2026-12-20T00:00:01.000Z", 21);
    let (fact_b, pk_b) = signed_fact(B_ID, "Office Public", "2026-12-20T00:00:02.000Z", 22);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s, A, env_a));

    // Unsettled subset view: only Hub A is known; list is marked incomplete.
    let d1 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d1.complete);
    assert!(!d1.legacy);
    assert_eq!(d1.routes.len(), 1);
    assert_eq!(d1.routes[0].hub_id.as_deref(), Some(A_ID));
    assert_eq!(d1.routes[0].name, "My Public");
    assert_eq!(d1.routes[0].verification, DeliveryVerification::Verified);
    assert!(d1.routes[0].direct);

    // Advance route cursor with settled gen-2 manifest carrying Hub B (unpinned here).
    let page = s.route_page(A, A_ID, ME, "dev1").unwrap().unwrap();
    let reset = json!({"reset": true, "cursor": "c1", "more": false, "changes": []});
    let (more, peers) = s.apply_route_page_with_peers(&page, &reset).unwrap();
    assert!(more);
    assert!(peers.is_empty());
    let p_reset = s.route_page(A, A_ID, ME, "dev1").unwrap().unwrap();
    let (ok, reset_peer) = s
        .finish_reset_id_with_peer(&p_reset, Some("m1"), None)
        .unwrap();
    assert!(ok && reset_peer.is_none());
    let p_reset2 = s.route_page(A, A_ID, ME, "dev1").unwrap().unwrap();
    let (ok, done_peer) = s.finish_reset_id_with_peer(&p_reset2, None, None).unwrap();
    assert!(ok && done_peer.is_none());

    let p_live = s.route_page(A, A_ID, ME, "dev1").unwrap().unwrap();
    let settled_m = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, fact_b]
    });
    let update = json!({
        "reset": false,
        "cursor": "c2",
        "more": false,
        "changes": [{"id": "m1", "route_facts": settled_m}]
    });
    let (more, changed_peers) = s.apply_route_page_with_peers(&p_live, &update).unwrap();
    assert!(!more);
    assert_eq!(changed_peers, vec![THEM.to_owned()]);

    // Unpinned Hub B stays Reported with its recorded public name (never borrows "Local Office").
    let d2 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d2.complete);
    assert_eq!(d2.routes.len(), 2);
    assert_eq!(d2.routes[0].hub_id.as_deref(), Some(A_ID));
    assert_eq!(d2.routes[0].name, "My Public");
    assert_eq!(d2.routes[0].verification, DeliveryVerification::Verified);
    assert_eq!(d2.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(d2.routes[1].name, "Office Public");
    assert_eq!(d2.routes[1].verification, DeliveryVerification::Reported);
    assert!(!d2.routes[1].direct);

    // Replaying identical manifest produces no redundant peer notification.
    let p_live2 = s.route_page(A, A_ID, ME, "dev1").unwrap().unwrap();
    let replay = json!({
        "reset": false,
        "cursor": "c3",
        "more": false,
        "changes": [{"id": "m1", "route_facts": settled_m}]
    });
    let (_, replay_peers) = s.apply_route_page_with_peers(&p_live2, &replay).unwrap();
    assert!(replay_peers.is_empty());

    // Pinning Hub B's key upgrades Hub B to Verified and resolves local configured name at read time.
    assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());
    let d3 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d3.complete);
    assert_eq!(d3.routes[1].verification, DeliveryVerification::Verified);
    assert_eq!(d3.routes[1].name, "Local Office");
}

#[test]
fn routes_info_stale_generation_and_false_claim_never_erase_or_spoof() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.hub_ok(A, "Public", None, "t").unwrap();
    s.hub_ok(B, "Office", None, "t").unwrap();
    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 31);
    let (env_b, fact_b, pk_b) = signed_envelope(B, B_ID, "Office", "2026-12-20T00:00:02.000Z", 32);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    // Hub A carries settled gen 2 [A, B]; Hub B still carries stale unsettled gen 1 [B].
    env_a["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a.clone(), fact_b.clone()]
    });
    assert!(admit(&s, A, env_a));
    assert!(!admit(&s, B, env_b));
    let d = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d.complete);
    assert_eq!(d.routes.len(), 2);
    assert_eq!(d.routes[0].hub_id.as_deref(), Some(A_ID));
    assert_eq!(d.routes[1].hub_id.as_deref(), Some(B_ID));

    // Separate store: Hub A carries a forged signature for pinned Hub B plus an unverified Hub C.
    let s2 = Store::open_in_memory().unwrap();
    setup(&s2);
    assert!(s2.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s2.pin_route_key(B, B_ID, "1", &pk_b).unwrap());
    let mut forged_b = fact_b.clone();
    forged_b["signature"] = fact_a["signature"].clone();
    let (fact_c, _) = signed_fact(C_ID, "Smuggled", "2026-12-20T00:00:03.000Z", 33);
    let mut bad_env = copy(A);
    bad_env["received_at"] = json!("2026-12-20T00:00:01.000Z");
    bad_env["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, forged_b, fact_c]
    });
    assert!(admit(&s2, A, bad_env));
    let d_bad = s2.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_bad.complete, "forged manifest cannot claim completeness");
    assert_eq!(
        d_bad.routes.len(),
        1,
        "forged pinned claim and smuggled sibling rejected"
    );
    assert_eq!(d_bad.routes[0].hub_id.as_deref(), Some(A_ID));
}

#[test]
fn routes_info_deduplicates_aliases_preserves_removed_hub_and_handles_rename() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.add_hub(A_ALIAS, "t").unwrap();
    s.set_hub_feeds(A_ALIAS, Some(A_ID), false, None).unwrap();
    s.set_roster(
        A_ALIAS,
        &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"kind":"person","slug":slug,"picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    s.hub_ok(A, "Office Primary", None, "t").unwrap();
    s.hub_ok(A_ALIAS, "Office Alias", None, "t").unwrap();

    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Office Public", "2026-12-20T00:00:01.000Z", 41);
    env_a["route_facts"]["settled"] = json!(true);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s, A, env_a.clone()));
    assert!(!admit(&s, A_ALIAS, env_a));

    let d1 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d1.complete);
    assert_eq!(
        d1.routes.len(),
        1,
        "alias URLs sharing one UUID merge to one row"
    );
    assert_eq!(d1.routes[0].name, "Office Primary");
    assert!(!d1.routes[0].historical);

    // Local rename reflects immediately on read.
    s.hub_ok(A, "Office Renamed", None, "t2").unwrap();
    let d2 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d2.routes[0].name, "Office Renamed");

    // Removing both local hub entries preserves the historical accepted route using its recorded public name.
    s.remove_hub(A).unwrap();
    s.remove_hub(A_ALIAS).unwrap();
    let d3 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d3.routes.len(), 1);
    assert_eq!(d3.routes[0].name, "Office Public");
    assert_eq!(d3.routes[0].verification, DeliveryVerification::Verified);
    assert!(d3.routes[0].historical);
    assert_eq!(d3.routes[0].outcome, None, "hub removal is not an unsend");
    let _ = fact_a;
}

#[test]
fn routes_info_suspended_key_halts_verification_and_alias_merging() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.add_hub(A_ALIAS, "t").unwrap();
    s.set_hub_feeds(A_ALIAS, Some(A_ID), false, None).unwrap();
    s.set_roster(
        A_ALIAS,
        &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"kind":"person","slug":slug,"picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    let (mut env_a, _, pk_a) = signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 51);
    env_a["route_facts"]["settled"] = json!(true);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s, A, env_a.clone()));
    assert!(!admit(&s, A_ALIAS, env_a));

    // Unexpected key change suspends A_ID.
    let bad_health: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}],
        "route_key": {"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}
    }))
    .unwrap();
    assert!(!s.observe_route_keys(A, &bad_health).unwrap());

    let d = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d.complete, "suspended hub cannot certify completeness");
    assert_eq!(
        d.routes.len(),
        2,
        "alias merging suspends until operator re-pins"
    );
    assert!(d
        .routes
        .iter()
        .all(|r| r.verification == DeliveryVerification::Suspended));
    assert!(d
        .routes
        .iter()
        .all(|r| !r.key.contains("a.invalid") && !r.key.contains("a-alias")));
}

#[test]
fn routes_info_partial_unsend_labels_cancelled_present_pending_and_refused() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.hub_ok(A, "Public", None, "t").unwrap();
    s.hub_ok(B, "Office", None, "t").unwrap();
    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 61);
    let (mut env_b, fact_b, pk_b) =
        signed_envelope(B, B_ID, "Office", "2026-12-20T00:00:02.000Z", 62);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    let m_pending = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a.clone(), fact_b.clone()],
        "outcomes": [{"hub_id": B_ID, "state": "pending"}]
    });
    env_a["route_facts"] = m_pending.clone();
    env_b["route_facts"] = m_pending;
    assert!(admit(&s, A, env_a));
    assert!(!admit(&s, B, env_b));

    let d_pend = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_pend.partial_unsend);
    assert_eq!(d_pend.routes[0].outcome, Some(DeliveryOutcome::Present));
    assert_eq!(d_pend.routes[1].outcome, Some(DeliveryOutcome::Pending));

    // Hub B cancellation refused; Hub A is then withdrawn locally (sibling B survives).
    let mut env_b_ref = copy(B);
    env_b_ref["received_at"] = json!("2026-12-20T00:00:02.000Z");
    env_b_ref["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, fact_b],
        "outcomes": [{"hub_id": B_ID, "state": "refused"}]
    });
    assert!(!admit(&s, B, env_b_ref));
    assert!(s.remove_synced_copy(A, "m1").unwrap().is_none());

    let d_part = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_part.partial_unsend);
    assert_eq!(
        d_part.routes.len(),
        2,
        "unsent route remains in historical list"
    );
    assert_eq!(d_part.routes[0].outcome, Some(DeliveryOutcome::Cancelled));
    assert!(d_part.routes[0].historical);
    assert_eq!(d_part.routes[1].outcome, Some(DeliveryOutcome::Refused));
    assert!(!d_part.routes[1].historical);

    // Full unsend removes the message and its Info view.
    assert!(s.remove_synced_copy(B, "m1").unwrap().is_some());
    assert!(s.message("m1").unwrap().is_none());
}

#[test]
fn routes_info_legacy_history_omits_unaccepted_outgoing_and_marks_incomplete() {
    let s = Store::open_in_memory().unwrap();
    s.add_hub(LEGACY_A, "t").unwrap();
    s.add_hub(LEGACY_B, "t").unwrap();
    s.hub_ok(LEGACY_A, "Legacy One", None, "t").unwrap();
    s.hub_ok(LEGACY_B, "Legacy Two", None, "t").unwrap();

    // Queued and failed outgoing messages list zero accepted hubs.
    s.queue_outgoing(
        &NewOutgoing {
            id: "q1".into(),
            peer: THEM.into(),
            body: "pending".into(),
            kind: None,
            reply_to: None,
            attachments: vec![],
        },
        "2026-12-20T00:00:00Z",
    )
    .unwrap();
    let dq = s.message("q1").unwrap().unwrap().delivery.unwrap();
    assert!(dq.routes.is_empty());
    assert!(!dq.complete);
    assert!(dq.legacy);

    s.set_state("q1", "failed", Some("offline")).unwrap();
    let df = s.message("q1").unwrap().unwrap().delivery.unwrap();
    assert!(df.routes.is_empty());

    // Multi-holder legacy incoming message uses opaque local keys and never fabricates second timestamp.
    let e = Envelope {
        id: "leg1".into(),
        from: THEM.into(),
        to: ME.into(),
        body: "hi".into(),
        kind: None,
        thread_id: None,
        sent_at: Some("2026-12-20T00:00:00Z".into()),
        received_at: "2026-12-20T00:00:05Z".into(),
        reply_to: None,
        attachments: vec![],
        meta: None,
    };
    assert!(s.insert_incoming(LEGACY_A, &e, "t1").unwrap());
    assert!(!s.insert_incoming(LEGACY_B, &e, "t2").unwrap());
    let dl = s.message("leg1").unwrap().unwrap().delivery.unwrap();
    assert!(dl.legacy && !dl.complete);
    assert_eq!(dl.routes.len(), 2);
    assert!(dl
        .routes
        .iter()
        .all(|r| r.key.starts_with("local:") && r.hub_id.is_none()));
    assert!(dl.routes.iter().all(|r| !r.key.contains("legacy-")));
    assert_eq!(dl.routes[0].name, "Legacy One");
    assert_eq!(
        dl.routes[0].accepted_at.as_deref(),
        Some("2026-12-20T00:00:05Z")
    );
    assert_eq!(dl.routes[1].name, "Legacy Two");
    assert_eq!(dl.routes[1].accepted_at, None);

    // Removing sole legacy hub keeps single-route retained evidence as historical and incomplete.
    let mut e2 = e;
    e2.id = "leg2".into();
    assert!(s.insert_incoming(LEGACY_A, &e2, "t3").unwrap());
    s.remove_hub(LEGACY_A).unwrap();
    let dl2 = s.message("leg2").unwrap().unwrap().delivery.unwrap();
    assert!(dl2.legacy && !dl2.complete);
    assert_eq!(dl2.routes.len(), 1);
    assert!(dl2.routes[0].historical);
}

#[test]
fn routes_info_sanitizes_carried_public_names_and_rejects_url_labels() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 71);
    let (fact_url, _) = signed_fact(
        B_ID,
        "https://evil.invalid/hub",
        "2026-12-20T00:00:02.000Z",
        72,
    );
    let (fact_bidi, _) = signed_fact(
        C_ID,
        " Office\u{202E}\nHub ",
        "2026-12-20T00:00:03.000Z",
        73,
    );
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    env_a["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, fact_url, fact_bidi]
    });
    assert!(admit(&s, A, env_a));

    let d = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d.routes.len(), 3);
    assert_eq!(d.routes[1].name, "Unnamed hub");
    assert_eq!(d.routes[1].verification, DeliveryVerification::Reported);
    assert_eq!(d.routes[2].name, "OfficeHub");
    assert_eq!(d.routes[2].verification, DeliveryVerification::Reported);
}

#[test]
fn routes_info_refresh_returns_changed_peer_only_when_manifest_changes() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let (env_a, fact_a, pk_a) = signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 81);
    let (fact_b, _) = signed_fact(B_ID, "Office", "2026-12-20T00:00:02.000Z", 82);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s, A, env_a));
    s.with(|c| {
        c.execute(
            "UPDATE route_copies SET refresh_due=0 WHERE id='m1' AND hub=?",
            [A],
        )
    })
    .unwrap();
    let p = s.route_page(A, A_ID, ME, "dev1").unwrap().unwrap();
    assert_eq!(s.due_route_refresh(&p, 10).unwrap().as_deref(), Some("m1"));
    let settled = json!({"generation": "2", "settled": true, "facts": [fact_a, fact_b]});
    let changed = s
        .finish_route_refresh_with_peer(&p, "m1", 10, &settled)
        .unwrap();
    assert_eq!(changed.as_deref(), Some(THEM));
    assert!(s.message("m1").unwrap().unwrap().delivery.unwrap().complete);
}

#[test]
fn routes_info_rejects_forged_and_conflicting_carried_fact_for_directly_observed_hub() {
    // Subcase 1: Hub B is pinned and directly observed. Hub A carries a forged
    // fact for Hub B, a smuggled unverified Hub C, and a spoofed outcome for B.
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.hub_ok(A, "Public", None, "t").unwrap();
    s.hub_ok(B, "Office", None, "t").unwrap();
    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 91);
    let (env_b, fact_b, pk_b) = signed_envelope(B, B_ID, "Office", "2026-12-20T00:00:02.000Z", 92);
    let (fact_c, _) = signed_fact(C_ID, "Smuggled", "2026-12-20T00:00:03.000Z", 93);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    let mut forged_b = fact_b.clone();
    forged_b["signature"] = fact_a["signature"].clone();
    env_a["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a.clone(), forged_b, fact_c],
        "outcomes": [{"hub_id": B_ID, "state": "refused"}]
    });
    assert!(admit(&s, B, env_b));
    assert!(!admit(&s, A, env_a));

    let d1 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(
        !d1.complete,
        "forged carried fact for directly observed pinned hub cannot certify completeness"
    );
    assert!(!d1.partial_unsend, "forged manifest cannot inject outcomes");
    assert_eq!(d1.routes.len(), 2, "smuggled unverified sibling rejected");
    assert_eq!(d1.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(d1.routes[1].outcome, None);

    // Subcase 2: Hub B is unpinned (Observed) and directly observed. Hub A
    // carries a conflicting fact for Hub B (altered name/timestamp) + outcome.
    let s2 = Store::open_in_memory().unwrap();
    setup(&s2);
    s2.hub_ok(A, "Public", None, "t").unwrap();
    s2.hub_ok(B, "Office Real", None, "t").unwrap();
    let (mut env_a2, fact_a2, pk_a2) =
        signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 94);
    let (env_b2, fact_b2, _) =
        signed_envelope(B, B_ID, "Office Real", "2026-12-20T00:00:02.000Z", 95);
    assert!(s2.pin_route_key(A, A_ID, "1", &pk_a2).unwrap());

    let mut conflicting_b = fact_b2;
    conflicting_b["name"] = json!("Office Tampered");
    env_a2["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a2, conflicting_b],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(admit(&s2, B, env_b2));
    assert!(!admit(&s2, A, env_a2));

    let d2 = s2.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(
        !d2.complete,
        "conflicting carried fact for directly observed unpinned hub cannot certify completeness"
    );
    assert!(
        !d2.partial_unsend,
        "conflicting manifest cannot inject outcomes"
    );
    assert_eq!(d2.routes.len(), 2);
    assert_eq!(d2.routes[1].name, "Office Real");
    assert_eq!(d2.routes[1].outcome, None);
}

#[test]
fn routes_info_requires_verified_endpoint_continuity_for_merge_and_name_reuse() {
    // Subcase 1: Two unpinned URLs self-asserting A_ID must NOT merge or reuse
    // each other's local configured name.
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.add_hub(A_ALIAS, "t").unwrap();
    s.set_hub_feeds(A_ALIAS, Some(A_ID), false, None).unwrap();
    s.set_roster(
        A_ALIAS,
        &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"kind":"person","slug":slug,"picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    s.hub_ok(A, "Unpinned One", None, "t").unwrap();
    s.hub_ok(A_ALIAS, "Unpinned Two", None, "t").unwrap();

    let (mut env_a, _, _) = signed_envelope(A, A_ID, "Public A", "2026-12-20T00:00:01.000Z", 101);
    env_a["route_facts"]["settled"] = json!(true);
    assert!(admit(&s, A, env_a.clone()));
    assert!(!admit(&s, A_ALIAS, env_a));

    let d1 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(
        !d1.complete,
        "unmerged duplicate self-asserted UUIDs cannot certify completeness"
    );
    assert_eq!(
        d1.routes.len(),
        2,
        "unpinned endpoints self-asserting the same UUID must stay separate"
    );
    assert!(d1.routes.iter().all(|r| r.key.starts_with("observed:")));
    assert!(d1
        .routes
        .iter()
        .all(|r| !r.key.contains("a.invalid") && !r.key.contains("a-alias")));

    // Removing A leaves A's historical copy with its recorded public name, NOT A_ALIAS's name.
    s.remove_hub(A).unwrap();
    let d1_removed = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d1_removed.routes.len(), 2);
    let hist = d1_removed
        .routes
        .iter()
        .find(|r| r.historical)
        .expect("removed unpinned hub stays historical");
    assert_eq!(hist.name, "Public A");

    // Subcase 2: Verified carried fact for B_ID must NOT reuse the local name
    // of an unconfirmed URL claiming B_ID after the enrolled URL was removed.
    let s2 = Store::open_in_memory().unwrap();
    setup(&s2);
    s2.hub_ok(A, "Public", None, "t").unwrap();
    s2.hub_ok(B, "Enrolled Office", None, "t").unwrap();
    let (mut env_a2, fact_a2, pk_a2) =
        signed_envelope(A, A_ID, "Public", "2026-12-20T00:00:01.000Z", 102);
    let (fact_b2, pk_b2) = signed_fact(B_ID, "Office Public", "2026-12-20T00:00:02.000Z", 103);
    assert!(s2.pin_route_key(A, A_ID, "1", &pk_a2).unwrap());
    assert!(s2.pin_route_key(B, B_ID, "1", &pk_b2).unwrap());
    s2.remove_hub(B).unwrap();
    s2.add_hub(A_ALIAS, "t").unwrap();
    s2.set_hub_feeds(A_ALIAS, Some(B_ID), false, None).unwrap();
    s2.hub_ok(A_ALIAS, "Spoof Local Name", None, "t").unwrap();

    env_a2["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a2, fact_b2]
    });
    assert!(admit(&s2, A, env_a2));
    let d2 = s2.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d2.routes.len(), 2);
    assert_eq!(d2.routes[1].verification, DeliveryVerification::Verified);
    assert_eq!(
        d2.routes[1].name, "Office Public",
        "unconfirmed local hub claiming B_ID cannot hijack verified carried route name"
    );

    // Subcase 3: Legacy multi-holder message must NOT merge two unpinned URLs
    // merely self-asserting the same hub_id.
    let s3 = Store::open_in_memory().unwrap();
    s3.add_hub(LEGACY_A, "t").unwrap();
    s3.add_hub(LEGACY_B, "t").unwrap();
    s3.set_hub_feeds(LEGACY_A, Some(A_ID), false, None).unwrap();
    s3.set_hub_feeds(LEGACY_B, Some(A_ID), false, None).unwrap();
    s3.hub_ok(LEGACY_A, "Legacy One", None, "t").unwrap();
    s3.hub_ok(LEGACY_B, "Legacy Two", None, "t").unwrap();
    let e = Envelope {
        id: "leg-unpinned".into(),
        from: THEM.into(),
        to: ME.into(),
        body: "hi".into(),
        kind: None,
        thread_id: None,
        sent_at: Some("2026-12-20T00:00:00Z".into()),
        received_at: "2026-12-20T00:00:05Z".into(),
        reply_to: None,
        attachments: vec![],
        meta: None,
    };
    assert!(s3.insert_incoming(LEGACY_A, &e, "t1").unwrap());
    assert!(!s3.insert_incoming(LEGACY_B, &e, "t2").unwrap());
    let d3 = s3
        .message("leg-unpinned")
        .unwrap()
        .unwrap()
        .delivery
        .unwrap();
    assert!(d3.legacy && !d3.complete);
    assert_eq!(
        d3.routes.len(),
        2,
        "legacy fallback must not merge unpinned URLs sharing self-asserted hub_id"
    );
    assert!(d3
        .routes
        .iter()
        .all(|r| r.key.starts_with("local:") && r.hub_id.is_none()));
}

#[test]
fn routes_info_observe_route_keys_status_tracks_rotation_and_suspension_changes() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let pair1 = Ed25519KeyPair::from_seed_unchecked(&[111; 32]).unwrap();
    let pair2 = Ed25519KeyPair::from_seed_unchecked(&[112; 32]).unwrap();
    let pk1 = URL_SAFE_NO_PAD.encode(pair1.public_key().as_ref());
    let pk2 = URL_SAFE_NO_PAD.encode(pair2.public_key().as_ref());
    let endorse_input = json!(["mailhub/rotation/v1", A_ID, "1", "2", pk2]);
    let endorse = URL_SAFE_NO_PAD.encode(
        pair1
            .sign(&orgtree_mailhub_routing::wire::canonical(&endorse_input).unwrap())
            .as_ref(),
    );
    assert!(s.pin_route_key(A, A_ID, "1", &pk1).unwrap());

    let h1: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": pk1}],
        "route_key": {"version": "1", "public_key": pk1}
    }))
    .unwrap();
    let obs_steady = s.observe_route_keys_status(A, &h1).unwrap();
    assert!(obs_steady.verified);
    assert!(
        !obs_steady.trust_changed,
        "steady state does not emit refresh"
    );

    let h2: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Public",
        "hub_id": A_ID,
        "route_keys": [
            {"version": "1", "public_key": pk1},
            {"version": "2", "public_key": pk2, "previous": "1", "endorsement": endorse}
        ],
        "route_key": {"version": "2", "public_key": pk2}
    }))
    .unwrap();
    let obs_rot = s.observe_route_keys_status(A, &h2).unwrap();
    assert!(obs_rot.verified);
    assert!(
        obs_rot.trust_changed,
        "key rotation signals open Info refresh"
    );

    let obs_rot_steady = s.observe_route_keys_status(A, &h2).unwrap();
    assert!(obs_rot_steady.verified);
    assert!(!obs_rot_steady.trust_changed);

    let h_bad: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}],
        "route_key": {"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}
    }))
    .unwrap();
    let obs_susp = s.observe_route_keys_status(A, &h_bad).unwrap();
    assert!(!obs_susp.verified);
    assert!(
        obs_susp.trust_changed,
        "suspension signals open Info refresh"
    );

    let obs_susp_again = s.observe_route_keys_status(A, &h_bad).unwrap();
    assert!(!obs_susp_again.verified);
    assert!(
        !obs_susp_again.trust_changed,
        "already-suspended endpoint does not re-emit refresh on later polls"
    );
}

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

fn add_routed_hub(s: &Store, url: &str, uuid: &str, added_at: &str) {
    s.add_hub(url, added_at).unwrap();
    s.set_hub_feeds(url, Some(uuid), false, None).unwrap();
    s.set_roster(
        url,
        &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"kind":"person","slug":slug,"picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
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
    // Distinct enrollment times: A is added earlier than A_ALIAS even though
    // A_ALIAS ("https://a-alias.invalid") sorts before A ("https://a.invalid").
    // Both share the same initial observation time so enrollment order selects A.
    add_routed_hub(&s, A, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s, A_ALIAS, A_ID, "2026-12-20T00:00:02Z");
    s.hub_ok(A, "Office Primary", None, "2026-12-20T00:00:02Z")
        .unwrap();
    s.hub_ok(A_ALIAS, "Office Alias", None, "2026-12-20T00:00:02Z")
        .unwrap();

    let (mut env_a, _, pk_a) =
        signed_envelope(A, A_ID, "Office Public", "2026-12-20T00:00:01.000Z", 41);
    env_a["route_facts"]["settled"] = json!(true);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    // Admitting A_ALIAS first still resolves A's enrolled name on equal observation time.
    assert!(admit(&s, A_ALIAS, env_a.clone()));
    let d0 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d0.complete);
    assert_eq!(d0.routes.len(), 1);
    assert_eq!(d0.routes[0].name, "Office Primary");
    assert!(!d0.routes[0].historical);

    assert!(!admit(&s, A, env_a));
    let d1 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d1.complete);
    assert_eq!(
        d1.routes.len(),
        1,
        "alias URLs sharing one UUID merge to one row"
    );
    assert_eq!(d1.routes[0].name, "Office Primary");
    assert!(!d1.routes[0].historical);

    // A fresher verified rename on the secondary alias reflects immediately
    // rather than being hidden by stale text on the earlier-enrolled alias.
    s.hub_ok(
        A_ALIAS,
        "Office Secondary Refreshed",
        None,
        "2026-12-20T00:00:03Z",
    )
    .unwrap();
    let d_sec = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d_sec.routes[0].name, "Office Secondary Refreshed");

    // A still newer rename on the primary alias reflects immediately on read.
    s.hub_ok(A, "Office Renamed", None, "2026-12-20T00:00:04Z")
        .unwrap();
    let d2 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d2.routes[0].name, "Office Renamed");

    // Disabling the fresher primary alias yields to the remaining enabled
    // enrolled alias; re-enabling restores the fresher enabled alias.
    s.set_hub_enabled(A, false).unwrap();
    let d_dis = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d_dis.routes[0].name, "Office Secondary Refreshed");
    s.set_hub_enabled(A, true).unwrap();
    let d_en = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d_en.routes[0].name, "Office Renamed");

    // Removing the primary alias falls back to the remaining verified enrolled alias.
    s.remove_hub(A).unwrap();
    let d_rem_a = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d_rem_a.routes.len(), 1);
    assert_eq!(d_rem_a.routes[0].name, "Office Secondary Refreshed");
    assert_eq!(
        d_rem_a.routes[0].verification,
        DeliveryVerification::Verified
    );
    assert!(!d_rem_a.routes[0].historical);
    assert_eq!(d_rem_a.routes[0].outcome, None);

    // Removing the last local alias preserves the historical accepted route using its recorded public name.
    s.remove_hub(A_ALIAS).unwrap();
    let d3 = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d3.routes.len(), 1);
    assert_eq!(d3.routes[0].name, "Office Public");
    assert_eq!(d3.routes[0].verification, DeliveryVerification::Verified);
    assert!(d3.routes[0].historical);
    assert_eq!(d3.routes[0].outcome, None, "hub removal is not an unsend");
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
    let (env_b2, fact_b2, pk_b2) =
        signed_envelope(B, B_ID, "Office Real", "2026-12-20T00:00:02.000Z", 95);
    assert!(s2.pin_route_key(A, A_ID, "1", &pk_a2).unwrap());
    assert!(s2.pin_route_key(B, B_ID, "1", &pk_b2).unwrap());

    let mut conflicting_b = fact_b2;
    conflicting_b["name"] = json!("Office Tampered");
    env_a2["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a2, conflicting_b],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(admit(&s2, B, env_b2));
    // Drop B's pin so Hub B stands as a pre-existing unpinned Observed direct holder.
    s2.with(|c| {
        c.execute("DELETE FROM route_endpoints WHERE hub=?", [B])?;
        c.execute("DELETE FROM route_trust WHERE uuid=?", [B_ID])?;
        c.execute("DELETE FROM route_keys WHERE uuid=?", [B_ID])?;
        Ok(())
    })
    .unwrap();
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

    let (mut env_a, _, pk_a) = signed_envelope(A, A_ID, "Public A", "2026-12-20T00:00:01.000Z", 101);
    env_a["route_facts"]["settled"] = json!(true);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s, A, env_a.clone()));
    assert!(!admit(&s, A_ALIAS, env_a));
    // Drop pins to simulate pre-existing unpinned historical copies from two URLs.
    s.with(|c| {
        c.execute_batch(
            "DELETE FROM route_endpoints; DELETE FROM route_trust; DELETE FROM route_keys;",
        )
    })
    .unwrap();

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

#[test]
fn routes_info_enforces_source_continuity_while_preserving_verified_and_healthy_routes() {
    let bad_health_a: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}],
        "route_key": {"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}
    }))
    .unwrap();

    // Subcase 1: Suspended pinned Hub A cannot inject unverified carried routes
    // or partial-unsend outcomes onto healthy pinned Hub B (subset or direct),
    // while independently verified facts and healthy Hub B's trusted manifest stay intact.
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.hub_ok(A, "Public", None, "t").unwrap();
    s.hub_ok(B, "Office", None, "t").unwrap();
    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Public Default", "2026-12-20T00:00:01.000Z", 121);
    let (env_b, fact_b, pk_b) =
        signed_envelope(B, B_ID, "Office Public", "2026-12-20T00:00:02.000Z", 122);
    let (fact_c, _) = signed_fact(C_ID, "Smuggled", "2026-12-20T00:00:03.000Z", 123);
    let (fact_c_legit, _) = signed_fact(C_ID, "Trusted Sibling", "2026-12-20T00:00:03.000Z", 124);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    env_a["route_facts"] = json!({
        "generation": "3",
        "settled": true,
        "facts": [fact_a.clone(), fact_b.clone(), fact_c.clone()],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(admit(&s, A, env_a));

    // Before suspension, trusted healthy Hub A's settled manifest applies normally.
    let d_healthy = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_healthy.complete);
    assert!(d_healthy.partial_unsend);
    assert_eq!(d_healthy.routes.len(), 3);
    assert_eq!(
        d_healthy.routes[1].outcome,
        Some(DeliveryOutcome::Cancelled)
    );
    assert_eq!(
        d_healthy.routes[2].verification,
        DeliveryVerification::Reported
    );

    // Unexpected key change suspends Hub A.
    let obs_susp = s.observe_route_keys_status(A, &bad_health_a).unwrap();
    assert!(!obs_susp.verified && obs_susp.trust_changed);

    // Subset view: independently verified Hub B survives with local name and no
    // spoofed cancel outcome; unverified Hub C and completeness are dropped.
    let d_sub = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_sub.complete);
    assert!(!d_sub.partial_unsend);
    assert_eq!(d_sub.routes.len(), 2);
    assert_eq!(d_sub.routes[0].hub_id.as_deref(), Some(A_ID));
    assert_eq!(
        d_sub.routes[0].verification,
        DeliveryVerification::Suspended
    );
    assert!(d_sub.routes[0].direct);
    assert_eq!(d_sub.routes[0].outcome, None);
    assert!(d_sub.routes[0].key.starts_with("suspended:"));
    assert_eq!(d_sub.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(d_sub.routes[1].verification, DeliveryVerification::Verified);
    assert!(!d_sub.routes[1].direct);
    assert_eq!(d_sub.routes[1].name, "Office");
    assert_eq!(d_sub.routes[1].outcome, None);

    // Dual-hub view: healthy direct Hub B stays clean alongside suspended Hub A.
    assert!(!admit(&s, B, env_b.clone()));
    let d_dual = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_dual.complete);
    assert!(!d_dual.partial_unsend);
    assert_eq!(d_dual.routes.len(), 2);
    assert_eq!(d_dual.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(
        d_dual.routes[1].verification,
        DeliveryVerification::Verified
    );
    assert!(d_dual.routes[1].direct);
    assert_eq!(d_dual.routes[1].name, "Office");
    assert_eq!(d_dual.routes[1].outcome, None);

    // Healthy continuous Hub B's own trusted manifest still admits sibling routes and outcomes.
    let mut env_b_gen2 = env_b;
    env_b_gen2["route_facts"] = json!({
        "generation": "2",
        "settled": false,
        "facts": [fact_a.clone(), fact_b.clone(), fact_c_legit],
        "outcomes": [{"hub_id": A_ID, "state": "pending"}]
    });
    assert!(!admit(&s, B, env_b_gen2));
    let d_b_trusted = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_b_trusted.complete);
    assert!(d_b_trusted.partial_unsend);
    assert_eq!(d_b_trusted.routes.len(), 3);
    assert_eq!(
        d_b_trusted.routes[0].outcome,
        Some(DeliveryOutcome::Pending)
    );
    assert_eq!(
        d_b_trusted.routes[1].outcome,
        Some(DeliveryOutcome::Present)
    );
    assert_eq!(d_b_trusted.routes[2].name, "Trusted Sibling");
    assert_eq!(
        d_b_trusted.routes[2].verification,
        DeliveryVerification::Reported
    );
    assert_eq!(
        d_b_trusted.routes[2].outcome,
        Some(DeliveryOutcome::Present)
    );

    // Subcase 2: Unconfirmed alias after re-confirming another alias (`suspended=0`,
    // `confirmed=0`) cannot inject carried routes, outcomes, or completeness.
    let s2 = Store::open_in_memory().unwrap();
    setup(&s2);
    s2.add_hub(A_ALIAS, "t").unwrap();
    s2.set_hub_feeds(A_ALIAS, Some(A_ID), false, None).unwrap();
    s2.set_roster(
        A_ALIAS,
        &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"kind":"person","slug":slug,"picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
    s2.hub_ok(A, "Public Local", None, "t").unwrap();
    s2.hub_ok(A_ALIAS, "Alias Local", None, "t").unwrap();
    s2.hub_ok(B, "Office", None, "t").unwrap();
    assert!(s2.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s2.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(s2.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    let (mut env_alias, _, _) = signed_envelope(
        A_ALIAS,
        A_ID,
        "Public Default",
        "2026-12-20T00:00:01.000Z",
        121,
    );
    env_alias["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a.clone(), fact_b.clone(), fact_c.clone()],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(admit(&s2, A_ALIAS, env_alias));

    // Suspend A_ID, then re-confirm only A so A_ALIAS stays confirmed=0.
    assert!(!s2.observe_route_keys(A, &bad_health_a).unwrap());
    assert!(s2.pin_route_key(A, A_ID, "1", &pk_a).unwrap());

    let d_unconf = s2.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(
        !d_unconf.complete,
        "unconfirmed alias cannot certify completeness"
    );
    assert!(
        !d_unconf.partial_unsend,
        "unconfirmed alias cannot inject outcomes"
    );
    assert_eq!(d_unconf.routes.len(), 2);
    assert!(d_unconf.routes[0].key.starts_with("observed:"));
    assert_eq!(
        d_unconf.routes[0].verification,
        DeliveryVerification::Verified
    );
    assert_eq!(d_unconf.routes[0].name, "Public Default");
    assert_eq!(d_unconf.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(
        d_unconf.routes[1].verification,
        DeliveryVerification::Verified
    );
    assert_eq!(d_unconf.routes[1].name, "Office");
    assert_eq!(d_unconf.routes[1].outcome, None);

    // Re-confirming A_ALIAS restores full continuity at read time.
    assert!(s2.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    let d_reconf = s2.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_reconf.complete);
    assert!(d_reconf.partial_unsend);
    assert_eq!(d_reconf.routes.len(), 3);
    assert_eq!(d_reconf.routes[0].key, A_ID);
    assert_eq!(d_reconf.routes[1].outcome, Some(DeliveryOutcome::Cancelled));

    // Subcase 3: Key-required unpinned endpoint (`route.keys_required.<hub>`)
    // loses manifest authority on first key advertisement until pinned, while
    // preserving direct Observed and independently Verified routes.
    let s3 = Store::open_in_memory().unwrap();
    setup(&s3);
    s3.hub_ok(A, "Public", None, "t").unwrap();
    s3.hub_ok(B, "Office", None, "t").unwrap();
    assert!(s3.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    let (mut env_a3, _, _) =
        signed_envelope(A, A_ID, "Public Default", "2026-12-20T00:00:01.000Z", 121);
    env_a3["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a.clone(), fact_b.clone(), fact_c.clone()],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(s3.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s3, A, env_a3));
    // Clear A's pin to represent a historical copy admitted before key advertisement.
    s3.with(|c| {
        c.execute("DELETE FROM route_endpoints WHERE hub=?", [A])?;
        c.execute("DELETE FROM route_trust WHERE uuid=?", [A_ID])?;
        c.execute("DELETE FROM route_keys WHERE uuid=?", [A_ID])?;
        Ok(())
    })
    .unwrap();

    let h_keys_a: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": pk_a}],
        "route_key": {"version": "1", "public_key": pk_a}
    }))
    .unwrap();
    let obs_lock = s3.observe_route_keys_status(A, &h_keys_a).unwrap();
    assert!(!obs_lock.verified && obs_lock.trust_changed);
    let obs_lock_again = s3.observe_route_keys_status(A, &h_keys_a).unwrap();
    assert!(!obs_lock_again.verified && !obs_lock_again.trust_changed);

    let d_keys_req = s3.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_keys_req.complete);
    assert!(!d_keys_req.partial_unsend);
    assert_eq!(d_keys_req.routes.len(), 2);
    assert_eq!(
        d_keys_req.routes[0].verification,
        DeliveryVerification::Observed
    );
    assert!(d_keys_req.routes[0].direct);
    assert_eq!(d_keys_req.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(
        d_keys_req.routes[1].verification,
        DeliveryVerification::Verified
    );
    assert_eq!(d_keys_req.routes[1].name, "Office");
    assert_eq!(d_keys_req.routes[1].outcome, None);

    assert!(s3.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    let d_pinned = s3.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_pinned.complete);
    assert!(d_pinned.partial_unsend);
    assert_eq!(d_pinned.routes.len(), 3);
    assert_eq!(
        d_pinned.routes[0].verification,
        DeliveryVerification::Verified
    );
    assert_eq!(d_pinned.routes[0].key, A_ID);

    // Subcase 4: Enrolled source whose own_fact is unverified (e.g. unknown key
    // version admitted before pinning) cannot certify completeness or inject
    // unverified siblings/outcomes, while preserving Observed A and Verified B.
    let s4 = Store::open_in_memory().unwrap();
    setup(&s4);
    s4.hub_ok(A, "Public", None, "t").unwrap();
    s4.hub_ok(B, "Office", None, "t").unwrap();
    assert!(s4.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    let mut fact_a_v99 = fact_a.clone();
    fact_a_v99["key_version"] = json!("99");
    let mut env_a_valid = copy(A);
    env_a_valid["received_at"] = json!("2026-12-20T00:00:01.000Z");
    env_a_valid["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, fact_b.clone(), fact_c.clone()],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(s4.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s4, A, env_a_valid));
    // Rewrite stored own_fact/manifest to an unverified historical key_version "99".
    let manifest_v99 = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a_v99, fact_b, fact_c],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    s4.with(|c| {
        c.execute(
            "UPDATE route_copies SET fact=?, manifest=? WHERE id='m1' AND hub=?",
            params![
                manifest_v99["facts"][0].to_string(),
                manifest_v99.to_string(),
                A
            ],
        )
    })
    .unwrap();

    let d_v99 = s4.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_v99.complete);
    assert!(!d_v99.partial_unsend);
    assert_eq!(d_v99.routes.len(), 2);
    assert_eq!(d_v99.routes[0].key, A_ID);
    assert_eq!(d_v99.routes[0].verification, DeliveryVerification::Observed);
    assert_eq!(d_v99.routes[1].hub_id.as_deref(), Some(B_ID));
    assert_eq!(d_v99.routes[1].verification, DeliveryVerification::Verified);
    assert_eq!(d_v99.routes[1].name, "Office");
    assert_eq!(d_v99.routes[1].outcome, None);

    // Subcase 5: Genuine legacy view stays intact (legacy=true, complete=false)
    // even when a hub's route key is suspended.
    let s5 = Store::open_in_memory().unwrap();
    s5.add_hub(LEGACY_A, "t").unwrap();
    s5.set_hub_feeds(LEGACY_A, Some(A_ID), false, None).unwrap();
    s5.hub_ok(LEGACY_A, "Legacy One", None, "t").unwrap();
    assert!(s5.pin_route_key(LEGACY_A, A_ID, "1", &pk_a).unwrap());
    let legacy_env = Envelope {
        id: "leg-susp".into(),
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
    assert!(s5.insert_incoming(LEGACY_A, &legacy_env, "t1").unwrap());
    let obs_leg_susp = s5
        .observe_route_keys_status(LEGACY_A, &bad_health_a)
        .unwrap();
    assert!(!obs_leg_susp.verified && obs_leg_susp.trust_changed);

    let d_leg = s5.message("leg-susp").unwrap().unwrap().delivery.unwrap();
    assert!(d_leg.legacy && !d_leg.complete && !d_leg.partial_unsend);
    assert_eq!(d_leg.routes.len(), 1);
    assert_eq!(d_leg.routes[0].verification, DeliveryVerification::Legacy);
    assert_eq!(d_leg.routes[0].name, "Legacy One");
    assert!(d_leg.routes[0].key.starts_with("local:"));
    assert!(d_leg.routes[0].hub_id.is_none());
}

#[test]
fn routes_info_alias_name_priority_equal_time_unconfirmed_and_order_independence() {
    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Office Public", "2026-12-20T00:00:01.000Z", 141);
    env_a["route_facts"]["settled"] = json!(true);
    let (mut env_b, fact_b, pk_b) =
        signed_envelope(B, B_ID, "Office B Public", "2026-12-20T00:00:02.000Z", 142);
    let (fact_c, _) = signed_fact(C_ID, "Smuggled Sibling", "2026-12-20T00:00:03.000Z", 143);

    // Subcase 1: Equal enrollment time breaks ties deterministically by URL ASC
    // ("https://a-alias.invalid" < "https://a.invalid") across direct-single,
    // direct-both (either admit order), and carried-verified views, while an
    // enabled alias still beats a disabled one regardless of URL order.
    let s_direct_a = Store::open_in_memory().unwrap();
    add_routed_hub(&s_direct_a, A, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s_direct_a, A_ALIAS, A_ID, "2026-12-20T00:00:01Z");
    s_direct_a
        .hub_ok(A, "Office Primary", None, "2026-12-20T00:00:01Z")
        .unwrap();
    s_direct_a
        .hub_ok(A_ALIAS, "Office Alias", None, "2026-12-20T00:00:01Z")
        .unwrap();
    assert!(s_direct_a.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s_direct_a.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s_direct_a, A, env_a.clone()));
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias",
        "single direct copy on A uses deterministic equal-time URL tie-break"
    );
    assert!(!admit(&s_direct_a, A_ALIAS, env_a.clone()));
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias"
    );

    let s_rev = Store::open_in_memory().unwrap();
    add_routed_hub(&s_rev, A_ALIAS, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s_rev, A, A_ID, "2026-12-20T00:00:01Z");
    s_rev
        .hub_ok(A, "Office Primary", None, "2026-12-20T00:00:01Z")
        .unwrap();
    s_rev
        .hub_ok(A_ALIAS, "Office Alias", None, "2026-12-20T00:00:01Z")
        .unwrap();
    assert!(s_rev.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s_rev.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(admit(&s_rev, A_ALIAS, env_a.clone()));
    assert!(!admit(&s_rev, A, env_a.clone()));
    assert_eq!(
        s_rev
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias"
    );

    let s_carried = Store::open_in_memory().unwrap();
    add_routed_hub(&s_carried, A, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s_carried, A_ALIAS, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s_carried, B, B_ID, "2026-12-20T00:00:02Z");
    s_carried
        .hub_ok(A, "Office Primary", None, "2026-12-20T00:00:01Z")
        .unwrap();
    s_carried
        .hub_ok(A_ALIAS, "Office Alias", None, "2026-12-20T00:00:01Z")
        .unwrap();
    s_carried
        .hub_ok(B, "Office B", None, "2026-12-20T00:00:02Z")
        .unwrap();
    assert!(s_carried.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s_carried.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(s_carried.pin_route_key(B, B_ID, "1", &pk_b).unwrap());
    env_b["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a.clone(), fact_b.clone()]
    });
    assert!(admit(&s_carried, B, env_b));
    let d_car = s_carried.message("m1").unwrap().unwrap().delivery.unwrap();
    assert_eq!(d_car.routes[0].hub_id.as_deref(), Some(A_ID));
    assert_eq!(d_car.routes[0].verification, DeliveryVerification::Verified);
    assert_eq!(d_car.routes[0].name, "Office Alias");

    // General enabled-hub priority overrides observation recency and URL order;
    // a fresher valid local name overrides equal enrollment/URL order, while a
    // newer invalid/empty local name is skipped rather than hiding valid text.
    s_direct_a
        .hub_ok(A, "Office Primary Fresh", None, "2026-12-20T00:00:02Z")
        .unwrap();
    s_carried
        .hub_ok(A, "Office Primary Fresh", None, "2026-12-20T00:00:02Z")
        .unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Fresh"
    );
    assert_eq!(
        s_carried
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Fresh"
    );
    s_direct_a
        .hub_ok(
            A_ALIAS,
            "https://spoof.invalid",
            None,
            "2026-12-20T00:00:03Z",
        )
        .unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Fresh",
        "invalid URL-like local name does not hide another alias's valid name"
    );
    s_direct_a
        .hub_ok(A_ALIAS, "   ", None, "2026-12-20T00:00:04Z")
        .unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Fresh",
        "blank local name does not hide another alias's valid name"
    );
    s_direct_a
        .hub_ok(A_ALIAS, "Office Alias Fresh", None, "2026-12-20T00:00:05Z")
        .unwrap();
    s_carried
        .hub_ok(A_ALIAS, "Office Alias Fresh", None, "2026-12-20T00:00:05Z")
        .unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias Fresh"
    );
    assert_eq!(
        s_carried
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias Fresh"
    );
    // Enabled beats disabled even when the disabled alias has a newer observation and smaller URL.
    s_direct_a.set_hub_enabled(A_ALIAS, false).unwrap();
    s_carried.set_hub_enabled(A_ALIAS, false).unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Fresh"
    );
    assert_eq!(
        s_carried
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Fresh"
    );
    // With both disabled, fresher valid observation wins; equal times fall back to URL ASC.
    s_direct_a.set_hub_enabled(A, false).unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias Fresh"
    );
    s_direct_a
        .hub_ok(A, "Office Primary Fresh", None, "2026-12-20T00:00:05Z")
        .unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias Fresh"
    );
    s_direct_a
        .hub_ok(A, "Office Primary Newest", None, "2026-12-20T00:00:06Z")
        .unwrap();
    assert_eq!(
        s_direct_a
            .message("m1")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Primary Newest"
    );

    // Subcase 2: Enrolled legacy merge also follows the verified display precedence
    // (enabled -> latest valid observation -> added_at ASC -> url ASC) rather than
    // message_hubs URL order.
    let s_leg = Store::open_in_memory().unwrap();
    add_routed_hub(&s_leg, A, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s_leg, A_ALIAS, A_ID, "2026-12-20T00:00:02Z");
    s_leg
        .hub_ok(A, "Office Primary", None, "2026-12-20T00:00:02Z")
        .unwrap();
    s_leg
        .hub_ok(A_ALIAS, "Office Alias", None, "2026-12-20T00:00:02Z")
        .unwrap();
    assert!(s_leg.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s_leg.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    let leg_env = Envelope {
        id: "leg-enrolled-alias".into(),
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
    assert!(s_leg.insert_incoming(A_ALIAS, &leg_env, "t1").unwrap());
    assert!(!s_leg.insert_incoming(A, &leg_env, "t2").unwrap());
    let d_leg1 = s_leg
        .message("leg-enrolled-alias")
        .unwrap()
        .unwrap()
        .delivery
        .unwrap();
    assert!(d_leg1.legacy && !d_leg1.complete);
    assert_eq!(d_leg1.routes.len(), 1);
    assert_eq!(d_leg1.routes[0].key, A_ID);
    assert_eq!(d_leg1.routes[0].hub_id.as_deref(), Some(A_ID));
    assert_eq!(d_leg1.routes[0].name, "Office Primary");
    s_leg
        .hub_ok(A_ALIAS, "Office Alias Fresh", None, "2026-12-20T00:00:03Z")
        .unwrap();
    assert_eq!(
        s_leg
            .message("leg-enrolled-alias")
            .unwrap()
            .unwrap()
            .delivery
            .unwrap()
            .routes[0]
            .name,
        "Office Alias Fresh"
    );
    s_leg.set_hub_enabled(A_ALIAS, false).unwrap();
    let d_leg2 = s_leg
        .message("leg-enrolled-alias")
        .unwrap()
        .unwrap()
        .delivery
        .unwrap();
    assert_eq!(d_leg2.routes[0].name, "Office Primary");

    // Subcase 3: An unconfirmed alias with newer observation, earlier added_at,
    // and smaller URL never hijacks an enrolled alias's name (neither before
    // initial pinning nor when left confirmed=0 after suspension + partial re-pin),
    // while preserving source-continuity gating on carried siblings and outcomes.
    let s_unc = Store::open_in_memory().unwrap();
    add_routed_hub(&s_unc, A_ALIAS, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s_unc, A, A_ID, "2026-12-20T00:00:02Z");
    add_routed_hub(&s_unc, B, B_ID, "2026-12-20T00:00:03Z");
    s_unc
        .hub_ok(
            A_ALIAS,
            "Early Fresh Unconfirmed Alias",
            None,
            "2026-12-20T00:00:05Z",
        )
        .unwrap();
    s_unc
        .hub_ok(A, "Later Confirmed Primary", None, "2026-12-20T00:00:02Z")
        .unwrap();
    s_unc
        .hub_ok(B, "Office B", None, "2026-12-20T00:00:03Z")
        .unwrap();
    assert!(s_unc.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s_unc.pin_route_key(B, B_ID, "1", &pk_b).unwrap());
    assert!(admit(&s_unc, A, env_a.clone()));
    let d_only_a_pinned = s_unc.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_only_a_pinned.complete);
    assert_eq!(d_only_a_pinned.routes.len(), 1);
    assert_eq!(d_only_a_pinned.routes[0].key, A_ID);
    assert_eq!(d_only_a_pinned.routes[0].name, "Later Confirmed Primary");

    // Pinning A_ALIAS enrolls it; its fresher observation and earlier added_at now win.
    assert!(s_unc.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    let mut env_alias = env_a;
    env_alias["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, fact_b, fact_c],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    assert!(!admit(&s_unc, A_ALIAS, env_alias));
    let d_both_pinned = s_unc.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_both_pinned.complete);
    assert!(d_both_pinned.partial_unsend);
    assert_eq!(d_both_pinned.routes.len(), 3);
    assert_eq!(d_both_pinned.routes[0].key, A_ID);
    assert_eq!(
        d_both_pinned.routes[0].name,
        "Early Fresh Unconfirmed Alias"
    );

    // Suspend A_ID, then re-confirm only A so A_ALIAS stays confirmed=0.
    let bad_health_a: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Office Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}],
        "route_key": {"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}
    }))
    .unwrap();
    assert!(!s_unc.observe_route_keys(A, &bad_health_a).unwrap());
    assert!(s_unc.pin_route_key(A, A_ID, "1", &pk_a).unwrap());

    let d_partial_repin = s_unc.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(
        !d_partial_repin.complete,
        "unconfirmed alias cannot certify completeness"
    );
    assert!(
        !d_partial_repin.partial_unsend,
        "unconfirmed alias cannot inject outcomes"
    );
    assert_eq!(d_partial_repin.routes.len(), 3);
    assert_eq!(d_partial_repin.routes[0].key, A_ID);
    assert_eq!(d_partial_repin.routes[0].name, "Later Confirmed Primary");
    assert_eq!(
        d_partial_repin.routes[0].verification,
        DeliveryVerification::Verified
    );
    assert!(d_partial_repin.routes[1].key.starts_with("observed:"));
    assert_eq!(d_partial_repin.routes[1].name, "Office Public");
    assert_eq!(
        d_partial_repin.routes[1].verification,
        DeliveryVerification::Verified
    );
    assert_eq!(d_partial_repin.routes[2].hub_id.as_deref(), Some(B_ID));
    assert_eq!(d_partial_repin.routes[2].name, "Office B");
    assert_eq!(d_partial_repin.routes[2].outcome, None);

    // Re-confirming A_ALIAS restores merging, priority, and continuity.
    assert!(s_unc.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    let d_restored = s_unc.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_restored.complete);
    assert!(d_restored.partial_unsend);
    assert_eq!(d_restored.routes.len(), 3);
    assert_eq!(d_restored.routes[0].key, A_ID);
    assert_eq!(d_restored.routes[0].name, "Early Fresh Unconfirmed Alias");
    assert_eq!(
        d_restored.routes[1].outcome,
        Some(DeliveryOutcome::Cancelled)
    );
}

#[test]
fn routes_info_removed_alias_display_grouping_preserves_isolation_provenance_and_reconfirmation() {
    let (mut env_unsettled, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Office Public", "2026-12-20T00:00:01.000Z", 151);
    env_unsettled["route_facts"] = json!({
        "generation": "1",
        "settled": false,
        "facts": [fact_a.clone()]
    });
    let (fact_b, pk_b) = signed_fact(B_ID, "Office B Public", "2026-12-20T00:00:02.000Z", 152);
    let (fact_c, _) = signed_fact(C_ID, "Reported Sibling", "2026-12-20T00:00:03.000Z", 153);
    let mut env_rich = env_unsettled.clone();
    env_rich["route_facts"] = json!({
        "generation": "2",
        "settled": true,
        "facts": [fact_a, fact_b, fact_c],
        "outcomes": [{"hub_id": B_ID, "state": "cancelled"}]
    });
    let bad_health_a: crate::hub::Health = serde_json::from_value(json!({
        "ok": true,
        "name": "Office Public",
        "hub_id": A_ID,
        "route_keys": [{"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}],
        "route_key": {"version": "1", "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}
    }))
    .unwrap();

    // Exercise all combinations of observation order (A then A_ALIAS vs A_ALIAS
    // then A) and which alias is removed first (lexically second A vs lexically
    // first A_ALIAS, which is visited first in `route_copies` ORDER BY).
    for (admit_first, admit_second, remove_first, keep_live, removed_name, live_name) in [
        (A, A_ALIAS, A, A_ALIAS, "Primary Fresh", "Alias Live"),
        (A_ALIAS, A, A, A_ALIAS, "Primary Fresh", "Alias Live"),
        (A, A_ALIAS, A_ALIAS, A, "Alias Fresh", "Primary Live"),
        (A_ALIAS, A, A_ALIAS, A, "Alias Fresh", "Primary Live"),
    ] {
        let s = Store::open_in_memory().unwrap();
        add_routed_hub(&s, A, A_ID, "2026-12-20T00:00:01Z");
        add_routed_hub(&s, A_ALIAS, A_ID, "2026-12-20T00:00:02Z");
        add_routed_hub(&s, B, B_ID, "2026-12-20T00:00:03Z");
        // Give `remove_first` a fresher local name so only active enrollment can win.
        s.hub_ok(keep_live, live_name, None, "2026-12-20T00:00:04Z")
            .unwrap();
        s.hub_ok(remove_first, removed_name, None, "2026-12-20T00:00:05Z")
            .unwrap();
        s.hub_ok(B, "Office B", None, "2026-12-20T00:00:03Z")
            .unwrap();
        assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
        assert!(s.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
        assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

        let env_for = |u: &str| {
            if u == remove_first {
                env_rich.clone()
            } else {
                env_unsettled.clone()
            }
        };
        assert!(admit(&s, admit_first, env_for(admit_first)));
        assert!(!admit(&s, admit_second, env_for(admit_second)));

        // Baseline: both aliases enrolled; richer manifest is active and continuous.
        let d_base = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(d_base.complete);
        assert!(d_base.partial_unsend);
        assert_eq!(d_base.routes.len(), 3);
        assert_eq!(d_base.routes[0].key, A_ID);
        assert_eq!(d_base.routes[0].name, removed_name);
        assert_eq!(d_base.routes[1].outcome, Some(DeliveryOutcome::Cancelled));

        // 1. Remove `remove_first`: display-only grouping merges absent
        //    `remove_first` with enrolled `keep_live` under canonical `A_ID`,
        //    resolves strictly `keep_live`'s local name, and strips removed
        //    manifest authority (no completeness, outcome, unverified sibling,
        //    endpoint trust, or dispatch).
        s.remove_hub(remove_first).unwrap();
        let d_one_removed = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(
            !d_one_removed.complete,
            "removed alias manifest must not certify completeness"
        );
        assert!(
            !d_one_removed.partial_unsend,
            "removed alias manifest must not supply outcomes"
        );
        assert_eq!(
            d_one_removed.routes.len(),
            2,
            "absent verified alias groups with enrolled alias; unverified sibling dropped"
        );
        assert_eq!(d_one_removed.routes[0].key, A_ID);
        assert_eq!(d_one_removed.routes[0].hub_id.as_deref(), Some(A_ID));
        assert_eq!(d_one_removed.routes[0].name, live_name);
        assert_eq!(
            d_one_removed.routes[0].verification,
            DeliveryVerification::Verified
        );
        assert!(d_one_removed.routes[0].direct);
        assert!(!d_one_removed.routes[0].historical);
        assert_eq!(d_one_removed.routes[0].outcome, None);
        assert_eq!(d_one_removed.routes[1].hub_id.as_deref(), Some(B_ID));
        assert_eq!(d_one_removed.routes[1].name, "Office B");
        assert_eq!(d_one_removed.routes[1].outcome, None);
        assert!(!s
            .with(|c| store_routes::trust::enrolled(c, remove_first, A_ID))
            .unwrap());
        assert_eq!(
            s.delete_instance(remove_first, "m1").unwrap().as_deref(),
            Some("")
        );
        assert!(s.owed_deliveries(remove_first).unwrap().is_empty());
        assert!(s
            .route_page(remove_first, A_ID, ME, "dev1")
            .unwrap()
            .is_none());

        // 2. Re-add `remove_first` UNCONFIRMED with a fresher local name:
        //    it is now active unconfirmed, so it MUST split out as `observed:`,
        //    keep its recorded public name, and supply no name/outcome/complete.
        add_routed_hub(&s, remove_first, A_ID, "2026-12-20T00:00:06Z");
        s.hub_ok(
            remove_first,
            "Readded Unconfirmed Fresh",
            None,
            "2026-12-20T00:00:07Z",
        )
        .unwrap();
        let d_readded_unconf = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(!d_readded_unconf.complete);
        assert!(!d_readded_unconf.partial_unsend);
        assert_eq!(
            d_readded_unconf.routes.len(),
            3,
            "re-added unconfirmed alias must isolate from enrolled alias"
        );
        assert_eq!(d_readded_unconf.routes[0].key, A_ID);
        assert_eq!(d_readded_unconf.routes[0].name, live_name);
        assert!(!d_readded_unconf.routes[0].historical);
        assert!(d_readded_unconf.routes[1].key.starts_with("observed:"));
        assert_eq!(d_readded_unconf.routes[1].hub_id.as_deref(), Some(A_ID));
        assert_eq!(d_readded_unconf.routes[1].name, "Office Public");
        assert_eq!(
            d_readded_unconf.routes[1].verification,
            DeliveryVerification::Verified
        );
        assert!(d_readded_unconf.routes[1].direct);
        assert!(d_readded_unconf.routes[1].historical);
        assert_eq!(d_readded_unconf.routes[2].hub_id.as_deref(), Some(B_ID));
        assert_eq!(d_readded_unconf.routes[2].outcome, None);
        assert!(!s
            .with(|c| store_routes::trust::enrolled(c, remove_first, A_ID))
            .unwrap());
        assert_eq!(
            s.delete_instance(remove_first, "m1").unwrap().as_deref(),
            Some("")
        );

        // 3. Explicit reconfirmation restores canonical grouping, name priority,
        //    and source continuity.
        assert!(s.pin_route_key(remove_first, A_ID, "1", &pk_a).unwrap());
        let d_reconfirmed = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(d_reconfirmed.complete);
        assert!(d_reconfirmed.partial_unsend);
        assert_eq!(d_reconfirmed.routes.len(), 3);
        assert_eq!(d_reconfirmed.routes[0].key, A_ID);
        assert_eq!(d_reconfirmed.routes[0].name, "Readded Unconfirmed Fresh");
        assert!(!d_reconfirmed.routes[0].historical);
        assert_eq!(
            d_reconfirmed.routes[1].outcome,
            Some(DeliveryOutcome::Cancelled)
        );

        // 4. All aliases removed: both absent URLs merge to one canonical
        //    historical Verified route with public fallback name, incomplete,
        //    no removed-manifest outcome or unverified sibling.
        s.remove_hub(keep_live).unwrap();
        s.remove_hub(remove_first).unwrap();
        let d_all_removed = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(!d_all_removed.complete);
        assert!(!d_all_removed.partial_unsend);
        assert_eq!(d_all_removed.routes.len(), 2);
        assert_eq!(d_all_removed.routes[0].key, A_ID);
        assert_eq!(d_all_removed.routes[0].hub_id.as_deref(), Some(A_ID));
        assert_eq!(d_all_removed.routes[0].name, "Office Public");
        assert_eq!(
            d_all_removed.routes[0].verification,
            DeliveryVerification::Verified
        );
        assert!(d_all_removed.routes[0].direct);
        assert!(d_all_removed.routes[0].historical);
        assert_eq!(d_all_removed.routes[0].outcome, None);
        assert_eq!(d_all_removed.routes[1].hub_id.as_deref(), Some(B_ID));
        assert_eq!(d_all_removed.routes[1].outcome, None);

        // 5. From all-removed: re-add `remove_first` unconfirmed -> splits from
        //    absent `keep_live` and cannot supply a live name, outcome, or completeness.
        add_routed_hub(&s, remove_first, A_ID, "2026-12-20T00:00:08Z");
        s.hub_ok(
            remove_first,
            "Readded After All Removed",
            None,
            "2026-12-20T00:00:09Z",
        )
        .unwrap();
        let d_all_then_unconf = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(!d_all_then_unconf.complete);
        assert!(!d_all_then_unconf.partial_unsend);
        assert_eq!(d_all_then_unconf.routes.len(), 3);
        assert_eq!(d_all_then_unconf.routes[0].key, A_ID);
        assert_eq!(d_all_then_unconf.routes[0].name, "Office Public");
        assert!(d_all_then_unconf.routes[0].historical);
        assert!(d_all_then_unconf.routes[1].key.starts_with("observed:"));
        assert_eq!(d_all_then_unconf.routes[1].name, "Office Public");
        assert!(d_all_then_unconf.routes[1].historical);

        // 6. Explicit reconfirmation merges re-added `remove_first` back with
        //    still-absent `keep_live` and restores `remove_first`'s continuity.
        assert!(s.pin_route_key(remove_first, A_ID, "1", &pk_a).unwrap());
        let d_all_then_reconf = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(d_all_then_reconf.complete);
        assert!(d_all_then_reconf.partial_unsend);
        assert_eq!(d_all_then_reconf.routes.len(), 3);
        assert_eq!(d_all_then_reconf.routes[0].key, A_ID);
        assert_eq!(
            d_all_then_reconf.routes[0].name,
            "Readded After All Removed"
        );
        assert!(d_all_then_reconf.routes[0].historical);
        assert_eq!(
            d_all_then_reconf.routes[1].outcome,
            Some(DeliveryOutcome::Cancelled)
        );

        // 7. Suspension immediately halts grouping even for absent URLs.
        assert!(!s.observe_route_keys(remove_first, &bad_health_a).unwrap());
        let d_susp = s.message("m1").unwrap().unwrap().delivery.unwrap();
        assert!(!d_susp.complete);
        assert!(!d_susp.partial_unsend);
        assert_eq!(d_susp.routes.len(), 3);
        assert!(d_susp.routes[0].key.starts_with("suspended:"));
        assert!(d_susp.routes[1].key.starts_with("suspended:"));
        assert_eq!(d_susp.routes[0].name, "Office Public");
        assert_eq!(d_susp.routes[1].name, "Office Public");
        assert_eq!(d_susp.routes[2].hub_id.as_deref(), Some(B_ID));
        assert_eq!(d_susp.routes[2].outcome, None);
    }
}

#[test]
fn routes_info_absent_url_rejects_unbound_or_unverified_fact_grouping() {
    let s = Store::open_in_memory().unwrap();
    add_routed_hub(&s, A, A_ID, "2026-12-20T00:00:01Z");
    add_routed_hub(&s, A_ALIAS, A_ID, "2026-12-20T00:00:02Z");
    add_routed_hub(&s, B, B_ID, "2026-12-20T00:00:03Z");
    s.hub_ok(A, "Primary Live", None, "2026-12-20T00:00:04Z")
        .unwrap();
    s.hub_ok(A_ALIAS, "Alias Removed", None, "2026-12-20T00:00:04Z")
        .unwrap();

    let (mut env_a, fact_a, pk_a) =
        signed_envelope(A, A_ID, "Office Public", "2026-12-20T00:00:01.000Z", 161);
    env_a["route_facts"]["settled"] = json!(true);
    let (fact_b, pk_b) = signed_fact(B_ID, "Other Hub", "2026-12-20T00:00:01.000Z", 162);
    assert!(s.pin_route_key(A, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(A_ALIAS, A_ID, "1", &pk_a).unwrap());
    assert!(s.pin_route_key(B, B_ID, "1", &pk_b).unwrap());

    assert!(admit(&s, A, env_a.clone()));
    assert!(!admit(&s, A_ALIAS, env_a));
    s.remove_hub(A_ALIAS).unwrap();

    // Control: matching verified fact on absent A_ALIAS groups cleanly with enrolled A.
    let d_ok = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(d_ok.complete);
    assert_eq!(d_ok.routes.len(), 1);
    assert_eq!(d_ok.routes[0].key, A_ID);

    // 1. Validly signed fact for a DIFFERENT instance (B_ID) stored in A_ALIAS's
    //    `route_copies` row (uuid = A_ID) MUST NOT group into A_ID.
    s.with(|c| {
        c.execute(
            "UPDATE route_copies SET fact=? WHERE id='m1' AND hub=?",
            params![fact_b.to_string(), A_ALIAS],
        )
    })
    .unwrap();
    let d_wrong_inst = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_wrong_inst.complete);
    assert_eq!(d_wrong_inst.routes.len(), 2);
    assert_eq!(d_wrong_inst.routes[0].key, A_ID);
    assert_eq!(d_wrong_inst.routes[0].name, "Primary Live");
    assert!(d_wrong_inst.routes[1].key.starts_with("observed:"));
    assert_eq!(
        d_wrong_inst.routes[1].verification,
        DeliveryVerification::Observed
    );

    // 2. Validly signed fact by A_ID's own key for a DIFFERENT message ID ("m2")
    //    MUST NOT group into m1's canonical A_ID row.
    let pair_a = Ed25519KeyPair::from_seed_unchecked(&[161; 32]).unwrap();
    let mut fact_other_msg = fact_a.clone();
    fact_other_msg["id"] = json!("m2");
    let input_other_msg = json!([
        "mailhub/fact/v1",
        fact_other_msg["hub_id"],
        fact_other_msg["name"],
        fact_other_msg["id"],
        fact_other_msg["from_owner"],
        fact_other_msg["to_owner"],
        fact_other_msg["content_digest"],
        fact_other_msg["accepted_at"],
        "1"
    ]);
    fact_other_msg["signature"] = json!(URL_SAFE_NO_PAD.encode(
        pair_a
            .sign(&orgtree_mailhub_routing::wire::canonical(&input_other_msg).unwrap())
            .as_ref()
    ));
    s.with(|c| {
        c.execute(
            "UPDATE route_copies SET fact=? WHERE id='m1' AND hub=?",
            params![fact_other_msg.to_string(), A_ALIAS],
        )
    })
    .unwrap();
    let d_wrong_msg = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_wrong_msg.complete);
    assert_eq!(d_wrong_msg.routes.len(), 2);
    assert!(d_wrong_msg.routes[1].key.starts_with("observed:"));
    assert_eq!(
        d_wrong_msg.routes[1].verification,
        DeliveryVerification::Observed
    );

    // 3. Validly signed fact by A_ID's own key for m1 with a DIFFERENT digest
    //    MUST NOT group into m1's canonical A_ID row.
    let mut fact_other_digest = fact_a;
    fact_other_digest["content_digest"] = json!("0".repeat(64));
    let input_other_digest = json!([
        "mailhub/fact/v1",
        fact_other_digest["hub_id"],
        fact_other_digest["name"],
        fact_other_digest["id"],
        fact_other_digest["from_owner"],
        fact_other_digest["to_owner"],
        fact_other_digest["content_digest"],
        fact_other_digest["accepted_at"],
        "1"
    ]);
    fact_other_digest["signature"] = json!(URL_SAFE_NO_PAD.encode(
        pair_a
            .sign(&orgtree_mailhub_routing::wire::canonical(&input_other_digest).unwrap())
            .as_ref()
    ));
    s.with(|c| {
        c.execute(
            "UPDATE route_copies SET fact=? WHERE id='m1' AND hub=?",
            params![fact_other_digest.to_string(), A_ALIAS],
        )
    })
    .unwrap();
    let d_wrong_digest = s.message("m1").unwrap().unwrap().delivery.unwrap();
    assert!(!d_wrong_digest.complete);
    assert_eq!(d_wrong_digest.routes.len(), 2);
    assert!(d_wrong_digest.routes[1].key.starts_with("observed:"));
    assert_eq!(
        d_wrong_digest.routes[1].verification,
        DeliveryVerification::Observed
    );
}

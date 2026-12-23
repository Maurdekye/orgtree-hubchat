use super::*;
#[path = "route_manifest_tests.rs"]
pub(crate) mod manifest;
#[path = "route_file_tests.rs"]
mod files;
#[path = "route_info_tests.rs"]
mod info;
use serde_json::{json, Value};
pub(crate) const A: &str = "https://a.invalid";
pub(crate) const B: &str = "https://b.invalid";
const ME: &str = "me.aaaaaa";
pub(crate) const THEM: &str = "sender.bbbbbb";
pub(crate) const A_ID: &str = "95ab826a-1406-46a2-b5be-dfb138ae3d98";
pub(crate) const B_ID: &str = "95ab826a-1406-46a2-b5be-dfb138ae3d99";

fn keypair(hub: &str) -> ring::signature::Ed25519KeyPair {
    ring::signature::Ed25519KeyPair::from_seed_unchecked(&[if hub == A { 11 } else { 12 }; 32])
        .unwrap()
}

fn sign_fact(hub: &str, m: &mut Value) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use ring::signature::KeyPair;
    let pair = keypair(hub);
    let f = &mut m["route_facts"]["facts"][0];
    let input = json!([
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
    f["signature"] = json!(URL_SAFE_NO_PAD.encode(
        pair.sign(&orgtree_mailhub_routing::wire::canonical(&input).unwrap())
            .as_ref()
    ));
    URL_SAFE_NO_PAD.encode(pair.public_key().as_ref())
}

fn setup(s: &Store) {
    for (url, uuid) in [(A, A_ID), (B, B_ID)] {
        s.add_hub(url, "t").unwrap();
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
}

fn setup_pinned(s: &Store) {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use ring::signature::KeyPair;
    setup(s);
    for (url, uuid) in [(A, A_ID), (B, B_ID)] {
        let pk = URL_SAFE_NO_PAD.encode(keypair(url).public_key().as_ref());
        let _ = s.pin_route_key(url, uuid, "1", &pk).unwrap();
    }
}

pub(crate) fn copy(hub: &str) -> Value {
    let v: Value = serde_json::from_str(include_str!("../tests/routing-wire-v1.json")).unwrap();
    let i = &v["input"];
    let (uuid, at, file) = if hub == A {
        (A_ID, "2026-12-20T00:00:08.000Z", "file-a")
    } else {
        (B_ID, "2026-12-20T00:00:05.000Z", "file-b")
    };
    let mut m = json!({"from":THEM,"to":ME,"id":"m1","kind":i[5],"sent_at":i[6],"received_at":at,
    "reply_to":i[8],"meta":i[9],"body":v["body"],"conversation":"main",
    "attachments":[{"id":file,"name":i[11][0][0],"bytes":3,"sha256":i[11][0][2]}],
    "content_digest":v["content_digest"],
    "route_facts":{"generation":"1","settled":false,"facts":[{"hub_id":uuid,
    "name":"Test","id":"m1","from_owner":i[1],"to_owner":i[2],"accepted_at":at,
    "content_digest":v["content_digest"],"key_version":"1","signature":v["fact"]["signature"]}]}});
    sign_fact(hub, &mut m);
    m
}
fn admit(s: &Store, hub: &str, v: Value) -> bool {
    s.upsert_synced_authorized_for_test(hub, ME, &serde_json::from_value(v).unwrap(), 0, true)
        .unwrap()
}

#[test]
fn routes_keep_first_anchor_and_isolate_collisions() {
    for (first, next) in [(A, B), (B, A)] {
        let s = Store::open_in_memory().unwrap();
        setup_pinned(&s);
        assert!(admit(&s, first, copy(first)));
        let anchor = s.message("m1").unwrap().unwrap().created_at;
        for (k, v) in [
            ("body", json!("other")),
            ("to", json!("other.111111")),
            ("conversation", json!("thread:other")),
            ("route_facts", Value::Null),
        ] {
            let mut bad = copy(next);
            bad[k] = v;
            bad["read_at"] = json!("later");
            assert!(!admit(&s, next, bad));
            assert_eq!(s.message_hubs("m1").unwrap(), [first], "{k}");
            assert_eq!(s.unread(THEM).unwrap(), 1);
        }
        assert!(!admit(&s, next, copy(next)));
        assert_eq!(s.message_hubs("m1").unwrap(), [A, B]);
        assert_eq!(s.message("m1").unwrap().unwrap().created_at, anchor);
        assert_eq!(s.unread(THEM).unwrap(), 1);
    }
}

#[test]
fn routes_deleted_here_stay_deleted_after_obligations_clear() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    assert!(admit(&s, A, copy(A)));
    s.forget_message("m1", &[B.to_owned()], "later").unwrap();
    assert_eq!(s.pending_deletes(A).unwrap(), ["m1"]);
    assert!(s.pending_deletes(B).unwrap().is_empty());
    s.delete_done(A, "m1").unwrap();
    let mut conflict = copy(B);
    conflict["body"] = json!("wrong");
    assert!(!admit(&s, B, conflict));
    assert!(s.pending_deletes(B).unwrap().is_empty());
    assert!(!admit(&s, B, copy(B)));
    assert_eq!(s.pending_deletes(B).unwrap(), ["m1"]);
    assert!(!admit(&s, A, copy(A)));
    assert_eq!(s.pending_deletes(A).unwrap(), ["m1"]);
    assert!(!admit(&s, B, copy(B)));
    assert!(s.message("m1").unwrap().is_none());
}

#[test]
fn routes_restart_cancel_siblings_and_keep_receipt_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail.sqlite");
    {
        let s = Store::open(&path).unwrap();
        setup_pinned(&s);
        assert!(admit(&s, A, copy(A)));
        s.mark_seen_for_routes(THEM, "now", false).unwrap();
        assert!(s.owed_route_reads(A, false).unwrap().is_empty());
        let a = s.owed_route_reads(A, true).unwrap();
        assert_eq!(a[0].1, "seen");
        s.finish_route_reads(A, &a).unwrap();
    }
    let s = Store::open(&path).unwrap();
    let mut late = copy(B);
    late["delivered_at"] = json!("delivered-b");
    assert!(!s
        .upsert_synced_authorized_for_test(B, ME, &serde_json::from_value(late).unwrap(), 0, false)
        .unwrap());
    assert_eq!(s.unread(THEM).unwrap(), 0);
    assert!(s.owed_route_reads(A, true).unwrap().is_empty());
    assert_eq!(
        s.owed_route_reads(B, true).unwrap(),
        vec![("m1".to_string(), "seen", "now".to_string())]
    );
    assert!(s.remove_synced_copy(A, "m1").unwrap().is_none());
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    assert_eq!(
        s.message("m1").unwrap().unwrap().attachments[0]
            .hub_id
            .as_deref(),
        Some("file-b")
    );
    assert!(!admit(&s, A, copy(A)));
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    assert!(s.remove_synced_copy(B, "m1").unwrap().is_some());
    assert!(!admit(&s, B, copy(B)));
    assert!(s.message("m1").unwrap().is_none());
    assert!(s.owed_route_reads(B, true).unwrap().is_empty());
    s.with(|c| {
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM route_copies WHERE id='m1'", [], |r| r
                .get::<_, usize>(0))?,
            2
        );
        assert_eq!(
            c.query_row(
                "SELECT uuid FROM route_copies WHERE delivered='delivered-b'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            B_ID
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn routes_cancel_before_copy_and_after_last_holder() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    s.remove_synced_copy(A, "m1").unwrap();
    assert!(!admit(&s, A, copy(A)));
    assert!(admit(&s, B, copy(B)));
    s.forget_hub_messages(B).unwrap();
    assert!(!admit(&s, B, copy(B)));
    assert_eq!(s.unread(THEM).unwrap(), 1);
    s.wipe().unwrap();
    setup_pinned(&s);
    assert!(admit(&s, A, copy(A)));
    s.remove_synced_copy(A, "m1").unwrap();
    assert!(!admit(&s, B, copy(B)));
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    assert_eq!(s.unread(THEM).unwrap(), 1);
}

#[test]
fn routes_delivery_debt_is_durable_and_scoped_to_its_holder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delivery.sqlite");
    {
        let s = Store::open(&path).unwrap();
        setup_pinned(&s);
        for hub in [A, B] {
            let m = serde_json::from_value(copy(hub)).unwrap();
            for public_reads in [false, true] {
                let delivery = Delivery {
                    at: "arrival",
                    public_reads,
                    notify: true,
                    quiet: false,
                    latch_unread: false,
                };
                s.upsert_live_synced_at_outcome(hub, ME, &m, 0, delivery)
                    .unwrap();
            }
        }
        s.finish_deliveries(A, &s.owed_deliveries(A).unwrap())
            .unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert!(s.owed_deliveries(A).unwrap().is_empty());
    assert_eq!(
        s.owed_deliveries(B).unwrap(),
        vec![(
            "m1".to_owned(),
            "delivered",
            "arrival".to_owned(),
            Some(false)
        )]
    );
    s.remove_synced_copy(B, "m1").unwrap();
    assert!(s.owed_deliveries(B).unwrap().is_empty());
    let evidence = s.route_evidence("m1").unwrap();
    assert_eq!(evidence.len(), 2);
    assert_eq!(evidence[0].hub_id, B_ID);
    assert!(evidence[0].removed);
    assert_eq!(evidence[1].hub_id, A_ID);
    assert!(!evidence[1].removed);
}

#[test]
fn routes_sent_echoes_and_changed_roster_owners() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    let first = serde_json::from_value(copy(A)).unwrap();
    assert!(!s
        .upsert_synced_authorized_for_test(A, THEM, &first, 0, false)
        .unwrap());
    let mut v = copy(B);
    v["delivered_at"] = json!("delivered");
    let second = serde_json::from_value(v).unwrap();
    s.upsert_roster(
        B,
        &[serde_json::from_value(
            json!({"slug":ME,"kind":"person","picture_owner":"c".repeat(64)}),
        )
        .unwrap()],
    )
    .unwrap();
    assert!(!s
        .upsert_synced_authorized_for_test(B, THEM, &second, 0, false)
        .unwrap());
    assert_eq!(s.message_hubs("m1").unwrap(), [A]);
    assert!(s.message("m1").unwrap().unwrap().delivered_at.is_none());
    setup_pinned(&s);
    assert!(!s
        .upsert_synced_authorized_for_test(B, THEM, &second, 0, false)
        .unwrap());
    assert_eq!(s.message_hubs("m1").unwrap(), [A, B]);
    assert_eq!(
        s.message("m1").unwrap().unwrap().delivered_at.as_deref(),
        Some("delivered")
    );
    assert_eq!(s.unread(ME).unwrap(), 0);
    s.forget_chat(ME, &[], "later").unwrap();
    assert_eq!(s.pending_deletes(A).unwrap(), ["m1"]);
    assert_eq!(s.pending_deletes(B).unwrap(), ["m1"]);
    assert!(!s
        .upsert_synced_authorized_for_test(B, THEM, &second, 0, false)
        .unwrap());
    assert!(s.message("m1").unwrap().is_none());
}

#[test]
fn routes_missing_uuid_survives_restart_and_cancel_invalidates_readiness() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.sqlite");
    {
        let s = Store::open(&path).unwrap();
        setup_pinned(&s);
        s.set_hub_feeds(A, None, false, None).unwrap();
        assert!(!admit(&s, A, copy(A)));
        assert!(s.message("m1").unwrap().is_none());
    }
    let s = Store::open(&path).unwrap();
    s.set_hub_feeds(A, Some(A_ID), false, None).unwrap();
    let mut copies = s.pending_copies(A, 0).unwrap();
    let p = copies.pop().unwrap();
    s.remove_synced_copy(A, "m1").unwrap();
    assert!(!s.retry_copy(A, ME, &p).unwrap().accepted);
    assert!(s.message("m1").unwrap().is_none());
}

pub(crate) fn named(hub: &str, reference: &str) -> Value {
    let v: Value = serde_json::from_str(include_str!("../tests/routing-wire-v1.json")).unwrap();
    let vector = &v["controls"];
    let mut m = copy(hub);
    m["thread"] = json!("review");
    m["thread_ref"] = json!(reference);
    m["conversation"] = vector["input"][3].clone();
    m["meta"] = vector["input"][9].clone();
    m["attachments"][0]["name"] = vector["input"][11][0][0].clone();
    m["content_digest"] = vector["content_digest"].clone();
    m["route_facts"]["facts"][0]["content_digest"] = vector["content_digest"].clone();
    sign_fact(hub, &mut m);
    m
}
fn put(s: &Store, hub: &str, reference: &str) {
    let row=serde_json::from_value(json!({"with":THEM,"thread":"review","id":reference,"state":"open","peer_owner":"b".repeat(64)})).unwrap();
    s.put_thread(hub, &row).unwrap();
}

#[test]
fn routes_named_holder_reuse_cannot_move_a_message() {
    for (a, b) in [(A, B), (B, A)] {
        let s = Store::open_in_memory().unwrap();
        setup_pinned(&s);
        put(&s, a, "left");
        put(&s, b, "right");
        assert!(admit(&s, a, named(a, "left")));
        assert!(!admit(&s, b, named(b, "left")));
        assert_eq!(s.message_hubs("m1").unwrap(), [a]);
        put(&s, b, "replacement");
        assert!(!admit(&s, b, named(b, "replacement")));
        assert_eq!(s.message_hubs("m1").unwrap(), [a]);
        assert_eq!(s.unread(&format!("{THEM}/review")).unwrap(), 1);
        assert_eq!(s.unread(THEM).unwrap(), 0);
    }
}

#[test]
fn routes_named_distinct_refs_share_an_incarnation() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    put(&s, A, "one");
    put(&s, B, "two");
    assert!(admit(&s, A, named(A, "one")));
    assert!(!admit(&s, B, named(B, "two")));
    assert_eq!(s.message_hubs("m1").unwrap(), [A, B]);
    assert_eq!(s.unread(&format!("{THEM}/review")).unwrap(), 1);
}

#[test]
fn routes_named_waits_for_catalog_and_fences_a_late_download() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    assert!(!admit(&s, A, named(A, "thread-1")));
    assert!(s.message("m1").unwrap().is_none());
    let p = s.pending_copies(A, 0).unwrap().pop().unwrap();
    put(&s, A, "thread-1");
    assert!(s.retry_copy(A, ME, &p).unwrap().fresh_unread);
    assert!(!s.retry_copy(A, ME, &p).unwrap().accepted);
    s.wipe().unwrap();
    setup_pinned(&s);
    put(&s, A, "thread-1");
    let mut m = named(A, "thread-1");
    let full = m["body"].as_str().unwrap().to_owned();
    m["body_bytes"] = json!(full.len());
    m["body"] = json!("Hello");
    assert!(!admit(&s, A, m));
    let mut p = s.due_copies(A, 0, true).unwrap().pop().unwrap();
    assert!(s.body_candidate(A, ME, &p).unwrap());
    put(&s, A, "thread-2");
    p.message.body_bytes = None;
    p.message.env.body = full;
    assert!(!s.retry_copy(A, ME, &p).unwrap().accepted);
    assert!(s.due_copies(A, 0, true).unwrap().is_empty());
    assert!(s.routed_or_pending("m1").unwrap());
    assert!(s.message("m1").unwrap().is_none());
}

#[test]
fn routes_incomplete_file_evidence_waits_for_a_complete_copy() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    let mut m = copy(A);
    m["attachments"][0]["sha256"] = Value::Null;
    assert!(!admit(&s, A, m));
    assert_eq!(s.pending_copies(A, 0).unwrap().len(), 1);
    assert!(s.message("m1").unwrap().is_none());
    assert!(admit(&s, A, copy(A)));
    assert!(s.pending_copies(A, 0).unwrap().is_empty());
}

#[test]
fn routes_original_thread_candidate_survives_missing_roster_in_both_orders() {
    for (a, b) in [(A, B), (B, A)] {
        let s = Store::open_in_memory().unwrap();
        setup_pinned(&s);
        put(&s, a, "one");
        put(&s, b, "two");
        s.set_roster(b, &[]).unwrap();
        assert!(admit(&s, a, named(a, "one")));
        assert!(!admit(&s, b, named(b, "two")));
        assert_eq!(s.message_hubs("m1").unwrap(), [a]);
        let p = s.pending_copies(b, 0).unwrap().pop().unwrap();
        setup_pinned(&s);
        assert!(s.retry_copy(b, ME, &p).unwrap().accepted);
        assert_eq!(s.message_hubs("m1").unwrap(), [A, B]);
        assert!(s.remove_synced_copy(a, "m1").unwrap().is_none());
        assert_eq!(s.message_hubs("m1").unwrap(), [b]);
        assert_eq!(s.unread(&format!("{THEM}/review")).unwrap(), 1);
    }
}

#[test]
fn routes_terminal_previews_leave_room_and_keep_collision_fences() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    put(&s, A, "current");
    for i in 0..257 {
        let mut m = named(A, "obsolete");
        m["id"] = json!(format!("old-{i}"));
        m["route_facts"]["facts"][0]["id"] = m["id"].clone();
        m["body_bytes"] = json!(if i % 2 == 0 {
            crate::engine::LONG_BODY_FETCH_MAX + 1
        } else {
            99
        });
        assert!(!admit(&s, A, m));
    }
    assert!(s.due_copies(A, 0, true).unwrap().is_empty());
    assert!(s.routed_or_pending("old-0").unwrap());
    assert!(s.routed_or_pending("old-1").unwrap());
    let mut incomplete = copy(A);
    incomplete["attachments"][0]["sha256"] = Value::Null;
    assert!(!admit(&s, A, incomplete));
    assert!(admit(&s, A, copy(A)));
}

pub(crate) fn held_manifest(s: &Store, hub: &str) -> Value {
    let raw: String = s
        .with(|c| {
            c.query_row(
                "SELECT manifest FROM route_copies WHERE id='m1' AND hub=?",
                [hub],
                |r| r.get(0),
            )
        })
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn routes_a_new_generation_cannot_rewrite_a_sealed_manifest() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    let mut a = copy(A);
    let mut b = copy(B)["route_facts"]["facts"][0].clone();
    a["route_facts"]["facts"]
        .as_array_mut()
        .unwrap()
        .push(b.clone());
    a["route_facts"]["settled"] = json!(true);
    assert!(admit(&s, A, a.clone()));
    let first = held_manifest(&s, A);
    a["route_facts"]["generation"] = json!("2");
    b["name"] = json!("Changed");
    a["route_facts"]["facts"][1] = b;
    assert!(!admit(&s, A, a));
    assert_eq!(held_manifest(&s, A), first);
}

#[test]
fn routes_authorized_routed_delete_noop_returns_sibling_survived_and_preserves_unread() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    assert!(admit(&s, B, copy(B)));
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    s.set_old_unread(A, THEM, 2, None).unwrap();

    // Authorized cancel-before-copy / duplicate delete on Hub A when routed "m1"
    // is held only on sibling Hub B must return SiblingSurvived (never NoOp),
    // commit the route_removed tombstone, and keep sibling custody + old_unread intact.
    let out = s
        .remove_synced_copy_with_auth(A, "m1", None, RouteReadAuth::Authorized { uuid: A_ID })
        .unwrap();
    assert!(
        matches!(out, RemoveCopyOutcome::SiblingSurvived { peer: Some(ref p) } if p == THEM),
        "expected SiblingSurvived(Some(THEM)), got {out:?}"
    );
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    let removed_rows: i64 = s
        .with(|c| {
            c.query_row(
                "SELECT count(*) FROM route_removed WHERE id='m1' AND uuid=?",
                [A_ID],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(removed_rows, 1);
    let old_unread: i64 = s
        .with(|c| {
            c.query_row(
                "SELECT old_unread FROM history_marks WHERE hub=? AND peer=?",
                params![A, THEM],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(old_unread, 2);

    // When the routed message is locally hidden (messages row gone, routed_mail kept),
    // an authorized routed delete with removed == 0 still returns SiblingSurvived(None)
    // rather than NoOp so callers never decrement history_marks.old_unread.
    s.forget_message("m1", &[], "later").unwrap();
    let hidden_out = s
        .remove_synced_copy_with_auth(B, "m1", None, RouteReadAuth::Authorized { uuid: B_ID })
        .unwrap();
    assert!(
        matches!(hidden_out, RemoveCopyOutcome::SiblingSurvived { peer: None }),
        "expected SiblingSurvived(None) for hidden routed row, got {hidden_out:?}"
    );
}

// ---- One hub's unsend counts for every hub (user 2026-12-23 m45c0c25e3600)

#[test]
fn routes_an_unsend_on_one_hub_removes_the_message_and_every_later_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unsent.sqlite");
    for both in [true, false] {
        let s = Store::open(&path).unwrap();
        s.wipe().unwrap();
        setup_pinned(&s);
        assert!(admit(&s, B, copy(B)));
        if both {
            assert!(!admit(&s, A, copy(A)));
        }
        assert!(s.take_back_synced_copy(A, "m1", Some(THEM)).unwrap().is_some(), "with a copy from that hub: {both}");
        assert!(s.message("m1").unwrap().is_none());
        assert!(s.pending_deletes(B).unwrap().is_empty(), "a hub's own copy goes when the sender's app asks it");
        drop(s);
        let s = Store::open(&path).unwrap();
        for hub in [A, B] {
            assert!(!admit(&s, hub, copy(hub)));
            assert!(s.message("m1").unwrap().is_none(), "back from {hub}");
        }
        assert_eq!(s.unread(THEM).unwrap(), 0);
    }
    // heard before any copy
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    s.take_back_synced_copy(A, "m1", Some(THEM)).unwrap();
    assert!(!admit(&s, B, copy(B)));
    assert!(s.message("m1").unwrap().is_none());
    // POSITIVE CONTROL: "delete for me" on another device names nobody and is that hub's copy only
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    s.remove_synced_copy(A, "m1").unwrap();
    assert!(admit(&s, B, copy(B)));
}

#[test]
fn routes_a_message_that_was_read_stays_when_one_hub_says_unsent() {
    // read here
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    assert!(admit(&s, A, copy(A)));
    assert!(!admit(&s, B, copy(B)));
    s.mark_seen_for_routes(THEM, "now", true).unwrap();
    s.take_back_synced_copy(A, "m1", Some(THEM)).unwrap();
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    assert!(s.message("m1").unwrap().is_some());
    // read on another device, which this one hears from the other hub afterwards
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    assert!(admit(&s, A, copy(A)));
    s.take_back_synced_copy(A, "m1", Some(THEM)).unwrap();
    assert!(s.message("m1").unwrap().is_none());
    let mut read = copy(B);
    read["read_at"] = json!("2026-12-20T00:01:00.000Z");
    admit(&s, B, read);
    assert!(s.message("m1").unwrap().is_some(), "it was read, so it stays for both");
    assert_eq!(s.unread(THEM).unwrap(), 0);
}

#[test]
fn routes_the_unsend_of_somebody_elses_message_under_the_same_id_changes_nothing() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    assert!(admit(&s, B, copy(B)));
    s.take_back_synced_copy(A, "m1", Some("mallory.cccccc")).unwrap();
    assert_eq!(s.message_hubs("m1").unwrap(), [B]);
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    s.take_back_synced_copy(A, "m1", Some("mallory.cccccc")).unwrap();
    assert!(admit(&s, B, copy(B)));
}

/// The sender's other device: a hub tells it only that the message is gone there.
#[test]
fn routes_our_message_unsent_on_another_device_goes_unless_it_was_read() {
    let echo = |s: &Store, hub: &str, read: Option<&str>| {
        let mut v = copy(hub);
        if let Some(at) = read {
            v["read_at"] = json!(at);
        }
        s.upsert_synced_authorized_for_test(hub, THEM, &serde_json::from_value(v).unwrap(), 0, false).unwrap();
    };
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    echo(&s, A, None);
    echo(&s, B, None);
    assert_eq!(s.message_hubs("m1").unwrap(), [A, B]);
    s.remove_synced_copy(A, "m1").unwrap();
    assert!(s.message("m1").unwrap().is_none());
    echo(&s, B, None);
    assert!(s.message("m1").unwrap().is_none(), "the other hub's copy doesn't bring it back");
    echo(&s, B, Some("2026-12-20T00:01:00.000Z"));
    assert_eq!(s.message("m1").unwrap().unwrap().state, "read", "it was read, so it stays for both");
    s.remove_synced_copy(A, "m1").unwrap();
    assert!(s.message("m1").unwrap().is_some());
}

/// The recipient knows our message's ID and unsends a message of their own under it on another hub.
#[test]
fn routes_the_recipients_unsend_under_our_messages_id_changes_nothing() {
    // on a device that heard of it from the hub
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    let echo = serde_json::from_value(copy(A)).unwrap();
    s.upsert_synced_authorized_for_test(A, THEM, &echo, 0, false).unwrap();
    s.take_back_synced_copy(B, "m1", Some(ME)).unwrap();
    assert_eq!(s.message_hubs("m1").unwrap(), [A]);
    s.upsert_synced_authorized_for_test(A, THEM, &echo, 0, false).unwrap();
    assert!(s.message("m1").unwrap().is_some());
    // on the device that sent it
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    let m = NewOutgoing { id: "m1".into(), peer: ME.into(), body: "x".into(), kind: None, reply_to: None, attachments: vec![] };
    s.queue_outgoing(&m, "2026-12-20T00:00:00.000Z").unwrap();
    s.mark_sent("m1", A, "2026-12-20T00:00:08.000Z").unwrap();
    assert!(!s.routed("m1").unwrap());
    s.take_back_synced_copy(B, "m1", Some(ME)).unwrap();
    assert!(s.message("m1").unwrap().is_some());
    // POSITIVE CONTROL: our own unsend names nobody
    s.remove_synced_copy(B, "m1").unwrap();
    assert!(s.message("m1").unwrap().is_none());
}

#[test]
fn routes_a_waiting_copy_of_an_unsent_message_ends_and_a_read_one_still_comes() {
    for long in [true, false] {
        let s = Store::open_in_memory().unwrap();
        setup_pinned(&s);
        let mut m = copy(B);
        if long {
            m["body_bytes"] = json!(m["body"].as_str().unwrap().len());
        } else {
            m["attachments"][0]["sha256"] = Value::Null;
        }
        assert!(!admit(&s, B, m));
        let p = s.due_copies(B, 0, long).unwrap().pop().unwrap();
        s.take_back_synced_copy(A, "m1", Some(THEM)).unwrap();
        if long {
            assert!(!s.body_candidate(B, ME, &p).unwrap(), "its text isn't fetched");
        } else {
            assert!(!s.retry_copy(B, ME, &p).unwrap().accepted);
        }
        assert!(s.due_copies(B, u64::MAX >> 1, long).unwrap().is_empty(), "long: {long}");
        let mut read = copy(B);
        read["read_at"] = json!("2026-12-20T00:01:00.000Z");
        admit(&s, B, read);
        assert!(s.message("m1").unwrap().is_some(), "long: {long}");
    }
}

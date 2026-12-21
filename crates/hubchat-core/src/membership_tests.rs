use super::*;
use crate::store::store_routes_tests::{manifest::signed, A, A_ID, B, B_ID, THEM};
const ME: &str = "reader.aaaaaa";
fn answer(i: usize) -> Value {
    serde_json::from_str::<Value>(include_str!("../tests/unread-membership-v1.json")).unwrap()
        ["pages"][i]["answer"]
        .clone()
}
fn peer() -> String {
    format!("{THEM}/review")
}
fn setup(s: &Store) {
    for (url, uuid, i, count) in [(A, A_ID, 0, 3), (B, B_ID, 2, 2)] {
        let page = answer(i);
        s.add_hub(url, "t").unwrap();
        s.set_hub_feeds(url, Some(uuid), false, None).unwrap();
        s.set_roster(
            url,
            &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
                serde_json::from_value(
                    json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
                )
                .unwrap()
            }),
        )
        .unwrap();
        s.set_meta(&cursor_key(url), page["sync_cursor"].as_str().unwrap())
            .unwrap();
        s.put_thread(url,&serde_json::from_value(json!({"with":THEM,"thread":"review","id":page["thread_ref"],"state":"open","peer_owner":"b".repeat(64)})).unwrap()).unwrap();
        s.set_old_unread(url, &peer(), count, None).unwrap();
        assert!(s.pin_route_key(url, uuid, "1", &signed(url).1).unwrap());
    }
}
fn scan(s: &Store, h: &str) -> Membership {
    s.begin_membership(h, ME, "d", 1).unwrap().unwrap()
}
fn publish(s: &Store, h: &str) {
    let mut x = scan(s, h);
    if h == A {
        assert_eq!(x.push(answer(0)), Some(false));
    }
    assert_eq!(x.push(answer(if h == A { 1 } else { 2 })), Some(true));
    assert!(s.publish_membership(h, ME, "d", &x).unwrap());
    assert!(!s.publish_membership(h, ME, "d", &x).unwrap());
}
#[test]
fn routes_membership_scope_epoch_duplicates_and_expiry_do_not_publish() {
    for (k, v) in [
        ("mail_seq", json!("108")),
        ("retention_epoch", json!("3")),
        ("thread_ref", json!("92")),
        ("slug", json!("other")),
        ("from_owner", json!("f".repeat(64))),
        ("to_owner", json!("d".repeat(64))),
        ("hub_id", json!(B_ID)),
        ("sync_cursor", json!("new")),
        ("legacy_ids", json!(["msg_b"])),
        ("after", json!("fixture-A1")),
        ("mail_seq", json!("0107")),
    ] {
        let s = Store::open_in_memory().unwrap();
        setup(&s);
        let mut x = scan(&s, A);
        assert_eq!(x.push(answer(0)), Some(false));
        let mut bad = answer(1);
        bad[k] = v;
        assert_eq!(x.push(bad), None, "{k}");
        assert!(!s.publish_membership(A, ME, "d", &x).unwrap());
        assert_eq!(s.unread(&peer()).unwrap(), 5);
        assert_eq!(s.unread_coverage(&peer()).unwrap(), "incomplete");
    }
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let mut expired = scan(&s, A);
    expired.push(answer(0)).unwrap();
    assert_eq!(expired.push(json!({"reset":true})), None);
    assert!(!s.publish_membership(A, ME, "d", &expired).unwrap());
}
#[test]
fn routes_membership_inflight_cursor_owner_device_and_mark_read() {
    for change in 0..4 {
        let s = Store::open_in_memory().unwrap();
        setup(&s);
        let mut x = scan(&s, A);
        x.push(answer(0)).unwrap();
        match change {
            0 => s.set_meta(&cursor_key(A), "new").unwrap(),
            1 => {
                s.mark_seen(&peer(), "now").unwrap();
            }
            2 => s.set_roster(A, &[]).unwrap(),
            _ => {}
        }
        x.push(answer(1)).unwrap();
        assert!(!s
            .publish_membership(A, ME, if change == 3 { "other" } else { "d" }, &x)
            .unwrap());
        assert_eq!(s.unread(&peer()).unwrap(), if change == 1 { 0 } else { 5 });
    }
}

#[test]
fn routes_membership_survivors_reads_and_legacy_coverage() {
    for cancel in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("unread.db");
        let s = Store::open(&path).unwrap();
        setup(&s);
        publish(&s, B);
        assert_eq!(s.unread_coverage(&peer()).unwrap(), "provisional");
        publish(&s, A);
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.unread(&peer()).unwrap(), 4);
        assert_eq!(s.unread_coverage(&peer()).unwrap(), "provisional");
        assert!(s.uncount_read_elsewhere(A, &peer(), "legacy-1").unwrap());
        assert_eq!(s.unread_coverage(&peer()).unwrap(), "exact");
        assert_eq!(s.unread(&peer()).unwrap(), 3);
        assert!(s.uncount_member(A, &peer(), "msg_b", cancel).unwrap());
        assert_eq!(s.unread(&peer()).unwrap(), if cancel { 3 } else { 2 });
        assert!(!s.uncount_member(A, &peer(), "msg_b", cancel).unwrap());
        if cancel {
            assert!(s.uncount_member(B, &peer(), "msg_b", true).unwrap());
        }
        assert_eq!(s.unread(&peer()).unwrap(), 2);
        s.clear_history_marks(A).unwrap();
        assert_eq!(s.unread(&peer()).unwrap(), 1);
    }
}

#[test]
fn routes_membership_loaded_main_read_and_digest_conflict() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let (mut m, _) = signed(A);
    m["to"] = json!(ME);
    let digest = m["content_digest"].clone();
    for h in [A, B] {
        s.set_old_unread(h, THEM, 1, None).unwrap();
        let mut stage = scan(&s, h);
        assert_eq!(stage.peer, THEM);
        let mut page = answer(if h == A { 0 } else { 2 });
        for k in ["thread", "thread_ref", "after"] {
            page[k] = Value::Null;
        }
        page["legacy_ids"] = json!([]);
        page["routed"] = json!([{"id":"m1","content_digest":digest}]);
        assert_eq!(stage.push(page.clone()), Some(true));
        assert!(s.publish_membership(h, ME, "d", &stage).unwrap());
        assert_eq!(s.unread(THEM).unwrap(), 1);
        if h == B {
            let mut bad = s.begin_membership(h, ME, "d", 120002).unwrap().unwrap();
            if bad.peer != THEM {
                bad = s.begin_membership(h, ME, "d", 120002).unwrap().unwrap();
            }
            page["routed"][0]["content_digest"] = json!("f".repeat(64));
            assert_eq!(bad.push(page), Some(true));
            assert!(!s.publish_membership(h, ME, "d", &bad).unwrap());
            assert_eq!(s.unread(THEM).unwrap(), 1);
            assert_eq!(s.unread_coverage(THEM).unwrap(), "incomplete");
        }
    }
    let row = serde_json::from_value(m).unwrap();
    assert!(s
        .upsert_synced_authorized_for_test(A, ME, &row, 0, false)
        .unwrap());
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(
        s.chats()
            .unwrap()
            .iter()
            .find(|c| c.peer == THEM)
            .unwrap()
            .unread,
        1
    );
    s.mark_seen(THEM, "later").unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 0);
}

fn main_store(s: &Store) {
    setup(s);
    for h in [A, B] {
        s.set_old_unread(h, &peer(), 0, None).unwrap();
    }
}
fn main_page(
    s: &Store,
    h: &str,
    n: i64,
    listed: Option<&str>,
    ids: &[&str],
    legacy: &[&str],
) -> bool {
    s.set_old_unread(h, THEM, n, listed).unwrap();
    let mut stage = scan(s, h);
    let mut page = answer(if h == A { 0 } else { 2 });
    for k in ["thread", "thread_ref", "after"] {
        page[k] = Value::Null;
    }
    page["legacy_ids"] = json!(legacy);
    page["routed"] = Value::Array(
        ids.iter()
            .map(|id| json!({"id":id,"content_digest":signed(A).0["content_digest"]}))
            .collect(),
    );
    assert_eq!(stage.push(page), Some(true));
    s.publish_membership(h, ME, "d", &stage).unwrap()
}
fn load_one(s: &Store, h: &str) {
    let mut m = signed(h).0;
    m["to"] = json!(ME);
    assert!(s
        .upsert_synced_authorized_for_test(h, ME, &serde_json::from_value(m).unwrap(), 0, false)
        .unwrap());
}
fn legacy(s: &Store, h: &str, id: &str, from: &str) {
    let row=serde_json::from_value(json!({"from":from,"to":ME,"id":id,"body":"test","sent_at":"2026-12-20T00:00:01Z","received_at":"2026-12-20T00:00:01Z"})).unwrap();
    assert!(s.upsert_synced_at(h, ME, &row, 0).unwrap());
}

#[test]
fn routes_membership_withdrawal_preserves_unloaded_sibling() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    load_one(&s, A);
    legacy(&s, B, "msg_c", THEM);
    assert!(main_page(
        &s,
        A,
        2,
        Some("m1"),
        &["msg_a", "m1"],
        &["legacy-1"]
    ));
    assert!(main_page(&s, B, 1, Some("msg_c"), &["m1"], &["msg_c"]));
    assert_eq!(s.unread(THEM).unwrap(), 4);
    s.remove_synced_copy(A, "m1").unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 4);
    assert!(main_page(&s, B, 1, Some("msg_c"), &["m1"], &["msg_c"]));
    assert_eq!(s.unread(THEM).unwrap(), 4);
    assert!(s.message("m1").unwrap().is_none());
    assert!(s.message_hubs("m1").unwrap().is_empty());
    assert!(s.owed_deliveries(B).unwrap().is_empty());
    s.remove_synced_copy(B, "m1").unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 3);
}

#[test]
fn routes_membership_read_precedes_late_holder_and_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("seen.db");
    let s = Store::open(&path).unwrap();
    main_store(&s);
    assert!(main_page(&s, A, 2, None, &["m1", "msg_y"], &[]));
    assert!(s.uncount_member(A, THEM, "m1", false).unwrap());
    assert!(main_page(&s, A, 1, None, &["msg_y"], &[]));
    drop(s);
    let s = Store::open(&path).unwrap();
    assert!(main_page(&s, B, 1, None, &["m1"], &[]));
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(s.unread_coverage(THEM).unwrap(), "exact");
    assert!(s.owed_deliveries(B).unwrap().is_empty());
    assert!(s.owed_route_reads(B, false).unwrap().is_empty());
    let mut m = signed(B).0;
    m["to"] = json!(ME);
    assert!(!s
        .upsert_synced_authorized_for_test(B, ME, &serde_json::from_value(m).unwrap(), 0, false)
        .unwrap());
    assert!(s.message("m1").unwrap().unwrap().seen);
}

#[test]
fn routes_membership_detaches_invalid_published_scopes() {
    for change in 0..4 {
        let s = Store::open_in_memory().unwrap();
        setup(&s);
        publish(&s, A);
        publish(&s, B);
        match change {
            0 => s.set_roster(A, &[]).unwrap(),
            1 => {
                s.set_hub_feeds(A, Some(B_ID), false, None).unwrap();
            }
            2 => {
                let health =
                    serde_json::from_value(json!({"ok":true,"name":"changed","hub_id":A_ID}))
                        .unwrap();
                assert!(!s.observe_route_keys(A, &health).unwrap());
            }
            _ => {
                s.put_thread(A,&serde_json::from_value(json!({"with":THEM,"thread":"review","id":"101","state":"open","peer_owner":"b".repeat(64)})).unwrap()).unwrap();
            }
        }
        assert_eq!(
            s.unread_coverage(&peer()).unwrap(),
            "incomplete",
            "case {change}"
        );
        assert!(
            !s.uncount_read_elsewhere(A, &peer(), "msg_b").unwrap(),
            "case {change}"
        );
        assert_eq!(s.unread(&peer()).unwrap(), 2, "case {change}");
    }
}

#[test]
fn routes_membership_other_peer_collision_both_orders() {
    for first in [true, false] {
        let s = Store::open_in_memory().unwrap();
        main_store(&s);
        let other = "other.aaaaaa";
        if first {
            legacy(&s, B, "m1", other);
        }
        assert_eq!(main_page(&s, A, 1, None, &["m1"], &[]), !first);
        if !first {
            legacy(&s, B, "m1", other);
        }
        assert_eq!(s.unread(THEM).unwrap(), 1);
        assert_eq!(s.unread_coverage(THEM).unwrap(), "incomplete");
        assert_eq!(s.unread(other).unwrap(), 1);
    }
}

#[test]
fn routes_membership_mixed_with_only_loaded_routed_newest() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    s.set_old_unread(A, THEM, 2, None).unwrap();
    s.set_old_unread(B, THEM, 0, Some("m1")).unwrap();
    assert_eq!(s.unread_coverage(THEM).unwrap(), "legacy");
    load_one(&s, B);
    assert_eq!(s.unread(THEM).unwrap(), 3);
    assert_eq!(s.unread_coverage(THEM).unwrap(), "provisional");
    s.set_old_unread(A, THEM, 0, None).unwrap();
    assert_eq!(s.unread_coverage(THEM).unwrap(), "exact");
}

#[test]
fn routes_membership_preview_after_published_snapshot_loses_capability() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    let mut full = signed(A).0;
    full["to"] = json!(ME);
    let mut m = full.clone();
    m["body_bytes"] = json!(full["body"].as_str().unwrap().len());
    m["body"] = json!("Hello ");
    assert!(!s
        .upsert_synced_authorized_for_test(A, ME, &serde_json::from_value(m).unwrap(), 0, false)
        .unwrap());
    s.set_list_unread(A, THEM, 0, Some("m1"), full["content_digest"].as_str())
        .unwrap();
    let mut stage = scan(&s, A);
    let mut page = answer(0);
    for k in ["thread", "thread_ref", "after"] {
        page[k] = Value::Null;
    }
    page["legacy_ids"] = json!([]);
    page["routed"] = json!([{"id":"m1","content_digest":full["content_digest"]}]);
    assert_eq!(stage.push(page), Some(true));
    assert!(s.publish_membership(A, ME, "d", &stage).unwrap());
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(s.unread_coverage(THEM).unwrap(), "incomplete");
    s.membership_session(A, false).unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(s.unread_coverage(THEM).unwrap(), "incomplete");
    assert!(s.message("m1").unwrap().is_none());
    assert!(s.owed_deliveries(A).unwrap().is_empty());
    load_one(&s, A);
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(s.unread_coverage(THEM).unwrap(), "exact");
    assert!(s.owed_deliveries(A).unwrap().is_empty());
}

fn list_preview(s: &Store, h: &str) {
    let mut m = signed(h).0;
    m["to"] = json!(ME);
    m["body_bytes"] = json!(m["body"].as_str().unwrap().len());
    m["body"] = json!("Hello ");
    assert!(!s
        .upsert_synced_authorized_for_test(h, ME, &serde_json::from_value(m.clone()).unwrap(), 0, false)
        .unwrap());
    s.set_list_unread(h, THEM, 0, Some("m1"), m["content_digest"].as_str())
        .unwrap();
}
fn project_preview(s: &Store, h: &str) {
    let mut stage = scan(s, h);
    let mut page = answer(if h == A { 0 } else { 2 });
    for k in ["thread", "thread_ref", "after"] {
        page[k] = Value::Null;
    }
    page["legacy_ids"] = json!([]);
    page["routed"] = json!([{"id":"m1","content_digest":signed(h).0["content_digest"]}]);
    assert_eq!(stage.push(page), Some(true));
    assert!(s.publish_membership(h, ME, "d", &stage).unwrap());
}
#[test]
fn routes_preview_read_before_publish_survives_restart_and_admission() {
    for published in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("read.db");
        let s = Store::open(&path).unwrap();
        main_store(&s);
        list_preview(&s, A);
        if published {
            project_preview(&s, A);
        }
        assert_eq!(s.unread(THEM).unwrap(), 1);
        s.mark_seen(THEM, "now").unwrap();
        assert_eq!(s.unread(THEM).unwrap(), 0);
        assert!(s.owed_route_reads(A, false).unwrap().is_empty());
        drop(s);
        let s = Store::open(&path).unwrap();
        let mut m = signed(A).0;
        m["to"] = json!(ME);
        assert!(!s
            .upsert_synced_authorized_for_test(A, ME, &serde_json::from_value(m).unwrap(), 0, false)
            .unwrap());
        assert!(s.message("m1").unwrap().unwrap().seen);
        assert_eq!(s.unread(THEM).unwrap(), 0);
        assert!(s.owed_route_reads(A, false).unwrap().is_empty());
        assert!(s.owed_deliveries(A).unwrap().is_empty());
    }
}
#[test]
fn routes_preview_remote_read_and_late_holder() {
    for late in [false, true] {
        let s = Store::open_in_memory().unwrap();
        main_store(&s);
        if late {
            assert!(main_page(&s, A, 2, None, &["msg_y", "m1"], &[]));
            assert!(s.uncount_member(A, THEM, "m1", false).unwrap());
        }
        assert!(main_page(&s, A, 1, None, &["msg_y"], &[]));
        list_preview(&s, B);
        assert_eq!(s.unread(THEM).unwrap(), if late { 1 } else { 2 });
        project_preview(&s, B);
        if !late {
            let mut m = signed(B).0;
            m["to"] = json!(ME);
            m["seen_at"] = json!("now");
            let change = serde_json::from_value(m).unwrap();
            assert!(s
                .uncount_change(B, THEM, "m1", false, Some(&change))
                .unwrap());
        }
        assert_eq!(s.unread(THEM).unwrap(), 1);
        s.membership_session(B, false).unwrap();
        assert_eq!(s.unread(THEM).unwrap(), 1);
        let mut m = signed(B).0;
        m["to"] = json!(ME);
        assert!(!s
            .upsert_synced_authorized_for_test(B, ME, &serde_json::from_value(m).unwrap(), 0, false)
            .unwrap());
        assert_eq!(s.unread(THEM).unwrap(), 1);
        assert!(s.owed_route_reads(B, false).unwrap().is_empty());
        assert!(s.owed_deliveries(B).unwrap().is_empty());
    }
}
#[test]
fn routes_preview_only_surviving_holder_counts_after_withdrawal() {
    for hide in [false, true] {
        let s = Store::open_in_memory().unwrap();
        main_store(&s);
        load_one(&s, A);
        assert!(main_page(&s, A, 1, Some("m1"), &["msg_a", "m1"], &[]));
        list_preview(&s, B);
        project_preview(&s, B);
        s.membership_session(B, false).unwrap();
        assert_eq!(s.unread(THEM).unwrap(), 2);
        if hide {
            s.forget_message("m1", &[A.to_owned()], "now").unwrap();
        } else {
            s.remove_synced_copy(A, "m1").unwrap();
        }
        assert_eq!(s.unread(THEM).unwrap(), if hide { 1 } else { 2 });
        assert!(main_page(&s, A, 1, None, &["msg_a"], &[]));
        assert_eq!(s.unread(THEM).unwrap(), if hide { 1 } else { 2 });
        assert!(s.owed_deliveries(B).unwrap().is_empty());
    }
}
#[test]
fn routes_preview_loses_owner_even_without_snapshot_authority() {
    for published in [false, true] {
        let s = Store::open_in_memory().unwrap();
        main_store(&s);
        list_preview(&s, B);
        if published {
            project_preview(&s, B);
        }
        s.membership_session(B, false).unwrap();
        assert_eq!(s.unread(THEM).unwrap(), 1);
        s.set_roster(B, &[]).unwrap();
        assert_eq!(s.unread(THEM).unwrap(), 0);
        assert!(s.owed_deliveries(B).unwrap().is_empty());
    }
}

fn restore_roster(s: &Store, h: &str) {
    s.set_roster(
        h,
        &[(THEM, "b"), (ME, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug":slug,"kind":"person","picture_owner":c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
}
fn preview_read(s: &Store, h: &str) -> bool {
    let mut m = signed(h).0;
    m["to"] = json!(ME);
    m["seen_at"] = json!("now");
    let change = serde_json::from_value(m).unwrap();
    s.uncount_change(h, THEM, "m1", false, Some(&change))
        .unwrap()
}
fn no_authority(s: &Store, h: &str) {
    assert!(s.owed_route_reads(h, false).unwrap().is_empty());
    assert!(s.owed_deliveries(h).unwrap().is_empty());
}
#[test]
fn routes_preview_snapshot_late_proof_counts_once_and_accepts_matching_read() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    s.set_roster(A, &[]).unwrap();
    list_preview(&s, A);
    assert_eq!(s.unread(THEM).unwrap(), 1);
    restore_roster(&s, A);
    project_preview(&s, A);
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert!(preview_read(&s, A));
    assert_eq!(s.unread(THEM).unwrap(), 0);
    assert!(!preview_read(&s, A));
    assert!(s.message("m1").unwrap().is_none());
    no_authority(&s, A);
}
#[test]
fn routes_preview_snapshot_late_proof_honors_read_on_other_holder() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    assert!(main_page(&s, B, 1, None, &["m1"], &[]));
    assert!(s.uncount_member(B, THEM, "m1", false).unwrap());
    s.set_roster(A, &[]).unwrap();
    list_preview(&s, A);
    restore_roster(&s, A);
    project_preview(&s, A);
    assert_eq!(s.unread(THEM).unwrap(), 0);
    s.membership_session(A, false).unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 0);
    no_authority(&s, A);
}
#[test]
fn routes_preview_snapshot_prune_removes_only_omitting_holder() {
    for sibling in [false, true] {
        let s = Store::open_in_memory().unwrap();
        main_store(&s);
        if sibling {
            assert!(main_page(&s, B, 1, None, &["m1"], &[]));
        }
        list_preview(&s, A);
        project_preview(&s, A);
        let mut stage = s.begin_membership(A, ME, "d", 120002).unwrap().unwrap();
        let mut page = answer(0);
        for k in ["thread", "thread_ref", "after"] {
            page[k] = Value::Null;
        }
        page["legacy_ids"] = json!([]);
        page["routed"] = json!([]);
        page["retention_epoch"] = json!("4");
        assert_eq!(stage.push(page), Some(true));
        assert!(s.publish_membership(A, ME, "d", &stage).unwrap());
        assert_eq!(s.unread(THEM).unwrap(), u64::from(sibling));
        assert_eq!(s.unread_coverage(THEM).unwrap(), "exact");
        s.membership_session(A, false).unwrap();
        assert_eq!(s.unread(THEM).unwrap(), u64::from(sibling));
        assert!(s.message("m1").unwrap().is_none());
        assert_eq!(s.due_copies(A, i64::MAX as u64, true).unwrap().len(), 1);
        no_authority(&s, A);
    }
}
#[test]
fn routes_preview_snapshot_relisting_after_read_stays_quiet() {
    for remote in [false, true] {
        for scoped in [true, false] {
            let s = Store::open_in_memory().unwrap();
            main_store(&s);
            list_preview(&s, A);
            list_preview(&s, B);
            if remote {
                assert!(preview_read(&s, A));
            } else {
                s.mark_seen(THEM, "now").unwrap();
            }
            assert_eq!(s.unread(THEM).unwrap(), 0);
            for h in [A, B] {
                s.clear_history_marks(h).unwrap();
                if !scoped {
                    s.set_roster(h, &[]).unwrap();
                }
                list_preview(&s, h);
                assert_eq!(
                    s.unread(THEM).unwrap(),
                    0,
                    "remote={remote} scoped={scoped}"
                );
                assert_eq!(
                    s.unread_coverage(THEM).unwrap(),
                    "exact",
                    "remote={remote} scoped={scoped}"
                );
                no_authority(&s, h);
            }
        }
    }
}
#[test]
fn routes_preview_snapshot_seen_unscoped_insert_does_not_bind_legacy_count() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    s.set_roster(A, &[]).unwrap();
    list_preview(&s, A);
    s.mark_seen(THEM, "now").unwrap();
    s.clear_history_marks(A).unwrap();
    restore_roster(&s, A);
    s.set_list_unread(
        A,
        THEM,
        2,
        Some("m1"),
        signed(A).0["content_digest"].as_str(),
    )
    .unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 2);
    s.set_roster(A, &[]).unwrap();
    assert_eq!(s.unread(THEM).unwrap(), 2);
    assert_eq!(s.unread_coverage(THEM).unwrap(), "legacy");
    no_authority(&s, A);
}
#[test]
fn routes_preview_snapshot_seen_unscoped_merges_into_existing_unseen() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    s.set_roster(B, &[]).unwrap();
    list_preview(&s, B);
    s.mark_seen(THEM, "now").unwrap();
    load_one(&s, A);
    assert_eq!(s.unread(THEM).unwrap(), 1);
    restore_roster(&s, B);
    let mut m = signed(B).0;
    m["to"] = json!(ME);
    assert!(!s
        .upsert_synced_authorized_for_test(B, ME, &serde_json::from_value(m).unwrap(), 0, false)
        .unwrap());
    assert!(s.message("m1").unwrap().unwrap().seen);
    assert_eq!(s.unread(THEM).unwrap(), 0);
    for h in [A, B] {
        no_authority(&s, h);
    }
}

#[test]
fn routes_preview_snapshot_preproof_read_with_another_older_unread() {
    let s = Store::open_in_memory().unwrap();
    main_store(&s);
    s.set_roster(A, &[]).unwrap();
    list_preview(&s, A);
    s.mark_seen(THEM, "now").unwrap();
    s.clear_history_marks(A).unwrap();
    restore_roster(&s, A);
    assert!(main_page(&s, A, 1, Some("m1"), &["msg_a", "m1"], &[]));
    assert_eq!(s.unread(THEM).unwrap(), 1);
    no_authority(&s, A);
}

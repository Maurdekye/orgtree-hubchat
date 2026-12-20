use super::*;

fn delivery() -> Delivery<'static> {
    Delivery {
        at: "first",
        public_reads: false,
        latch_unread: true,
        notify: true,
        quiet: false,
    }
}

#[test]
fn routes_unconfirmed_alias_cannot_install_tombstone_or_remove() {
    for before in [true, false] {
        let s = Store::open_in_memory().unwrap();
        setup(&s);
        let (m, pk) = signed(A);
        s.set_hub_feeds(B, Some(A_ID), false, None).unwrap();
        assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
        if before {
            s.remove_synced_copy(B, "m1").unwrap();
        }
        assert!(admit(&s, A, m));
        s.remove_synced_copy(B, "m1").unwrap();
        assert_eq!(s.message_hubs("m1").unwrap(), [A]);
        assert!(!s.route_evidence("m1").unwrap()[0].removed);
        assert!(s.pin_route_key(B, A_ID, "1", &pk).unwrap());
        assert!(s.remove_synced_copy(B, "m1").unwrap().is_some());
    }
}

#[test]
fn routes_suspension_freezes_debts_and_withdrawal_until_reconfirmed() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let (m, pk) = signed(A);
    assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
    let m = serde_json::from_value(m).unwrap();
    assert!(
        s.upsert_live_synced_at_outcome(A, ME, &m, 0, delivery())
            .unwrap()
            .accepted
    );
    s.mark_seen_for_routes(THEM, "later", true).unwrap();
    let changed = json!({"version":"1","public_key":signed(B).1});
    let health = serde_json::from_value(
        json!({"ok":true,"name":"test","hub_id":A_ID,"route_key":changed,"route_keys":[changed]}),
    )
    .unwrap();
    assert!(!s.observe_route_keys(A, &health).unwrap());
    assert!(s.owed_deliveries(A).unwrap().is_empty());
    assert!(s.owed_route_reads(A, true).unwrap().is_empty());
    assert_eq!(s.delete_instance(A, "m1").unwrap().as_deref(), Some(""));
    assert!(s.remove_synced_copy(A, "m1").unwrap().is_none());
    assert_eq!(s.message_hubs("m1").unwrap(), [A]);
    assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
    assert_eq!(s.owed_deliveries(A).unwrap().len(), 1);
    assert_eq!(s.owed_route_reads(A, true).unwrap().len(), 1);
    assert_eq!(s.delete_instance(A, "m1").unwrap().as_deref(), Some(A_ID));
}

#[test]
fn routes_delayed_blank_device_does_not_replace_other_cursor() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    assert!(s.pin_route_key(A, A_ID, "1", &signed(A).1).unwrap());
    let page = |d| s.route_page(A, A_ID, ME, d).unwrap().unwrap();
    let reset = |c| json!({"cursor":c,"reset":true,"more":false,"changes":[]});
    let stale = page("D1");
    assert!(s.apply_route_page(&page("D2"), &reset("durable")).unwrap());
    assert!(s.finish_reset_id(&page("D2"), None, None).unwrap());
    s.apply_route_page(&stale, &reset("other")).unwrap();
    assert_eq!(page("D2").request(), Some("durable"));
}

#[test]
fn routes_explicit_prior_anchor_after_current_does_not_roll_back() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let (m, old) = signed(A);
    let current = signed(B).1;
    let one = json!({"version":"1","public_key":old});
    let two = json!({"version":"2","public_key":current,"previous":"1"});
    let health = serde_json::from_value(
        json!({"ok":true,"name":"test","hub_id":A_ID,"route_key":two,"route_keys":[one,two]}),
    )
    .unwrap();
    assert!(s.pin_route_key(A, A_ID, "2", &current).unwrap());
    assert!(s.observe_route_keys(A, &health).unwrap());
    assert!(!admit(&s, A, m.clone()));
    assert!(s.pin_route_key(A, A_ID, "1", &old).unwrap());
    assert!(!s.pin_route_key(A, A_ID, "1", &current).unwrap());
    assert!(s.observe_route_keys(A, &health).unwrap());
    assert!(admit(&s, A, m));
    assert_eq!(s.signed_acceptances("m1").unwrap().len(), 1);
    let active: String = s
        .with(|c| {
            c.query_row("SELECT active FROM route_trust WHERE uuid=?", [A_ID], |r| {
                r.get(0)
            })
        })
        .unwrap();
    assert_eq!(active, "2");
}

use super::*;
#[path = "route_continuity_tests.rs"]
mod continuity;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{Ed25519KeyPair, KeyPair};

pub(crate) fn signed(hub: &str) -> (Value, String) {
    let mut m = copy(hub);
    let pair = Ed25519KeyPair::from_seed_unchecked(&[if hub == A { 11 } else { 12 }; 32]).unwrap();
    let at = "2026-12-20T00:00:00.000Z";
    m["received_at"] = json!(at);
    let f = &mut m["route_facts"]["facts"][0];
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
    f["signature"] = json!(URL_SAFE_NO_PAD.encode(
        pair.sign(&orgtree_mailhub_routing::wire::canonical(&input).unwrap())
            .as_ref()
    ));
    (m, URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()))
}

#[test]
fn routes_pin_rotation_and_sticky_suspension() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let wire: Value = serde_json::from_str(include_str!("../tests/routing-wire-v1.json")).unwrap();
    let r = &wire["rotation"];
    let pk = r["public_key"].as_str().unwrap();
    let next = r["input"][4].as_str().unwrap();
    let one = json!({"version":"1","public_key":pk});
    let two = json!({"version":"2","public_key":next,"previous":"1","endorsement":r["signature"]});
    let health = |active: &str, keys: Value| {
        serde_json::from_value(json!({"ok":true,"name":"test","hub_id":A_ID,
        "route_keys":keys,"route_key":{"version":active,"public_key":if active=="1"{pk}else{next}}})).unwrap()
    };
    let good = health("2", json!([one, two]));
    assert!(!s.observe_route_keys(A, &good).unwrap());
    assert!(s.pin_route_key(A, A_ID, "1", pk).unwrap());
    let mut bad = two.clone();
    bad["endorsement"] = json!(wire["fact"]["signature"]);
    assert!(!s
        .observe_route_keys(A, &health("2", json!([one, bad])))
        .unwrap());
    assert!(!s.observe_route_keys(A, &good).unwrap());
    assert!(s.pin_route_key(A, A_ID, "1", pk).unwrap());
    assert!(s.observe_route_keys(A, &good).unwrap());
    assert!(!s.pin_route_key(A, A_ID, "1", pk).unwrap());
    assert!(!s.observe_route_keys(A, &health("1", json!([one]))).unwrap());
    assert!(!s.observe_route_keys(A, &good).unwrap());
    assert!(s.pin_route_key(A, A_ID, "2", next).unwrap());
    assert!(s.observe_route_keys(A, &good).unwrap());
    // The exact historical fixture remains independently verifiable.
    let i = &wire["fact"]["input"];
    let f = json!({"hub_id":i[1],"name":i[2],"id":i[3],"from_owner":i[4],"to_owner":i[5],
        "content_digest":i[6],"accepted_at":i[7],"key_version":i[8],"signature":wire["fact"]["signature"]});
    assert!(s.with(|c| store_routes::trust::verified(c, &f)).unwrap());
    let mut f = f;
    f["name"] = json!("wrong");
    assert!(!s.with(|c| store_routes::trust::verified(c, &f)).unwrap());
}

#[test]
fn routes_manifest_recovery_survives_restart_and_never_creates_mail() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("app.db");
    let s = Store::open(&db).unwrap();
    setup(&s);
    let (a, pk) = signed(A);
    let (b, remote) = signed(B);
    assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
    let mut bad = a.clone();
    bad["route_facts"]["facts"][0]["name"] = json!("Wrong");
    assert!(!admit(&s, A, bad));
    assert!(admit(&s, A, a.clone()));
    let page = |s: &Store| s.route_page(A, A_ID, ME, "device").unwrap().unwrap();
    let start = page(&s);
    assert_eq!(start.request(), Some(""));
    let reset = json!({"reset":true,"cursor":"high","more":false,"changes":[]});
    assert!(s.apply_route_page(&start, &reset).unwrap());
    assert!(!s.apply_route_page(&start, &reset).unwrap());
    drop(s);
    let s = Store::open(&db).unwrap();
    let p = page(&s);
    assert!(p.resetting());
    assert_eq!(s.reset_ids(&p).unwrap(), ["m1"]);
    assert!(!s.finish_reset_id(&p, None, None).unwrap());
    let mut m = a["route_facts"].clone();
    m["facts"]
        .as_array_mut()
        .unwrap()
        .push(b["route_facts"]["facts"][0].clone());
    assert!(s.finish_reset_id(&p, Some("m1"), Some(&m)).unwrap());
    assert!(s.finish_reset_id(&page(&s), None, None).unwrap());
    assert_eq!(page(&s).request(), Some("high"));
    assert_eq!(s.signed_acceptances("m1").unwrap().len(), 1);
    assert!(s.pin_route_key(B, B_ID, "1", &remote).unwrap());
    assert_eq!(s.signed_acceptances("m1").unwrap().len(), 2);
    assert_eq!(s.message_hubs("m1").unwrap(), [A]);
    let p = page(&s);
    let mut changes = json!({"reset":false,"cursor":"next","more":true,"changes":[
        {"id":"m1","route_facts":m},{"id":"absent","route_facts":m}]});
    changes["changes"][0]["route_facts"]["settled"] = json!(true);
    let mut bad = changes.clone();
    bad["changes"][1]["id"] = json!("../oops");
    assert!(!s.apply_route_page(&p, &bad).unwrap());
    assert_eq!(page(&s), p);
    assert_eq!(held_manifest(&s, A)["settled"], false);
    assert!(s.apply_route_page(&p, &changes).unwrap());
    assert_eq!(page(&s).request(), Some("next"));
    assert!(s.message("absent").unwrap().is_none());
    assert_eq!(s.unread(THEM).unwrap(), 1);
    assert_eq!(
        s.route_page(A, A_ID, ME, "another")
            .unwrap()
            .unwrap()
            .request(),
        Some("")
    );
    assert!(s.route_page(A, B_ID, ME, "device").unwrap().is_none());
    let mut changed = m;
    changed["settled"] = json!(true);
    let update = |generation: &str, state: &str| {
        changed["generation"] = json!(generation);
        changed["outcomes"] = json!([{"hub_id":B_ID,"state":state}]);
        json!({"reset":false,"cursor":format!("{generation}{state}"),"more":false,"changes":[{"id":"m1","route_facts":changed}]})
    };
    let mut update = update;
    for (g, state, expected) in [
        ("2", "refused", "refused"),
        ("2", "pending", "refused"),
        ("3", "pending", "pending"),
        ("3", "cancelled", "cancelled"),
        ("4", "pending", "cancelled"),
    ] {
        s.apply_route_page(&page(&s), &update(g, state)).unwrap();
        assert_eq!(held_manifest(&s, A)["outcomes"][0]["state"], expected);
    }
    assert!(s.message("m1").unwrap().is_some());
}

#[test]
fn routes_enrollment_precedes_keyed_delivery_and_owner_change_fences_reset() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    let (m, pk) = signed(A);
    let key = json!({"public_key":pk,"version":"1"});
    let mut health: crate::hub::Health = serde_json::from_value(json!({
        "ok":true,"name":"fake","hub_id":A_ID,"route_key":key,"route_keys":[key]}))
    .unwrap();
    assert!(!s.observe_route_keys(A, &health).unwrap());
    assert!(!admit(&s, A, m.clone()));
    assert!(s.message("m1").unwrap().is_none());
    assert!(s.routed_or_pending("m1").unwrap());
    assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
    assert!(s.observe_route_keys(A, &health).unwrap());
    assert!(admit(&s, A, m));
    let page = || s.route_page(A, A_ID, ME, "device").unwrap().unwrap();
    let reset = json!({"reset":true,"cursor":"high","more":false,"changes":[]});
    assert!(s.apply_route_page(&page(), &reset).unwrap());
    let old = page();
    assert_eq!(s.reset_ids(&old).unwrap(), ["m1"]);
    s.set_roster(
        A,
        &[serde_json::from_value(
            json!({"kind":"person","slug":ME,"picture_owner":"c".repeat(64)}),
        )
        .unwrap()],
    )
    .unwrap();
    assert!(s.reset_ids(&old).unwrap().is_empty());
    assert!(!s.finish_reset_id(&old, Some("m1"), None).unwrap());
    assert!(s.apply_route_page(&page(), &reset).unwrap());
    assert!(s.reset_ids(&page()).unwrap().is_empty());
    assert!(s.finish_reset_id(&page(), None, None).unwrap());
    assert_eq!(page().request(), Some("high"));
    health.hub_id = Some(B_ID.to_string());
    assert!(!s.observe_route_keys(A, &health).unwrap());
    assert!(s.signed_acceptances("m1").unwrap().is_empty());
    assert!(s.route_page(A, A_ID, ME, "device").unwrap().is_none());
}

// Mail hub 98f1d28, copy_acceptance::named_copy_survives_reopen_with_its_original_fact_and_local_reference.
// Synthetic peers and local key. The fixture digest comes from the canonical
// JSON array independent of the Rust projection under test.
#[test]
fn routes_named_server_envelope_projects_only_the_opaque_digest_slot() {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[14; 32]).unwrap();
    let pk = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
    let mut packet: Value =
        serde_json::from_str(include_str!("../tests/named-envelope-v1.json")).unwrap();
    let f = &mut packet["route_facts"]["facts"][0];
    let bytes = orgtree_mailhub_routing::wire::canonical(&json!([
        "mailhub/fact/v1",
        f["hub_id"],
        f["name"],
        f["id"],
        f["from_owner"],
        f["to_owner"],
        f["content_digest"],
        f["accepted_at"],
        f["key_version"]
    ]))
    .unwrap();
    f["signature"] = json!(URL_SAFE_NO_PAD.encode(pair.sign(&bytes).as_ref()));
    for (field, value, ok) in [
        ("thread_id", json!("other"), false),
        ("thread_id", json!("Topic"), false),
        ("thread_ref", json!("2"), false),
        ("thread", json!("other"), false),
        ("conversation", json!("thread:other"), false),
        ("thread_id", Value::Null, true),
        ("thread_id", json!("topic"), true),
    ] {
        let s = Store::open_in_memory().unwrap();
        setup(&s);
        let thread = serde_json::from_value(json!({"with":THEM,"thread":"topic","id":"1",
            "state":"open","peer_owner":"b".repeat(64)}))
        .unwrap();
        s.put_thread(A, &thread).unwrap();
        assert!(s.pin_route_key(A, A_ID, "1", &pk).unwrap());
        let mut m = packet.clone();
        m[field] = value;
        assert_eq!(admit(&s, A, m.clone()), ok, "{field} = {}", m[field]);
        assert_eq!(
            s.signed_acceptances("named").unwrap().len(),
            usize::from(ok)
        );
        assert_eq!(s.unread(&format!("{THEM}/topic")).unwrap(), u64::from(ok));
        assert_eq!(s.unread(THEM).unwrap(), 0);
    }
}

#[test]
fn routes_main_opaque_id_is_still_hashed() {
    let s = Store::open_in_memory().unwrap();
    setup_pinned(&s);
    let mut m = copy(A);
    m["thread_id"] = json!("topic");
    assert!(!admit(&s, A, m));
    assert!(admit(&s, A, copy(A)));
}

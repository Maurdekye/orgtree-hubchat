use super::*;
use crate::store::Comparison;
fn vectors() -> Value {
    serde_json::from_str(include_str!("../tests/route-key-comparison-v1.json")).unwrap()
}
fn health(secure: bool, rotated: bool) -> Value {
    let wire: Value = serde_json::from_str(include_str!("../tests/routing-wire-v1.json")).unwrap();
    let r = &wire["rotation"];
    let one = json!({"version":"1","public_key":r["public_key"]});
    let two = json!({"version":"2","public_key":r["input"][4],"previous":"1","endorsement":r["signature"]});
    let mut h = json!({"ok":true,"name":"local","secure":secure,"hub_id":A_ID,
        "features":[RETAINED_COPY_READS_V1],
        "route_key":one,"route_keys":[one]});
    if secure {
        h["token"] = json!({"kind":"member","valid":true,"id":"tok-member-1"});
    }
    if rotated {
        h["route_key"] = json!({"version":"2","public_key":r["input"][4]});
        h["route_keys"] = json!([one, two]);
    }
    h
}
fn serve(h: &FakeHub, answer: Value) {
    h.cancel_status
        .lock()
        .unwrap()
        .insert("/healthz".into(), (200, answer.to_string()));
}
fn attach(e: &Arc<Engine>, h: &FakeHub, secure: bool) {
    let url = &h.url;
    e.store.add_hub(url, "t").unwrap();
    e.store.set_hub_feeds(url, Some(A_ID), false, None).unwrap();
    attach_hub(e, url, "local", HubState::Connected, &[RETAINED_COPY_READS_V1]);
    {
        let mut hubs = e.hubs.lock().unwrap();
        let r = hubs.get_mut(url).unwrap();
        r.client = r.client.clone().bind_stop(r.stop.clone());
        r.status.hub_id = Some(A_ID.into());
        r.status.secure = secure;
    }
    if secure {
        e.set_hub_token(url, Some("fixture".into())).unwrap();
    }
    let answer = health(secure, false);
    assert!(!e
        .store
        .observe_route_keys(url, &serde_json::from_value(answer.clone()).unwrap())
        .unwrap());
    serve(h, answer);
}
async fn fixture(secure: bool) -> (FakeHub, Arc<Engine>) {
    let h = FakeHub::start().await;
    let (e, _, _) = if secure {
        make_route_engine(&h.url)
    } else {
        make_route_engine_open_fixture(&h.url)
    };
    e.set_device("device", "fixture");
    attach(&e, &h, secure);
    (h, e)
}
async fn compare(e: &Engine, h: &FakeHub) -> (String, Comparison) {
    let t = e.begin_comparison(&h.url).unwrap();
    let rows = e.comparison_choices(&t).await.unwrap();
    assert_eq!(rows.len(), 1);
    (t, rows.into_iter().next().unwrap())
}

#[tokio::test]
async fn routes_enrollment_explicit_open_or_member_only_and_no_replay() {
    for secure in [false, true] {
        let (h, e) = fixture(secure).await;
        let (t, c) = compare(&e, &h).await;
        assert_eq!(c.hub_id, A_ID);
        assert_eq!(
            c.fingerprint,
            vectors()["initial"]["keys"][0]["fingerprint"]
        );
        assert_eq!(c.role, "current");
        assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
        e.confirm_comparison(&t, c.clone()).await.unwrap();
        assert!(e.confirm_comparison(&t, c).await.is_err());
        let v = e.route_verification(&h.url).unwrap();
        assert_eq!(v.status, "verified");
        assert!(v.confirmed_ms.is_some());
        assert_eq!(h.calls("GET", "/healthz").len(), 2);
        assert!(h.calls("POST", "/").is_empty());
    }
}
#[tokio::test]
async fn routes_enrollment_both_probes_require_current_member_and_unchanged_mode() {
    let (h, e) = fixture(true).await;
    for token in [
        json!({"valid":true,"kind":"operator","id":"tok-member-1"}),
        json!({"valid":true,"id":"tok-member-1"}),
        json!({"valid":true,"kind":"unknown","id":"tok-member-1"}),
        json!({"valid":false,"kind":"member","id":"tok-member-1"}),
        Value::Null,
    ] {
        let mut bad = health(true, false);
        bad["token"] = token;
        serve(&h, bad.clone());
        let t = e.begin_comparison(&h.url).unwrap();
        assert!(e.comparison_choices(&t).await.is_err());
        serve(&h, health(true, false));
        let (t, c) = compare(&e, &h).await;
        serve(&h, bad);
        assert!(e.confirm_comparison(&t, c).await.is_err());
        assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
    }
    serve(&h, health(true, false));
    e.set_hub_token(&h.url, None).unwrap();
    let gets_before = h.calls("GET", "/healthz").len();
    assert!(e.begin_comparison(&h.url).is_err());
    assert_eq!(h.calls("GET", "/healthz").len(), gets_before);
    for secure in [false, true] {
        let (h, e) = fixture(secure).await;
        let (t, c) = compare(&e, &h).await;
        serve(&h, health(!secure, false));
        assert!(e.confirm_comparison(&t, c).await.is_err());
        assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
    }
}

#[tokio::test]
async fn routes_enrollment_changed_connection_identity_or_credential_fails_closed() {
    for change in 0..11 {
        let (h, e) = fixture(true).await;
        let (t, c) = compare(&e, &h).await;
        match change {
            0 => {
                e.set_hub_token(&h.url, None).unwrap();
                e.set_hub_token(&h.url, Some("fixture".into())).unwrap();
            }
            1 => e.set_device("next", "device"),
            2 => e
                .store
                .set_meta("identity.address", "other.aaaaaa")
                .unwrap(),
            3 => e.set_hub_enabled(&h.url, false).unwrap(),
            4 => e.remove_hub(&h.url, false).await.unwrap(),
            5 => e.shutdown(),
            6 => e.store.wipe().unwrap(),
            7 => {
                e.begin_comparison(&h.url).unwrap();
            }
            8 => {
                attach_hub(&e, &h.url, "local", HubState::Connected, &[]);
            }
            9 => serve(&h, health(true, true)),
            _ => e.cancel_comparison(&t),
        }
        assert!(e.confirm_comparison(&t, c).await.is_err(), "case {change}");
        assert!(e.route_verification(&h.url).unwrap().confirmed_ms.is_none());
    }
}

#[tokio::test]
async fn routes_enrollment_claim_remains_cancellable_and_expires_during_confirmation() {
    use std::future::{poll_fn, Future};
    use std::task::Poll;
    for change in 0..5 {
        let (h, e) = fixture(false).await;
        let (t, c) = compare(&e, &h).await;
        let mut claimed = Box::pin(e.confirm_comparison(&t, c.clone()));
        poll_fn(|cx| {
            assert!(claimed.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        match change {
            0 => e.cancel_comparison(&t),
            1 => e.enrollment.lock().unwrap().expire(),
            2 => e.shutdown(),
            3 => assert!(e.confirm_comparison(&t, c.clone()).await.is_err()),
            _ => e.set_device("replaced", "test"),
        }
        assert!(claimed.await.is_err());
        assert!(e.confirm_comparison(&t, c).await.is_err());
        assert!(e.route_verification(&h.url).unwrap().confirmed_ms.is_none());
    }
}
#[tokio::test]
async fn routes_enrollment_operator_vectors_and_malformed_keys() {
    let (h, e) = fixture(false).await;
    let v = vectors();
    for key in v["reject_public_key"].as_array().unwrap() {
        let mut bad = health(false, false);
        bad["route_key"]["public_key"] = key.clone();
        bad["route_keys"][0]["public_key"] = key.clone();
        serve(&h, bad);
        let t = e.begin_comparison(&h.url).unwrap();
        assert!(e.comparison_choices(&t).await.is_err());
    }
    for version in v["valid_version_strings"].as_array().unwrap() {
        let mut view = health(false, false);
        view["route_key"]["version"] = version.clone();
        view["route_keys"][0]["version"] = version.clone();
        serve(&h, view);
        let (t, c) = compare(&e, &h).await;
        assert_eq!(c.version, *version);
        e.cancel_comparison(&t);
    }
    serve(&h, health(false, false));
    for bad in v["reject_against_initial"].as_array().unwrap() {
        let (t, c) = compare(&e, &h).await;
        let mut row = serde_json::to_value(&c).unwrap();
        row[bad["field"].as_str().unwrap()] = bad["value"].clone();
        if let Ok(changed) = serde_json::from_value(row) {
            assert!(e.confirm_comparison(&t, changed).await.is_err());
            assert!(e.confirm_comparison(&t, c).await.is_err());
        } else {
            e.cancel_comparison(&t);
        }
    }
    assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
}

#[tokio::test]
async fn routes_enrollment_current_then_independent_history_and_alias_reconfirmation() {
    let (h, e) = fixture(false).await;
    let alias = FakeHub::start().await;
    attach(&e, &alias, false);
    serve(&h, health(false, true));
    serve(&alias, health(false, true));
    let (t, c) = compare(&e, &h).await;
    let view = vectors();
    assert_eq!(c.fingerprint, view["rotated"]["keys"][1]["fingerprint"]);
    e.confirm_comparison(&t, c).await.unwrap();
    let time = e.route_verification(&h.url).unwrap().confirmed_ms;
    let t = e.begin_comparison(&h.url).unwrap();
    let mut choices = e.comparison_choices(&t).await.unwrap();
    assert_eq!(choices.len(), 2);
    let old = choices.remove(0);
    assert_eq!(old.role, "historical");
    assert_eq!(old.fingerprint, view["rotated"]["keys"][0]["fingerprint"]);
    e.confirm_comparison(&t, old).await.unwrap();
    assert_eq!(e.route_verification(&h.url).unwrap().confirmed_ms, time);
    let (t, c) = compare(&e, &h).await;
    assert_eq!(c.version, "2");
    e.cancel_comparison(&t);
    assert_eq!(
        e.route_verification(&alias.url).unwrap().status,
        "unverified"
    );
    let (t, c) = compare(&e, &alias).await;
    e.confirm_comparison(&t, c).await.unwrap();
    let bad = serde_json::from_value(health(false, false)).unwrap();
    assert!(!e.store.observe_route_keys(&h.url, &bad).unwrap());
    assert_eq!(
        e.route_verification(&alias.url).unwrap().status,
        "suspended"
    );
    let (t, c) = compare(&e, &h).await;
    e.confirm_comparison(&t, c).await.unwrap();
    assert_eq!(e.route_verification(&h.url).unwrap().status, "verified");
    assert_ne!(e.route_verification(&alias.url).unwrap().status, "verified");
}
#[tokio::test]
async fn routes_enrollment_rechecks_history_and_deadline_in_transaction() {
    let (h, e) = fixture(false).await;
    let url = &h.url;
    let account = e.me().address();
    let state = e.store.enrollment_state(url, &account).unwrap().unwrap();
    let offer = state
        .offer_open_fixture_for_test(&serde_json::from_value(health(false, true)).unwrap(), false)
        .unwrap();
    let count = std::cell::Cell::new(0);
    assert!(!e
        .store
        .confirm_enrollment(url, &account, &state, &offer, &offer.choices[0], 1, || {
            count.set(count.get() + 1);
            count.get() == 1
        })
        .unwrap());
    assert_eq!(count.get(), 2);
    assert_eq!(e.route_verification(url).unwrap().status, "unverified");
    let (t, c) = compare(&e, &h).await;
    assert!(e
        .store
        .pin_route_key(
            url,
            A_ID,
            "1",
            vectors()["public_keys"][0]["public_key"].as_str().unwrap()
        )
        .unwrap());
    assert!(e.confirm_comparison(&t, c).await.is_err());
    assert!(e.route_verification(url).unwrap().confirmed_ms.is_none());
}

#[tokio::test]
async fn routes_enrollment_changed_and_restored_clone_during_probe() {
    use std::future::{poll_fn, Future};
    use std::task::Poll;
    let (h, e) = fixture(true).await;
    let (t, c) = compare(&e, &h).await;
    let mut claimed = Box::pin(e.confirm_comparison(&t, c));
    poll_fn(|cx| {
        assert!(claimed.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    let aux = e.hub_client(&h.url).unwrap();
    aux.set_access_token(Some("changed".into()));
    let _other = aux.with_access_token(Some("fixture".into()));
    assert!(claimed.await.is_err());
    assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
    let (t, c) = compare(&e, &h).await;
    e.confirm_comparison(&t, c).await.unwrap();
}
#[tokio::test]
async fn routes_enrollment_clone_only_member_cannot_stand_in_for_saved_one() {
    let (h, e) = fixture(true).await;
    e.set_hub_token(&h.url, None).unwrap();
    let aux = e.hub_client(&h.url).unwrap();
    let _other = aux.with_access_token(Some("fixture".into()));
    assert!(e.hub_token_for(&h.url).is_none());
    assert!(e.begin_comparison(&h.url).is_err());
    assert!(!e.hub_client(&h.url).unwrap().has_access_token());
    assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
}
async fn legacy_only(secure: bool) {
    let (h, e) = fixture(secure).await;
    let mut answer = health(secure, false);
    if secure {
        answer["token"] = json!({"valid":true,"role":"member","id":"tok-member-1"});
    } else {
        answer.as_object_mut().unwrap().remove("secure");
    }
    serve(&h, answer.clone());
    let legacy = e.hub_client(&h.url).unwrap().healthz().await.unwrap();
    assert_eq!(legacy.secure, secure);
    if secure {
        assert_eq!(legacy.token.unwrap().kind.as_deref(), Some("member"));
    }
    let t = e.begin_comparison(&h.url).unwrap();
    assert!(e.comparison_choices(&t).await.is_err());
    serve(&h, health(secure, false));
    let (t, c) = compare(&e, &h).await;
    serve(&h, answer);
    assert!(e.confirm_comparison(&t, c).await.is_err());
    assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
}
#[tokio::test]
async fn routes_enrollment_requires_member_kind_not_legacy_role() {
    legacy_only(true).await;
}
#[tokio::test]
async fn routes_enrollment_requires_explicit_open_mode() {
    legacy_only(false).await;
}

#[tokio::test]
async fn routes_enrollment_reconnected_carrier_same_runtime_unchanged_health() {
    use std::future::{poll_fn, Future};
    use std::task::Poll;
    let (h, e) = fixture(false).await;
    let client = e.hub_client(&h.url).unwrap();
    let before = client.carrier_epoch().await;
    let (t, c) = compare(&e, &h).await;
    let mut claimed = Box::pin(e.confirm_comparison(&t, c));
    poll_fn(|cx| {
        assert!(claimed.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    client.carrier.test_reconnect().await;
    assert_ne!(e.hub_client(&h.url).unwrap().carrier_epoch().await, before);
    assert!(claimed.await.is_err());
    assert_eq!(e.route_verification(&h.url).unwrap().status, "unverified");
    let (t, c) = compare(&e, &h).await;
    e.confirm_comparison(&t, c).await.unwrap();
}

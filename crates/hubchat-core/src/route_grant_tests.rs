//! What a hub's multi-hub mail does while the read grant is missing (1.10.0
//! release review): nothing is lost, and it all comes once there is a grant.
use super::*;

const FROM: &str = "1-0-0000000000000000";
const NEXT: &str = "2-0-0000000000000000";

fn answer(cursor: &str, changes: Vec<Value>, me: &str) -> String {
    json!({"name": "Auth2b", "cursor": cursor, "more": false, "changes": changes,
        "roster": [{"slug": THEM, "kind": "person", "picture_owner": "b".repeat(64)},
                   {"slug": me, "kind": "person", "picture_owner": "a".repeat(64)}]})
    .to_string()
}

async fn soon(what: &str, mut ok: impl FnMut() -> bool) {
    let t0 = std::time::Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(8), "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The request for the grant fails once. A message beyond a full waiting list
/// and a deletion come meanwhile. Ordinary mail goes on, and the hub is asked
/// again by itself, without another connection.
#[tokio::test]
async fn a_failed_grant_request_is_made_again_and_nothing_is_lost_until_then() {
    let pk = pubkey_for_seed(41);
    let features = all_r1_features();
    let health_json = secure_health_json(A_ID, &pk, "tok-a1", "member", false, &features);
    let hub = Auth2bHub::start(health_json.clone()).await;
    let url = hub.url.clone();
    let (e, events, s) = make_route_engine(&url);
    let me = e.me().address();
    e.set_device("dev-grant", "Dev Grant");
    let (client, stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    seed_roster(&s, &url, &me);
    assert!(s.pin_route_key(&url, A_ID, "1", &pk).unwrap());
    s.set_meta(&cursor_key(&url), FROM).unwrap();
    let held = signed_copy(A_ID, 41, "m-held", &me, "unsent meanwhile", None);
    assert!(s.upsert_synced_authorized_for_test(&url, &me, &serde_json::from_value(held).unwrap(), 0, false).unwrap());

    let many: Vec<String> = (0..300).map(|n| format!("m-many-{n:03}")).collect();
    let mut changes: Vec<Value> = many
        .iter()
        .map(|id| json!({"type": "message", "message": signed_copy(A_ID, 41, id, &me, "one of many", None)}))
        .collect();
    changes.push(json!({"type": "deleted", "id": "m-held", "from": THEM}));
    changes.push(json!({"type": "message", "message": ordinary_msg("m-plain", &me, "ordinary", "2026-12-20T00:00:09.000Z")}));

    hub.push("GET", "/healthz", 500, "{}");
    let page = answer(NEXT, changes, &me);
    hub.push("POST", "/api/sync", 200, page.clone());
    let (first, go) = hub.arm_barrier("POST", "/api/sync");
    let (e2, u2, stop2) = (e.clone(), url.clone(), stop.clone());
    let health: Health = serde_json::from_value(health_json).unwrap();
    let session = tokio::spawn(async move { e2.sync_session(&client, &u2, &stop2, &Profile::default(), &health).await });
    tokio::time::timeout(Duration::from_secs(5), first.notified()).await.unwrap();
    // the next request stays parked, as on a hub without news
    let (parked, _never) = hub.arm_barrier("POST", "/api/sync");
    go.notify_one();
    soon("ordinary mail without a grant", || s.message("m-plain").unwrap().is_some()).await;
    tokio::time::timeout(Duration::from_secs(5), parked.notified()).await.expect("the session goes on");
    assert_eq!(s.meta(&cursor_key(&url)).unwrap().as_deref(), Some(NEXT));
    assert!(s.message(&many[0]).unwrap().is_none() && s.message("m-held").unwrap().is_some());

    // the hub sends the same again from where something was refused
    hub.push("POST", "/api/sync", 200, page);
    soon("every message", || many.iter().all(|id| s.message(id).unwrap().is_some())).await;
    soon("the unsent one gone", || s.message("m-held").unwrap().is_none()).await;
    let asked: Vec<Value> = hub.calls("POST", "/api/sync").iter().map(|r| serde_json::from_str(&r.body).unwrap()).collect();
    assert_eq!(asked[2]["cursor"], FROM, "back to where something was refused");
    let alerts: Vec<String> = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|ev| match ev {
            Event::Incoming { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(alerts.len(), 301, "each once");
    assert_eq!(alerts[1..], many[..], "in the order they came");
    assert_eq!(table_count(&s, "SELECT count(*) FROM route_pending"), 0);
    soon("the place is forgotten", || s.meta(&format!("sync.refused_from.{url}")).unwrap().is_none()).await;
    stop.cancel();
    let _ = session.await;
}

/// Copies that waited are all taken in at once, not eight an answer.
#[tokio::test]
async fn everything_that_waited_comes_with_the_first_answer() {
    let pk = pubkey_for_seed(42);
    let features = all_r1_features();
    let health_json = secure_health_json(A_ID, &pk, "tok-a1", "member", false, &features);
    let hub = Auth2bHub::start(health_json.clone()).await;
    let url = hub.url.clone();
    let (e, _, s) = make_route_engine(&url);
    let me = e.me().address();
    e.set_device("dev-wait", "Dev Wait");
    let (client, stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    seed_roster(&s, &url, &me);
    assert!(s.pin_route_key(&url, A_ID, "1", &pk).unwrap());
    s.set_meta(&cursor_key(&url), FROM).unwrap();
    let delivery = crate::store::Delivery { at: "t0", public_reads: false, latch_unread: false, notify: true, quiet: false };
    let ids: Vec<String> = (0..30).map(|n| format!("m-wait-{n:02}")).collect();
    for id in &ids {
        let m = serde_json::from_value(signed_copy(A_ID, 42, id, &me, "waited", None)).unwrap();
        let out = s
            .upsert_live_synced_at_outcome_with_auth(&url, &me, &m, 0, delivery, crate::store::RouteReadAuth::Unauthorized)
            .unwrap();
        assert!(!out.accepted);
    }
    assert_eq!(table_count(&s, "SELECT count(*) FROM route_pending"), 30);
    hub.push("POST", "/api/sync", 200, answer(NEXT, vec![], &me));
    let health: Health = serde_json::from_value(health_json).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), e.sync_session(&client, &url, &stop, &Profile::default(), &health)).await.unwrap();
    let here = ids.iter().filter(|id| s.message(id).unwrap().is_some()).count();
    assert_eq!(here, 30);
}

/// An open hub needs no token. An old one still saved for it, which the hub
/// calls invalid, doesn't keep its multi-hub mail hidden.
#[tokio::test]
async fn an_old_token_on_an_open_hub_keeps_nothing_hidden() {
    let pk = pubkey_for_seed(43);
    let features = all_r1_features();
    let mut health_json = secure_health_json(A_ID, &pk, "tok-a1", "member", false, &features);
    health_json["secure"] = json!(false);
    health_json["token"] = json!({"valid": false, "code": "hub_token_invalid"});
    let hub = Auth2bHub::start(health_json.clone()).await;
    let url = hub.url.clone();
    let (e, _, s) = make_route_engine(&url);
    let me = e.me().address();
    e.set_device("dev-open", "Dev Open");
    let (client, stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    e.hubs.lock().unwrap().get_mut(&url).unwrap().status.secure = false;
    seed_roster(&s, &url, &me);
    s.set_meta(&cursor_key(&url), FROM).unwrap();
    let good = signed_copy(A_ID, 43, "m-open", &me, "shown", None);
    // signed by somebody else: the check of the sender stays
    let forged = signed_copy(A_ID, 44, "m-forged", &me, "not shown", None);
    hub.push("POST", "/api/sync", 200, answer(NEXT, vec![json!({"type": "message", "message": good}), json!({"type": "message", "message": forged})], &me));
    let health: Health = serde_json::from_value(health_json).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), e.sync_session(&client, &url, &stop, &Profile::default(), &health)).await.unwrap();
    assert!(s.message("m-open").unwrap().is_some());
    assert!(s.message("m-forged").unwrap().is_none());
}

/// A hub whose answers name another version than its `/healthz` (kept by something in between) takes
/// the grant away with every answer. Its mail still comes.
#[tokio::test]
async fn a_grant_that_never_outlasts_an_answer_doesnt_stop_the_mail() {
    let pk = pubkey_for_seed(45);
    let features = all_r1_features();
    let mut health_json = secure_health_json(A_ID, &pk, "tok-a1", "member", false, &features);
    health_json["version"] = json!("2.11.0");
    let hub = Auth2bHub::start(health_json.clone()).await;
    let url = hub.url.clone();
    let (e, events, s) = make_route_engine(&url);
    let me = e.me().address();
    e.set_device("dev-cut", "Dev Cut");
    let (client, stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    seed_roster(&s, &url, &me);
    assert!(s.pin_route_key(&url, A_ID, "1", &pk).unwrap());
    s.set_meta(&cursor_key(&url), FROM).unwrap();
    let changes = vec![
        json!({"type": "message", "message": signed_copy(A_ID, 45, "m-copy", &me, "through several hubs", None)}),
        json!({"type": "message", "message": ordinary_msg("m-plain", &me, "ordinary", "2026-12-20T00:00:09.000Z")}),
    ];
    let mut page: Value = serde_json::from_str(&answer(NEXT, changes, &me)).unwrap();
    page["version"] = json!("2.12.0");
    let health: Health = serde_json::from_value(health_json).unwrap();
    for _ in 0..5 {
        if s.message("m-copy").unwrap().is_some() {
            break;
        }
        hub.push("POST", "/api/sync", 200, page.to_string());
        let _ = tokio::time::timeout(Duration::from_secs(5), e.sync_session(&client, &url, &stop, &Profile::default(), &health)).await.unwrap();
    }
    assert!(s.message("m-copy").unwrap().is_some() && s.message("m-plain").unwrap().is_some());
    let alerts = events.0.lock().unwrap().iter().filter(|ev| matches!(ev, Event::Incoming { .. })).count();
    assert_eq!(alerts, 2);
}

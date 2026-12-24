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
        assert!(t0.elapsed() < Duration::from_secs(60), "never: {what}");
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
    tokio::time::timeout(Duration::from_secs(60), first.notified()).await.unwrap();
    // the next request stays parked, as on a hub without news
    let (parked, let_go) = hub.arm_barrier("POST", "/api/sync");
    go.notify_one();
    soon("ordinary mail without a grant", || s.message("m-plain").unwrap().is_some()).await;
    tokio::time::timeout(Duration::from_secs(5), parked.notified()).await.expect("the session goes on");
    assert_eq!(s.meta(&cursor_key(&url)).unwrap().as_deref(), Some(NEXT));
    assert!(s.message(&many[0]).unwrap().is_none() && s.message("m-held").unwrap().is_some());

    // the hub sends the same again from where something was refused
    hub.push("POST", "/api/sync", 200, page);
    let asked = || -> Vec<Value> { hub.calls("POST", "/api/sync").iter().map(|r| serde_json::from_str(&r.body).unwrap()).collect() };
    // on a slow PC the grant is there before the parked request: then that is the one from there
    if asked()[1]["cursor"] == FROM {
        let_go.notify_one();
    }
    soon("every message", || many.iter().all(|id| s.message(id).unwrap().is_some())).await;
    soon("the unsent one gone", || s.message("m-held").unwrap().is_none()).await;
    assert!(asked()[1..].iter().take(2).any(|r| r["cursor"] == FROM), "back to where something was refused");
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
        let out = s.upsert_live_run(&url, &me, &[&m], 0, delivery).unwrap();
        assert!(out.len() == 1 && !out[0].accepted);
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

/// Two hubs with the contact's devices: A is connected, B in `state`. No grant yet on either.
struct Two {
    e: Arc<Engine>,
    s: Arc<Store>,
    features: Vec<&'static str>,
}
const A: &str = "http://127.0.0.1:1";
const B: &str = "http://127.0.0.1:2";

impl Two {
    /// `known`: B was connected before; else this is its first connection since the start.
    fn new(state: HubState, known: bool) -> Two {
        let features = [&all_r1_features()[..], &[engine_enrollment::DEVICE_ROUTES_V1, "message_copies_v1", "push_ids_v1"]].concat();
        let (e, _, s) = make_route_engine(A);
        let me = e.me().address();
        for (url, id, seed) in [(A, A_ID, 46), (B, B_ID, 47)] {
            attach_secure_hub(&e, url, id, None, &features);
            seed_roster(&s, url, &me);
            assert!(s.pin_route_key(url, id, "1", &pubkey_for_seed(seed)).unwrap());
            s.keep_people(id, &[("a".repeat(64), false), ("b".repeat(64), false)], crate::engine::unix_ms()).unwrap();
        }
        e.restore_people().unwrap();
        let two = Two { e, s, features };
        two.set(state, known);
        two
    }
    fn set(&self, state: HubState, known: bool) {
        let mut hubs = self.e.hubs.lock().unwrap();
        let status = &mut hubs.get_mut(B).unwrap().status;
        status.state = state;
        status.features = if known { self.features.iter().map(|f| f.to_string()).collect() } else { vec![] };
    }
    /// Let this happen right after the hubs were read.
    fn meanwhile(&self, f: impl FnOnce(&Two) + 'static) {
        let two = Two { e: self.e.clone(), s: self.s.clone(), features: self.features.clone() };
        engine_legs::MEANWHILE.with(|m| *m.borrow_mut() = Some(Box::new(move || f(&two))));
    }
    fn write(&self, peer: &str) -> Message {
        self.s.queue_outgoing(&NewOutgoing { id: "m".into(), peer: peer.into(), body: "hello".into(), kind: None, reply_to: None, attachments: vec![] }, &now()).unwrap();
        // as the send worker does before it plans
        self.s.set_state("m", "sending", None).unwrap();
        self.s.message("m").unwrap().unwrap()
    }
    /// Plan it, again if it waits, and say which hubs have a copy to take.
    fn plan(&self, m: &Message) -> Vec<String> {
        let usual = self.e.connected_hubs().into_iter().find(|h| h.0 == A).unwrap();
        if matches!(self.e.plan_send(m, &usual).unwrap(), engine_legs::Plan::Wait) {
            self.e.plan_send(m, &usual).unwrap();
        }
        let mut hubs = self.s.leg_hubs("m").unwrap();
        hubs.sort();
        hubs
    }
    fn thread_on_a(&self) -> String {
        let t = json!({"id": "7", "with": THEM, "thread": "plan", "state": "open", "rev": 1, "picture_owner": "b".repeat(64)});
        self.s.put_thread(A, &serde_json::from_value(t).unwrap()).unwrap();
        crate::chat::key(THEM, Some("plan"))
    }
}

/// Nothing happens in between: whatever B is doing, it gets its copy.
#[tokio::test]
async fn both_hubs_get_a_copy_when_nothing_happens_in_between() {
    for (state, known) in [(HubState::Connected, true), (HubState::Connecting, true), (HubState::Disconnected, false)] {
        let two = Two::new(state.clone(), known);
        let m = two.write(THEM);
        assert_eq!(two.plan(&m), [A, B], "{state:?}");
    }
}

/// A hub connects while a message is being planned. It gets its copy: it is never left out.
#[tokio::test]
async fn a_hub_that_connects_again_while_a_message_is_planned_gets_its_copy() {
    let two = Two::new(HubState::Connecting, true);
    let m = two.write(THEM);
    two.meanwhile(|t| t.set(HubState::Connected, true));
    assert_eq!(two.plan(&m), [A, B]);
}

/// The same with its first connection since the start: the message waits for it.
#[tokio::test]
async fn a_hub_that_connects_first_while_a_message_is_planned_gets_its_copy() {
    let two = Two::new(HubState::Connecting, false);
    let m = two.write(THEM);
    two.meanwhile(|t| t.set(HubState::Connected, true));
    assert_eq!(two.plan(&m), [A, B]);
}

/// The read grant of a connected hub comes while a message is being planned.
#[tokio::test]
async fn a_hub_whose_grant_comes_while_a_message_is_planned_gets_its_copy() {
    let two = Two::new(HubState::Connected, true);
    let m = two.write(THEM);
    two.meanwhile(|t| {
        let mut hubs = t.e.hubs.lock().unwrap();
        for (url, id) in [(A, A_ID), (B, B_ID)] {
            let h = hubs.get_mut(url).unwrap();
            h.read_grant = Some(engine_enrollment::ReadGrant {
                grant_seq: 1,
                url: url.into(),
                hub_id: id.into(),
                account: String::new(),
                device: String::new(),
                binding: (0, 0),
                stop: h.stop.clone(),
                secure: true,
                member_token_id: None,
                features: engine_enrollment::ReadGrantFeatures { unread_membership: true, private_read: true, delete: true },
            });
        }
    });
    assert_eq!(two.plan(&m), [A, B]);
}

/// Somebody writes in a thread that a connected hub doesn't have yet, before there is a grant for that
/// hub: it owes the thread, and the message.
#[tokio::test]
async fn a_thread_spreads_to_a_hub_without_a_grant() {
    let two = Two::new(HubState::Connected, true);
    let key = two.thread_on_a();
    two.e.spread_thread(&key).unwrap();
    assert_eq!(two.s.thread_owing(THEM, "plan").unwrap(), [B]);
    let m = two.write(&key);
    assert_eq!(two.plan(&m), [A, B]);
}

/// The same with a hub that connects just then.
#[tokio::test]
async fn a_thread_spreads_to_a_hub_that_connects_just_then() {
    let two = Two::new(HubState::Connecting, true);
    let key = two.thread_on_a();
    two.meanwhile(|t| t.set(HubState::Connected, true));
    two.e.spread_thread(&key).unwrap();
    assert_eq!(two.s.thread_owing(THEM, "plan").unwrap(), [B]);
}
/// Mail is saved many messages at a time. When one can't be (here: the drive is full), those before it stay, the
/// rest and the place in the hub's mail don't, and the next session brings the rest: each once, in order.
#[tokio::test]
async fn a_sync_that_breaks_off_goes_on_without_losing_or_doubling() {
    let pk = pubkey_for_seed(44);
    let features = all_r1_features();
    let health_json = secure_health_json(A_ID, &pk, "tok-a1", "member", false, &features);
    let hub = Auth2bHub::start(health_json.clone()).await;
    let url = hub.url.clone();
    let (e, events, s) = make_route_engine(&url);
    let me = e.me().address();
    e.set_device("dev-run", "Dev Run");
    let (client, stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    seed_roster(&s, &url, &me);
    assert!(s.pin_route_key(&url, A_ID, "1", &pk).unwrap());
    s.set_meta(&cursor_key(&url), FROM).unwrap();
    // signed copies, one of them unsent in between, then ordinary mail
    let ids: Vec<String> = (0..260).map(|n| format!("m-run-{n:03}")).collect();
    let mut changes = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        let at = format!("2026-12-20T00:{:02}:{:02}.000Z", 1 + n / 60, n % 60);
        let m = if n < 130 { signed_copy(A_ID, 44, id, &me, "one of a run", None) } else { ordinary_msg(id, &me, "ordinary", &at) };
        changes.push(json!({"type": "message", "message": m}));
        if n == 100 {
            changes.push(json!({"type": "deleted", "id": "m-run-099", "from": THEM}));
        }
    }
    let page = answer(NEXT, changes, &me);
    let sql = |q: &'static str| s.with_for_test(|c| c.execute_batch(q)).unwrap();
    let health: Health = serde_json::from_value(health_json).unwrap();
    let here = || ids.iter().map(|id| s.message(id).unwrap().is_some()).collect::<Vec<_>>();
    for (bad, trigger) in [
        (33, "CREATE TRIGGER full BEFORE INSERT ON messages WHEN NEW.id='m-run-033' BEGIN SELECT RAISE(ABORT,'full'); END"),
        (170, "CREATE TRIGGER full BEFORE INSERT ON messages WHEN NEW.id='m-run-170' BEGIN SELECT RAISE(ABORT,'full'); END"),
    ] {
        sql(trigger);
        hub.push("POST", "/api/sync", 200, page.clone());
        let end = tokio::time::timeout(Duration::from_secs(8), e.sync_session(&client, &url, &stop, &Profile::default(), &health)).await.unwrap();
        assert!(end.is_err(), "the session ends with the error");
        let want: Vec<bool> = (0..260).map(|n| n < bad && !(n == 99 && bad > 100)).collect();
        assert_eq!(here(), want, "stored up to the one that failed");
        assert_eq!(s.meta(&cursor_key(&url)).unwrap().as_deref(), Some(FROM), "asked for again");
        sql("DROP TRIGGER full");
    }
    hub.push("POST", "/api/sync", 200, page);
    let (e2, u2, stop2) = (e.clone(), url.clone(), stop.clone());
    let session = tokio::spawn(async move { e2.sync_session(&client, &u2, &stop2, &Profile::default(), &health).await });
    soon("every message", || here().iter().filter(|h| **h).count() == 259).await;
    soon("the new place", || s.meta(&cursor_key(&url)).unwrap().as_deref() == Some(NEXT)).await;
    let want: Vec<String> = ids.iter().filter(|id| *id != "m-run-099").cloned().collect();
    let shown: Vec<String> = s.chat(THEM, None, None, 1000).unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(shown, want, "in order, each once");
    let alerts: Vec<String> = events.0.lock().unwrap().iter().filter_map(|ev| match ev { Event::Incoming { id, .. } => Some(id.clone()), _ => None }).collect();
    let mut first: Vec<String> = alerts.clone();
    first.dedup();
    assert_eq!(first.iter().filter(|id| *id != "m-run-099").cloned().collect::<Vec<_>>(), want, "one alert each");
    stop.cancel();
    let _ = session.await;
}

/// The app ended after a setup's answer was saved and before it was noted: the hub sends it again, and it counts then.
#[tokio::test]
async fn a_setups_answer_that_was_only_saved_is_noted_when_it_comes_again() {
    let pk = pubkey_for_seed(45);
    let features = all_r1_features();
    let health_json = secure_health_json(A_ID, &pk, "tok-a1", "member", false, &features);
    let hub = Auth2bHub::start(health_json.clone()).await;
    let url = hub.url.clone();
    let (e, _, s) = make_route_engine(&url);
    let me = e.me().address();
    e.set_device("dev-setup", "Dev Setup");
    let (client, stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    seed_roster(&s, &url, &me);
    s.set_meta(&cursor_key(&url), FROM).unwrap();
    let waiting = json!({"outcome": null, "code": "K7QD-4MXP", "orgname": "Org", "pc": "pc", "sent_at": "t0"});
    s.set_meta(&crate::setup::meta_key(THEM), &waiting.to_string()).unwrap();
    let reply = ordinary_msg("m-setup", &me, "Welcome!\n\nSetup code: K7QD-4MXP linked", "2026-12-20T00:00:09.000Z");
    let delivery = crate::store::Delivery { at: "t0", public_reads: false, latch_unread: false, notify: true, quiet: false };
    let saved = s.upsert_live_run(&url, &me, &[&serde_json::from_value(reply.clone()).unwrap()], 0, delivery).unwrap();
    assert!(saved[0].fresh_unread && e.setup_state(THEM).unwrap().outcome.is_none());
    hub.push("POST", "/api/sync", 200, answer(NEXT, vec![json!({"type": "message", "message": reply})], &me));
    let health: Health = serde_json::from_value(health_json).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), e.sync_session(&client, &url, &stop, &Profile::default(), &health)).await.unwrap();
    let now = e.setup_state(THEM).unwrap();
    assert_eq!((now.outcome, now.reply_id.as_deref()), (Some(crate::setup::Outcome::Linked), Some("m-setup")));
}

/// The app was closed before its first chat list came, and mail arrived meanwhile: sync brings it first, then the
/// list counts it too. Each unread message counts once, those that aren't here among them.
#[tokio::test]
async fn mail_that_came_before_the_chat_list_is_counted_once() {
    let features = all_r1_features();
    let hub = Auth2bHub::start(secure_health_json(A_ID, &pubkey_for_seed(41), "tok-a1", "member", false, &features)).await;
    let url = hub.url.clone();
    let (e, _, s) = make_route_engine(&url);
    let me = e.me().address();
    let (client, _stop) = attach_secure_hub(&e, &url, A_ID, Some(TOK_A), &features);
    seed_roster(&s, &url, &me);
    let thread = json!({"id": "7", "with": THEM, "thread": "plan", "state": "open", "rev": 1, "picture_owner": "b".repeat(64)});
    s.put_thread(&url, &serde_json::from_value(thread.clone()).unwrap()).unwrap();
    let mail = |id: &str, n: u32, name: Option<&str>| {
        let mut m = ordinary_msg(id, &me, "unread", &format!("2026-12-20T00:00:{n:02}.000Z"));
        if let Some(t) = name {
            m["thread"] = json!(t);
        }
        m
    };
    let delivery = crate::store::Delivery { at: "t0", public_reads: false, latch_unread: false, notify: true, quiet: false };
    // the hub has 6 unread in the main chat, of which 4 are here, and 5 in the thread, of which 3 are
    for (name, first, last) in [(None, 3, 6), (Some("plan"), 13, 15)] {
        for n in first..=last {
            let m = serde_json::from_value(mail(&format!("m{n}"), n, name)).unwrap();
            assert!(s.upsert_live_run(&url, &me, &[&m], 0, delivery).unwrap()[0].accepted);
        }
    }
    let key = crate::chat::key(THEM, Some("plan"));
    assert_eq!((s.unread(THEM).unwrap(), s.unread(&key).unwrap()), (4, 3));
    let mut row = thread;
    row["unread"] = json!(5);
    row["last"] = mail("m15", 15, Some("plan"));
    // it is read once more when a grant comes later
    for _ in 0..2 {
        hub.push("GET", "/api/conversations", 200, json!({"conversations": [{"with": THEM, "unread": 6, "last": mail("m6", 6, None)}]}).to_string());
        hub.push("GET", "/api/threads", 200, json!({"threads": [row]}).to_string());
        e.take_chat_list(&client, &url, None).await.unwrap();
        assert_eq!((s.unread(THEM).unwrap(), s.unread(&key).unwrap()), (6, 5));
    }
    s.mark_seen(THEM, "now").unwrap();
    assert_eq!((s.unread(THEM).unwrap(), s.unread(&key).unwrap()), (0, 5), "opened");
}

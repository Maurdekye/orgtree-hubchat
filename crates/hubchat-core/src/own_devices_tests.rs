//! Our own other devices count when the hub of a message is chosen (user 2026-12-24 maf2c32124b93;
//! docs/multi-hub.md, "Our own devices").
use super::*;
use crate::store::OwnDeviceSeen;
use orgtree_mailhub_routing::sender::Device;

const A: &str = "http://127.0.0.1:1";
const B: &str = "http://127.0.0.1:2";
const HOUR: u64 = 3_600_000;

/// The usual hub A and hub B, both connected. The contact's one device is on `theirs`; our phone is on B.
struct Own {
    e: Arc<Engine>,
    s: Arc<Store>,
}

fn device(id: &str, seen_ago_ms: u64) -> OwnDeviceSeen {
    OwnDeviceSeen { id: id.into(), seen_ago_ms, signed_out_ago_ms: None }
}

impl Own {
    fn new(kind: &str) -> Own {
        Own::on(A, B, kind)
    }
    fn on(a: &str, b: &str, kind: &str) -> Own {
        let features = [&all_r1_features()[..], &["devices", "typing", engine_enrollment::DEVICE_ROUTES_V1, "message_copies_v1", "push_ids_v1"]].concat();
        let (e, _, s) = make_route_engine(a);
        let me = e.me().address();
        e.set_device("me", "Me");
        for (url, id, seed) in [(a, A_ID, 46), (b, B_ID, 47)] {
            attach_secure_hub(&e, url, id, None, &features);
            let row = |slug: &str, kind: &str, c: &str| serde_json::from_value(json!({"slug": slug, "kind": kind, "online": true, "picture_owner": c.repeat(64)})).unwrap();
            s.set_roster(url, &[row(THEM, kind, "b"), row(&me, "person", "a")]).unwrap();
            assert!(s.pin_route_key(url, id, "1", &pubkey_for_seed(seed)).unwrap());
        }
        let own = Own { e, s };
        for id in [A_ID, B_ID] {
            own.hears(id, &[1]);
        }
        own.lists(a, &[]);
        own.lists(b, &[device("me", 0), device("phone", 0)]);
        own
    }
    /// What the hub `id` says about the contact's devices.
    fn hears(&self, id: &str, open: &[u8]) {
        let (day, now) = (self.e.route_day(), self.e.route_now());
        let row = |o: &str, d: &[u8]| {
            let d: Vec<Value> = d.iter().map(|d| json!({"alias": URL_SAFE_NO_PAD.encode([*d; 16]), "ttl_ms": 90_000})).collect();
            json!({"owner": o.repeat(64), "ttl_ms": 90_000, "devices": d, "legacy_present": false, "all_duplicate_safe": true, "closed": []})
        };
        let none = |o: &str| json!({"owner": o.repeat(64), "ttl_ms": 90_000, "entries": []});
        let page = |peers: Value| json!({"epoch": day, "rev": "r", "reset": true, "next": null, "peers": peers});
        let me = Device { nonce: &[9; 16], generation: std::num::NonZeroU64::MIN };
        let mut book = self.e.book.lock().unwrap();
        let (_, asked) = book.ask(id, 1, me, true, day, now);
        assert!(!book.heard(&asked, Some(&page(json!([row("b", open), row("a", &[9])]))), Some(&page(json!([none("b"), none("a")]))), now));
    }
    fn lists(&self, url: &str, list: &[OwnDeviceSeen]) {
        self.s.keep_own_devices(url, list, unix_ms()).unwrap();
    }
    /// Hub B with several hubs turned off: it names no devices.
    fn b_names_nobody(&self) {
        self.e.hubs.lock().unwrap().get_mut(B).unwrap().status.features = ["sync", "devices", "threads"].map(str::to_owned).to_vec();
    }
    /// Write a message, say which hubs it goes to, and whether one of our devices misses it.
    fn sends(&self, id: &str) -> (Vec<String>, bool) {
        self.s.queue_outgoing(&NewOutgoing { id: id.into(), peer: THEM.into(), body: "hello".into(), kind: None, reply_to: None, attachments: vec![] }, &now()).unwrap();
        self.s.set_state(id, "sending", None).unwrap();
        let m = self.s.message(id).unwrap().unwrap();
        let usual = self.e.connected_hubs().into_iter().find(|h| h.0 == A).unwrap();
        let mut hubs = match self.e.plan_send(&m, &usual).unwrap() {
            engine_legs::Plan::Usual => vec![usual.0],
            engine_legs::Plan::Through(other) => vec![other.0],
            engine_legs::Plan::Several => self.s.leg_hubs(id).unwrap(),
            engine_legs::Plan::Wait => panic!("it waits"),
        };
        hubs.sort();
        (hubs, self.s.message_delivery(&m).unwrap().own_short)
    }
    fn wrote(&self, id: &str, via: &str) {
        let m = serde_json::from_value(ordinary_msg(id, &self.e.me().address(), "from them", "2026-12-24T08:00:00.000Z")).unwrap();
        let delivery = crate::store::Delivery { at: "t0", public_reads: false, latch_unread: false, notify: true, quiet: false };
        assert!(self.s.upsert_live_run(via, &self.e.me().address(), &[&m], 0, delivery).unwrap()[0].accepted);
    }
}
fn just(hub: &str) -> (Vec<String>, bool) {
    (vec![hub.to_owned()], false)
}

/// The user's case: both hubs reach the contact, only one reaches all of our devices.
#[tokio::test]
async fn the_hub_that_also_reaches_our_devices_takes_the_message() {
    let own = Own::new("org");
    own.wrote("m-theirs", A);
    assert_eq!(own.sends("m1"), just(B), "though their last message came through the other hub");
    // our phone is on both: as ever
    own.lists(A, &[device("phone", 0)]);
    assert_eq!(own.sends("m2"), just(A));
    // the hub with our phone doesn't reach the contact: both
    own.lists(A, &[]);
    own.hears(B_ID, &[]);
    assert_eq!(own.sends("m3"), (vec![A.into(), B.into()], false));
}

/// The same while that hub names no devices. It shows an organization online, which is one device.
#[tokio::test]
async fn an_organization_online_on_a_hub_that_names_no_devices_is_reached_there() {
    // as hubs say it since 2.8.0, and before
    for kind in ["agent/org", "agent/org/Orgtree", "org"] {
        let own = Own::new(kind);
        own.b_names_nobody();
        assert_eq!(own.sends("m1"), just(B), "{kind}");
    }
    // a person may have more devices, which that hub doesn't say: the hub that names them, and a mark
    let own = Own::new("person");
    own.b_names_nobody();
    assert_eq!(own.sends("m1"), (vec![A.into()], true));
}

#[tokio::test]
async fn an_answer_to_a_person_goes_back_through_a_hub_that_names_no_devices() {
    let own = Own::new("person");
    own.b_names_nobody();
    own.lists(B, &[]);
    assert_eq!(own.sends("m1"), just(A), "CONTROL: they haven't written there");
    // our own last message went there: that says nothing about them
    own.s.with_for_test(|c| c.execute("UPDATE messages SET hub=?", [B])).unwrap();
    assert_eq!(own.sends("m2"), just(A));
    own.wrote("m-theirs", B);
    assert_eq!(own.sends("m3"), just(B));
}

/// Ours never add a hub to a priority hub, nor to those that stand in for it; the message says so.
#[tokio::test]
async fn a_priority_hub_stays_and_the_message_is_marked() {
    let own = Own::new("org");
    own.s.set_send_hub(THEM, Some(A)).unwrap();
    assert_eq!(own.sends("m1"), (vec![A.into()], true));
    // Message info hears of it, apart from the mark for the contact's devices
    let info = serde_json::to_value(own.s.message_delivery(&own.s.message("m1").unwrap().unwrap()).unwrap()).unwrap();
    assert!(info["own_short"] == true && info.get("short").is_none(), "{info}");
    own.lists(B, &[device("me", 0)]);
    assert_eq!(own.sends("m2"), just(A), "there is only this device");
}

/// Without a current list from a connected hub it goes as before, and is not marked.
#[tokio::test]
async fn a_list_counts_for_an_hour_and_after_a_restart() {
    let own = Own::new("org");
    let phone = [device("phone", 0)];
    own.s.keep_own_devices(B, &phone, unix_ms() - HOUR - 1_000).unwrap();
    assert_eq!(own.sends("m1"), just(A));
    own.s.keep_own_devices(B, &phone, unix_ms() - HOUR + 60_000).unwrap();
    assert_eq!(own.sends("m2"), just(B), "read before this start, as after a restart");
    // a removed hub takes its list along
    own.s.remove_hub(B).unwrap();
    assert_eq!(own.s.own_devices().unwrap().len(), 1);
    // and one that isn't here any more gets none
    own.lists(B, &phone);
    assert_eq!(own.s.own_devices().unwrap().len(), 1);
}

/// A new thread is made on the hub a message would take, and the others get it from there.
#[tokio::test]
async fn a_new_thread_is_made_on_the_hub_that_reaches_our_devices() {
    let health = |id: &str| secure_health_json(id, &pubkey_for_seed(46), "t", "member", false, &all_r1_features());
    let (a, b) = Auth2bHub::start_ordered_pair(health(A_ID), health(B_ID)).await;
    let own = Own::on(&a.url, &b.url, "org");
    let _ = own.e.create_thread(THEM, "plan").await;
    assert_eq!((a.calls("POST", "/api/threads").len(), b.calls("POST", "/api/threads").len()), (0, 1));
    // the priority hub has the say
    own.s.set_send_hub(THEM, Some(&a.url)).unwrap();
    let _ = own.e.create_thread(THEM, "other").await;
    assert_eq!((a.calls("POST", "/api/threads").len(), b.calls("POST", "/api/threads").len()), (1, 1));
}

/// "Is typing" goes where the message would go.
#[tokio::test]
async fn typing_goes_through_the_hubs_the_message_would_take() {
    let health = |id: &str| secure_health_json(id, &pubkey_for_seed(46), "t", "member", false, &all_r1_features());
    let beats = |h: &Auth2bHub| h.calls("POST", "/api/typing").len();
    // the usual hub, the one with our phone; the contact is on both, on none of B, or A is their priority hub
    for (on_b, pinned, want) in [(true, false, (false, true)), (false, false, (true, true)), (true, true, (true, false))] {
        let (a, b) = Auth2bHub::start_ordered_pair(health(A_ID), health(B_ID)).await;
        let own = Own::on(&a.url, &b.url, "agent/org");
        if !on_b {
            own.hears(B_ID, &[]);
        }
        if pinned {
            own.s.set_send_hub(THEM, Some(&a.url)).unwrap();
        }
        own.e.composing(THEM, true);
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        own.e.composing(THEM, false);
        assert_eq!((beats(&a) > 0, beats(&b) > 0), want, "on_b {on_b} pinned {pinned}");
    }
}

/// Each hub is asked for our devices when it connects, beside the mail. One without such a list has none.
#[tokio::test]
async fn a_hub_is_asked_for_our_devices_when_it_connects() {
    for with_list in [true, false] {
        let mut features = all_r1_features();
        if with_list {
            features.push("devices");
        }
        let health_json = secure_health_json(A_ID, &pubkey_for_seed(41), "tok-a1", "member", false, &features);
        let hub = Auth2bHub::start(health_json.clone()).await;
        let (e, _, s) = make_route_engine(&hub.url);
        let (client, stop) = attach_secure_hub(&e, &hub.url, A_ID, Some(TOK_A), &features);
        e.hubs.lock().unwrap().get_mut(&hub.url).unwrap().status.clock_offset_ms = Some(-(HOUR as i64));
        let at = |ago: u64| humantime::format_rfc3339_millis(std::time::UNIX_EPOCH + Duration::from_millis(unix_ms() - HOUR - ago)).to_string();
        let phone = json!({"device_id": "phone", "name": "", "last_seen": at(60_000), "online": true, "signed_out_at": null});
        let gone = json!({"device_id": "gone", "last_seen": at(120_000), "online": false, "signed_out_at": at(90_000)});
        hub.push("GET", "/api/devices", 200, json!({"slug": "x", "devices": [phone, gone]}).to_string());
        // the receive is parked, as on a hub without news
        let (_entered, _go) = hub.arm_barrier("POST", "/api/sync");
        let health: Health = serde_json::from_value(health_json).unwrap();
        let (e2, u2) = (e.clone(), hub.url.clone());
        let session = tokio::spawn(async move { e2.mail_session(&client, &u2, &stop, &Profile::default(), &health).await.is_ok() });
        let t0 = std::time::Instant::now();
        while s.own_devices().unwrap().is_empty() {
            assert!(t0.elapsed() < Duration::from_secs(4), "never read");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        session.abort();
        let (_, heard, list) = s.own_devices().unwrap().remove(0);
        assert!(unix_ms() - heard < 5_000);
        assert_eq!(hub.calls("GET", "/api/devices").len(), with_list as usize);
        if with_list {
            let near = |ms: Option<u64>, want: u64| ms.is_some_and(|ms| ms.abs_diff(want) < 5_000);
            assert_eq!(list.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["phone", "gone"]);
            assert!(near(Some(list[0].seen_ago_ms), 60_000) && list[0].signed_out_ago_ms.is_none(), "by the hub's clock: {list:?}");
            assert!(near(Some(list[1].seen_ago_ms), 120_000) && near(list[1].signed_out_ago_ms, 90_000), "{list:?}");
        } else {
            assert!(list.is_empty());
        }
    }
}

// ------------------------------------------------ a thread that is just being added to a hub

/// Thread "plan" is on hub A alone. The contact has one device on A and another on B.
fn thread_on_a() -> Own {
    let own = Own::new("person");
    own.hears(B_ID, &[2]);
    own.lists(B, &[]);
    own.s.put_thread(A, &plan("7")).unwrap();
    own
}
fn plan(id: &str) -> crate::hub_threads::HubThread {
    serde_json::from_value(json!({"id": id, "with": THEM, "thread": "plan", "state": "open", "rev": 1, "picture_owner": "b".repeat(64)})).unwrap()
}
fn in_plan(id: &str) -> NewOutgoing {
    NewOutgoing { id: id.into(), peer: crate::chat::key(THEM, Some("plan")), body: "hello".into(), kind: None, reply_to: None, attachments: vec![] }
}
/// Hub B makes the copy it owes, if it does.
fn b_gets_it(s: &Store) {
    for copy in s.due_thread_copies(B, i64::MAX).unwrap() {
        assert!(s.thread_copied(&copy, B, &plan("9")).unwrap());
    }
}
/// What the send worker does with a queued message: the hubs it goes to, now or later.
fn planned(e: &Engine, s: &Store, id: &str) -> Vec<String> {
    s.set_state(id, "sending", None).unwrap();
    let m = s.message(id).unwrap().unwrap();
    let usual = e.connected_hubs().into_iter().find(|h| h.0 == A).unwrap();
    let mut hubs = match e.plan_send(&m, &usual).unwrap() {
        engine_legs::Plan::Usual => vec![usual.0],
        engine_legs::Plan::Through(other) => vec![other.0],
        engine_legs::Plan::Several => s.leg_hubs(id).unwrap(),
        engine_legs::Plan::Wait => panic!("it waits"),
    };
    hubs.sort();
    hubs
}
/// `what` happens once, just before the store is used for the `n`th time from now. Whether it did.
fn at_use(s: &Store, n: usize, what: impl FnOnce() + Send + 'static) -> Arc<std::sync::atomic::AtomicBool> {
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (d, mut left, mut what) = (done.clone(), n, Some(what));
    *s.before_each.lock().unwrap() = Some(Box::new(move || {
        if left == 0 {
            if let Some(f) = what.take() {
                f();
                d.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        left = left.saturating_sub(1);
    }));
    done
}

/// Whenever B gets the thread while the message's hubs are chosen, it gets the message too.
#[tokio::test]
async fn a_thread_that_reaches_a_hub_during_the_choice_takes_the_message_along() {
    let mut missed = Vec::new();
    for n in 0.. {
        let own = thread_on_a();
        own.e.send(in_plan("m1")).await.unwrap();
        let s = own.s.clone();
        let done = at_use(&own.s, n, move || b_gets_it(&s));
        let hubs = planned(&own.e, &own.s, "m1");
        if !done.load(std::sync::atomic::Ordering::Relaxed) {
            assert!(n > 10, "CONTROL: only {n} moments");
            break;
        }
        if hubs != [A, B] {
            missed.push(n);
        }
    }
    assert!(missed.is_empty(), "not sent to B: {missed:?}");
}

/// The worker may take a message the moment it is queued. B is owed the thread by then.
#[tokio::test]
async fn a_queued_message_never_goes_out_before_its_thread_is_owed() {
    let mut missed = Vec::new();
    for n in 0.. {
        let own = thread_on_a();
        let got = Arc::new(Mutex::new(None));
        let (e, s, g) = (own.e.clone(), own.s.clone(), got.clone());
        let done = at_use(&own.s, n, move || {
            if s.message("m1").unwrap().is_some() {
                *g.lock().unwrap() = Some(planned(&e, &s, "m1"));
            }
        });
        own.e.send(in_plan("m1")).await.unwrap();
        if !done.load(std::sync::atomic::Ordering::Relaxed) {
            *own.s.before_each.lock().unwrap() = None;
            assert_eq!(planned(&own.e, &own.s, "m1"), [A, B], "CONTROL: once it is queued");
            assert!(n > 2, "CONTROL: only {n} moments");
            break;
        }
        if got.lock().unwrap().take().is_some_and(|hubs| hubs != [A, B]) {
            missed.push(n);
        }
    }
    assert!(missed.is_empty(), "not sent to B: {missed:?}");
}

/// B gets the thread while a message is being written down, for example while its files are copied.
#[tokio::test]
async fn a_thread_that_reaches_a_hub_during_the_send_takes_the_message_along() {
    let mut missed = Vec::new();
    for n in 0.. {
        let own = thread_on_a();
        own.e.spread_thread(&in_plan("m1").peer).unwrap();
        let s = own.s.clone();
        let done = at_use(&own.s, n, move || b_gets_it(&s));
        own.e.send(in_plan("m1")).await.unwrap();
        if !done.load(std::sync::atomic::Ordering::Relaxed) {
            assert!(n > 2, "CONTROL: only {n} moments");
            break;
        }
        if planned(&own.e, &own.s, "m1") != [A, B] {
            missed.push(n);
        }
    }
    assert!(missed.is_empty(), "not sent to B: {missed:?}");
}

/// An answer typed in the notification adds the thread to the other hubs like any message.
#[tokio::test]
async fn an_answer_from_a_notification_reaches_every_hub_too() {
    let own = thread_on_a();
    let id = "bb05866b-b96c-46c0-ae3f-236b3dd65fa2";
    let of = own.s.thread_admitted(THEM, "plan").unwrap().unwrap().of;
    assert!(own.e.queue_notification_reply_of(&own.e.me().address(), id, &in_plan(id).peer, "hello", Some(&of)).unwrap());
    assert_eq!(planned(&own.e, &own.s, id), [A, B]);
}

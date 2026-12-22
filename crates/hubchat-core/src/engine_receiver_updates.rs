//! Opt in on individual private requests only. The ordinary receiver and the
//! two real health responses retain their normal feature gates.
use super::*;
use crate::store::RoutePage;
use std::path::Path;

const D1: &str = "pair";
const D2: &str = "pair-second";
type Facts = [Value; 2];

fn reader(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn stored(db: &Connection, h: &Holder) -> (Value, Value) {
    let (fact, report): (String, String) = db
        .query_row(
            "SELECT fact,manifest FROM route_copies WHERE id='newer' AND hub=? AND uuid=?
         AND ack_sent=1 AND ack_rr=1 AND public_read IS NULL AND private_seen IS NULL",
            [h.url(), h.id()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    (
        serde_json::from_str(&fact).unwrap(),
        serde_json::from_str(&report).unwrap(),
    )
}

fn original(db: &Connection, h: &Holder, echo: &Echo) -> Value {
    let (fact, report) = stored(db, h);
    assert!(
        fact["hub_id"] == h.id()
            && fact["id"] == "newer"
            && fact["content_digest"] == echo.newer
            && fact["from_owner"] == h.from
            && fact["to_owner"] == h.to
            && fact["key_version"] == "1"
    );
    text(&fact, "signature");
    assert!(report == json!({"generation":"1","settled":false,"facts":[fact]}));
    report
}

// Compare against the two original signed facts, never against a later
// projection of all reports, which deliberately prefers direct evidence.
fn sealed(report: &Value, originals: &Facts, state: &str) {
    fields(report, &["generation", "settled", "facts", "outcomes"]);
    assert!(report["generation"] == "2" && report["settled"] == true);
    let set = report["facts"].as_array().unwrap();
    assert!(set.len() == 2 && originals.iter().all(|m| set.contains(&m["facts"][0])));
    assert!(
        report["outcomes"] == json!([{"hub_id":originals[1]["facts"][0]["hub_id"],"state":state}])
    );
}

fn reports(db: &Connection, holders: &[Holder; 2], originals: &Facts, a_state: &str) {
    for (i, h) in holders.iter().enumerate() {
        let (direct, m) = stored(db, h);
        assert!(direct == originals[i]["facts"][0]);
        sealed(&m, originals, if i == 0 { a_state } else { "pending" });
    }
}

fn custody(
    e: &Engine,
    events: &Events,
    peer: &str,
    holders: &[Holder; 2],
    originals: &Facts,
    withdrawn: bool,
) {
    let s = &e.store;
    let signed = s.signed_acceptances("newer").unwrap();
    let evidence = s.route_evidence("newer").unwrap();
    let urls = s.message_hubs("newer").unwrap();
    assert!(
        signed.len() == 2 && evidence.len() == 2 && urls.len() == if withdrawn { 1 } else { 2 }
    );
    for (i, h) in holders.iter().enumerate() {
        let f = &originals[i]["facts"][0];
        let removed = i == 1 && withdrawn;
        assert!(urls.contains(&h.origin.url) != removed);
        assert!(signed.iter().any(|a| a.hub_id == h.id()
            && f["name"] == a.name
            && f["accepted_at"] == a.accepted_at));
        assert!(evidence.iter().any(|r| r.hub_id == h.id()
            && r.removed == removed
            && f["accepted_at"] == r.accepted_at
            && r.read_at.is_none()
            && r.delivered_at.is_some()));
        assert!(s.owed_deliveries(h.url()).unwrap().is_empty());
        assert!(s.owed_route_reads(h.url(), true).unwrap().is_empty());
    }
    let messages = s.chat(peer, None, None, 10).unwrap();
    assert!(
        messages.len() == 1
            && messages[0].id == "newer"
            && !messages[0].outgoing
            && !messages[0].seen
    );
    assert!(s.message("older").unwrap().is_none() && s.route_evidence("older").unwrap().is_empty());
    assert!(
        s.unread(peer).unwrap() == 1
            && s.taskbar_counts().unwrap().0 == 1
            && s.queued().unwrap().is_empty()
    );
    let log = events.0.lock().unwrap();
    assert!(!log
        .iter()
        .any(|ev| matches!(ev, Event::UnreadRemoved { .. })));
    assert_eq!(
        log.iter()
            .filter(|ev| matches!(ev, Event::Incoming { .. }))
            .count(),
        1
    );
}

struct View<'a> {
    h: &'a Holder,
    device: &'static str,
    mail: &'a str,
}

impl View<'_> {
    fn page(&self, e: &Engine) -> RoutePage {
        assert!(e.store.meta(&cursor_key(self.h.url())).unwrap().as_deref() == Some(self.mail));
        e.store
            .route_page(self.h.url(), self.h.id(), &e.me().address(), self.device)
            .unwrap()
            .unwrap()
    }

    fn progress(
        &self,
        e: &Engine,
        db: &Connection,
        cursor: &str,
        high: Option<&str>,
        through: &str,
    ) -> RoutePage {
        let scope = json!([self.h.id(), e.me().address(), self.h.to, self.device]).to_string();
        let ok: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM route_cursors
            WHERE hub=? AND scope=? AND cursor=? AND high_water IS ? AND through_id=?)",
                params![self.h.url(), scope, cursor, high, through],
                |r| r.get(0),
            )
            .unwrap();
        assert!(ok, "wrong persisted route progress");
        let p = self.page(e);
        assert!(p.resetting() == high.is_some() && p.request() == high.is_none().then_some(cursor));
        p
    }

    async fn sync(&self, e: &Engine, route: Option<&str>) -> Value {
        let r = self
            .h
            .client
            .sync_route_page(
                e.me(),
                self.device,
                "fixture",
                Some(self.mail),
                false,
                0,
                None,
                None,
                None,
                None,
                None,
                route,
                None,
            )
            .await
            .ok()
            .expect("fixture sync");
        assert!(!r.reset && !r.more && r.changes.is_empty() && r.start.is_none());
        if route.is_some() {
            fields(&r.route_updates, &["cursor", "reset", "more", "changes"]);
            assert!(r.route_updates["more"] == false && r.route_updates["reset"].is_boolean());
            text(&r.route_updates, "cursor");
        } else {
            assert!(r.route_updates.is_null());
        }
        r.route_updates
    }

    async fn reset(&self, e: &Engine, wire: &str) -> Value {
        let r = self.sync(e, Some(wire)).await;
        assert!(r["reset"] == true && r["changes"] == json!([]));
        assert!(text(&r, "cursor") != wire);
        r
    }

    async fn start(&self, e: &Engine, db: &Connection, wire: &str) -> (RoutePage, Value) {
        let p = self.page(e);
        assert!(p.request() == Some(""));
        let r = self.reset(e, wire).await;
        assert!(e.store.apply_route_page(&p, &r).unwrap());
        self.progress(e, db, "", Some(text(&r, "cursor")), "");
        (p, r)
    }

    async fn get(&self, e: &Engine) -> Option<Value> {
        self.h
            .client
            .route_manifest(e.me(), "newer")
            .await
            .ok()
            .expect("route GET")
    }

    async fn recover(&self, e: &Engine, db: &Connection, high: &str, originals: &Facts, i: usize) {
        let s = &e.store;
        let p = self.progress(e, db, "", Some(high), "");
        assert!(s.reset_ids(&p).unwrap() == ["newer"]);
        assert!(!s.finish_reset_id(&p, None, None).unwrap());
        self.progress(e, db, "", Some(high), "");
        let m = self.get(e).await.expect("visible report");
        if self.device == D2 {
            sealed(&m, originals, "cancelled");
        } else {
            assert!(m == originals[i]);
        }
        assert!(s.finish_reset_id(&p, Some("newer"), Some(&m)).unwrap());
        // Observe the committed through-ID on a separate reader before promotion.
        let committed = reader(Path::new(db.path().expect("file database")));
        let next = self.progress(e, &committed, "", Some(high), "newer");
        let (_, report) = stored(&committed, self.h);
        if self.device == D2 {
            sealed(&report, originals, "cancelled");
        } else {
            assert!(report == originals[i]);
        }
        assert!(s.reset_ids(&next).unwrap().is_empty());
        assert!(s.finish_reset_id(&next, None, None).unwrap());
        self.progress(e, db, high, None, "");
    }

    async fn initial(&self, e: &Engine, db: &Connection, originals: &Facts, i: usize) -> String {
        let (stale, r) = self.start(e, db, "").await;
        let high = text(&r, "cursor");
        self.recover(e, db, high, originals, i).await;
        assert!(!e.store.apply_route_page(&stale, &r).unwrap());
        self.progress(e, db, high, None, "");
        high.to_owned()
    }

    async fn delta(
        &self,
        e: &Engine,
        db: &Connection,
        before: &str,
        originals: &Facts,
        state: Option<&str>,
    ) -> String {
        let p = self.progress(e, db, before, None, "");
        let r = self.sync(e, p.request()).await;
        assert!(r["reset"] == false);
        let changes = r["changes"].as_array().unwrap();
        if let Some(state) = state {
            assert!(changes.len() == 1 && changes[0]["id"] == "newer");
            sealed(&changes[0]["route_facts"], originals, state);
        } else {
            assert!(changes.is_empty());
        }
        let next = text(&r, "cursor");
        assert!(!e.store.apply_route_page(&p, &r).unwrap());
        self.progress(e, db, next, None, "");
        next.to_owned()
    }
}

async fn withdraw(e: &Arc<Engine>, b: &Holder, echo: &Echo, pipe: &mut Pipe) -> String {
    let profile = e.profile();
    let barrier = tokio::select! {
        _=Box::pin(e.sync_session(&b.client,b.url(),&b.stop,&profile,&b.health))=>panic!("early deletion sync end"),
        v=frame(pipe)=>v,
    };
    fields(&barrier, &["hub_id", "c3"]);
    let c3 = text(&barrier, "c3");
    assert!(text(&barrier, "hub_id") == b.id() && c3 != echo.c2 && c3 != echo.c1 && c3 != b.c0);
    assert!(e.store.meta(&cursor_key(b.url())).unwrap().as_deref() == Some(c3));
    assert!(!b.stop.is_cancelled() && !b.client.session_cancelled());
    c3.to_owned()
}

async fn reconnect(e: &Engine, h: &mut Holder) {
    assert!(h.stop.is_cancelled());
    let mut client = HubClient::new(HubAddress::parse(h.url()).unwrap());
    client.http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    h.stop = CancelFlag::default();
    client = client.bind_stop(h.stop.clone());
    let health = client
        .comparison_health_open_fixture_for_test()
        .await
        .ok()
        .expect("reopened A health");
    assert!(
        health.ok
            && !health.secure
            && health.token.is_none()
            && health.hub_id == h.health.hub_id
            && health.features == h.health.features
            && health.route_key == h.health.route_key
            && health.route_keys == h.health.route_keys
    );
    let state = e
        .store
        .enrollment_state(h.url(), &e.me().address())
        .unwrap()
        .unwrap();
    assert!(state.status() == "verified");
    assert!(
        state
            .offer_open_fixture_for_test(&health, false)
            .unwrap()
            .choices
            .as_slice()
            == std::slice::from_ref(&h.origin.key)
    );
    assert!(e.store.observe_route_keys(h.url(), &health).unwrap());
    client.note_health(&health).await;
    h.client = client;
}

fn counts(db: &Connection, cursors: i64) {
    let ok: bool = db
        .query_row(
            "SELECT (SELECT count(*) FROM route_cursors)=? AND
            (SELECT count(*) FROM messages)=1 AND (SELECT count(*) FROM route_copies)=2
            AND NOT EXISTS(SELECT 1 FROM route_pending)
            AND NOT EXISTS(SELECT 1 FROM route_copies WHERE refresh_due IS NOT NULL)
            AND NOT EXISTS(SELECT 1 FROM pending_deletes)
            AND NOT EXISTS(SELECT 1 FROM unread_members)",
            [cursors],
            |r| r.get(0),
        )
        .unwrap();
    assert!(ok);
}

pub(super) async fn exercise(
    path: &Path,
    e: Arc<Engine>,
    events: Arc<Events>,
    peer: &str,
    mut holders: [Holder; 2],
    echoes: [Echo; 2],
    mut pipe: Pipe,
) {
    let [a, b] = &holders;
    let db = reader(path);
    counts(&db, 0);
    let originals = [original(&db, a, &echoes[0]), original(&db, b, &echoes[1])];
    custody(&e, &events, peer, &holders, &originals, false);

    let a1 = View {
        h: a,
        device: D1,
        mail: &echoes[0].c2,
    };
    let b1 = View {
        h: b,
        device: D1,
        mail: &echoes[1].c2,
    };
    let aj0 = a1.initial(&e, &db, &originals, 0).await;
    let bj0 = b1.initial(&e, &db, &originals, 1).await;
    let aj1 = a1.delta(&e, &db, &aj0, &originals, Some("pending")).await;
    let bj1 = b1.delta(&e, &db, &bj0, &originals, Some("pending")).await;
    assert!(aj0 != aj1 && bj0 != bj1 && aj1 != bj1);
    reports(&db, &holders, &originals, "pending");
    counts(&db, 2);
    custody(&e, &events, peer, &holders, &originals, false);

    // No longer visible on B. Only the ordinary deletion may withdraw custody.
    assert!(b1.get(&e).await.is_none());
    reports(&db, &holders, &originals, "pending");
    custody(&e, &events, peer, &holders, &originals, false);
    let c3 = withdraw(&e, b, &echoes[1], &mut pipe).await;
    custody(&e, &events, peer, &holders, &originals, true);
    reports(&db, &holders, &originals, "pending");
    let after = View {
        h: b,
        device: D1,
        mail: &c3,
    };
    let bj2 = after.delta(&e, &db, &bj1, &originals, None).await;
    assert!(bj2 != bj1);
    reports(&db, &holders, &originals, "pending");

    // Foreign journal cursors appear only in the test requests. In particular,
    // never write a D1 cursor to the second device's SQLite row.
    a1.progress(&e, &db, &aj1, None, "");
    a1.reset(&e, &bj1).await;
    a1.progress(&e, &db, &aj1, None, "");
    let a2 = View {
        h: a,
        device: D2,
        mail: &echoes[0].c2,
    };
    let (_, reset) = a2.start(&e, &db, &aj1).await;
    let high = text(&reset, "cursor");
    a1.progress(&e, &db, &aj1, None, "");
    after.progress(&e, &db, &bj2, None, "");
    counts(&db, 3);
    reports(&db, &holders, &originals, "pending");
    custody(&e, &events, peer, &holders, &originals, true);

    let id = e.me().clone();
    let profile = e.profile();
    let previous = Arc::downgrade(&e.store);
    drop(db);
    e.shutdown();
    drop(e);
    assert!(previous.upgrade().is_none(), "original store still held");
    let e = Engine::new_with_route_enrollment_open_fixture_for_test(
        Arc::new(Store::open(path).unwrap()),
        id,
        profile,
        events.clone(),
        true,
    );
    e.set_device(D2, "fixture");
    e.set_read_receipts(true);
    reconnect(&e, &mut holders[0]).await;
    let db = reader(path);
    let [a, b] = &holders;
    let a1 = View {
        h: a,
        device: D1,
        mail: &echoes[0].c2,
    };
    let a2 = View {
        h: a,
        device: D2,
        mail: &echoes[0].c2,
    };
    let after = View {
        h: b,
        device: D1,
        mail: &c3,
    };
    counts(&db, 3);
    a1.progress(&e, &db, &aj1, None, "");
    after.progress(&e, &db, &bj2, None, "");
    a2.progress(&e, &db, "", Some(high), "");
    reports(&db, &holders, &originals, "pending");
    a2.recover(&e, &db, high, &originals, 0).await;
    // D2 must have changed A's shared report before D1 can possibly do so.
    reports(&db, &holders, &originals, "cancelled");
    custody(&e, &events, peer, &holders, &originals, true);
    a1.progress(&e, &db, &aj1, None, "");
    after.progress(&e, &db, &bj2, None, "");
    let aj2 = a1.delta(&e, &db, &aj1, &originals, Some("cancelled")).await;
    assert!(aj2 != aj1 && aj2 != high);
    reports(&db, &holders, &originals, "cancelled");
    let resumed = a2.delta(&e, &db, high, &originals, None).await;
    assert!(resumed == high);
    a1.sync(&e, None).await;
    let fresh = reader(path);
    counts(&fresh, 3);
    a1.progress(&e, &fresh, &aj2, None, "");
    a2.progress(&e, &fresh, high, None, "");
    after.progress(&e, &fresh, &bj2, None, "");
    reports(&fresh, &holders, &originals, "cancelled");
    custody(&e, &events, peer, &holders, &originals, true);
    e.shutdown();
}

//! Child of the isolated Mail hub copy-test fixture. No scheduler, UI or real account.
use super::*;
use crate::hub::Health;
use crate::store::Comparison;
use rusqlite::{params, Connection, OpenFlags};
use std::io::{IsTerminal, Write};
use tokio::io::{AsyncReadExt, BufReader, Stdin};

type Pipe = BufReader<Stdin>;

async fn frame(pipe: &mut Pipe) -> Value {
    let mut bytes = Vec::new();
    loop {
        assert!(bytes.len() < 16_384, "oversize pair frame");
        let b = pipe.read_u8().await.expect("incomplete pair frame");
        if b == b'\n' {
            break;
        }
        bytes.push(b);
    }
    orgtree_mailhub_routing::wire::parse_unique(&bytes)
        .ok()
        .expect("invalid pair frame")
}

fn fields(v: &Value, names: &[&str]) {
    let object = v.as_object().expect("object required");
    assert!(object.len() == names.len() && names.iter().all(|name| object.contains_key(*name)));
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .expect("missing pair string")
}

fn decimal(v: &Value, key: &str) -> i64 {
    let s = text(v, key);
    let n = s.parse::<i64>().expect("decimal watermark");
    assert!(n >= 0 && n.to_string() == s);
    n
}

struct Origin {
    url: String,
    key: Comparison,
}

fn origin(v: &Value) -> Origin {
    fields(v, &["endpoint", "listing"]);
    let url = text(v, "endpoint");
    let port = url
        .strip_prefix("http://127.0.0.1:")
        .and_then(|s| s.parse::<u16>().ok())
        .expect("loopback port");
    assert!(port != 0 && url == format!("http://127.0.0.1:{port}"));
    let listing = &v["listing"];
    fields(listing, &["hub_id", "keys"]);
    let id = text(listing, "hub_id");
    assert!(uuid::Uuid::parse_str(id).is_ok_and(|u| !u.is_nil() && u.to_string() == id));
    assert!(listing["keys"].as_array().is_some_and(|a| a.len() == 1));
    let key = &listing["keys"][0];
    fields(key, &["version", "role", "fingerprint"]);
    assert!(key["version"] == "1" && key["role"] == "current");
    let fp = text(key, "fingerprint");
    assert!(fp
        .strip_prefix("ed25519-sha256:")
        .is_some_and(crate::pictures::valid_owner));
    Origin {
        url: url.into(),
        key: Comparison {
            hub_id: id.into(),
            fingerprint: fp.into(),
            version: "1".into(),
            role: "current".into(),
        },
    }
}

struct Holder {
    origin: Origin,
    client: HubClient,
    stop: CancelFlag,
    health: Health,
    c0: String,
    from: String,
    to: String,
}

async fn bootstrap(e: &Arc<Engine>, origin: Origin, sender: &str) -> Holder {
    let url = &origin.url;
    let addr = HubAddress::parse(url).unwrap();
    assert!(addr.as_str() == url);
    let mut client = HubClient::new(addr);
    client.http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let health = client
        .comparison_health_open_fixture_for_test()
        .await
        .ok()
        .expect("open health");
    assert!(health.ok && !health.secure && health.token.is_none());
    assert!(health.hub_id.as_deref() == Some(origin.key.hub_id.as_str()));
    assert!(health
        .route_keys
        .as_array()
        .is_some_and(|keys| keys.len() == 1));
    for feature in [
        "device_routes_v1",
        "message_copies_v1",
        "push_ids_v1",
        "route_facts_v1",
        "unread_membership_v1",
        "stream",
    ] {
        assert!(!health.supports(feature));
    }
    assert!(
        health.supports("sync") && health.supports("threads") && health.supports("lazy_history")
    );
    client.note_health(&health).await;
    let s = &e.store;
    s.add_hub(url, "fixture").unwrap();
    s.set_hub_feeds(url, health.hub_id.as_deref(), false, None)
        .unwrap();
    attach_hub(e, url, &health.name, HubState::Connected, &[]);
    let stop = {
        let mut hubs = e.hubs.lock().unwrap();
        let rt = hubs.get_mut(url).unwrap();
        client = client.bind_stop(rt.stop.clone());
        rt.client = client.clone();
        rt.status.hub_id = health.hub_id.clone();
        rt.status.features = health.features.clone();
        rt.status.version = health.version.clone();
        rt.stop.clone()
    };
    assert!(!s.observe_route_keys(url, &health).unwrap());
    assert_eq!(e.route_verification(url).unwrap().status, "unverified");
    let token = e.begin_comparison(url).unwrap();
    let offers = e
        .comparison_choices(&token)
        .await
        .ok()
        .expect("comparison probe");
    assert!(offers.as_slice() == std::slice::from_ref(&origin.key));
    e.confirm_comparison(&token, origin.key.clone())
        .await
        .ok()
        .expect("comparison commit");
    assert_eq!(e.route_verification(url).unwrap().status, "verified");

    client
        .register(e.me(), &e.profile())
        .await
        .ok()
        .expect("child registration");
    // Avoid the cursorless engine catch-up, which would take a list and
    // potentially load newer before its live sync.
    let page = client
        .sync(e.me(), "pair", "fixture", None, true, 0, None)
        .await
        .ok()
        .expect("initial sync");
    assert!(
        page.start.as_deref() == Some("now")
            && page.changes.is_empty()
            && !page.more
            && !page.reset
    );
    assert!(!page.cursor.is_empty() && page.roster_removed.is_empty());
    let owner = |slug: &str| {
        let mut rows = page.roster.iter().filter(|r| r.slug == slug);
        let id = rows
            .next()
            .and_then(|r| r.picture_owner.clone())
            .expect("roster owner");
        assert!(crate::pictures::valid_owner(&id) && rows.next().is_none());
        id
    };
    let from = owner(sender);
    let to = owner(&e.me().address());
    assert!(from != to);
    s.set_roster(url, &page.roster).unwrap();
    s.set_meta(&cursor_key(url), &page.cursor).unwrap();
    for k in [
        chats_key(url),
        start_key(url),
        crate::store::status_owed_key(url),
        engine_profile::profile_owed_key(url),
    ] {
        assert!(s.meta(&k).unwrap().is_none());
    }
    Holder {
        origin,
        client,
        stop,
        health,
        c0: page.cursor,
        from,
        to,
    }
}

struct Echo {
    c1: String,
    c2: String,
    seq: i64,
    epoch: i64,
    older: String,
    newer: String,
}

impl Holder {
    fn url(&self) -> &str {
        &self.origin.url
    }
    fn id(&self) -> &str {
        &self.origin.key.hub_id
    }

    async fn drive(&self, e: &Arc<Engine>, pipe: &mut Pipe) -> Echo {
        let profile = e.profile();
        // The parent sends a barrier only when it sees the poll with the
        // receipt-echo cursor. Drop just the pending future, never rt.stop.
        let v = tokio::select! {
            _=Box::pin(e.sync_session(&self.client,self.url(),&self.stop,&profile,&self.health))=>panic!("early sync end"),
            v=frame(pipe)=>v,
        };
        fields(
            &v,
            &[
                "hub_id",
                "c1",
                "c2",
                "mail_seq",
                "retention_epoch",
                "digests",
            ],
        );
        assert!(text(&v, "hub_id") == self.id());
        let c1 = text(&v, "c1");
        let c2 = text(&v, "c2");
        assert!(c1 != c2 && c1 != self.c0 && c2 != self.c0);
        assert!(!self.stop.is_cancelled() && !self.client.session_cancelled());
        assert!(e.store.meta(&cursor_key(self.url())).unwrap().as_deref() == Some(c2));
        let hashes = &v["digests"];
        fields(hashes, &["older", "newer"]);
        let older = text(hashes, "older");
        let newer = text(hashes, "newer");
        assert!(older != newer && [older, newer].into_iter().all(crate::pictures::valid_owner));
        Echo {
            c1: c1.into(),
            c2: c2.into(),
            seq: decimal(&v, "mail_seq"),
            epoch: decimal(&v, "retention_epoch"),
            older: older.into(),
            newer: newer.into(),
        }
    }

    async fn replay(&self, e: &Engine, peer: &str, echo: &Echo) {
        let page = self
            .client
            .sync(e.me(), "pair", "fixture", Some(&self.c0), false, 0, None)
            .await
            .ok()
            .expect("wire replay");
        assert!(!page.reset && !page.more && !page.changes.is_empty() && page.start.is_none());
        for item in &page.changes {
            let crate::hub_v2::Change::Message(m) = item else {
                panic!("unexpected replay change")
            };
            assert!(m.env.id == "newer" && m.env.from == peer && m.env.to == e.me().address());
            assert!(m.delivered_at.is_some() && !m.read_by_reader());
            assert!(m.content_digest.as_deref() == Some(echo.newer.as_str()));
            let facts = m.route_facts["facts"].as_array().expect("holder fact");
            assert!(
                facts.len() == 1
                    && facts[0]["hub_id"] == self.id()
                    && facts[0]["id"] == "newer"
                    && facts[0]["content_digest"] == echo.newer
                    && facts[0]["from_owner"] == self.from
                    && facts[0]["to_owner"] == self.to
            );
        }
        assert!(
            e.store.meta(&cursor_key(self.url())).unwrap().as_deref() == Some(echo.c2.as_str())
        );
    }

    async fn list(&self, e: &Engine, peer: &str) {
        assert!(e.has_threads(self.url()));
        let grant = e
            .try_mint_read_grant(self.url(), &self.stop, &self.health)
            .await
            .ok()
            .flatten();
        e.take_chat_list(&self.client, self.url(), grant.as_ref())
            .await
            .ok()
            .expect("take list");
        if let Some(g) = grant {
            e.clear_read_grant(self.url(), g.grant_seq);
        }
        let mark = e
            .store
            .history_mark(self.url(), peer)
            .unwrap()
            .expect("history mark");
        assert!(mark.old_unread == 1 && mark.listed_id.as_deref() == Some("newer"));
    }

    // Bypass the scan scheduler for this negative control. An intentional
    // 409 must never consume the real scan's ticket or 120-second due time.
    async fn stale(&self, e: &Engine, peer: &str, echo: &Echo) {
        let req = json!({"hub_id":self.id(),"slug":e.me().address(),"with":peer,
            "from_owner":self.from,"to_owner":self.to,"thread":null,"thread_ref":null,
            "sync_cursor":echo.c1,"limit":200,"after":null});
        let mut response = self
            .client
            .http
            .post(self.client.address().join("/api/unread-membership"))
            .header("X-Org-Auth", e.me().auth_header())
            .json(&req)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .ok()
            .expect("stale control");
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok().expect("reset body") {
            assert!(bytes.len() + chunk.len() <= 1024);
            bytes.extend_from_slice(&chunk);
        }
        assert!(
            orgtree_mailhub_routing::wire::parse_unique(&bytes).ok() == Some(json!({"reset":true}))
        );
    }

    fn published(&self, db: &Connection, peer: &str) -> bool {
        db.query_row(
            "SELECT member_status IS 'exact' FROM history_marks WHERE hub=? AND peer=?",
            [self.url(), peer],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn check_snapshot(&self, db: &Connection, e: &Engine, peer: &str, echo: &Echo) {
        let identity = json!([e.me().address(), self.to, self.from, peer, null]).to_string();
        let ok: bool = db
            .query_row(
                "SELECT member_status='exact' AND member_ticket IS NULL AND old_unread=1
            AND listed_id='newer' AND member_preview IS NULL
            AND json_extract(member_scope,'$.hub_id')=?3
            AND json_extract(member_scope,'$.identity')=?4
            AND json_type(member_scope,'$.thread_ref')='null'
            AND member_water=?5
            AND (SELECT count(*) FROM unread_members WHERE hub=?1 AND peer=?2)=2
            AND (SELECT count(*) FROM unread_members WHERE hub=?1 AND peer=?2
                 AND cleared=0 AND identity_key=?4 AND
                 ((id='older' AND digest=?6) OR (id='newer' AND digest=?7)))=2
            FROM history_marks WHERE hub=?1 AND peer=?2",
                params![
                    self.url(),
                    peer,
                    self.id(),
                    identity,
                    json!([echo.seq, echo.epoch]).to_string(),
                    echo.older,
                    echo.newer
                ],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            ok,
            "snapshot did not match the independent holder watermark and IDs"
        );
        assert!(
            e.store.meta(&cursor_key(self.url())).unwrap().as_deref() == Some(echo.c2.as_str())
        );
    }
}

fn check_delivery(e: &Engine, events: &Events, peer: &str, holders: &[Holder; 2], unread: u64) {
    let s = &e.store;
    let rows = s.chat(peer, None, None, 10).unwrap();
    assert!(rows.len() == 1 && rows[0].id == "newer" && !rows[0].outgoing);
    assert_eq!(s.unread(peer).unwrap(), unread);
    assert_eq!(s.taskbar_counts().unwrap().0, unread);
    assert_eq!(s.unread_coverage(peer).unwrap(), "exact");
    assert!(s.message("older").unwrap().is_none());
    assert!(s.route_evidence("older").unwrap().is_empty());
    assert!(s.queued().unwrap().is_empty());
    let evidence = s.route_evidence("newer").unwrap();
    let urls = s.message_hubs("newer").unwrap();
    assert!(evidence.len() == 2 && urls.len() == 2);
    for h in holders {
        assert!(urls.contains(&h.origin.url));
        assert!(evidence.iter().any(|r| r.hub_id == h.id()
            && !r.removed
            && r.delivered_at.is_some()
            && r.read_at.is_none()));
        assert!(s.owed_deliveries(h.url()).unwrap().is_empty());
        assert!(s.owed_route_reads(h.url(), true).unwrap().is_empty());
        assert_eq!(e.route_verification(h.url()).unwrap().status, "verified");
        assert!(!h.client.session_cancelled());
    }
    let log = events.0.lock().unwrap();
    let mut incoming = log.iter().filter(|ev| matches!(ev, Event::Incoming { .. }));
    assert!(
        matches!(incoming.next(), Some(Event::Incoming{id,peer:p,owner,quiet:false,..})
        if id=="newer" && p==peer && owner==&e.me().address())
    );
    assert!(incoming.next().is_none());
}

#[path = "engine_receiver_updates.rs"]
mod updates;

async fn run(metadata: bool) {
    assert!(!std::io::stdin().is_terminal());
    assert!(!std::env::vars_os().any(|(key, _)| {
        let k = key.to_string_lossy().to_ascii_uppercase();
        k.starts_with("HUB_") || k.starts_with("PG") || k == "DATABASE_URL" || k.ends_with("_PROXY")
    }));
    let root = std::path::PathBuf::from(std::env::var_os("TMP").expect("isolated TMP"));
    assert!(root.is_absolute() && std::env::var_os("TEMP").as_deref() == Some(root.as_os_str()));
    assert!(
        root.canonicalize().unwrap() == std::env::current_dir().unwrap().canonicalize().unwrap()
    );
    assert!(std::fs::read_dir(&root).unwrap().next().is_none());
    let mut pipe = BufReader::new(tokio::io::stdin());
    let input = frame(&mut pipe).await;
    fields(&input, &["sender", "hubs"]);
    let peer = text(&input, "sender");
    assert!(peer
        .strip_prefix("pair-sender.")
        .is_some_and(|s| s.len() == 6
            && s.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))));
    let endpoints = input["hubs"].as_array().expect("pair of origins");
    assert_eq!(endpoints.len(), 2);
    let a = origin(&endpoints[0]);
    let b = origin(&endpoints[1]);
    assert!(
        a.url != b.url && a.key.hub_id != b.key.hub_id && a.key.fingerprint != b.key.fingerprint
    );

    let dir = tempfile::tempdir_in(&root).unwrap();
    let path = dir.path().join("pair.sqlite");
    let store = Arc::new(Store::open(&path).unwrap());
    let id = Identity::generate("pair-reader").unwrap();
    store.set_meta("identity.address", &id.address()).unwrap();
    let profile = Profile {
        kind: "person".into(),
        org_name: "fixture".into(),
        username: "fixture".into(),
        blurb: String::new(),
    };
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new_with_route_enrollment_open_fixture_for_test(
        store.clone(),
        id,
        profile,
        events.clone(),
        true,
    );
    e.set_device("pair", "fixture");
    e.set_read_receipts(true);
    let holders = [bootstrap(&e, a, peer).await, bootstrap(&e, b, peer).await];
    assert!(holders[0].from == holders[1].from && holders[0].to == holders[1].to);
    assert!(store.message("older").unwrap().is_none() && store.message("newer").unwrap().is_none());
    assert!(events
        .0
        .lock()
        .unwrap()
        .iter()
        .all(|ev| !matches!(ev, Event::Incoming { .. })));
    let mut echoes = [
        holders[0].drive(&e, &mut pipe).await,
        holders[1].drive(&e, &mut pipe).await,
    ];
    assert!(echoes[0].older == echoes[1].older && echoes[0].newer == echoes[1].newer);
    check_delivery(&e, &events, peer, &holders, 1);
    for (h, echo) in holders.iter().zip(&echoes) {
        h.replay(&e, peer, echo).await;
    }
    check_delivery(&e, &events, peer, &holders, 1);

    if metadata {
        // Give the journal test sole ownership of the engine for the reopen.
        drop(store);
        updates::exercise(&path, e, events, peer, holders, echoes, pipe).await;
        dir.close().unwrap();
        assert!(std::fs::read_dir(root).unwrap().next().is_none());
        return;
    }
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for h in &holders {
        h.list(&e, peer).await;
    }
    for (h, echo) in holders.iter().zip(&mut echoes) {
        h.stale(&e, peer, echo).await;
        assert!(!h.published(&db, peer));
        let staged: i64 = db
            .query_row(
                "SELECT count(*) FROM unread_members WHERE hub=?1",
                [h.url()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(staged, 0);
        let grant = e
            .try_mint_read_grant(h.url(), &h.stop, &h.health)
            .await
            .ok()
            .flatten();
        e.refresh_membership(&h.client, h.url(), grant.as_ref())
            .await
            .unwrap();
        if let Some(g) = grant {
            e.clear_read_grant(h.url(), g.grant_seq);
        }
        if !h.published(&db, peer) {
            // Only the server's observed reset of the real request permits
            // another barrier. Retake the list to clear the failed scan's due time.
            let next = h.drive(&e, &mut pipe).await;
            assert!(
                next.c1 == echo.c1
                    && next.c2 != echo.c2
                    && next.seq > echo.seq
                    && next.older == echo.older
                    && next.newer == echo.newer
            );
            *echo = next;
            h.list(&e, peer).await;
            let grant = e
                .try_mint_read_grant(h.url(), &h.stop, &h.health)
                .await
                .ok()
                .flatten();
            e.refresh_membership(&h.client, h.url(), grant.as_ref())
                .await
                .unwrap();
            if let Some(g) = grant {
                e.clear_read_grant(h.url(), g.grant_seq);
            }
        }
        h.check_snapshot(&db, &e, peer, echo);
    }
    for (h, echo) in holders.iter().zip(&echoes) {
        h.check_snapshot(&db, &e, peer, echo);
    }
    check_delivery(&e, &events, peer, &holders, 2);
    let exact: bool = db
        .query_row(
            "SELECT (SELECT count(*) FROM messages)=1
        AND (SELECT count(*) FROM unread_members)=4
        AND (SELECT count(*) FROM route_copies WHERE id='newer' AND ack_sent=1)=2
        AND NOT EXISTS(SELECT 1 FROM route_pending)
        AND NOT EXISTS(SELECT 1 FROM route_cursors)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(exact);
    drop(db);
    e.shutdown();
    drop(holders);
    drop(e);
    drop(store);
    dir.close().unwrap();
    assert!(std::fs::read_dir(root).unwrap().next().is_none());
}

pub(super) fn check() {
    launch(false, 45, "HUBCHAT_PAIR_OK");
}

pub(super) fn check_updates() {
    launch(true, 60, "HUBCHAT_ROUTE_UPDATES_OK");
}

fn launch(metadata: bool, seconds: u64, marker: &str) {
    // A read from Tokio's stdin may still be waiting in the blocking pool
    // if sync fails before a barrier. Never wait for the parent to close
    // that pipe while it is waiting for this single-test process to exit.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(seconds), Box::pin(run(metadata)))
                .await
                .expect("pair deadline");
        })
    }));
    rt.shutdown_timeout(Duration::from_secs(1));
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "\n{marker}").unwrap();
    out.flush().unwrap();
}

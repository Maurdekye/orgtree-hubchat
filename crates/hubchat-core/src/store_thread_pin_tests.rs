//! Contact-wide hub pinning store & migration tests (docket
//! hub-pinning-covers-threads-a-contact-s-pinned-hu, user 2026-12-07:
//! "when i pin a particular hub, all thread communications should route over
//! that hub as well").
use super::*;
use crate::hub_threads::{HubThread, ThreadChange};

const ALICE: &str = "alice.111111";
const BOB: &str = "bob.222222";
const CAROL: &str = "carol.333333";
const DAVE: &str = "dave.444444";
const EVE: &str = "eve.555555";
const FRANK: &str = "frank.666666";
const GRACE: &str = "grace.777777";
const HUB_A: &str = "http://hub-a.invalid:7370";
const HUB_B: &str = "http://hub-b.invalid:7370";
const HUB_C: &str = "http://hub-c.invalid:7370";

fn hub_thread(with: &str, name: &str, id: &str) -> HubThread {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "with": with,
        "peer_owner": "o1",
        "thread": name,
        "state": "open",
        "rev": 1,
        "created_by": with,
        "created_at": "2026-12-07T00:00:00.000Z",
        "state_by": with,
        "state_at": "2026-12-07T00:00:00.000Z"
    }))
    .unwrap()
}

#[test]
fn send_hub_and_set_send_hub_operate_per_contact_across_threads() {
    let s = Store::open_in_memory().unwrap();
    for h in [HUB_A, HUB_B] {
        s.add_hub(h, "2026-12-07T00:00:00Z").unwrap();
    }
    let t1 = crate::chat::key(ALICE, Some("design"));
    let t2 = crate::chat::key(ALICE, Some("ops"));

    // Pinning the main chat covers every thread with that contact.
    s.set_send_hub(ALICE, Some(HUB_A)).unwrap();
    assert_eq!(s.send_hub(ALICE).unwrap().as_deref(), Some(HUB_A));
    assert_eq!(s.send_hub(&t1).unwrap().as_deref(), Some(HUB_A), "thread t1 must inherit contact pin");
    assert_eq!(s.send_hub(&t2).unwrap().as_deref(), Some(HUB_A), "thread t2 must inherit contact pin");

    // Changing the pin from inside a thread updates the contact's one pin for main and all sibling threads.
    s.set_send_hub(&t1, Some(HUB_B)).unwrap();
    assert_eq!(s.send_hub(ALICE).unwrap().as_deref(), Some(HUB_B), "main chat must follow thread pin change");
    assert_eq!(s.send_hub(&t1).unwrap().as_deref(), Some(HUB_B));
    assert_eq!(s.send_hub(&t2).unwrap().as_deref(), Some(HUB_B), "sibling thread must follow thread pin change");

    let slash_rows: i64 = s
        .with(|c| c.query_row("SELECT COUNT(*) FROM chat_hub WHERE instr(peer, '/') > 0", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(slash_rows, 0, "chat_hub must never store per-thread rows");

    // Dissolving a thread must not clear the contact's pin.
    s.put_thread(HUB_B, &hub_thread(ALICE, "design", "tid-1")).unwrap();
    s.hear_threads(
        HUB_B,
        &[ThreadChange::Gone { id: "tid-1".into(), with: ALICE.into(), thread: "design".into() }],
        false,
    )
    .unwrap();
    assert_eq!(s.send_hub(ALICE).unwrap().as_deref(), Some(HUB_B), "dissolving a thread must keep the contact pin");

    // Unpinning from inside a thread clears the pin for main chat and all threads.
    s.set_send_hub(&t2, None).unwrap();
    assert_eq!(s.send_hub(ALICE).unwrap(), None);
    assert_eq!(s.send_hub(&t1).unwrap(), None);
    assert_eq!(s.send_hub(&t2).unwrap(), None);
}

#[test]
fn migration_31_promotes_only_unanimous_thread_pins_drops_all_thread_rows_and_is_idempotent() {
    let dir = std::env::temp_dir().join(format!("hubchat-mig31-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");

    const LEGACY_UPSERT: &str =
        "INSERT INTO chat_hub(peer, hub) VALUES(?, ?) ON CONFLICT(peer) DO UPDATE SET hub=excluded.hub";

    {
        // Build a real pre-migration schema-30 store and seed legacy per-thread chat_hub rows,
        // including in-place UPSERTs that keep the original SQLite rowid.
        let c = legacy_schema_fixture(&path, 30);
        for h in [HUB_A, HUB_B, HUB_C] {
            c.execute("INSERT INTO hubs(url, name, added_at) VALUES(?, '', '2026-12-07T00:00:00Z')", [h])
                .unwrap();
        }
        // Alice: has main pin (HUB_A) AND unanimous per-thread pins (HUB_B) -> main pin wins, thread pins dropped.
        c.execute(LEGACY_UPSERT, [ALICE, HUB_A]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(ALICE, Some("t1")), HUB_B]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(ALICE, Some("t2")), HUB_B]).unwrap();

        // Bob: NO main pin, two per-thread pins that AGREE on HUB_B -> promoted to Bob.
        c.execute(LEGACY_UPSERT, [&crate::chat::key(BOB, Some("t1")), HUB_B]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(BOB, Some("t2")), HUB_B]).unwrap();

        // Carol: NO main pin, single per-thread pin (HUB_C) -> unanimous -> promoted to Carol.
        c.execute(LEGACY_UPSERT, [&crate::chat::key(CAROL, Some("only")), HUB_C]).unwrap();

        // Dave: main pin only -> preserved untouched.
        c.execute(LEGACY_UPSERT, [DAVE, HUB_A]).unwrap();

        // Eve: NO main pin, two per-thread pins that DISAGREE (HUB_A vs HUB_B) -> promote nothing (unpinned).
        c.execute(LEGACY_UPSERT, [&crate::chat::key(EVE, Some("t1")), HUB_A]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(EVE, Some("t2")), HUB_B]).unwrap();

        // Frank: NO main pin, t1->HUB_A, t2->HUB_B, then in-place UPSERT t1->HUB_C (keeps older rowid).
        // Threads disagree (HUB_C vs HUB_B) -> promote nothing (must NOT promote stale HUB_B).
        c.execute(LEGACY_UPSERT, [&crate::chat::key(FRANK, Some("t1")), HUB_A]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(FRANK, Some("t2")), HUB_B]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(FRANK, Some("t1")), HUB_C]).unwrap();

        // Grace: NO main pin, t1->HUB_A, t2->HUB_B, then in-place UPSERT t1->HUB_B -> now unanimous on HUB_B -> promoted.
        c.execute(LEGACY_UPSERT, [&crate::chat::key(GRACE, Some("t1")), HUB_A]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(GRACE, Some("t2")), HUB_B]).unwrap();
        c.execute(LEGACY_UPSERT, [&crate::chat::key(GRACE, Some("t1")), HUB_B]).unwrap();
    }

    let s = Store::open(&path).unwrap();
    let ver: usize = s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0))).unwrap();
    assert!(ver >= 31, "expected schema >= 31 after chat_hub migration, got {ver}");

    let assert_expected = |st: &Store, stage: &str| {
        let remaining_thread_rows: i64 = st
            .with(|c| c.query_row("SELECT COUNT(*) FROM chat_hub WHERE instr(peer, '/') > 0", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(remaining_thread_rows, 0, "{stage}: migration 31 must drop every per-thread row from chat_hub");

        // Alice kept main chat's pin.
        assert_eq!(st.send_hub(ALICE).unwrap().as_deref(), Some(HUB_A), "{stage}: alice main");
        assert_eq!(st.send_hub(&crate::chat::key(ALICE, Some("t1"))).unwrap().as_deref(), Some(HUB_A), "{stage}: alice t1");

        // Bob promoted unanimous thread pin HUB_B.
        assert_eq!(st.send_hub(BOB).unwrap().as_deref(), Some(HUB_B), "{stage}: bob unanimous");
        assert_eq!(st.send_hub(&crate::chat::key(BOB, Some("t1"))).unwrap().as_deref(), Some(HUB_B));
        assert_eq!(st.send_hub(&crate::chat::key(BOB, Some("t2"))).unwrap().as_deref(), Some(HUB_B));

        // Carol promoted sole thread pin HUB_C.
        assert_eq!(st.send_hub(CAROL).unwrap().as_deref(), Some(HUB_C), "{stage}: carol sole");
        assert_eq!(st.send_hub(&crate::chat::key(CAROL, Some("only"))).unwrap().as_deref(), Some(HUB_C));

        // Dave stayed pinned to HUB_A.
        assert_eq!(st.send_hub(DAVE).unwrap().as_deref(), Some(HUB_A), "{stage}: dave main");

        // Eve had disagreeing thread pins -> left unpinned (normal Automatic routing).
        assert_eq!(st.send_hub(EVE).unwrap(), None, "{stage}: eve disagreeing threads must stay unpinned");
        assert_eq!(st.send_hub(&crate::chat::key(EVE, Some("t1"))).unwrap(), None);
        assert_eq!(st.send_hub(&crate::chat::key(EVE, Some("t2"))).unwrap(), None);

        // Frank had disagreeing thread pins after in-place UPSERT -> left unpinned (never promotes stale HUB_B).
        assert_eq!(st.send_hub(FRANK).unwrap(), None, "{stage}: frank updated disagreeing threads must stay unpinned");
        assert_eq!(st.send_hub(&crate::chat::key(FRANK, Some("t1"))).unwrap(), None);
        assert_eq!(st.send_hub(&crate::chat::key(FRANK, Some("t2"))).unwrap(), None);

        // Grace converged to unanimous HUB_B after in-place UPSERT -> promoted to HUB_B.
        assert_eq!(st.send_hub(GRACE).unwrap().as_deref(), Some(HUB_B), "{stage}: grace unanimous after update");
        assert_eq!(st.send_hub(&crate::chat::key(GRACE, Some("t1"))).unwrap().as_deref(), Some(HUB_B));

        let integrity: String = st
            .with(|c| c.query_row("PRAGMA integrity_check", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(integrity, "ok", "{stage}: integrity_check");
        let fk_errors: i64 = st
            .with(|c| {
                let mut q = c.prepare("PRAGMA foreign_key_check")?;
                let n = q.query_map([], |_| Ok(()))?.count() as i64;
                Ok(n)
            })
            .unwrap();
        assert_eq!(fk_errors, 0, "{stage}: foreign_key_check");
    };

    assert_expected(&s, "after migration");
    drop(s);

    // Reopen and also replay exact migration 31 SQL to prove strict idempotency.
    let s2 = Store::open(&path).unwrap();
    assert_expected(&s2, "after reopen");
    s2.with(|c| c.execute_batch(MIGRATIONS[30])).unwrap();
    assert_expected(&s2, "after idempotent replay");
    drop(s2);

    let _ = std::fs::remove_dir_all(&dir);
}

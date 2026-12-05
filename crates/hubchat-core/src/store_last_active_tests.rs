//! Last active (Mail hub 2.6.0, feature `last_active`; docket
//! hubchat-last-seen-time-for-orgs-people-and-indep): a hub's roster rows say
//! `active` and `active_at`, and its sync answers `active_now`. The directory
//! takes the latest time any hub says and active from any hub where they are
//! online; a store from before it fetches each hub's roster again. Scratch
//! stores only; never a real hub.
use super::*;

const A: &str = "http://127.0.0.1:7997";
const B: &str = "http://127.0.0.1:7998";
const ACME: &str = "acme.4d5e6f";
/// The schema version before last active (MIGRATIONS of Hubchat 1.3.14).
const BEFORE_LAST_ACTIVE: usize = 24;

fn store() -> Store {
    let s = Store::open_in_memory().unwrap();
    for h in [A, B] {
        s.add_hub(h, "t0").unwrap();
    }
    s
}

fn row(online: bool, active: bool, at: Option<&str>) -> RosterEntry {
    serde_json::from_value(serde_json::json!({ "slug": ACME, "kind": "org", "online": online, "active": active, "active_at": at })).unwrap()
}

/// (active, active_at) as the directory lists it.
fn seen(s: &Store) -> (bool, Option<String>) {
    let d = s.directory().unwrap();
    let c = d.iter().find(|c| c.address == ACME).unwrap();
    (c.active, c.active_at.clone())
}

/// The hub whose clock the time is on.
fn said_by(s: &Store) -> Option<String> {
    s.directory().unwrap().into_iter().find(|c| c.address == ACME).unwrap().active_hub
}

#[test]
fn the_directory_takes_the_latest_time_and_active_from_any_hub() {
    let s = store();
    s.set_roster(A, &[row(true, false, Some("2026-11-24T10:40:00.000Z"))]).unwrap();
    s.set_roster(B, &[row(true, false, Some("2026-11-24T11:05:00.000Z"))]).unwrap();
    assert_eq!(seen(&s), (false, Some("2026-11-24T11:05:00.000Z".into())), "the latest any hub says");
    assert_eq!(said_by(&s).as_deref(), Some(B), "said by the hub whose time it is");
    s.set_active(A, &[ACME.into()]).unwrap();
    assert_eq!(seen(&s).0, true, "active on one hub where it is online: active");
    s.set_active(A, &[]).unwrap();
    assert_eq!(seen(&s).0, false, "active_now is the truth when it comes: the set replaces the rows' snapshot");
    s.upsert_roster(A, &[row(false, true, Some("2026-11-24T12:00:00.000Z"))]).unwrap();
    s.set_roster(B, &[row(false, false, None)]).unwrap();
    assert_eq!(seen(&s), (false, Some("2026-11-24T12:00:00.000Z".into())), "offline is never active; a hub with no time doesn't hide another's");
    assert_eq!(said_by(&s).as_deref(), Some(A), "the time and its hub move together");
    s.set_roster(A, &[row(true, false, None)]).unwrap();
    assert_eq!(seen(&s), (false, None), "no hub says a time: none");
    assert_eq!(said_by(&s), None, "no time: no hub");
}

#[test]
fn a_store_from_before_fetches_each_directory_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hubchat.db");
    {
        let c = legacy_schema_fixture(&path, BEFORE_LAST_ACTIVE);
        c.execute_batch(&format!(
            "INSERT INTO hubs(url, added_at) VALUES('{A}', 't0'), ('{B}', 't0');
             INSERT INTO roster(address, hub, kind, online) VALUES('{ACME}', '{A}', 'org', 1);
             INSERT INTO meta(key, value) VALUES('sync.cursor.{A}', '120-57-1e9b06e71ee91fc6');"
        ))
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    for h in [A, B] {
        assert_eq!(s.meta(&directory_refresh_key(h)).unwrap().as_deref(), Some("yes"), "{h}: its whole directory once more");
    }
    assert_eq!(s.meta(&cursor_key(A)).unwrap().as_deref(), Some("120-57-1e9b06e71ee91fc6"), "its sync position stays");
    assert_eq!(seen(&s), (false, None), "rows from before: not active, no time, until the hub sends them again");
}

#[test]
fn contact_active_at_merge_normalizes_hub_clock_offsets() {
    let s = Store::open_in_memory().unwrap();
    let hub_none = "https://0-none.example";
    let hub_fast = "https://a-fast.example";
    let hub_true = "https://b-true.example";
    let hub_slow = "https://c-slow.example";
    for h in [hub_none, hub_fast, hub_true, hub_slow] {
        s.add_hub(h, "t0").unwrap();
    }
    s.set_meta(&clock_key(hub_fast), "600000").unwrap(); // +10m fast
    s.set_meta(&clock_key(hub_true), "0").unwrap(); // on time
    s.set_meta(&clock_key(hub_slow), "-600000").unwrap(); // -10m slow

    let entry = |slug: &str, at: Option<&str>| -> RosterEntry {
        serde_json::from_value(serde_json::json!({ "slug": slug, "kind": "agent/org", "online": true, "active": false, "active_at": at })).unwrap()
    };

    // 0-none sorts first with None; a-fast (+10m) reports 12:10Z (real 12:00Z);
    // b-true (0m) reports 12:05Z (real 12:05Z, 5m NEWER).
    s.set_roster(hub_none, &[entry(ACME, None)]).unwrap();
    s.set_roster(hub_fast, &[entry(ACME, Some("2026-12-05T12:10:00.000Z"))]).unwrap();
    s.set_roster(hub_true, &[entry(ACME, Some("2026-12-05T12:05:00.000Z"))]).unwrap();

    let c1 = s.directory().unwrap().into_iter().find(|c| c.address == ACME).unwrap();
    assert_eq!(
        (c1.active_at.as_deref(), c1.active_hub.as_deref()),
        (Some("2026-12-05T12:05:00.000Z"), Some(hub_true)),
        "true hub's genuinely newer active_at must outrank +10m fast hub's raw string"
    );

    // c-slow (-10m) reports 11:58Z (real 12:08Z, newest of all) and must keep its raw timestamp + hub.
    s.set_roster(hub_slow, &[entry(ACME, Some("2026-12-05T11:58:00.000Z"))]).unwrap();
    let c2 = s.directory().unwrap().into_iter().find(|c| c.address == ACME).unwrap();
    assert_eq!(
        (c2.active_at.as_deref(), c2.active_hub.as_deref()),
        (Some("2026-12-05T11:58:00.000Z"), Some(hub_slow)),
        "slow hub's genuinely newest active_at must win and keep its original timestamp + hub"
    );

    // A second contact with earlier times must not inherit the first contact's merge watermark.
    const OTHER: &str = "beta.9a8b7c";
    s.upsert_roster(hub_fast, &[entry(OTHER, Some("2026-12-05T10:10:00.000Z"))]).unwrap(); // real 10:00Z
    s.upsert_roster(hub_true, &[entry(OTHER, Some("2026-12-05T10:05:00.000Z"))]).unwrap(); // real 10:05Z
    let other = s.directory().unwrap().into_iter().find(|c| c.address == OTHER).unwrap();
    assert_eq!(
        (other.active_at.as_deref(), other.active_hub.as_deref()),
        (Some("2026-12-05T10:05:00.000Z"), Some(hub_true)),
        "per-contact active_at merge must reset across contacts"
    );
}

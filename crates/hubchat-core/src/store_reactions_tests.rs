//! Reaction store, wire & push contract tests (Hubchat 1.7.0, Mail hub 2.9.0 `reactions`).
use super::*;

#[test]
fn migration_28_creates_reaction_tables_and_indexes() {
    let s = Store::open_in_memory().unwrap();
    let ver: usize = s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0))).unwrap();
    assert!(ver >= 28, "expected schema >= 28 for reactions, got {ver}");
    for table in ["message_reactions", "message_reaction_hubs", "pending_reactions"] {
        let exists: bool = s
            .with(|c| {
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
                    [table],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert!(exists, "expected SQLite table {table} to exist");
    }
}

#[test]
fn webpush_json_roundtrips_reactions_opt_in_default_false() {
    let with_on: crate::engine::WebPush = serde_json::from_value(serde_json::json!({
        "endpoint": "https://push.example/1",
        "p256dh": "k",
        "auth": "a",
        "vapid": "v",
        "navigate": "https://web.example/",
        "preview": true,
        "reactions": true,
    }))
    .unwrap();
    let v = serde_json::to_value(&with_on).unwrap();
    assert_eq!(v.get("reactions").and_then(|x| x.as_bool()), Some(true), "WebPush must keep reactions=true: {v}");

    let default_off: crate::engine::WebPush = serde_json::from_value(serde_json::json!({
        "endpoint": "https://push.example/1",
        "p256dh": "k",
        "auth": "a",
        "vapid": "v",
        "navigate": "https://web.example/",
        "preview": true,
    }))
    .unwrap();
    let v0 = serde_json::to_value(&default_off).unwrap();
    assert_eq!(v0.get("reactions").and_then(|x| x.as_bool()), Some(false), "WebPush reactions must default to false: {v0}");
}

#[test]
fn sync_result_and_synced_message_preserve_reactions_wire_fields() {
    let sync: crate::hub_v2::SyncResult = serde_json::from_value(serde_json::json!({
        "name": "hub",
        "cursor": "1",
        "changes": [],
        "reactions": {
            "cursor": "7",
            "changes": [{
                "message_id": "m-1",
                "reactions": [{ "by": "bob.222222", "emoji": "👍", "at": "2026-12-06T15:00:00.000Z" }]
            }],
            "more": false
        }
    }))
    .unwrap();
    let dbg = format!("{sync:?}");
    assert!(dbg.contains("m-1") && dbg.contains("bob.222222") && dbg.contains("👍"), "SyncResult dropped reactions news: {dbg}");

    let msg: crate::hub_v2::SyncedMessage = serde_json::from_value(serde_json::json!({
        "id": "m-2",
        "from": "bob.222222",
        "to": "alice.111111",
        "body": "hello",
        "received_at": "2026-12-06T15:00:00.000Z",
        "reactions": [{ "by": "alice.111111", "emoji": "❤️", "at": "2026-12-06T15:01:00.000Z" }]
    }))
    .unwrap();
    let mdbg = format!("{msg:?}");
    assert!(mdbg.contains("alice.111111") && mdbg.contains("❤️"), "SyncedMessage dropped history reactions: {mdbg}");
}

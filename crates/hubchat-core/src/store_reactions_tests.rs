//! Reaction store, wire & push contract tests (Hubchat 1.7.0, Mail hub 2.9.0 `reactions`).
use super::*;
use crate::reactions::{Reaction, ReactionChange};

fn seed_msg(s: &Store, hubs: &[&str], id: &str, peer: &str) {
    for h in hubs {
        s.add_hub(h, "2026-12-06T14:00:00Z").unwrap();
    }
    let env = crate::hub::Envelope {
        id: id.into(),
        from: peer.into(),
        to: "alice.111111".into(),
        body: "Hello reaction target".into(),
        kind: None,
        reply_to: None,
        sent_at: None,
        received_at: "2026-12-06T14:00:00.000Z".into(),
        attachments: vec![],
        meta: None,
        thread_id: None,
    };
    for h in hubs {
        s.insert_incoming(h, &env, "2026-12-06T14:00:00.000Z").unwrap();
    }
}

#[test]
fn migration_30_creates_reaction_tables_and_indexes() {
    let s = Store::open_in_memory().unwrap();
    let ver: usize = s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0))).unwrap();
    assert!(ver >= 30, "expected schema >= 30 for reactions, got {ver}");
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
    let rx_news = sync.reactions.expect("SyncResult must keep reactions news");
    assert_eq!(rx_news.cursor, "7");
    assert_eq!(rx_news.changes.len(), 1);
    assert_eq!(rx_news.changes[0].message_id, "m-1");
    assert_eq!(rx_news.changes[0].reactions[0].by, "bob.222222");
    assert_eq!(rx_news.changes[0].reactions[0].emoji, "👍");

    let msg: crate::hub_v2::SyncedMessage = serde_json::from_value(serde_json::json!({
        "id": "m-2",
        "from": "bob.222222",
        "to": "alice.111111",
        "body": "hello",
        "received_at": "2026-12-06T15:00:00.000Z",
        "reactions": [{ "by": "alice.111111", "emoji": "❤️", "at": "2026-12-06T15:01:00.000Z" }]
    }))
    .unwrap();
    assert_eq!(msg.reactions.len(), 1);
    assert_eq!(msg.reactions[0].by, "alice.111111");
    assert_eq!(msg.reactions[0].emoji, "❤️");
}

#[test]
fn multi_hub_union_preserves_other_hub_and_dedupes_identical_reactions() {
    let s = Store::open_in_memory().unwrap();
    let (hub_a, hub_b) = ("http://hub-a:7370", "http://hub-b:7370");
    let me = "alice.111111";
    s.set_meta("identity.address", me).unwrap();
    seed_msg(&s, &[hub_a, hub_b], "m-1", "bob.222222");

    // Hub A delivers Bob's 👍 -> added = [👍]
    let d1 = s.apply_hub_reactions(hub_a, &[ReactionChange {
        message_id: "m-1".into(),
        reactions: vec![Reaction { by: "bob.222222".into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() }],
    }], me).unwrap();
    assert_eq!(d1.len(), 1);
    assert_eq!(d1[0].added.len(), 1);
    assert_eq!(d1[0].added[0].emoji, "👍");

    // Hub B reports [] -> Hub A's 👍 is preserved, zero delta!
    let d2 = s.apply_hub_reactions(hub_b, &[ReactionChange {
        message_id: "m-1".into(),
        reactions: vec![],
    }], me).unwrap();
    assert!(d2.is_empty(), "Hub B empty snapshot must not wipe Hub A: {d2:?}");
    assert_eq!(s.message("m-1").unwrap().unwrap().reactions.len(), 1);

    // Hub B later reports the same (bob, 👍) -> already in union, zero added (no double notification)!
    let d3 = s.apply_hub_reactions(hub_b, &[ReactionChange {
        message_id: "m-1".into(),
        reactions: vec![Reaction { by: "bob.222222".into(), emoji: "👍".into(), at: "2026-12-06T15:00:05.000Z".into() }],
    }], me).unwrap();
    assert!(d3.is_empty(), "duplicate reaction from Hub B must not trigger delta/notify: {d3:?}");

    // Hub B adds ❤️ -> only ❤️ appears in added!
    let d4 = s.apply_hub_reactions(hub_b, &[ReactionChange {
        message_id: "m-1".into(),
        reactions: vec![
            Reaction { by: "bob.222222".into(), emoji: "👍".into(), at: "2026-12-06T15:00:05.000Z".into() },
            Reaction { by: "bob.222222".into(), emoji: "❤".into(), at: "2026-12-06T15:01:00.000Z".into() },
        ],
    }], me).unwrap();
    assert_eq!(d4.len(), 1);
    assert_eq!(d4[0].added.len(), 1);
    assert_eq!(d4[0].added[0].emoji, "❤️"); // canonicalized from ❤

    // Removing Hub B removes Hub B-only ❤️ while preserving Hub A's 👍!
    s.remove_hub(hub_b).unwrap();
    let rx = s.message("m-1").unwrap().unwrap().reactions;
    assert_eq!(rx.len(), 1);
    assert_eq!(rx[0].emoji, "👍");
}

#[test]
fn offline_toggle_collapses_pending_and_terminal_drop_reverts_optimistic_ui() {
    let s = Store::open_in_memory().unwrap();
    let hub = "http://hub-a:7370";
    let me = "alice.111111";
    seed_msg(&s, &[hub], "m-1", "bob.222222");

    // Rapid offline toggle: add -> remove -> add collapses to 1 pending 'add'
    s.queue_local_reaction("m-1", me, "❤", "add", "2026-12-06T15:00:00.000Z", &[hub.into()]).unwrap();
    s.queue_local_reaction("m-1", me, "❤️", "remove", "2026-12-06T15:00:01.000Z", &[hub.into()]).unwrap();
    s.queue_local_reaction("m-1", me, "❤️", "add", "2026-12-06T15:00:02.000Z", &[hub.into()]).unwrap();
    let pending = s.pending_reactions_for_hub(hub, 1000).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].emoji.as_str(), pending[0].op.as_str()), ("❤️", "add"));
    assert_eq!(s.message("m-1").unwrap().unwrap().reactions.len(), 1);

    // Terminal 403/404/422 drops pending and reverts optimistic UI pill
    s.drop_pending_reaction(hub, "m-1", "❤️", "add", me).unwrap();
    assert!(s.pending_reactions_for_hub(hub, 1000).unwrap().is_empty());
    assert!(s.message("m-1").unwrap().unwrap().reactions.is_empty());
}

#[test]
fn delete_message_cascades_reactions_and_batched_read_keeps_attach_queries_flat() {
    let s = Store::open_in_memory().unwrap();
    let hub = "http://hub-a:7370";
    let me = "alice.111111";
    seed_msg(&s, &[hub], "m-1", "bob.222222");
    s.apply_hub_reactions(hub, &[ReactionChange {
        message_id: "m-1".into(),
        reactions: vec![Reaction { by: "bob.222222".into(), emoji: "👀".into(), at: "2026-12-06T15:00:00.000Z".into() }],
    }], me).unwrap();

    let before = s.attach_queries.load(std::sync::atomic::Ordering::Relaxed);
    let rows = s.chat("bob.222222", None, None, 50).unwrap();
    let after = s.attach_queries.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(after - before, 1);
    assert_eq!(rows[0].reactions.len(), 1);
    assert_eq!(rows[0].reactions[0].emoji, "👀");

    s.delete_message("m-1").unwrap();
    let cnt: i64 = s.with(|c| c.query_row("SELECT COUNT(*) FROM message_reactions", [], |r| r.get(0))).unwrap();
    assert_eq!(cnt, 0);
}

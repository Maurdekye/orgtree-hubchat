//! Reaction persistence, lossless multi-hub union, and offline pending queue
//! (Mail hub 2.9.0, feature `reactions`, store migration 28).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::{Message, Store};
use crate::reactions::{canonical_emoji, PendingReaction, PendingReactionView, Reaction, ReactionChange, MAX_PER_ACTOR, MAX_PER_MESSAGE};
use crate::{Error, Result};

/// Meta key holding the opt-in reaction notification switch (`"on"` / `"off"`;
/// default off when absent).
pub const NOTIFY_REACTIONS_KEY: &str = "settings.notify_reactions";

/// Per-hub reaction sync cursor meta key.
pub fn reactions_cursor_key(url: &str) -> String {
    format!("sync.reactions_cursor.{url}")
}

/// Persisted flag recording that `url` advertised `"reactions"` in `/healthz`,
/// so offline reactions can still queue while disconnected.
pub fn hub_reactions_key(url: &str) -> String {
    format!("hub.reactions.{url}")
}

/// Result of applying a hub reaction snapshot to one local message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionDelta {
    pub peer: String,
    pub message_id: String,
    pub added: Vec<Reaction>,
    pub removed: Vec<Reaction>,
    pub changed: bool,
}

/// Load reactions for every message in `msgs` in batches of 500 (flat in
/// history, never N+1). Does not touch `attach_queries`.
pub(super) fn load_for_messages(c: &Connection, msgs: &mut [Message]) -> rusqlite::Result<()> {
    for chunk in msgs.chunks_mut(500) {
        if chunk.is_empty() {
            continue;
        }
        let marks = vec!["?"; chunk.len()].join(",");
        let mut st = c.prepare(&format!(
            "SELECT message_id, actor_slug, emoji, at
             FROM message_reactions
             WHERE message_id IN ({marks})
             ORDER BY at ASC, actor_slug ASC, emoji ASC"
        ))?;
        let mut by: HashMap<String, Vec<Reaction>> = HashMap::new();
        let rows = st.query_map(rusqlite::params_from_iter(chunk.iter().map(|m| m.id.as_str())), |r| {
            Ok((
                r.get::<_, String>(0)?,
                Reaction {
                    by: r.get(1)?,
                    emoji: r.get(2)?,
                    at: r.get(3)?,
                },
            ))
        })?;
        for row in rows {
            let (id, rx) = row?;
            by.entry(id).or_default().push(rx);
        }
        for m in chunk.iter_mut() {
            m.reactions = by.remove(&m.id).unwrap_or_default();
        }

        let mut pend_st = c.prepare(&format!(
            "SELECT DISTINCT message_id, emoji, op
             FROM pending_reactions
             WHERE message_id IN ({marks})
             ORDER BY message_id ASC, emoji ASC, op ASC"
        ))?;
        let mut pend_by: HashMap<String, Vec<(String, String)>> = HashMap::new();
        let pend_rows = pend_st.query_map(
            rusqlite::params_from_iter(chunk.iter().map(|m| m.id.as_str())),
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        )?;
        for row in pend_rows {
            let (id, emoji, op) = row?;
            let list = pend_by.entry(id).or_default();
            if !list.iter().any(|(e, _)| e == &emoji) {
                list.push((emoji, op));
            }
        }
        if !pend_by.is_empty() {
            let pending_ids: Vec<&str> = pend_by.keys().map(String::as_str).collect();
            let id_marks = vec!["?"; pending_ids.len()].join(",");
            let mut hubs_by_msg: HashMap<String, HashSet<String>> = HashMap::new();
            {
                let mut mh = c.prepare(&format!(
                    "SELECT id, hub FROM message_hubs WHERE id IN ({id_marks})"
                ))?;
                let rows = mh.query_map(rusqlite::params_from_iter(pending_ids.iter().copied()), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (id, hub) = row?;
                    hubs_by_msg.entry(id).or_default().insert(hub);
                }
            }
            let contacts: Vec<&str> = chunk
                .iter()
                .filter(|m| pend_by.contains_key(&m.id))
                .map(|m| crate::chat::contact(&m.peer))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut pin_by_contact: HashMap<String, String> = HashMap::new();
            if !contacts.is_empty() {
                let c_marks = vec!["?"; contacts.len()].join(",");
                let mut ch = c.prepare(&format!(
                    "SELECT peer, hub FROM chat_hub WHERE peer IN ({c_marks})"
                ))?;
                let rows = ch.query_map(rusqlite::params_from_iter(contacts.iter().copied()), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (contact, hub) = row?;
                    pin_by_contact.insert(contact, hub);
                }
            }
            for m in chunk.iter_mut() {
                let Some(items) = pend_by.remove(&m.id) else {
                    m.pending_reactions.clear();
                    continue;
                };
                let pin = pin_by_contact.get(crate::chat::contact(&m.peer));
                let not_on_pinned_hub = match pin {
                    Some(p) => {
                        let on_mh = hubs_by_msg.get(&m.id).is_some_and(|s| s.contains(p));
                        let on_msg = m.hub.as_deref() == Some(p.as_str());
                        !on_mh && !on_msg
                    }
                    None => false,
                };
                m.pending_reactions = items
                    .into_iter()
                    .map(|(emoji, op)| PendingReactionView { emoji, op, not_on_pinned_hub })
                    .collect();
            }
        } else {
            for m in chunk.iter_mut() {
                m.pending_reactions.clear();
            }
        }
    }
    Ok(())
}

/// Recompute `message_reactions` for one `message_id` from the union of
/// `message_reaction_hubs` across all hubs overlaid with any locally queued
/// `pending_reactions` for `me`. Returns the resulting sorted reactions.
fn recompute_one(tx: &Transaction, message_id: &str, me: &str) -> rusqlite::Result<Vec<Reaction>> {
    // 1. Existing timestamps (preserved for optimistic local additions).
    let mut existing_at: BTreeMap<(String, String), String> = BTreeMap::new();
    {
        let mut st = tx.prepare(
            "SELECT actor_slug, emoji, at FROM message_reactions WHERE message_id=?",
        )?;
        let rows = st.query_map([message_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        for row in rows {
            let (by, emoji, at) = row?;
            existing_at.insert((by, emoji), at);
        }
    }

    // 2. Per-hub state from `message_reaction_hubs` grouped into union (MIN(at)).
    let mut hub_rows: Vec<(String, String, String, String)> = Vec::new();
    {
        let mut st = tx.prepare(
            "SELECT hub, actor_slug, emoji, at FROM message_reaction_hubs WHERE message_id=?",
        )?;
        let rows = st.query_map([message_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            hub_rows.push(row?);
        }
    }

    // 3. Pending optimistic ops for `me` keyed by (hub, emoji) -> op.
    let mut pending_by_hub: HashMap<(String, String), String> = HashMap::new();
    let mut pending_adds: BTreeSet<String> = BTreeSet::new();
    {
        let mut st = tx.prepare(
            "SELECT hub, emoji, op FROM pending_reactions WHERE message_id=?",
        )?;
        let rows = st.query_map([message_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        for row in rows {
            let (hub, emoji, op) = row?;
            if op == "add" {
                pending_adds.insert(emoji.clone());
            }
            pending_by_hub.insert((hub, emoji), op);
        }
    }

    // 4. Union across hubs, omitting `(me, emoji)` from a hub whose pending op is `remove`.
    let mut merged: BTreeMap<(String, String), String> = BTreeMap::new();
    for (hub, by, emoji, at) in hub_rows {
        if by == me && pending_by_hub.get(&(hub, emoji.clone())).map(String::as_str) == Some("remove") {
            continue;
        }
        merged
            .entry((by, emoji))
            .and_modify(|cur| {
                if at < *cur {
                    *cur = at.clone();
                }
            })
            .or_insert(at);
    }

    // 5. Overlay any pending `add` for `me` so optimistic UI stays visible while syncing.
    if !me.is_empty() {
        for emoji in pending_adds {
            let key = (me.to_owned(), emoji);
            if !merged.contains_key(&key) {
                let at = existing_at
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(crate::engine::now);
                merged.insert(key, at);
            }
        }
    }

    // 6. Write sorted `message_reactions` rows.
    let mut out: Vec<Reaction> = merged
        .into_iter()
        .map(|((by, emoji), at)| Reaction { by, emoji, at })
        .collect();
    out.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then_with(|| a.by.cmp(&b.by))
            .then_with(|| a.emoji.cmp(&b.emoji))
    });

    tx.execute("DELETE FROM message_reactions WHERE message_id=?", [message_id])?;
    if !out.is_empty() {
        let mut ins = tx.prepare(
            "INSERT INTO message_reactions(message_id, actor_slug, emoji, at) VALUES(?,?,?,?)",
        )?;
        for rx in &out {
            ins.execute(params![message_id, rx.by, rx.emoji, rx.at])?;
        }
    }
    Ok(out)
}

/// Remove one hub's per-hub reaction snapshots and pending ops, recomputing
/// the canonical union for any surviving messages that still exist locally.
pub(super) fn forget_hub(tx: &Transaction, url: &str) -> rusqlite::Result<Vec<String>> {
    let affected: Vec<(String, String)> = {
        let mut st = tx.prepare(
            "SELECT DISTINCT m.id, m.peer
             FROM messages m
             WHERE m.id IN (
                 SELECT message_id FROM message_reaction_hubs WHERE hub=?1
                 UNION
                 SELECT message_id FROM pending_reactions WHERE hub=?1
             )",
        )?;
        let rows = st.query_map([url], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute("DELETE FROM message_reaction_hubs WHERE hub=?", [url])?;
    tx.execute("DELETE FROM pending_reactions WHERE hub=?", [url])?;
    let me: String = tx
        .query_row("SELECT value FROM meta WHERE key='identity.address'", [], |r| r.get(0))
        .optional()?
        .unwrap_or_default();
    let mut peers = BTreeSet::new();
    for (id, peer) in affected {
        recompute_one(tx, &id, &me)?;
        peers.insert(peer);
    }
    Ok(peers.into_iter().collect())
}

/// Sanitize an untrusted reaction list from a hub: validate & canonicalize
/// emojis, dedupe `(by, emoji)` keeping earliest `at`.
fn sanitize_hub_reactions(raw: &[Reaction]) -> Vec<Reaction> {
    let mut map: BTreeMap<(String, String), String> = BTreeMap::new();
    for r in raw {
        if r.by.is_empty() || r.at.is_empty() {
            continue;
        }
        let Ok(emoji) = canonical_emoji(&r.emoji) else {
            continue;
        };
        map.entry((r.by.clone(), emoji))
            .and_modify(|cur| {
                if r.at < *cur {
                    *cur = r.at.clone();
                }
            })
            .or_insert_with(|| r.at.clone());
    }
    let mut out: Vec<Reaction> = map
        .into_iter()
        .map(|((by, emoji), at)| Reaction { by, emoji, at })
        .collect();
    out.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then_with(|| a.by.cmp(&b.by))
            .then_with(|| a.emoji.cmp(&b.emoji))
    });
    out
}

impl Store {
    /// Whether reaction notifications are enabled on this device (default false).
    pub fn notify_reactions(&self) -> bool {
        self.meta(NOTIFY_REACTIONS_KEY)
            .ok()
            .flatten()
            .as_deref()
            == Some("on")
    }

    /// Record whether `url` advertises `"reactions"` in `/healthz`.
    pub fn set_hub_reactions(&self, url: &str, supported: bool) -> Result<()> {
        let key = hub_reactions_key(url);
        if supported {
            self.set_meta(&key, "1")
        } else {
            self.delete_meta(&key)
        }
    }

    /// Whether `url` last advertised `"reactions"` in `/healthz`.
    pub fn hub_supports_reactions(&self, url: &str) -> Result<bool> {
        Ok(self.meta(&hub_reactions_key(url))?.as_deref() == Some("1"))
    }

    /// Apply a batch of reaction snapshots from `hub` (from `/api/sync` or
    /// `/api/stream`), projecting the lossless multi-hub union into
    /// `message_reactions` and returning exact per-message diffs.
    pub fn apply_hub_reactions(
        &self,
        hub: &str,
        changes: &[ReactionChange],
        me: &str,
    ) -> Result<Vec<ReactionDelta>> {
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        self.with(|c| {
            let tx = c.transaction()?;
            let mut deltas = Vec::new();
            for ch in changes {
                let Some(peer) = tx
                    .query_row("SELECT peer FROM messages WHERE id=?", [&ch.message_id], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
                else {
                    continue;
                };
                let old: BTreeMap<(String, String), Reaction> = {
                    let mut st = tx.prepare(
                        "SELECT actor_slug, emoji, at FROM message_reactions WHERE message_id=?",
                    )?;
                    let rows = st.query_map([&ch.message_id], |r| {
                        let by: String = r.get(0)?;
                        let emoji: String = r.get(1)?;
                        let at: String = r.get(2)?;
                        Ok(((by.clone(), emoji.clone()), Reaction { by, emoji, at }))
                    })?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                tx.execute(
                    "DELETE FROM message_reaction_hubs WHERE hub=? AND message_id=?",
                    params![hub, ch.message_id],
                )?;
                let clean = sanitize_hub_reactions(&ch.reactions);
                if !clean.is_empty() {
                    let mut ins = tx.prepare(
                        "INSERT INTO message_reaction_hubs(hub, message_id, actor_slug, emoji, at)
                         VALUES(?,?,?,?,?)",
                    )?;
                    for rx in &clean {
                        ins.execute(params![hub, ch.message_id, rx.by, rx.emoji, rx.at])?;
                    }
                }
                let next = recompute_one(&tx, &ch.message_id, me)?;
                let next_map: BTreeMap<(String, String), &Reaction> = next
                    .iter()
                    .map(|r| ((r.by.clone(), r.emoji.clone()), r))
                    .collect();

                let mut added: Vec<Reaction> = next
                    .iter()
                    .filter(|r| !old.contains_key(&(r.by.clone(), r.emoji.clone())))
                    .cloned()
                    .collect();
                added.sort_by(|a, b| {
                    a.at.cmp(&b.at)
                        .then_with(|| a.by.cmp(&b.by))
                        .then_with(|| a.emoji.cmp(&b.emoji))
                });
                let mut removed: Vec<Reaction> = old
                    .iter()
                    .filter(|(k, _)| !next_map.contains_key(*k))
                    .map(|(_, r)| r.clone())
                    .collect();
                removed.sort_by(|a, b| {
                    a.at.cmp(&b.at)
                        .then_with(|| a.by.cmp(&b.by))
                        .then_with(|| a.emoji.cmp(&b.emoji))
                });
                let changed = !added.is_empty()
                    || !removed.is_empty()
                    || old.len() != next.len()
                    || next.iter().any(|r| {
                        old.get(&(r.by.clone(), r.emoji.clone()))
                            .is_some_and(|o| o.at != r.at)
                    });
                if changed {
                    deltas.push(ReactionDelta {
                        peer,
                        message_id: ch.message_id.clone(),
                        added,
                        removed,
                        changed: true,
                    });
                }
            }
            tx.commit()?;
            Ok(deltas)
        })
    }

    /// Apply reactions returned on a `GET /api/history?reactions=1` message.
    /// Always silent (history backfill never notifies).
    pub fn apply_history_reactions(
        &self,
        hub: &str,
        message_id: &str,
        reactions: &[Reaction],
        me: &str,
    ) -> Result<bool> {
        let ch = [ReactionChange {
            message_id: message_id.to_owned(),
            reactions: reactions.to_vec(),
        }];
        let deltas = self.apply_hub_reactions(hub, &ch, me)?;
        Ok(!deltas.is_empty())
    }

    /// Queue a local reaction add/remove across `target_hubs` and apply it
    /// optimistically to `message_reactions`. Repeated offline toggles on
    /// `(hub, message_id, emoji)` collapse into a single row with the latest `op`.
    pub fn queue_local_reaction(
        &self,
        message_id: &str,
        me: &str,
        raw_emoji: &str,
        op: &str,
        now_str: &str,
        target_hubs: &[String],
    ) -> Result<String> {
        if op != "add" && op != "remove" {
            return Err(Error::Invalid("op must be add or remove".into()));
        }
        let emoji = canonical_emoji(raw_emoji).map_err(|e| Error::Invalid(e.into()))?;
        if target_hubs.is_empty() {
            return Err(Error::Invalid("This hub needs an update for reactions.".into()));
        }
        let peer_and_state: Option<(String, String)> = self.with(|c| {
            c.query_row(
                "SELECT peer, state FROM messages WHERE id=?",
                [message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        let Some((peer, state)) = peer_and_state else {
            return Err(Error::Invalid("Message not found.".into()));
        };
        if matches!(state.as_str(), "queued" | "sending" | "failed") {
            return Err(Error::Invalid("Wait for this message to send before reacting.".into()));
        }
        self.with(|c| {
            let tx = c.transaction()?;
            if op == "add" {
                let already: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM message_reactions WHERE message_id=? AND actor_slug=? AND emoji=?)",
                    params![message_id, me, emoji],
                    |r| r.get(0),
                )?;
                if !already {
                    let distinct_msg: i64 = tx.query_row(
                        "SELECT COUNT(DISTINCT emoji) FROM message_reactions WHERE message_id=?",
                        [message_id],
                        |r| r.get(0),
                    )?;
                    let emoji_exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM message_reactions WHERE message_id=? AND emoji=?)",
                        params![message_id, emoji],
                        |r| r.get(0),
                    )?;
                    if !emoji_exists && distinct_msg >= MAX_PER_MESSAGE as i64 {
                        return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                            std::io::Error::new(
                                std::io::ErrorKind::InvalidInput,
                                "Reaction limit reached on this message.",
                            ),
                        )));
                    }
                    let actor_count: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM message_reactions WHERE message_id=? AND actor_slug=?",
                        params![message_id, me],
                        |r| r.get(0),
                    )?;
                    if actor_count >= MAX_PER_ACTOR as i64 {
                        return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                            std::io::Error::new(
                                std::io::ErrorKind::InvalidInput,
                                "You can add at most 10 reactions to one message.",
                            ),
                        )));
                    }
                }
            }
            tx.execute(
                "DELETE FROM pending_reactions WHERE message_id=?1 AND emoji=?2 AND op!=?3",
                params![message_id, emoji, op],
            )?;
            for hub in target_hubs {
                tx.execute(
                    "INSERT INTO pending_reactions(hub, message_id, emoji, op, tries, last_err, next_at)
                     VALUES(?1, ?2, ?3, ?4, 0, NULL, 0)
                     ON CONFLICT(hub, message_id, emoji) DO UPDATE SET
                       op=excluded.op, tries=0, last_err=NULL, next_at=0",
                    params![hub, message_id, emoji, op],
                )?;
            }
            if op == "add" {
                tx.execute(
                    "INSERT OR IGNORE INTO message_reactions(message_id, actor_slug, emoji, at)
                     VALUES(?, ?, ?, ?)",
                    params![message_id, me, emoji, now_str],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM message_reactions WHERE message_id=? AND actor_slug=? AND emoji=?",
                    params![message_id, me, emoji],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .map_err(|e| match e {
            Error::Store(msg) if msg.contains("Reaction limit reached") || msg.contains("at most 10 reactions") => {
                Error::Invalid(msg)
            }
            other => other,
        })?;
        Ok(peer)
    }

    /// Pending reaction ops for `hub` whose `next_at <= now_ms`.
    pub fn pending_reactions_for_hub(&self, hub: &str, now_ms: i64) -> Result<Vec<PendingReaction>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT hub, message_id, emoji, op, tries, last_err, next_at
                 FROM pending_reactions
                 WHERE hub=? AND next_at<=?
                 ORDER BY next_at ASC, message_id ASC, emoji ASC",
            )?;
            let rows = st.query_map(params![hub, now_ms], |r| {
                Ok(PendingReaction {
                    hub: r.get(0)?,
                    message_id: r.get(1)?,
                    emoji: r.get(2)?,
                    op: r.get(3)?,
                    tries: r.get(4)?,
                    last_err: r.get(5)?,
                    next_at: r.get(6)?,
                })
            })?;
            rows.collect()
        })
    }

    /// Pending reaction ops eligible to drain on `hub` right now, re-checked against
    /// each contact's current hub pin (`chat_hub`) and message presence (`message_hubs`):
    /// - Contact unpinned: drains rows queued for `hub`.
    /// - Contact pinned to `hub`: drains every queued reaction for messages held on `hub`
    ///   (even if originally queued under another hub before the pin changed), deduped per
    ///   `(message_id, emoji)`.
    /// - Contact pinned elsewhere (or pinned to `hub` when `hub` does not hold the message):
    ///   returns nothing; the reaction stays queued in a visible waiting state.
    pub fn drainable_pending_reactions_for_hub(
        &self,
        hub: &str,
        now_ms: i64,
    ) -> Result<Vec<(PendingReaction, String, bool)>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT p.hub, p.message_id, p.emoji, p.op, p.tries, p.last_err, p.next_at,
                        m.peer, ch.hub IS NOT NULL AS is_pinned
                 FROM pending_reactions p
                 JOIN messages m ON m.id = p.message_id
                 LEFT JOIN chat_hub ch ON ch.peer = m.contact
                 WHERE p.next_at <= ?2
                   AND (
                     (ch.hub IS NULL AND p.hub = ?1)
                     OR (ch.hub = ?1 AND (
                           EXISTS(SELECT 1 FROM message_hubs mh WHERE mh.id = p.message_id AND mh.hub = ?1)
                           OR m.hub = ?1
                         ))
                   )
                 ORDER BY p.next_at ASC, p.message_id ASC, p.emoji ASC,
                          CASE WHEN p.hub = ?1 THEN 0 ELSE 1 END ASC",
            )?;
            let rows = st.query_map(params![hub, now_ms], |r| {
                Ok((
                    PendingReaction {
                        hub: r.get(0)?,
                        message_id: r.get(1)?,
                        emoji: r.get(2)?,
                        op: r.get(3)?,
                        tries: r.get(4)?,
                        last_err: r.get(5)?,
                        next_at: r.get(6)?,
                    },
                    r.get::<_, String>(7)?,
                    r.get::<_, bool>(8)?,
                ))
            })?;
            let mut out = Vec::new();
            let mut seen: HashSet<(String, String)> = HashSet::new();
            for row in rows {
                let (item, peer, pinned_here) = row?;
                if seen.insert((item.message_id.clone(), item.emoji.clone())) {
                    out.push((item, peer, pinned_here));
                }
            }
            Ok(out)
        })
    }

    /// Whether `hub` currently holds `message_id` (in `message_hubs` or `messages.hub`).
    pub fn message_held_on_hub(&self, message_id: &str, hub: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM message_hubs WHERE id=?1 AND hub=?2)
                     OR EXISTS(SELECT 1 FROM messages WHERE id=?1 AND hub=?2)",
                params![message_id, hub],
                |r| r.get(0),
            )
        })
    }

    /// Mark a pending reaction op completed on `hub` (only if `op` still
    /// matches what was sent!) and apply the hub's authoritative snapshot.
    pub fn complete_pending_reaction(
        &self,
        hub: &str,
        message_id: &str,
        emoji: &str,
        op: &str,
        hub_snapshot: &[Reaction],
        me: &str,
    ) -> Result<Option<String>> {
        self.complete_pending_reaction_for(hub, message_id, emoji, op, hub_snapshot, me, false)
    }

    /// Like `complete_pending_reaction`; when `all_hubs` is true (drained under a contact
    /// pin), removes any stale off-pin pending rows for the same `(message_id, emoji, op)` too.
    pub fn complete_pending_reaction_for(
        &self,
        hub: &str,
        message_id: &str,
        emoji: &str,
        op: &str,
        hub_snapshot: &[Reaction],
        me: &str,
        all_hubs: bool,
    ) -> Result<Option<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            if all_hubs {
                tx.execute(
                    "DELETE FROM pending_reactions WHERE message_id=? AND emoji=? AND op=?",
                    params![message_id, emoji, op],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM pending_reactions WHERE hub=? AND message_id=? AND emoji=? AND op=?",
                    params![hub, message_id, emoji, op],
                )?;
            }
            let Some(peer) = tx
                .query_row("SELECT peer FROM messages WHERE id=?", [message_id], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
            else {
                tx.commit()?;
                return Ok(None);
            };
            tx.execute(
                "DELETE FROM message_reaction_hubs WHERE hub=? AND message_id=?",
                params![hub, message_id],
            )?;
            let clean = sanitize_hub_reactions(hub_snapshot);
            if !clean.is_empty() {
                let mut ins = tx.prepare(
                    "INSERT INTO message_reaction_hubs(hub, message_id, actor_slug, emoji, at)
                     VALUES(?,?,?,?,?)",
                )?;
                for rx in &clean {
                    ins.execute(params![hub, message_id, rx.by, rx.emoji, rx.at])?;
                }
            }
            recompute_one(&tx, message_id, me)?;
            tx.commit()?;
            Ok(Some(peer))
        })
    }

    /// Drop a pending reaction op after a terminal 4xx refusal and revert
    /// optimistic UI state from the surviving `message_reaction_hubs` union.
    pub fn drop_pending_reaction(
        &self,
        hub: &str,
        message_id: &str,
        emoji: &str,
        op: &str,
        me: &str,
    ) -> Result<Option<String>> {
        self.drop_pending_reaction_for(hub, message_id, emoji, op, me, false)
    }

    /// Like `drop_pending_reaction`; when `all_hubs` is true (refused by the contact's
    /// pinned hub), clears all matching pending rows for `(message_id, emoji, op)`.
    pub fn drop_pending_reaction_for(
        &self,
        hub: &str,
        message_id: &str,
        emoji: &str,
        op: &str,
        me: &str,
        all_hubs: bool,
    ) -> Result<Option<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            if all_hubs {
                tx.execute(
                    "DELETE FROM pending_reactions WHERE message_id=? AND emoji=? AND op=?",
                    params![message_id, emoji, op],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM pending_reactions WHERE hub=? AND message_id=? AND emoji=? AND op=?",
                    params![hub, message_id, emoji, op],
                )?;
            }
            let Some(peer) = tx
                .query_row("SELECT peer FROM messages WHERE id=?", [message_id], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
            else {
                tx.commit()?;
                return Ok(None);
            };
            recompute_one(&tx, message_id, me)?;
            tx.commit()?;
            Ok(Some(peer))
        })
    }

    /// Record a retryable error on a pending reaction op (429 / 5xx).
    pub fn retry_pending_reaction(
        &self,
        hub: &str,
        message_id: &str,
        emoji: &str,
        op: &str,
        err: &str,
        next_at_ms: i64,
    ) -> Result<()> {
        self.retry_pending_reaction_for(hub, message_id, emoji, op, err, next_at_ms, false)
    }

    /// Like `retry_pending_reaction`; when `all_hubs` is true, updates backoff across
    /// all rows for `(message_id, emoji, op)` so another row cannot bypass backoff.
    pub fn retry_pending_reaction_for(
        &self,
        hub: &str,
        message_id: &str,
        emoji: &str,
        op: &str,
        err: &str,
        next_at_ms: i64,
        all_hubs: bool,
    ) -> Result<()> {
        self.with(|c| {
            if all_hubs {
                c.execute(
                    "UPDATE pending_reactions
                     SET tries=tries+1, last_err=?, next_at=?
                     WHERE message_id=? AND emoji=? AND op=?",
                    params![err, next_at_ms, message_id, emoji, op],
                )
                .map(|_| ())
            } else {
                c.execute(
                    "UPDATE pending_reactions
                     SET tries=tries+1, last_err=?, next_at=?
                     WHERE hub=? AND message_id=? AND emoji=? AND op=?",
                    params![err, next_at_ms, hub, message_id, emoji, op],
                )
                .map(|_| ())
            }
        })
    }
}

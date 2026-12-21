//! Read on one device is read on all, for unread this device counts without
//! holding (docs/mark-read.md, "On your other devices"; docket
//! hubchat-dismissing-unread-read-state-no-longer-s). A device that started
//! from now on a hub counts that hub's older unread mail from its chat list
//! (`history_marks.old_unread`) and holds none of it. When another device
//! reads one of them, the hub's sync tells this one about a message it does
//! not hold: `uncount_read_elsewhere` takes it off the count, once. When
//! this device reads the chat, `unloaded_unread` says per hub how many it
//! still has to tell the hub about (the engine pages their ids in, without
//! storing them, and sends the read receipts).
use super::*;

/// The ids already taken off a chat's `old_unread` on a hub (newline
/// separated), so a second change for the same message counts nothing.
fn uncounted_key(hub: &str, peer: &str) -> String {
    format!("{UNCOUNTED}{hub} {peer}")
}

/// The prefix of those keys. A hub's address and a chat key hold no space,
/// so the part after the first space is the chat (`forget_uncounted`).
pub(crate) const UNCOUNTED: &str = "read_elsewhere.";

/// Forget those ids where a count starts over: `peer`'s on `hub` (a new
/// chat list), `peer`'s on every hub (read here), or all of `hub`'s (it
/// starts this device over).
pub(crate) fn forget_uncounted(tx: &rusqlite::Connection, hub: Option<&str>, peer: Option<&str>) -> rusqlite::Result<usize> {
    tx.execute(
        "DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1
           AND (?2 IS NULL OR substr(key, length(?1) + 1, instr(key, ' ') - length(?1) - 1) = ?2)
           AND (?3 IS NULL OR substr(key, instr(key, ' ') + 1) = ?3)",
        params![UNCOUNTED, hub, peer],
    )
}

/// What `unloaded_unread` reports for one hub.
#[derive(Debug, Clone, PartialEq)]
pub struct Unloaded {
    pub hub: String,
    /// Unread on the hub and not held here.
    pub count: i64,
    /// The hub's cursor for the next older page, when this device paged some
    /// already (what it paged is held here).
    pub before: Option<String>,
    /// The chat list's newest message, held here (not among `count`).
    pub listed_id: Option<String>,
}

impl Store {
    /// Another device read message `id` of the chat with `peer`, which this
    /// device does not hold and counts on `hub` as unread and not loaded:
    /// one fewer. False when nothing changed (not counted there, already
    /// taken off, the listed one, or nothing left to take off).
    /// Public entry is strictly unauthorized (ordinary legacy IDs only).
    pub fn uncount_read_elsewhere(&self, hub: &str, peer: &str, id: &str) -> Result<bool> {
        self.uncount_change_with_auth(
            hub,
            peer,
            id,
            false,
            None,
            store_routes::RouteReadAuth::Unauthorized,
        )
    }

    #[cfg(test)]
    pub(crate) fn uncount_member(
        &self,
        hub: &str,
        peer: &str,
        id: &str,
        withdrawn: bool,
    ) -> Result<bool> {
        self.uncount_change(hub, peer, id, withdrawn, None)
    }

    #[cfg(test)]
    pub(crate) fn uncount_change(
        &self,
        hub: &str,
        peer: &str,
        id: &str,
        withdrawn: bool,
        change: Option<&SyncedMessage>,
    ) -> Result<bool> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) if store_routes::trust::enrolled(&tx, hub, u)? => {
                    store_routes::RouteReadAuth::Authorized { uuid: u }
                }
                _ => store_routes::RouteReadAuth::Unauthorized,
            };
            let changed = Self::uncount_change_tx(&mut tx, hub, peer, id, withdrawn, change, auth)?;
            tx.commit()?;
            Ok(changed)
        })
    }

    pub(crate) fn uncount_change_with_auth(
        &self,
        hub: &str,
        peer: &str,
        id: &str,
        withdrawn: bool,
        change: Option<&SyncedMessage>,
        auth: store_routes::RouteReadAuth<'_>,
    ) -> Result<bool> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let changed = Self::uncount_change_tx(&mut tx, hub, peer, id, withdrawn, change, auth)?;
            tx.commit()?;
            Ok(changed)
        })
    }

    pub(crate) fn uncount_change_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        peer: &str,
        id: &str,
        withdrawn: bool,
        change: Option<&SyncedMessage>,
        auth: store_routes::RouteReadAuth<'_>,
    ) -> rusqlite::Result<bool> {
        let key = uncounted_key(hub, peer);
        let sp = tx.savepoint()?;
        let authorized = match auth {
            store_routes::RouteReadAuth::Authorized { uuid } => {
                if store_routes::local_uuid(&sp, hub)?.as_deref() != Some(uuid)
                    || !store_routes::trust::enrolled(&sp, hub, uuid)?
                {
                    return Ok(false);
                }
                true
            }
            store_routes::RouteReadAuth::Unauthorized => false,
        };
        if !authorized {
            if change.is_some_and(store_routes::is_wire_protected)
                || store_route_pending::is_any_route_table_id_tx(&sp, id)?
            {
                return Ok(false);
            }
        }
        // The newest preview is separate from old_unread, and may
        // survive loss of the optional membership feature. A matching
        // remote read clears it without spending another row's count
        // (strictly gated on Authorized).
        if authorized {
            if let Some(m) = change.filter(|m| !withdrawn && m.read_by_reader()) {
                let identity: Option<String> = sp
                    .query_row(
                        "SELECT json_extract(preview_scope,'$.identity') FROM history_marks
                         WHERE hub=? AND peer=? AND listed_id=? AND member_preview=?
                           AND json_extract(json_extract(preview_scope,'$.identity'),'$[0]')=?
                           AND json_extract(preview_scope,'$.thread_ref') IS ?",
                        params![hub, peer, id, m.content_digest, m.env.to, m.thread_ref],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(identity) = identity {
                    sp.execute(
                        "INSERT OR IGNORE INTO membership_reads VALUES(?,?,?)",
                        params![id, identity, m.content_digest],
                    )?;
                    // Retain the local suppression on every matching
                    // pending envelope, even across a full list reset.
                    sp.execute(
                        "UPDATE route_pending SET preview_seen=1 WHERE (hub,id,digest) IN
                        (SELECT hub,listed_id,member_preview FROM history_marks
                        WHERE peer=? AND listed_id=? AND member_preview=?
                          AND json_extract(preview_scope,'$.identity')=?)",
                        params![peer, id, m.content_digest, identity],
                    )?;
                    sp.execute(
                        "UPDATE history_marks SET member_preview=NULL,member_ticket=NULL
                        WHERE peer=? AND listed_id=? AND member_preview=?
                          AND json_extract(preview_scope,'$.identity')=?",
                        params![peer, id, m.content_digest, identity],
                    )?;
                    sp.commit()?;
                    return Ok(true);
                }
            }
        }
        let mark: Option<(i64, Option<String>, bool)> = sp
            .query_row(
                "SELECT old_unread, listed_id, member_scope IS NOT NULL
                 FROM history_marks WHERE hub=? AND peer=? AND member_status IS NOT 'detached'",
                [hub, peer],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((n, listed, tracked)) = mark else {
            return Ok(false);
        };
        if n <= 0 || listed.as_deref() == Some(id) {
            return Ok(false);
        }
        // Withdrawal changes one holder. Read affects the same logical
        // identity across all proven holders, but legacy IDs are local.
        if tracked {
            if !authorized {
                if change.is_some_and(|m| m.content_digest.is_some()) {
                    return Ok(false);
                }
                let changed = sp.execute(
                    "UPDATE unread_members SET cleared=?4
                     WHERE peer=?1 AND id=?2 AND hub=?3 AND digest IS NULL AND cleared=0",
                    params![peer, id, hub, if withdrawn { 2 } else { 1 }],
                )?;
                if changed == 0 {
                    return Ok(false);
                }
            } else {
                if let Some(m) = change {
                    // A legacy receipt or a same-name replacement cannot
                    // create a cross-hub read on a different logical copy.
                    let matched: bool = sp.query_row(
                        "SELECT EXISTS(SELECT 1 FROM unread_members u
                        JOIN history_marks h USING(hub,peer) WHERE u.hub=? AND u.peer=? AND u.id=?
                        AND u.digest IS ? AND (u.digest IS NULL OR
                          (json_extract(u.identity_key,'$[0]')=? AND json_extract(h.member_scope,'$.thread_ref') IS ?)))",
                        params![hub, peer, id, m.content_digest, m.env.to, m.thread_ref],
                        |r| r.get(0),
                    )?;
                    if !matched {
                        return Ok(false);
                    }
                }
                let changed = sp.execute(
                    "UPDATE unread_members SET cleared=?4
                    WHERE peer=?1 AND id=?2 AND hub=?3 AND cleared=0",
                    params![peer, id, hub, if withdrawn { 2 } else { 1 }],
                )?;
                if changed == 0 {
                    return Ok(false);
                }
                if !withdrawn {
                    sp.execute(
                        "UPDATE unread_members SET cleared=1 WHERE peer=?1 AND id=?2 AND
                        identity_key=(SELECT identity_key FROM unread_members WHERE peer=?1 AND id=?2 AND hub=?3)",
                        [peer, id, hub],
                    )?;
                }
            }
        }
        let done: Option<String> = sp
            .query_row("SELECT value FROM meta WHERE key=?", [&key], |r| r.get(0))
            .optional()?;
        let done = done.unwrap_or_default();
        if done.split('\n').any(|d| d == id) {
            return Ok(false);
        }
        let left = n - 1;
        sp.execute(
            "UPDATE history_marks SET old_unread=? WHERE hub=? AND peer=?",
            params![left, hub, peer],
        )?;
        if left == 0 {
            // nothing left to count: nothing left to remember
            sp.execute("DELETE FROM meta WHERE key=?", [&key])?;
        } else {
            let v = if done.is_empty() {
                id.to_owned()
            } else {
                format!("{done}\n{id}")
            };
            sp.execute(
                "INSERT INTO meta(key, value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [&key, &v],
            )?;
        }
        sp.commit()?;
        Ok(true)
    }

    /// Per hub, how much of the chat with `peer` is unread there and not
    /// held here (before `mark_seen_with_old` clears it).
    pub fn unloaded_unread(&self, peer: &str) -> Result<Vec<Unloaded>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub, old_unread, before, listed_id FROM history_marks WHERE peer=? AND old_unread>0 ORDER BY hub")?;
            let rows = st.query_map([peer], |r| Ok(Unloaded { hub: r.get(0)?, count: r.get(1)?, before: r.get(2)?, listed_id: r.get(3)? }))?;
            rows.collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUB: &str = "http://127.0.0.1:7996";
    const HUB2: &str = "http://127.0.0.1:7997";
    const PEER: &str = "maya.e71f2b";

    fn store() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.add_hub(HUB, "t0").unwrap();
        s.add_hub(HUB2, "t0").unwrap();
        s
    }

    #[test]
    fn a_read_elsewhere_counts_once_per_message_and_hub() {
        let s = store();
        s.set_old_unread(HUB, PEER, 3, Some("listed")).unwrap();
        s.set_old_unread(HUB2, PEER, 1, None).unwrap();
        assert_eq!(s.unread(PEER).unwrap(), 4);
        assert!(s.uncount_read_elsewhere(HUB, PEER, "m1").unwrap());
        assert!(!s.uncount_read_elsewhere(HUB, PEER, "m1").unwrap(), "the same change twice counts once");
        assert!(!s.uncount_read_elsewhere(HUB, PEER, "listed").unwrap(), "the listed one is held, not counted there");
        assert_eq!(s.unread(PEER).unwrap(), 3);
        // the same message on the other hub is counted there too
        assert!(s.uncount_read_elsewhere(HUB2, PEER, "m1").unwrap());
        assert!(!s.uncount_read_elsewhere(HUB2, PEER, "m2").unwrap(), "nothing left there");
        assert!(s.uncount_read_elsewhere(HUB, PEER, "m2").unwrap());
        assert!(s.uncount_read_elsewhere(HUB, PEER, "m3").unwrap());
        assert!(!s.uncount_read_elsewhere(HUB, PEER, "m4").unwrap(), "never below zero");
        assert_eq!(s.unread(PEER).unwrap(), 0);
        assert!(s.meta(&uncounted_key(HUB, PEER)).unwrap().is_none(), "forgotten once nothing is left");
        // a chat this device holds whole, or another chat: nothing
        assert!(!s.uncount_read_elsewhere(HUB, "kim.000000", "m9").unwrap());
    }

    #[test]
    fn a_new_chat_list_count_or_reading_here_starts_the_record_over() {
        let s = store();
        s.set_old_unread(HUB, PEER, 2, None).unwrap();
        assert!(s.uncount_read_elsewhere(HUB, PEER, "m1").unwrap());
        // a fresh list counts m1 again (it was unread when listed)
        s.set_old_unread(HUB, PEER, 2, None).unwrap();
        assert!(s.uncount_read_elsewhere(HUB, PEER, "m1").unwrap());
        s.mark_seen_with_old(PEER, "t1").unwrap();
        assert!(s.meta(&uncounted_key(HUB, PEER)).unwrap().is_none());
        s.set_old_unread(HUB, PEER, 1, None).unwrap();
        assert!(s.uncount_read_elsewhere(HUB, PEER, "m1").unwrap());
        s.clear_history_marks(HUB).unwrap();
        assert!(s.meta(&uncounted_key(HUB, PEER)).unwrap().is_none(), "a hub starting over forgets it");
    }

    #[test]
    fn unloaded_unread_lists_each_hub_with_its_place() {
        let s = store();
        s.set_old_unread(HUB, PEER, 2, Some("l1")).unwrap();
        s.set_history_mark(HUB2, PEER, &HistoryMark { before: Some("c9".into()), oldest_ms: Some(5), done: false, old_unread: 4, listed_id: None }).unwrap();
        s.set_old_unread(HUB, "kim.000000", 0, None).unwrap();
        assert_eq!(
            s.unloaded_unread(PEER).unwrap(),
            vec![
                Unloaded { hub: HUB.into(), count: 2, before: None, listed_id: Some("l1".into()) },
                Unloaded { hub: HUB2.into(), count: 4, before: Some("c9".into()), listed_id: None },
            ]
        );
        assert!(s.unloaded_unread("kim.000000").unwrap().is_empty());
    }
}

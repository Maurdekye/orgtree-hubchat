//! An unsend one hub confirmed counts for every hub (user 2026-12-23 m45c0c25e3600; docs/multi-hub.md).
use super::*;

/// Was this message taken back before this copy came? `route_removed.sender` says whose message a hub
/// said was unsent; for our own a hub says only that it is gone there. Not once somebody has read it.
/// A copy still waiting to be checked or fetched goes; its ID isn't retired, since it may yet be read.
pub(super) fn taken_back(c: &rusqlite::Connection, hub: &str, me: &str, m: &SyncedMessage) -> rusqlite::Result<bool> {
    let e = &m.env;
    if if e.from == me { m.read_at.is_some() } else { m.read_by_reader() } {
        return Ok(false);
    }
    let gone = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_removed WHERE id=?1 AND (sender=?2 OR (sender IS NULL AND ?2=?3)))
            AND NOT EXISTS(SELECT 1 FROM messages WHERE id=?1)
            AND NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1 AND read_kind IS NOT NULL)",
        [&e.id, &e.from, me],
        |r| r.get(0),
    )?;
    if gone {
        c.execute("DELETE FROM route_pending WHERE hub=? AND id=?", [hub, &e.id])?;
    }
    Ok(gone)
}

/// One of our own messages is gone on `hub`, and was read: it stays for the other hubs that have it.
/// False: no other hub has it, or nobody read it.
pub(super) fn read_elsewhere(c: &rusqlite::Connection, hub: &str, id: &str) -> rusqlite::Result<bool> {
    let left = c.execute(
        "UPDATE messages SET hub=(SELECT hub FROM message_hubs h WHERE h.id=?1 AND h.hub<>?2 ORDER BY hub LIMIT 1)
          WHERE id=?1 AND outgoing=1 AND state='read' AND EXISTS(SELECT 1 FROM message_hubs h WHERE h.id=?1 AND h.hub<>?2)",
        [id, hub],
    )?;
    if left > 0 {
        c.execute("DELETE FROM message_hubs WHERE id=? AND hub=?", [id, hub])?;
    }
    Ok(left > 0)
}

impl Store {
    /// Our own message `id` was unsent: it goes here, and each of `ask` (hub, not before) is still to be
    /// asked (`pending_deletes`). `by`: the hubs that confirmed; none for one no hub had. Returns its
    /// attachments' local ids, so that active transfers can be cancelled. None: a hub's news said meanwhile
    /// that it was read, so it stays.
    pub fn unsent(&self, id: &str, me: &str, by: &[String], ask: &[(String, u64)]) -> Result<Option<Vec<String>>> {
        self.with(|c| {
            let tx = c.transaction()?;
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE id=? AND (state='read' OR read_at IS NOT NULL))", [id], |r| r.get(0))? {
                return Ok(None);
            }
            let lids = attachment_ids(&tx, "a.message_id=?", id)?;
            for hub in by {
                // a hub whose copies can't be checked has none
                if let Some(uuid) = store_routes::local_uuid(&tx, hub)? {
                    if store_routes::trust::enrolled(&tx, hub, &uuid)? {
                        tx.execute("INSERT OR REPLACE INTO route_removed(id,uuid,hub,sender) VALUES(?,?,'',?)", [id, &uuid, me])?;
                    }
                }
            }
            for (hub, at) in ask {
                tx.execute(
                    "INSERT OR REPLACE INTO pending_deletes(hub,id,queued_at,next_try_at,unsend) SELECT url,?,'',?,1 FROM hubs WHERE url=?",
                    params![id, at, hub],
                )?;
            }
            tx.execute("DELETE FROM messages WHERE id=?", [id])?;
            tx.commit()?;
            Ok(Some(lids))
        })
    }

    /// The delete `hub` is owed is an unsend.
    pub(crate) fn owes_unsend(&self, hub: &str, id: &str) -> Result<bool> {
        self.with(|c| c.query_row("SELECT EXISTS(SELECT 1 FROM pending_deletes WHERE hub=? AND id=? AND unsend=1)", [hub, id], |r| r.get(0)))
    }
}

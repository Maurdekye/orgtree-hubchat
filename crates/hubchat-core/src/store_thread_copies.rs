//! What this device still owes the hubs of a thread it made
//! (docs/multi-hub.md, "Threads"): a copy on every other hub, until it is
//! there or turns out not to be needed. Separate from the moves of a contact's
//! priority hub (`pending_thread_moves`), which go when that changes.
use super::store_threads::{expand_thread_ids_tx, of, put};
use super::*;
use crate::hub_threads::HubThread;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ThreadCopy {
    pub contact: String,
    pub thread: String,
    pub thread_of: String,
    pub op: String,
}

/// One hub's copy of a thread, its state as it counts here: a close or reopen
/// that hub is still to be told goes before what it last said.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ThreadHolder {
    pub hub: String,
    pub owner: Option<String>,
    pub open: bool,
    /// On this device's clock.
    pub state_at_ms: Option<i64>,
}

const EFFECTIVE: &str = "SELECT hub, COALESCE(peer_owner,''), COALESCE(owed, telling, open), owed_at, state_at,
        COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key='hub.clock_offset_ms.' || threads.hub), 0),
        owed IS NOT NULL OR telling IS NOT NULL
   FROM threads WHERE contact=? AND thread=? ORDER BY hub";

fn holders(c: &rusqlite::Connection, contact: &str, thread: &str) -> rusqlite::Result<Vec<ThreadHolder>> {
    let mut st = c.prepare(EFFECTIVE)?;
    let rows = st.query_map([contact, thread], |r| {
        let (owed_at, state_at): (Option<String>, Option<String>) = (r.get(3)?, r.get(4)?);
        let (offset, owed): (i64, bool) = (r.get(5)?, r.get(6)?);
        let told = state_at.as_deref().and_then(history_ms).map(|ms| ms.saturating_sub(offset));
        Ok(ThreadHolder {
            hub: r.get(0)?,
            owner: Some(r.get::<_, String>(1)?).filter(|o| !o.is_empty()),
            open: r.get(2)?,
            state_at_ms: if owed { owed_at.as_deref().and_then(history_ms).or(told) } else { told },
        })
    })?;
    rows.collect()
}

fn iso(ms: i64) -> String {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0) as u64);
    humantime::format_rfc3339_millis(at).to_string()
}

impl Store {
    /// The thread was just made on `hub`: every other hub of ours owes a copy.
    pub(crate) fn owe_thread_copies(&self, contact: &str, thread: &str, hub: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(word) = of(&tx, contact, thread)? else { return Ok(()) };
            let hubs: Vec<String> = {
                let mut st = tx.prepare("SELECT url FROM hubs WHERE url<>?")?;
                let rows = st.query_map([hub], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for url in hubs {
                tx.execute(
                    "INSERT OR REPLACE INTO thread_copies(contact,thread,hub,thread_of,op) VALUES(?,?,?,?,?)",
                    params![contact, thread, url, word, uuid::Uuid::new_v4().simple().to_string()],
                )?;
            }
            tx.commit()
        })
    }

    /// The copies `hub` owes that are due. One of a thread that is gone here, or
    /// whose name another one has, is forgotten.
    pub(crate) fn due_thread_copies(&self, hub: &str, now: i64) -> Result<Vec<ThreadCopy>> {
        self.with(|c| {
            c.execute(
                "DELETE FROM thread_copies WHERE NOT EXISTS(SELECT 1 FROM threads t JOIN meta m ON m.key='threads.of.'||t.contact||'/'||t.thread
                   WHERE t.contact=thread_copies.contact AND t.thread=thread_copies.thread AND m.value=thread_copies.thread_of)",
                [],
            )?;
            let mut st = c.prepare("SELECT contact,thread,thread_of,op FROM thread_copies WHERE hub=? AND next_at<=? ORDER BY contact,thread LIMIT 32")?;
            let rows = st.query_map(params![hub, now], |r| Ok(ThreadCopy { contact: r.get(0)?, thread: r.get(1)?, thread_of: r.get(2)?, op: r.get(3)? }))?;
            rows.collect()
        })
    }

    /// When `hub`'s next one is due.
    pub(crate) fn next_thread_copy_at(&self, hub: &str) -> Result<Option<i64>> {
        self.with(|c| c.query_row("SELECT MIN(next_at) FROM thread_copies WHERE hub=?", [hub], |r| r.get(0)))
    }

    /// Set before the hub is asked, so one that never answers isn't asked at
    /// once again. `wait`: at least this long.
    pub(crate) fn thread_copy_tried(&self, copy: &ThreadCopy, hub: &str, now: i64, wait: i64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE thread_copies SET tries=tries+1, next_at=?1+MAX(?2, MIN(300000, 5000*(1<<MIN(tries,6))))
                  WHERE contact=?3 AND thread=?4 AND hub=?5",
                params![now, wait, copy.contact, copy.thread, hub],
            )
            .map(|_| ())
        })
    }

    pub(crate) fn forget_thread_copy(&self, copy: &ThreadCopy, hub: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM thread_copies WHERE contact=? AND thread=? AND hub=?", [&copy.contact, &copy.thread, hub]).map(|_| ()))
    }

    pub(crate) fn thread_holders(&self, contact: &str, thread: &str) -> Result<Vec<ThreadHolder>> {
        self.with(|c| holders(c, contact, thread))
    }

    /// `hub` has the thread now, as it answered. Waiting messages may go through
    /// it. Closed meanwhile: the new copy is owed that close, dated as it was.
    /// False: the thread went while the hub was asked, so nothing is kept.
    pub(crate) fn thread_copied(&self, copy: &ThreadCopy, hub: &str, made: &HubThread) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM thread_copies WHERE contact=? AND thread=? AND hub=?", [&copy.contact, &copy.thread, hub])?;
            let same = of(&tx, &copy.contact, &copy.thread)?.as_deref() == Some(copy.thread_of.as_str());
            if same {
                put(&tx, hub, made)?;
                expand_thread_ids_tx(&tx, &copy.contact, &copy.thread, hub, &made.id)?;
                let (own, others): (Vec<_>, Vec<_>) = holders(&tx, &copy.contact, &copy.thread)?.into_iter().partition(|h| h.hub == hub);
                let last = others.iter().map(|h| h.state_at_ms).max().flatten();
                let own = own.first();
                if !others.is_empty() && own.is_some_and(|o| o.open) && !others.iter().any(|h| h.open && h.state_at_ms == last) {
                    // a hub that dated the copy by its making gets a close as new as that
                    let at = last.max(own.and_then(|o| o.state_at_ms)).map(iso).unwrap_or_else(crate::engine::now);
                    tx.execute(
                        "UPDATE threads SET owed=0, owed_rev=rev, owed_at=? WHERE hub=? AND contact=? AND thread=?",
                        params![at, hub, copy.contact, copy.thread],
                    )?;
                }
            }
            tx.commit()?;
            Ok(same)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "http://a";
    const B: &str = "http://b";
    const P: &str = "pat.abcdef";

    fn t(id: &str, state: &str, at: &str) -> HubThread {
        serde_json::from_value(serde_json::json!({
            "id": id, "with": P, "peer_owner": null, "thread": "plan", "state": state, "rev": 1,
            "created_by": P, "created_at": at, "state_by": P, "state_at": at
        }))
        .unwrap()
    }
    fn made() -> Store {
        let s = Store::open_in_memory().unwrap();
        for h in [A, B] {
            s.add_hub(h, "t").unwrap();
        }
        s.put_thread(A, &t("a1", "open", "2026-12-22T00:00:00.000Z")).unwrap();
        s.owe_thread_copies(P, "plan", A).unwrap();
        s
    }

    #[test]
    fn a_new_thread_is_owed_to_every_other_hub_until_it_is_there() {
        let s = made();
        assert!(s.due_thread_copies(A, 0).unwrap().is_empty());
        let copy = s.due_thread_copies(B, 0).unwrap().remove(0);
        // the same request however often it is asked, later each time
        s.thread_copy_tried(&copy, B, 1_000, 0).unwrap();
        assert!(s.due_thread_copies(B, 5_999).unwrap().is_empty());
        assert_eq!(s.due_thread_copies(B, 6_000).unwrap(), [copy.clone()]);
        s.queue_outgoing(
            &NewOutgoing { id: "m".into(), peer: crate::chat::key(P, Some("plan")), body: "x".into(), kind: None, reply_to: None, attachments: vec![] },
            "2026-12-22T00:00:01.000Z",
        )
        .unwrap();
        assert!(s.thread_copied(&copy, B, &t("b1", "open", "2026-12-22T00:00:00.000Z")).unwrap());
        assert_eq!(s.thread_send_hubs("m").unwrap(), [A, B], "a waiting message may take the new copy");
        assert!(s.due_thread_copies(B, i64::MAX).unwrap().is_empty());
        assert!(s.threads_owed(B).unwrap().is_empty());
    }

    #[test]
    fn a_thread_closed_while_it_was_copied_closes_the_copy_with_that_date() {
        let s = made();
        let copy = s.due_thread_copies(B, 0).unwrap().remove(0);
        s.pick_thread_open(P, "plan", false, None).unwrap();
        let closed_at = s.thread_holders(P, "plan").unwrap()[0].state_at_ms.unwrap();
        s.thread_copied(&copy, B, &t("b1", "open", "2026-12-22T00:00:00.000Z")).unwrap();
        assert_eq!(s.threads_owed(B).unwrap().len(), 1);
        let b = s.thread_holders(P, "plan").unwrap().remove(1);
        assert_eq!((b.open, b.state_at_ms), (false, Some(closed_at)));
        assert!(!s.threads().unwrap()[0].open);
    }

    #[test]
    fn a_thread_that_went_or_was_replaced_is_owed_no_more() {
        let s = made();
        let copy = s.due_thread_copies(B, 0).unwrap().remove(0);
        // removed, and another one made under the name
        s.hear_threads(A, &[crate::hub_threads::ThreadChange::Gone { id: "a1".into(), with: P.into(), thread: "plan".into() }], false).unwrap();
        s.put_thread(A, &t("a2", "open", "2026-12-22T00:00:00.000Z")).unwrap();
        assert!(!s.thread_copied(&copy, B, &t("b1", "open", "2026-12-22T00:00:00.000Z")).unwrap());
        assert_eq!(s.thread_hubs(P, "plan").unwrap().len(), 1);
        s.owe_thread_copies(P, "plan", A).unwrap();
        s.hear_threads(A, &[crate::hub_threads::ThreadChange::Gone { id: "a2".into(), with: P.into(), thread: "plan".into() }], false).unwrap();
        assert!(s.due_thread_copies(B, i64::MAX).unwrap().is_empty());
    }
}

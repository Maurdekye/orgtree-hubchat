//! What this device still owes the hubs of a thread it made or writes in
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

/// The thread as `hub` has it, for a message written before it had it.
#[derive(Debug, PartialEq)]
pub(crate) enum ThreadThere {
    /// Its id there.
    As(String),
    /// The hub still owes it.
    Coming,
    /// It never will: refused, or the message's thread is gone.
    Never,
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

/// A hub that refused a thread is asked again for a later message, after this.
const REFUSED_MS: i64 = 86_400_000;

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

    /// A message is written in the thread: these hubs, which don't have it, owe a copy too. True: one is new.
    pub(crate) fn owe_thread_to(&self, contact: &str, thread: &str, hubs: &[String], now: i64) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(word) = of(&tx, contact, thread)? else { return Ok(false) };
            let mut new = false;
            for url in hubs {
                new |= tx.execute(
                    "INSERT INTO thread_copies(contact,thread,hub,thread_of,op)
                     SELECT ?1,?2,url,?4,?5 FROM hubs WHERE url=?3
                        AND NOT EXISTS(SELECT 1 FROM threads WHERE contact=?1 AND thread=?2 AND hub=?3)
                     ON CONFLICT(contact,thread,hub) DO UPDATE SET thread_of=excluded.thread_of,op=excluded.op,tries=0,next_at=0
                      WHERE thread_of<>excluded.thread_of OR (tries<0 AND next_at<=?6)",
                    params![contact, thread, url, word, uuid::Uuid::new_v4().simple().to_string(), now],
                )? > 0;
            }
            tx.commit()?;
            Ok(new)
        })
    }

    /// The hubs whose copy is being made now, or is about to be for the first time.
    pub(crate) fn thread_copies_coming(&self, contact: &str, thread: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub FROM thread_copies WHERE contact=? AND thread=? AND tries BETWEEN 0 AND 1")?;
            let rows = st.query_map([contact, thread], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// The hubs that still owe the thread and weren't refused it.
    pub(crate) fn thread_owing(&self, contact: &str, thread: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub FROM thread_copies WHERE contact=? AND thread=? AND tries>=0")?;
            let rows = st.query_map([contact, thread], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// Where the thread `word` (`Thread.of`) stands on `hub`.
    pub(crate) fn thread_there(&self, contact: &str, thread: &str, word: &str, hub: &str) -> Result<ThreadThere> {
        self.with(|c| {
            if of(c, contact, thread)?.as_deref() != Some(word) {
                return Ok(ThreadThere::Never);
            }
            let id: Option<String> = c.query_row("SELECT id FROM threads WHERE contact=? AND thread=? AND hub=?", [contact, thread, hub], |r| r.get(0)).optional()?;
            if let Some(id) = id {
                return Ok(ThreadThere::As(id));
            }
            let coming: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM thread_copies WHERE contact=? AND thread=? AND hub=? AND tries>=0)",
                [contact, thread, hub],
                |r| r.get(0),
            )?;
            Ok(if coming { ThreadThere::Coming } else { ThreadThere::Never })
        })
    }

    /// The hub said no for good: not asked again before `REFUSED_MS`, and then only for a new message.
    pub(crate) fn thread_copy_refused(&self, copy: &ThreadCopy, hub: &str, now: i64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE thread_copies SET tries=-1,next_at=? WHERE contact=? AND thread=? AND hub=?",
                params![now + REFUSED_MS, copy.contact, copy.thread, hub],
            )
            .map(|_| ())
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
            let mut st = c.prepare("SELECT contact,thread,thread_of,op FROM thread_copies WHERE hub=? AND tries>=0 AND next_at<=? ORDER BY contact,thread LIMIT 32")?;
            let rows = st.query_map(params![hub, now], |r| Ok(ThreadCopy { contact: r.get(0)?, thread: r.get(1)?, thread_of: r.get(2)?, op: r.get(3)? }))?;
            rows.collect()
        })
    }

    /// When `hub`'s next one is due.
    pub(crate) fn next_thread_copy_at(&self, hub: &str) -> Result<Option<i64>> {
        self.with(|c| c.query_row("SELECT MIN(next_at) FROM thread_copies WHERE hub=? AND tries>=0", [hub], |r| r.get(0)))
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

    /// Whether the thread is closed on a hub, or to be, by a close after `at` (this device's clock).
    pub(crate) fn thread_closed_after(&self, contact: &str, thread: &str, at: i64) -> Result<bool> {
        Ok(self.thread_holders(contact, thread)?.iter().any(|h| !h.open && h.state_at_ms.is_some_and(|closed| closed > at)))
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
                // and the copies of messages that waited for the thread there
                tx.execute(
                    "UPDATE send_legs SET retry_at=0 WHERE hub=? AND state='open' AND tries=0 AND id IN (SELECT id FROM messages WHERE peer=?)",
                    [hub, &crate::chat::key(&copy.contact, Some(&copy.thread))],
                )?;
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
    fn writing_in_a_thread_owes_it_to_the_hubs_without_it_and_a_refusal_holds_for_a_day() {
        let s = Store::open_in_memory().unwrap();
        for h in [A, B] {
            s.add_hub(h, "t").unwrap();
        }
        s.put_thread(A, &t("a1", "open", "2026-12-22T00:00:00.000Z")).unwrap();
        let both = [A.to_owned(), B.to_owned()];
        assert!(s.owe_thread_to(P, "plan", &both, 1_000).unwrap());
        assert!(!s.owe_thread_to(P, "plan", &both, 1_000).unwrap(), "once");
        assert_eq!(s.thread_copies_coming(P, "plan").unwrap(), [B]);
        let copy = s.due_thread_copies(B, 1_000).unwrap().remove(0);
        let word = s.thread_of(P, "plan").unwrap().unwrap();
        assert_eq!(s.thread_there(P, "plan", &word, B).unwrap(), ThreadThere::Coming);
        assert_eq!((s.thread_owing(P, "plan").unwrap(), s.thread_there(P, "plan", &word, A).unwrap()), (vec![B.to_owned()], ThreadThere::As("a1".into())));
        s.thread_copy_refused(&copy, B, 1_000).unwrap();
        assert_eq!(s.thread_there(P, "plan", &word, B).unwrap(), ThreadThere::Never);
        assert_eq!(s.thread_there(P, "plan", "another", A).unwrap(), ThreadThere::Never, "a later thread of the name");
        assert!(s.due_thread_copies(B, i64::MAX).unwrap().is_empty() && s.next_thread_copy_at(B).unwrap().is_none());
        assert!(s.thread_copies_coming(P, "plan").unwrap().is_empty());
        assert!(!s.owe_thread_to(P, "plan", &both, 2_000).unwrap());
        assert!(s.owe_thread_to(P, "plan", &both, 1_000 + REFUSED_MS).unwrap());
        // there, dropped by that hub later, written in again: made again
        let copy = s.due_thread_copies(B, i64::MAX).unwrap().remove(0);
        s.thread_copied(&copy, B, &t("b1", "open", "2026-12-22T00:00:00.000Z")).unwrap();
        assert!(!s.owe_thread_to(P, "plan", &both, 1_000 + REFUSED_MS).unwrap());
        s.hear_threads(B, &[crate::hub_threads::ThreadChange::Gone { id: "b1".into(), with: P.into(), thread: "plan".into() }], false).unwrap();
        assert!(s.owe_thread_to(P, "plan", &both, 1_000 + REFUSED_MS).unwrap());
        assert!(!s.owe_thread_to(P, "no-such", &both, 1_000).unwrap());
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
    fn a_close_counts_only_for_what_was_written_before_it() {
        let s = made();
        assert!(!s.thread_closed_after(P, "plan", 0).unwrap(), "open");
        s.pick_thread_open(P, "plan", false, None).unwrap();
        let closed_at = s.thread_holders(P, "plan").unwrap()[0].state_at_ms.unwrap();
        assert!(s.thread_closed_after(P, "plan", closed_at - 1).unwrap());
        assert!(!s.thread_closed_after(P, "plan", closed_at).unwrap() && !s.thread_closed_after(P, "plan", closed_at + 1).unwrap());
        s.pick_thread_open(P, "plan", true, None).unwrap();
        assert!(!s.thread_closed_after(P, "plan", closed_at - 1).unwrap(), "open again");
        assert!(!s.thread_closed_after(P, "no-such", 0).unwrap());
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

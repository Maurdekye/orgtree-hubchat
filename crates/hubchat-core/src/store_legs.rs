//! What this device still owes the hubs of a message that goes to several
//! (docs/multi-hub.md). All legs are written before any is sent, each with the
//! exact request for its hub; a retry repeats that request.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// A leg no hub answered for this long is given up.
const KEEP_MS: u64 = 7 * 86_400_000;

#[derive(Debug, Clone)]
pub(crate) struct SendLeg {
    pub hub: String,
    pub request: serde_json::Value,
    /// Written while its hub was down, and not sent yet.
    pub owed: bool,
}

/// A message whose every leg is decided: `facts` go to each hub that has it.
pub(crate) struct Settled {
    pub id: String,
    pub facts: Vec<serde_json::Value>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LegTaken {
    /// The first hub that has it: the message is sent.
    First,
    Another,
    /// The message was deleted here meanwhile.
    Gone,
}

/// How long somebody counts as being on a hub that doesn't say so now (as the shared `Book`).
const PEOPLE_MS: u64 = 30 * 86_400_000;

fn retry_after(tries: u32) -> u64 {
    (5_000u64 << tries.min(6)).min(300_000)
}

/// How often a file that can't be read here is tried: for about 10 minutes, one that isn't there at
/// all, or a message no hub has yet, for half a minute.
const READS: u32 = 8;
const READS_SHORT: u32 = 4;

/// This device sent `id` to `hub`, with exactly this content.
pub(super) fn sent_as(c: &rusqlite::Connection, id: &str, hub: &str, digest: Option<&str>) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM send_legs WHERE id=? AND hub=? AND json_extract(request,'$.copy.content_digest')=?)",
        params![id, hub, digest],
        |r| r.get(0),
    )
}

impl Store {
    /// Messages sent to `hub` with others that nobody is known to have read, by chat.
    pub(crate) fn unread_sends(&self, hub: &str) -> Result<BTreeMap<String, BTreeSet<String>>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT m.peer,m.id FROM send_legs l JOIN messages m USING(id)
                  WHERE l.hub=? AND l.state='accepted' AND m.state IN ('sent','fetched','delivered')",
            )?;
            let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for row in st.query_map([hub], |r| Ok((r.get(0)?, r.get(1)?)))? {
                let (peer, id) = row?;
                out.entry(peer).or_default().insert(id);
            }
            Ok(out)
        })
    }

    /// Write the legs of a message that is being sent. False: it is no longer.
    pub(crate) fn save_legs(&self, id: &str, legs: &[SendLeg], now: u64) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let sending: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=? AND outgoing=1 AND state='sending')",
                [id],
                |r| r.get(0),
            )?;
            if !sending {
                return Ok(false);
            }
            for (rank, l) in legs.iter().enumerate() {
                tx.execute(
                    "INSERT INTO send_legs(id,hub,rank,request,made_ms,owed) VALUES(?,?,?,?,?,?)",
                    params![id, l.hub, rank as i64, l.request.to_string(), now, l.owed],
                )?;
            }
            tx.commit()?;
            Ok(true)
        })
    }

    /// (a leg is open, it was planned for several hubs): it is planned once.
    pub(crate) fn legs_of(&self, id: &str) -> Result<(bool, bool)> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM send_legs WHERE id=?1 AND state='open'),
                        EXISTS(SELECT 1 FROM send_legs WHERE id=?1)",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    /// `id` is about to go to `hub` alone: from here on that hub may have it.
    /// `known`: chosen by what the hubs said about the person's devices.
    pub(crate) fn hand_over(&self, id: &str, hub: &str, known: bool) -> Result<()> {
        self.with(|c| c.execute("INSERT OR REPLACE INTO send_handed(id,hub,known) VALUES(?,?,?)", params![id, hub, known]).map(|_| ()))
    }

    /// The hub said yes or no.
    pub(crate) fn not_handed(&self, id: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM send_handed WHERE id=?", [id]).map(|_| ()))
    }

    pub(crate) fn handed(&self, id: &str) -> Result<Option<(String, bool)>> {
        self.with(|c| c.query_row("SELECT hub,known FROM send_handed WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional())
    }

    /// The open legs of `id` that are due, best hub first.
    pub(crate) fn due_legs(&self, id: &str, now: u64) -> Result<Vec<SendLeg>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub,request,owed FROM send_legs WHERE id=? AND state='open' AND retry_at<=? ORDER BY rank")?;
            let rows = st.query_map(params![id, now], |r| {
                Ok(SendLeg {
                    hub: r.get(0)?,
                    request: serde_json::from_str(&r.get::<_, String>(1)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
                    owed: r.get(2)?,
                })
            })?;
            rows.collect()
        })
    }

    /// Every hub this message goes to.
    pub(crate) fn leg_hubs(&self, id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub FROM send_legs WHERE id=? ORDER BY rank")?;
            let rows = st.query_map([id], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// The request of its first leg: what every hub gets, but for its own parts.
    pub(crate) fn first_leg(&self, id: &str) -> Result<Option<serde_json::Value>> {
        self.with(|c| {
            let raw: Option<String> = c.query_row("SELECT request FROM send_legs WHERE id=? ORDER BY rank LIMIT 1", [id], |r| r.get(0)).optional()?;
            Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
        })
    }

    /// More hubs for a message whose hubs gave no clear answer. False: one has it by now, or it
    /// is no longer being sent; then the list of its hubs may be final, and none is added.
    pub(crate) fn add_legs(&self, id: &str, legs: &[SendLeg], now: u64) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let open: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1 AND outgoing=1 AND state IN ('queued','sending'))
                    AND EXISTS(SELECT 1 FROM send_legs WHERE id=?1 AND state='open')
                    AND NOT EXISTS(SELECT 1 FROM send_legs WHERE id=?1 AND state='accepted')",
                [id],
                |r| r.get(0),
            )?;
            if !open {
                return Ok(false);
            }
            for l in legs {
                tx.execute(
                    "INSERT INTO send_legs(id,hub,rank,request,made_ms,owed)
                     SELECT ?1,?2,MAX(rank)+1,?3,?4,?5 FROM send_legs WHERE id=?1",
                    params![id, l.hub, l.request.to_string(), now, l.owed],
                )?;
            }
            tx.commit()?;
            Ok(true)
        })
    }

    /// Some of the person's devices are on no hub that takes this message.
    pub(crate) fn note_short(&self, id: &str) -> Result<()> {
        self.with(|c| c.execute("INSERT OR IGNORE INTO send_short(id) VALUES(?)", [id]).map(|_| ()))
    }

    /// The upload of the file `local` to `hub`: its id there, and whether the hub has all of it.
    pub(crate) fn leg_file(&self, id: &str, hub: &str, local: &str) -> Result<Option<(String, bool)>> {
        self.with(|c| {
            c.query_row("SELECT hub_id,done FROM leg_files WHERE id=? AND hub=? AND local_id=?", [id, hub, local], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })
    }

    pub(crate) fn set_leg_file(&self, id: &str, hub: &str, local: &str, hub_id: &str, done: bool) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO leg_files(id,hub,local_id,hub_id,done)
                 SELECT id,hub,?3,?4,?5 FROM send_legs WHERE id=?1 AND hub=?2",
                params![id, hub, local, hub_id, done],
            )
            .map(|_| ())
        })
    }

    /// Its files aren't all there yet: again after a while. The hub was not asked to take the message.
    pub(crate) fn leg_later(&self, id: &str, hub: &str, at: u64) -> Result<()> {
        self.with(|c| c.execute("UPDATE send_legs SET retry_at=? WHERE id=? AND hub=? AND state='open'", params![at, id, hub]).map(|_| ()))
    }

    /// A file of `id` can't be read on this device: again after a while. False: that was the last time.
    /// The count is in the leg's request, where `send_leg` takes it out, so it survives a restart.
    pub(crate) fn leg_unreadable(&self, id: &str, hub: &str, gone: bool, now: u64) -> Result<bool> {
        self.with(|c| {
            let found: Option<(u32, bool)> = c
                .query_row(
                    "SELECT COALESCE(json_extract(request,'$.unreadable'),0),
                            EXISTS(SELECT 1 FROM send_legs a WHERE a.id=l.id AND a.state='accepted')
                       FROM send_legs l WHERE id=? AND hub=? AND state='open'",
                    [id, hub],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((before, held)) = found else { return Ok(false) };
            c.execute(
                "UPDATE send_legs SET request=json_set(request,'$.unreadable',?1),retry_at=?2 WHERE id=?3 AND hub=?4",
                params![before + 1, now + retry_after(before), id, hub],
            )?;
            Ok(before + 1 < if held && !gone { READS } else { READS_SHORT })
        })
    }

    /// It can be read again.
    pub(crate) fn leg_read(&self, id: &str, hub: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE send_legs SET request=json_remove(request,'$.unreadable')
                  WHERE id=? AND hub=? AND json_extract(request,'$.unreadable') IS NOT NULL",
                [id, hub],
            )
            .map(|_| ())
        })
    }

    /// Messages some hub already has with a leg due on one of `up`, oldest first. The send queue
    /// itself carries on with one that no hub has yet.
    pub(crate) fn unfinished_sends(&self, up: &[String], files: bool, now: u64) -> Result<Vec<String>> {
        self.with(|c| {
            c.execute(
                "UPDATE send_legs SET state='refused' WHERE state='open' AND (made_ms<=?
                    OR NOT EXISTS(SELECT 1 FROM hubs WHERE url=send_legs.hub))",
                [now.saturating_sub(KEEP_MS)],
            )?;
            let mut st = c.prepare(
                "SELECT DISTINCT l.id FROM send_legs l JOIN messages m USING(id)
                 WHERE l.state='open' AND l.retry_at<=?1 AND m.state NOT IN ('queued','sending')
                   AND l.hub IN (SELECT value FROM json_each(?2))
                   AND EXISTS(SELECT 1 FROM attachments a WHERE a.message_id=m.id)=?3 ORDER BY m.created_at,m.id LIMIT 32",
            )?;
            let rows = st.query_map(params![now, serde_json::json!(up).to_string(), files], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// A leg is on its way: from here on its hub may have the message.
    pub(crate) fn leg_tried(&self, id: &str, hub: &str, now: u64) -> Result<bool> {
        self.with(|c| {
            let tries: Option<u32> = c
                .query_row("SELECT tries FROM send_legs WHERE id=? AND hub=? AND state='open'", [id, hub], |r| r.get(0))
                .optional()?;
            let Some(tries) = tries else { return Ok(false) };
            c.execute(
                "UPDATE send_legs SET tries=tries+1,retry_at=? WHERE id=? AND hub=?",
                params![now + retry_after(tries), id, hub],
            )?;
            Ok(true)
        })
    }

    pub(crate) fn leg_refused(&self, id: &str, hub: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE send_legs SET state='refused' WHERE id=? AND hub=? AND state='open'", [id, hub]).map(|_| ()))
    }

    pub(crate) fn leg_accepted(&self, id: &str, hub: &str, received_at: &str, fact: Option<&serde_json::Value>) -> Result<LegTaken> {
        self.with(|c| {
            let tx = c.transaction()?;
            let state: Option<String> = tx.query_row("SELECT state FROM messages WHERE id=?", [id], |r| r.get(0)).optional()?;
            let Some(state) = state else { return Ok(LegTaken::Gone) };
            // without the hub's signed fact there is nothing to tell the others
            tx.execute(
                "UPDATE send_legs SET state='accepted',fact=?3,told=(?3 IS NULL),tries=0,retry_at=0 WHERE id=?1 AND hub=?2",
                params![id, hub, fact.map(|f| f.to_string())],
            )?;
            held_by(&tx, id, hub)?;
            let first = matches!(state.as_str(), "queued" | "sending" | "failed");
            if first {
                tx.execute(
                    "UPDATE messages SET hub=?,received_at=?,error=NULL,
                        state=CASE WHEN read_at IS NOT NULL THEN 'read' WHEN delivered_at IS NOT NULL THEN 'delivered'
                                   WHEN fetched_at IS NOT NULL THEN 'fetched' ELSE 'sent' END
                      WHERE id=?",
                    params![hub, received_at, id],
                )?;
                tx.execute("DELETE FROM transfer_send_state WHERE message_id=?", [id])?;
                tx.execute(
                    "UPDATE attachments SET state='uploaded',error=NULL,hub=?2,upload_confirmed=bytes,
                            hub_id=(SELECT hub_id FROM leg_files f WHERE f.id=?1 AND f.hub=?2 AND f.local_id=attachments.local_id)
                      WHERE message_id=?1 AND local_id IN (SELECT local_id FROM leg_files WHERE id=?1 AND hub=?2 AND done=1)",
                    [id, hub],
                )?;
            }
            tx.commit()?;
            Ok(if first { LegTaken::First } else { LegTaken::Another })
        })
    }

    /// Unsend: legs never tried are dropped. False: a hub that hasn't answered
    /// may have the message, so it can't be taken back everywhere yet.
    pub(crate) fn withdraw_legs(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let unsure: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM send_legs WHERE id=? AND state='open' AND tries>0)",
                [id],
                |r| r.get(0),
            )?;
            if unsure {
                return Ok(false);
            }
            tx.execute("UPDATE send_legs SET state='refused' WHERE id=? AND state='open'", [id])?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// `hub` hasn't said yes or no yet.
    pub(crate) fn leg_waits(&self, id: &str, hub: &str) -> Result<bool> {
        self.with(|c| c.query_row("SELECT EXISTS(SELECT 1 FROM send_legs WHERE id=? AND hub=? AND state='open')", [id, hub], |r| r.get(0)))
    }

    /// Every leg decided and `hub` not told the final list yet.
    pub(crate) fn settled_sends(&self, hub: &str, now: u64) -> Result<Vec<Settled>> {
        self.with(|c| {
            let ids: Vec<String> = {
                let mut st = c.prepare(
                    "SELECT id FROM send_legs l WHERE hub=? AND state='accepted' AND told=0 AND retry_at<=? AND fact IS NOT NULL
                       AND NOT EXISTS(SELECT 1 FROM send_legs o WHERE o.id=l.id AND o.state='open') LIMIT 32",
                )?;
                let rows = st.query_map(params![hub, now], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                rows
            };
            let mut out = Vec::new();
            for id in ids {
                let mut st = c.prepare("SELECT fact FROM send_legs WHERE id=? AND fact IS NOT NULL ORDER BY rank")?;
                let rows = st.query_map([&id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let facts = rows.iter().filter_map(|f| serde_json::from_str(f).ok()).collect();
                out.push(Settled { id, facts });
            }
            Ok(out)
        })
    }

    pub(crate) fn told_hub(&self, id: &str, hub: &str, done: bool, now: u64) -> Result<()> {
        self.with(|c| {
            let tries: u32 = c
                .query_row("SELECT tries FROM send_legs WHERE id=? AND hub=?", [id, hub], |r| r.get(0))
                .optional()?
                .unwrap_or(0);
            c.execute(
                "UPDATE send_legs SET told=?,tries=tries+1,retry_at=? WHERE id=? AND hub=?",
                params![done, now + retry_after(tries), id, hub],
            )
            .map(|_| ())
        })
    }

    /// The account's name on `hub` that copies are signed for (its picture owner).
    pub(crate) fn route_owner(&self, hub: &str, address: &str) -> Result<Option<String>> {
        self.with(|c| store_routes::owner(c, hub, address))
    }

    /// Who is on the hub `id`, by what it said now, in place of what it said before (`Book::people`).
    pub(crate) fn keep_people(&self, id: &str, people: &[(String, bool)], now: u64) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM route_people WHERE hub_id=?", [id])?;
            for (owner, old_app) in people {
                tx.execute("INSERT INTO route_people(hub_id,owner,old_app,heard_ms) VALUES(?,?,?,?)", params![id, owner, old_app, now])?;
            }
            tx.commit()
        })
    }

    /// What `keep_people` kept, by hub: (hub id, owner, an old app is among their devices).
    pub(crate) fn kept_people(&self, now: u64) -> Result<Vec<(String, String, bool)>> {
        self.with(|c| {
            c.execute("DELETE FROM route_people WHERE heard_ms<=?", [now.saturating_sub(PEOPLE_MS)])?;
            let mut st = c.prepare("SELECT hub_id,owner,old_app FROM route_people ORDER BY hub_id,owner")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })
    }

    /// The hub's id while its copies can be checked.
    pub(crate) fn trusted_hub_id(&self, hub: &str) -> Result<Option<String>> {
        self.with(|c| {
            let Some(uuid) = store_routes::local_uuid(c, hub)? else { return Ok(None) };
            Ok(store_routes::trust::enrolled(c, hub, &uuid)?.then_some(uuid))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const A: &str = "http://a";
    const B: &str = "http://b";

    fn leg(hub: &str, n: u32, owed: bool) -> SendLeg {
        SendLeg { hub: hub.into(), request: json!({"n": n}), owed }
    }
    fn up(hubs: &[&str]) -> Vec<String> {
        hubs.iter().map(|h| h.to_string()).collect()
    }
    fn sending(s: &Store) {
        for h in [A, B] {
            s.add_hub(h, "t").unwrap();
        }
        let m = NewOutgoing { id: "m".into(), peer: "p.aaaaaa".into(), body: "x".into(), kind: None, reply_to: None, attachments: vec![] };
        s.queue_outgoing(&m, "2026-12-22T00:00:00.000Z").unwrap();
        s.set_state("m", "sending", None).unwrap();
        assert!(s.save_legs("m", &[leg(A, 1, false), leg(B, 2, false)], 1_000).unwrap());
    }

    #[test]
    fn a_leg_repeats_its_request_until_its_hub_answers_and_then_every_holder_is_told() {
        let s = Store::open_in_memory().unwrap();
        sending(&s);
        assert!(s.leg_tried("m", A, 1_000).unwrap() && s.leg_tried("m", B, 1_000).unwrap());
        assert_eq!(s.leg_accepted("m", A, "2026-12-22T00:00:01.000Z", Some(&json!({"hub_id": "a"}))).unwrap(), LegTaken::First);
        assert_eq!(s.message("m").unwrap().unwrap().state, "sent");
        // the other one: not yet, then the same request; nobody is told meanwhile
        assert!(s.unfinished_sends(&up(&[A, B]), false, 1_001).unwrap().is_empty() && s.settled_sends(A, 1_001).unwrap().is_empty());
        assert_eq!(s.unfinished_sends(&up(&[A, B]), false, 9_000).unwrap(), ["m"]);
        assert!(s.unfinished_sends(&up(&[A]), false, 9_000).unwrap().is_empty(), "its hub is down");
        assert_eq!(s.message("m").unwrap().unwrap().delivery.unwrap().waiting.len(), 1, "Message info names the hub it waits for");
        assert_eq!(s.due_legs("m", 9_000).unwrap()[0].request, json!({"n": 2}));
        assert_eq!(s.leg_accepted("m", B, "2026-12-22T00:00:09.000Z", Some(&json!({"hub_id": "b", "accepted_at": "2026-12-22T00:00:09.000Z"}))).unwrap(), LegTaken::Another);
        let info = s.message("m").unwrap().unwrap().delivery.unwrap();
        let times: Vec<_> = info.routes.iter().map(|r| r.accepted_at.as_deref()).collect();
        assert_eq!(times, [Some("2026-12-22T00:00:01.000Z"), Some("2026-12-22T00:00:09.000Z")], "Message info names both, with their times");
        assert_eq!(s.message_hubs("m").unwrap(), [A, B]);
        assert_eq!(s.message("m").unwrap().unwrap().hub.as_deref(), Some(A));
        for hub in [A, B] {
            let all = s.settled_sends(hub, 9_000).unwrap();
            assert_eq!((all.len(), all[0].facts.len()), (1, 2), "{hub}");
        }
        assert!(!s.leg_waits("m", A).unwrap());
        s.told_hub("m", A, true, 9_000).unwrap();
        s.told_hub("m", B, false, 9_000).unwrap();
        assert!(s.settled_sends(B, 9_001).unwrap().is_empty(), "a hub that didn't hear is told later");
        assert_eq!((s.settled_sends(A, 60_000).unwrap().len(), s.settled_sends(B, 60_000).unwrap().len()), (0, 1));
    }

    #[test]
    fn who_was_on_a_hub_is_kept_for_thirty_days_and_replaced_by_its_next_answer() {
        let s = Store::open_in_memory().unwrap();
        let day = 86_400_000;
        let all = |s: &Store, at: u64| s.kept_people(at).unwrap();
        s.keep_people("a", &[("pat".into(), false), ("rob".into(), true)], 100 * day).unwrap();
        s.keep_people("b", &[("pat".into(), false)], 110 * day).unwrap();
        s.keep_people("a", &[("pat".into(), false)], 120 * day).unwrap();
        assert_eq!(all(&s, 121 * day), [("a".into(), "pat".into(), false), ("b".into(), "pat".into(), false)], "rob left");
        assert_eq!(all(&s, 141 * day), [("a".into(), "pat".into(), false)], "hub b said nothing for 30 days");
        s.keep_people("a", &[], 142 * day).unwrap();
        assert!(all(&s, 142 * day).is_empty());
    }

    #[test]
    fn a_hub_says_our_message_was_delivered_and_read() {
        let s = Store::open_in_memory().unwrap();
        for h in [A, B] {
            s.add_hub(h, "t").unwrap();
        }
        let m = NewOutgoing { id: "m".into(), peer: "p.aaaaaa".into(), body: "x".into(), kind: None, reply_to: None, attachments: vec![] };
        s.queue_outgoing(&m, "2026-12-22T00:00:00.000Z").unwrap();
        s.set_state("m", "sending", None).unwrap();
        let digest = "a".repeat(64);
        let leg = |hub: &str| SendLeg { hub: hub.into(), request: json!({"copy": {"content_digest": digest}}), owed: false };
        s.save_legs("m", &[leg(A), leg(B)], 1_000).unwrap();
        let heard = |hub: &str, digest: &str, from: &str, marks: serde_json::Value| {
            let mut v = json!({"id": "m", "from": from, "to": "p.aaaaaa", "body": "x", "received_at": "2026-12-22T00:00:01.000Z", "content_digest": digest});
            v.as_object_mut().unwrap().extend(marks.as_object().unwrap().clone());
            let m: crate::hub_v2::SyncedMessage = serde_json::from_value(v).unwrap();
            s.upsert_synced_at_outcome_with_auth(hub, "me.bbbbbb", &m, 0, RouteReadAuth::Unauthorized).unwrap().accepted
        };
        let state = || s.message("m").unwrap().unwrap().state;
        // the mark can be here before the answer to the send
        assert!(heard(A, &digest, "me.bbbbbb", json!({"delivered_at": "2026-12-22T00:00:02.000Z"})));
        assert_eq!(state(), "sending");
        assert_eq!(s.leg_accepted("m", A, "2026-12-22T00:00:01.000Z", None).unwrap(), LegTaken::First);
        assert_eq!(state(), "delivered");
        s.leg_accepted("m", B, "2026-12-22T00:00:01.000Z", None).unwrap();
        assert_eq!(s.unread_sends(B).unwrap().len(), 1);
        // other words, another sender, a hub it wasn't sent to: not this message
        let read = || json!({"read_at": "2026-12-22T00:00:03.000Z"});
        assert!(!heard(A, &"b".repeat(64), "me.bbbbbb", read()) && !heard(A, &digest, "p.aaaaaa", read()) && !heard("http://c", &digest, "me.bbbbbb", read()));
        assert_eq!(state(), "delivered");
        // read on the other hub, and never back
        assert!(heard(B, &digest, "me.bbbbbb", read()));
        assert!(heard(A, &digest, "me.bbbbbb", json!({"delivered_at": "2026-12-22T00:00:09.000Z"})));
        let m = s.message("m").unwrap().unwrap();
        assert_eq!((m.state.as_str(), m.delivered_at.as_deref()), ("read", Some("2026-12-22T00:00:02.000Z")));
        assert!(s.unread_sends(B).unwrap().is_empty());
    }

    #[test]
    fn refused_everywhere_it_goes_once_more_through_one_hub() {
        let s = Store::open_in_memory().unwrap();
        sending(&s);
        s.leg_refused("m", A).unwrap();
        assert_eq!(s.legs_of("m").unwrap(), (true, true));
        s.leg_refused("m", B).unwrap();
        // nothing open, and never planned again: the ordinary send decides
        assert_eq!(s.legs_of("m").unwrap(), (false, true));
        assert_eq!(s.message("m").unwrap().unwrap().state, "sending");
    }

    #[test]
    fn taking_back_waits_for_a_hub_that_may_have_it_and_a_removed_hub_is_given_up() {
        let s = Store::open_in_memory().unwrap();
        sending(&s);
        s.leg_tried("m", A, 1_000).unwrap();
        s.leg_accepted("m", A, "2026-12-22T00:00:01.000Z", None).unwrap();
        s.leg_tried("m", B, 1_000).unwrap();
        assert!(!s.withdraw_legs("m").unwrap());
        s.remove_hub(B).unwrap();
        assert!(s.unfinished_sends(&up(&[A, B]), false, 9_000).unwrap().is_empty());
        assert!(s.withdraw_legs("m").unwrap());
        s.delete_message("m").unwrap();
        assert_eq!(s.leg_accepted("m", B, "t", None).unwrap(), LegTaken::Gone);
    }

    #[test]
    fn a_copy_for_a_hub_that_is_down_can_be_taken_back() {
        let s = Store::open_in_memory().unwrap();
        for h in [A, B] {
            s.add_hub(h, "t").unwrap();
        }
        let m = NewOutgoing { id: "m".into(), peer: "p.aaaaaa".into(), body: "x".into(), kind: None, reply_to: None, attachments: vec![] };
        s.queue_outgoing(&m, "2026-12-22T00:00:00.000Z").unwrap();
        s.set_state("m", "sending", None).unwrap();
        s.save_legs("m", &[leg(A, 1, false), leg(B, 2, true)], 1_000).unwrap();
        assert!(s.due_legs("m", 1_000).unwrap()[1].owed);
        s.leg_tried("m", A, 1_000).unwrap();
        s.leg_accepted("m", A, "2026-12-22T00:00:01.000Z", None).unwrap();
        s.with(|c| c.execute("UPDATE send_legs SET tries=0", [])).unwrap();
        assert!(s.withdraw_legs("m").unwrap(), "a hub that was never asked holds nothing up");
    }

    #[test]
    fn a_hub_is_added_only_until_one_has_the_message() {
        let s = Store::open_in_memory().unwrap();
        for h in [A, B, "http://c"] {
            s.add_hub(h, "t").unwrap();
        }
        let m = NewOutgoing { id: "m".into(), peer: "p.aaaaaa".into(), body: "x".into(), kind: None, reply_to: None, attachments: vec![] };
        s.queue_outgoing(&m, "2026-12-22T00:00:00.000Z").unwrap();
        assert!(!s.add_legs("m", &[leg(B, 2, false)], 1_000).unwrap(), "never planned");
        s.set_state("m", "sending", None).unwrap();
        s.save_legs("m", &[leg(A, 1, false)], 1_000).unwrap();
        s.leg_tried("m", A, 1_000).unwrap();
        assert!(s.add_legs("m", &[leg(B, 2, false)], 2_000).unwrap());
        assert_eq!((s.leg_hubs("m").unwrap(), s.first_leg("m").unwrap()), (vec![A.to_owned(), B.to_owned()], Some(json!({"n": 1}))));
        // both hold the end back until each has answered
        s.leg_tried("m", B, 2_000).unwrap();
        s.leg_accepted("m", B, "2026-12-22T00:00:02.000Z", Some(&json!({"hub_id": "b"}))).unwrap();
        assert!(!s.add_legs("m", &[leg("http://c", 3, false)], 3_000).unwrap(), "one has it");
        assert!(s.settled_sends(B, 3_000).unwrap().is_empty());
        s.leg_accepted("m", A, "2026-12-22T00:00:03.000Z", Some(&json!({"hub_id": "a"}))).unwrap();
        assert_eq!(s.settled_sends(A, 3_000).unwrap()[0].facts.len(), 2);
        assert!(!s.add_legs("m", &[leg("http://c", 3, false)], 3_000).unwrap(), "final");
    }
}

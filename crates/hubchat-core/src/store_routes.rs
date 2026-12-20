//! Direct copy custody for sync and history. Only an authenticated local
//! holder can supply locators or remove its own copy. Carried facts remain
//! reports until key continuity and signature checks are available.
use super::*;
use orgtree_mailhub_routing::wire::{sha256, Content, FileDigest};
use rusqlite::Result as Sql;
use serde_json::Value;

type Logical = (String, String, String, String, bool, Option<String>);
pub(super) enum Admission {
    Legacy,
    Pending,
    Skip,
    Hidden,
    Copy {
        anchor: String,
        replay: bool,
        seen: bool,
    },
}

fn local_uuid(c: &Connection, hub: &str) -> Sql<Option<String>> {
    c.query_row(
        "SELECT value FROM meta WHERE key=?",
        [store_feeds::hub_id_key(hub)],
        |r| r.get(0),
    )
    .optional()
}

fn owner(c: &Connection, hub: &str, address: &str) -> Sql<Option<String>> {
    c.query_row(
        "SELECT value FROM meta JOIN roster ON key='picture.peer.' || hub || char(10) || address
        WHERE hub=? AND address=?",
        [hub, address],
        |r| r.get(0),
    )
    .optional()
}

fn generation(v: &Value) -> Option<u64> {
    let s = v.as_str()?;
    let n = s.parse::<u64>().ok()?;
    (n > 0 && n.to_string() == s).then_some(n)
}

fn validate<'a>(
    m: &'a SyncedMessage,
    uuid: &str,
    from: &str,
    to: &str,
) -> Option<(&'a Value, u64)> {
    let e = &m.env;
    let facts = &m.route_facts;
    let digest = m.content_digest.as_deref()?;
    // A preview cannot prove the entire body. Neither can a thread name
    // identify its incarnation. Defer these until holder recovery is wired.
    if m.thread.is_some()
        || m.conversation.as_deref() != Some("main")
        || m.body_bytes.is_some()
        || e.body.contains('\0')
        || uuid::Uuid::parse_str(uuid).is_err()
    {
        return None;
    }
    let files = e
        .attachments
        .iter()
        .map(|a| {
            Some(FileDigest {
                name: &a.name,
                bytes: a.bytes,
                sha256: a.sha256.as_deref()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let content = Content {
        from_owner: from,
        to_owner: to,
        conversation: "main",
        id: &e.id,
        kind: e.kind.as_deref(),
        sent_at: e.sent_at.as_deref()?,
        thread_id: e.thread_id.as_deref(),
        reply_to: e.reply_to.as_deref(),
        meta: e.meta.as_ref().unwrap_or(&Value::Null),
        body_sha256: &sha256(e.body.as_bytes()),
        files: &files,
    };
    if content.digest().ok()? != digest {
        return None;
    }
    let gen = generation(&facts["generation"])?;
    facts["settled"].as_bool()?;
    let mut local = None;
    let mut seen = std::collections::HashSet::new();
    for f in facts["facts"].as_array()? {
        let id = f["hub_id"].as_str()?;
        if !seen.insert(id)
            || f["id"] != e.id
            || f["from_owner"] != from
            || f["to_owner"] != to
            || f["content_digest"] != digest
        {
            return None;
        }
        if id == uuid {
            if f["accepted_at"] != e.received_at {
                return None;
            }
            local = Some(f);
        }
    }
    Some((local?, gen))
}

pub(super) fn admit(
    c: &Connection,
    hub: &str,
    me: &str,
    m: &SyncedMessage,
    at: &str,
    exists: bool,
) -> Sql<Admission> {
    let e = &m.env;
    let old: Option<Logical> = c
        .query_row(
            "SELECT sender,recipient,digest,anchor,hidden,read_kind FROM routed_mail WHERE id=?",
            [&e.id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?;
    if m.content_digest.is_none() && m.conversation.is_none() && m.route_facts.is_null() {
        let waiting: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM route_pending WHERE id=?)",
            [&e.id],
            |r| r.get(0),
        )?;
        return Ok(if old.is_none() && !waiting {
            Admission::Legacy
        } else {
            Admission::Skip
        });
    }
    if (exists && old.is_none()) || (e.from != me && e.to != me) || e.from == e.to {
        return Ok(Admission::Skip);
    }
    if !orgtree_mailhub_routing::wire::valid_route_id(&e.id)
        || !m
            .content_digest
            .as_deref()
            .is_some_and(crate::pictures::valid_owner)
        || !m.route_facts["facts"].is_array()
    {
        return Ok(Admission::Skip);
    }
    let (Some(uuid), Some(from), Some(to)) = (
        local_uuid(c, hub)?,
        owner(c, hub, &e.from)?,
        owner(c, hub, &e.to)?,
    ) else {
        return Ok(Admission::Pending);
    };
    if c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_removed WHERE id=? AND uuid=?)",
        params![e.id, uuid],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(Admission::Skip);
    }
    let Some((fact, gen)) = validate(m, &uuid, &from, &to) else {
        return Ok(Admission::Skip);
    };
    let digest = m.content_digest.as_deref().unwrap();
    let replay = old.is_some();
    let (anchor, seen, hidden) = if let Some((sender, recipient, hash, anchor, hidden, read)) = old
    {
        if sender != e.from || recipient != e.to || hash != digest {
            return Ok(Admission::Skip);
        }
        (anchor, read.is_some(), hidden)
    } else {
        c.execute(
            "INSERT INTO routed_mail(id,sender,recipient,digest,anchor) VALUES(?,?,?,?,?)",
            params![e.id, e.from, e.to, digest, at],
        )?;
        (at.to_owned(), false, false)
    };
    let prior: Option<(String, String, String)> = c
        .query_row(
            "SELECT uuid,fact,manifest FROM route_copies WHERE id=? AND hub=?",
            params![e.id, hub],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let mut manifest = m.route_facts.to_string();
    if let Some((held, first, previous)) = prior {
        if held != uuid || fact.to_string() != first {
            return Ok(Admission::Skip);
        }
        let prev: Value = serde_json::from_str(&previous).unwrap_or_default();
        if generation(&prev["generation"]) > Some(gen)
            || (prev["settled"] == true && m.route_facts["settled"] != true)
        {
            manifest = previous;
        }
    }
    c.execute("INSERT INTO route_copies(id,hub,uuid,accepted,fact,manifest,locators,fetched,delivered,public_read,private_seen)
        VALUES(?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id,hub) DO UPDATE SET
        manifest=excluded.manifest,fetched=coalesce(fetched,excluded.fetched),delivered=coalesce(delivered,excluded.delivered),
        public_read=coalesce(public_read,excluded.public_read),private_seen=coalesce(private_seen,excluded.private_seen)",
        params![e.id,hub,uuid,e.received_at,fact.to_string(),manifest,serde_json::json!(e.attachments).to_string(),m.fetched_at,m.delivered_at,m.read_at,m.seen_at])?;
    if hidden {
        // Keep the acceptance evidence and repay this newly discovered
        // holder without resurrecting the message or acknowledging it.
        c.execute(
            "INSERT OR IGNORE INTO pending_deletes(hub,id,queued_at)
            SELECT url,?,? FROM hubs WHERE url=?",
            params![e.id, at, hub],
        )?;
        return Ok(Admission::Hidden);
    }
    if e.to == me && m.read_by_reader() {
        c.execute("UPDATE routed_mail SET read_kind=coalesce(read_kind,?),read_time=coalesce(read_time,?) WHERE id=?",
            params![if m.seen_at.is_some(){"seen"}else{"read"},m.seen_at.as_ref().or(m.read_at.as_ref()),e.id])?;
    }
    Ok(Admission::Copy {
        anchor,
        replay,
        seen,
    })
}

/// Directly observed holder evidence. Deliberately excludes URLs, file
/// locators, signatures, remote claims and private reads.
#[derive(Debug, Serialize)]
pub struct RouteEvidence {
    pub hub_id: String,
    pub accepted_at: String,
    pub fetched_at: Option<String>,
    pub delivered_at: Option<String>,
    pub read_at: Option<String>,
    pub removed: bool,
}

type Ack = (String, &'static str, String, Option<bool>);

impl Store {
    /// None is ordinary legacy mail. Empty means routed without proof.
    pub(crate) fn delete_instance(&self, hub: &str, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT COALESCE(c.uuid,'') FROM routed_mail r
             LEFT JOIN route_copies c ON c.id=r.id AND c.hub=? AND c.uuid=
                (SELECT value FROM meta WHERE key='hub.hub_id.' || c.hub)
             WHERE r.id=?",
                [hub, id],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn route_evidence(&self, id: &str) -> Result<Vec<RouteEvidence>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT uuid,MIN(accepted),MIN(fetched),MIN(delivered),MIN(public_read),
                EXISTS(SELECT 1 FROM route_removed r WHERE r.id=c.id AND r.uuid=c.uuid)
                FROM route_copies c WHERE c.id=? GROUP BY uuid ORDER BY MIN(accepted),uuid",
            )?;
            let rows = st.query_map([id], |r| {
                Ok(RouteEvidence {
                    hub_id: r.get(0)?,
                    accepted_at: r.get(1)?,
                    fetched_at: r.get(2)?,
                    delivered_at: r.get(3)?,
                    read_at: r.get(4)?,
                    removed: r.get(5)?,
                })
            })?;
            rows.collect()
        })
    }

    pub(crate) fn owed_deliveries(&self, hub: &str) -> Result<Vec<Ack>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT c.id,c.ack_at,c.ack_rr FROM route_copies c
                JOIN message_hubs h USING(id,hub)
                JOIN meta u ON u.key='hub.hub_id.'||c.hub AND u.value=c.uuid
                WHERE c.hub=? AND c.ack_at IS NOT NULL AND c.ack_sent=0 ORDER BY c.id LIMIT 64",
            )?;
            let rows = st.query_map([hub], |r| {
                Ok((r.get(0)?, "delivered", r.get(1)?, r.get(2)?))
            })?;
            rows.collect()
        })
    }

    pub(crate) fn finish_deliveries(&self, hub: &str, items: &[Ack]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            for (id, _, at, _) in items {
                tx.execute(
                    "UPDATE route_copies SET ack_sent=1 WHERE id=? AND hub=? AND ack_at=?",
                    params![id, hub, at],
                )?;
            }
            tx.commit()
        })
    }

    /// None means a sibling survived or this hub had no authority over
    /// the visible row. Do not dismiss the notification in either case.
    pub(crate) fn remove_synced_copy(&self, hub: &str, id: &str) -> Result<Option<Vec<String>>> {
        self.with(|c|{
            let tx=c.transaction()?;
            tx.execute("DELETE FROM route_pending WHERE id=? AND hub=?",[id,hub])?;
            let routed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?)",[id],|r|r.get(0))?;
            let uuid=local_uuid(&tx,hub)?;
            if let Some(uuid)=&uuid {
                tx.execute("INSERT OR IGNORE INTO route_removed(id,uuid) VALUES(?,?)",[id,uuid])?;
            }
            if routed {
                let Some(uuid)=uuid else {return Ok(None)};
                let removed=tx.execute("DELETE FROM message_hubs WHERE id=?1 AND hub IN (SELECT hub FROM route_copies WHERE id=?1 AND uuid=?2)",params![id,uuid])?;
                let other:Option<(String,String)>=tx.query_row("SELECT h.hub,c.locators FROM message_hubs h JOIN route_copies c USING(id,hub)
                    WHERE h.id=? ORDER BY h.hub LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
                if let Some((next,files))=other {
                    tx.execute("UPDATE messages SET hub=? WHERE id=? AND hub NOT IN (SELECT hub FROM message_hubs WHERE id=?)",params![next,id,id])?;
                    let files:Vec<AttachmentMeta>=serde_json::from_str(&files).map_err(|_|rusqlite::Error::InvalidQuery)?;
                    for (i,a) in files.iter().enumerate() {
                        tx.execute("UPDATE attachments SET hub=?,hub_id=? WHERE message_id=? AND position=?
                            AND hub NOT IN (SELECT hub FROM message_hubs WHERE id=?)",params![next,a.id,id,i as i64,id])?;
                    }
                    tx.commit()?;
                    return Ok(None)
                }
                if removed==0 {tx.commit()?;return Ok(None)}
            }
            let lids=attachment_ids(&tx,"a.message_id=?",id)?;
            tx.execute("DELETE FROM messages WHERE id=?",[id])?;
            tx.commit()?;
            Ok(Some(lids))
        })
    }

    pub(crate) fn routed(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?)",
                [id],
                |r| r.get(0),
            )
        })
    }

    pub(crate) fn owed_route_reads(
        &self,
        hub: &str,
        private: bool,
    ) -> Result<Vec<(String, &'static str, String)>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT c.id,r.read_kind,r.read_time FROM route_copies c
                JOIN routed_mail r USING(id) JOIN message_hubs h USING(id,hub)
                JOIN meta u ON u.key='hub.hub_id.'||c.hub AND u.value=c.uuid
                WHERE c.hub=? AND c.read_sent=0 AND c.public_read IS NULL AND c.private_seen IS NULL
                AND (r.read_kind='read' OR (? AND r.read_kind='seen')) ORDER BY c.id LIMIT 64",
            )?;
            let rows = st.query_map(params![hub, private], |r| {
                Ok((
                    r.get(0)?,
                    if r.get::<_, String>(1)? == "seen" {
                        "seen"
                    } else {
                        "read"
                    },
                    r.get(2)?,
                ))
            })?;
            rows.collect()
        })
    }

    pub(crate) fn finish_route_reads(
        &self,
        hub: &str,
        items: &[(String, &str, String)],
    ) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            for (id, _, _) in items {
                tx.execute(
                    "UPDATE route_copies SET read_sent=1 WHERE id=? AND hub=?",
                    [id, hub],
                )?;
            }
            tx.commit()
        })
    }
}

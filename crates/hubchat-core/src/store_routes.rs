//! Direct copy custody for sync and history. Only an authenticated local
//! holder can supply locators or remove its own copy. Carried facts remain
//! reports unless their signature chains to a local pin.
#[path = "route_trust.rs"]
pub(super) mod trust;
#[path = "route_updates.rs"]
pub(super) mod updates;
pub use trust::SignedAcceptance;
pub(crate) use trust::RouteKeyObservation;
pub(crate) use updates::RoutePage;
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

pub(super) fn local_uuid(c: &Connection, hub: &str) -> Sql<Option<String>> {
    c.query_row(
        "SELECT value FROM meta WHERE key=?",
        [store_feeds::hub_id_key(hub)],
        |r| r.get(0),
    )
    .optional()
}

pub(super) fn owner(c: &Connection, hub: &str, address: &str) -> Sql<Option<String>> {
    c.query_row(
        "SELECT value FROM meta JOIN roster ON key='picture.peer.' || hub || char(10) || address
        WHERE hub=? AND address=?",
        [hub, address],
        |r| r.get(0),
    )
    .optional()
}

pub(super) fn generation(v: &Value) -> Option<u64> {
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
    if e.body.contains('\0') || uuid::Uuid::parse_str(uuid).is_err() {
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
    // Named sends use thread_id for the canonical name, which the hub
    // echoes in the legacy envelope. Only main mail has an opaque ID in
    // the digest. Never infer a named thread from the opaque field.
    let thread_id = match m.thread.as_deref() {
        Some(name) if e.thread_id.as_deref().is_some_and(|id| id != name) => return None,
        Some(_) => None,
        None => e.thread_id.as_deref(),
    };
    let content = Content {
        from_owner: from,
        to_owner: to,
        conversation: m.conversation.as_deref()?,
        id: &e.id,
        kind: e.kind.as_deref(),
        sent_at: e.sent_at.as_deref()?,
        thread_id,
        reply_to: e.reply_to.as_deref(),
        meta: e.meta.as_ref().unwrap_or(&Value::Null),
        body_sha256: &sha256(e.body.as_bytes()),
        files: &files,
    };
    let computed = content.digest().ok()?;
    // A body_part preview is never admitted. It can only enter the
    // deferred lane until the original bytes have been fetched.
    if m.body_bytes.is_none() && computed != digest {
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

// Thread names are reusable. Snapshot the catalog while the original
// holder is current, including each hub UUID and its own reference.
// A later catalog entry with only a matching name cannot extend that set.
fn thread_binding(
    c: &Connection,
    hub: &str,
    uuid: &str,
    me: &str,
    m: &SyncedMessage,
    from: &str,
    to: &str,
) -> Sql<Option<(String, String)>> {
    let e = &m.env;
    let Some(name) = m.thread.as_deref() else {
        return Ok(
            (m.conversation.as_deref() == Some("main") && m.thread_ref.is_none())
                .then(|| (String::new(), String::new())),
        );
    };
    let Some(reference) = m.thread_ref.as_deref().filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !crate::chat::valid_thread(name)
        || m.conversation.as_deref() != Some(&format!("thread:{name}"))
    {
        return Ok(None);
    }
    let (peer, peer_owner) = if e.from == me {
        (&e.to, to)
    } else {
        (&e.from, from)
    };
    let Some(of) = store_threads::of(c, peer, name)?.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let mut st = c.prepare(
        "SELECT hub,id FROM threads WHERE contact=? AND thread=? AND stale=0 AND peer_owner=?",
    )?;
    let rows = st.query_map(params![peer, name, peer_owner], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut map = serde_json::Map::new();
    let mut current = false;
    for row in rows {
        let (url, id) = row?;
        let Some(key) = local_uuid(c, &url)? else {
            continue;
        };
        // The catalog supplies candidates only. An empty sibling roster
        // cannot disprove a reference. Require both owners for the actual
        // incoming hub here and on every promotion from deferred custody.
        let sender=owner(c,&url,&e.from)?;
        let recipient=owner(c,&url,&e.to)?;
        if sender.as_deref().is_some_and(|v| v!=from)
            || recipient.as_deref().is_some_and(|v| v!=to) {
            continue;
        }
        if url == hub && key == uuid && id == reference && sender.is_some() && recipient.is_some() {
            current = true
        }
        if map
            .insert(key, Value::String(id.clone()))
            .is_some_and(|old| old != id)
        {
            return Ok(None);
        }
    }
    if !current {
        return Ok(None);
    }
    let saved: Option<(String, String)> = c
        .query_row(
            "SELECT thread_of,holder_refs FROM routed_mail WHERE id=?",
            [&e.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((original, raw)) = saved {
        let refs: Value = serde_json::from_str(&raw).unwrap_or_default();
        if original != of || refs[uuid] != reference {
            return Ok(None);
        }
    }
    Ok(Some((of, Value::Object(map).to_string())))
}

/// Bind only the estimate. A pending body grants no custody or receipt
/// authority. The holder, owner pair and occurrence must already agree
/// before a local read can suppress an estimate from another endpoint.
pub(super) fn preview_scope(
    c: &Connection, hub: &str, peer: &str, id: &str, digest: &str,
) -> Sql<Option<String>> {
    let raw: Option<(String,String,Option<String>)> = c.query_row(
        "SELECT envelope,uuid,thread_of FROM route_pending WHERE hub=? AND id=? AND digest=? AND preview_seen=0",
        params![hub,id,digest], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((raw, recorded, original))=raw else {return Ok(None)};
    let Ok(m) = serde_json::from_str::<SyncedMessage>(&raw) else {return Ok(None)};
    let e=&m.env;
    if e.id!=id || e.from!=crate::chat::contact(peer) || m.chat_key(&e.to)!=peer
        || m.content_digest.as_deref()!=Some(digest) {return Ok(None)}
    let (Some(uuid),Some(from),Some(to))=(local_uuid(c,hub)?,owner(c,hub,&e.from)?,owner(c,hub,&e.to)?) else {return Ok(None)};
    let Some((fact,_))=validate(&m,&uuid,&from,&to) else {return Ok(None)};
    if (!recorded.is_empty() && recorded!=uuid) || trust::direct_rejection(c,hub,&uuid,fact)?.is_some() {return Ok(None)}
    let Some((of,_))=thread_binding(c,hub,&uuid,&e.to,&m,&from,&to)? else {return Ok(None)};
    if original.as_ref().is_some_and(|v|v!=&of) {return Ok(None)}
    let identity = serde_json::json!([e.to,to,from,peer,m.thread.as_ref().map(|_| &of)]).to_string();
    Ok(Some(serde_json::json!({"identity":identity,"hub_id":uuid,"thread_ref":m.thread_ref}).to_string()))
}

pub(super) fn body_candidate(c: &Connection, hub: &str, me: &str, p: &PendingCopy) -> Sql<bool> {
    let m = &p.message;
    let e = &m.env;
    let (Some(uuid), Some(from), Some(to)) = (
        local_uuid(c, hub)?,
        owner(c, hub, &e.from)?,
        owner(c, hub, &e.to)?,
    ) else {
        return Ok(false);
    };
    if (me != e.from && me != e.to) || validate(m, &uuid, &from, &to).is_none() {
        return Ok(false);
    }
    let Some((of, _)) = thread_binding(c, hub, &uuid, me, m, &from, &to)? else {
        return Ok(false);
    };
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_pending WHERE hub=?1 AND id=?2 AND token=?3
        AND (thread_of IS NULL OR thread_of=?4) AND (uuid='' OR uuid=?5))
        AND NOT EXISTS(SELECT 1 FROM route_removed WHERE id=?2 AND uuid=?5 AND hub IN ('',?1))",
        params![hub, e.id, p.token, of, uuid],
        |r| r.get(0),
    )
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
            "SELECT EXISTS(SELECT 1 FROM route_pending WHERE id=?1 UNION ALL SELECT 1 FROM route_retired WHERE id=?1)",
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
        "SELECT EXISTS(SELECT 1 FROM route_removed WHERE id=? AND uuid=? AND hub IN ('',?))",
        params![e.id, uuid, hub],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(Admission::Skip);
    }
    // A replay can supply missing file digests or local evidence. Keep
    // custody deferred without treating a carried report as our holder.
    if m.route_facts["facts"]
        .as_array()
        .is_none_or(|facts| !facts.iter().any(|f| f["hub_id"] == uuid))
        || e.attachments.iter().any(|f| f.sha256.is_none())
    {
        return Ok(Admission::Pending);
    }
    let Some((fact, _)) = validate(m, &uuid, &from, &to) else {
        return Ok(Admission::Skip);
    };
    if let Some(rejected) = trust::direct_rejection(c, hub, &uuid, fact)? {
        return Ok(rejected);
    }
    let digest = m.content_digest.as_deref().unwrap();
    if old
        .as_ref()
        .is_some_and(|(sender, recipient, hash, _, _, _)| {
            sender != &e.from || recipient != &e.to || hash != digest
        })
    {
        return Ok(Admission::Skip);
    }
    let Some((thread_of, holder_refs)) = thread_binding(c, hub, &uuid, me, m, &from, &to)? else {
        return Ok(Admission::Pending);
    };
    if m.body_bytes.is_some() {
        return Ok(Admission::Pending);
    }
    if updates::merge(&m.route_facts,&m.route_facts).is_none() {
        return Ok(Admission::Skip);
    }
    let replay = old.is_some();
    let (anchor, seen, hidden) = if let Some((sender, recipient, hash, anchor, hidden, read)) = old
    {
        if sender != e.from || recipient != e.to || hash != digest {
            return Ok(Admission::Skip);
        }
        (anchor, read.is_some(), hidden)
    } else {
        c.execute(
            "INSERT INTO routed_mail(id,sender,recipient,digest,anchor,thread_of,holder_refs) VALUES(?,?,?,?,?,?,?)",
            params![e.id, e.from, e.to, digest, at,thread_of,holder_refs],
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
        manifest = updates::merge(&prev,&m.route_facts)
            .map(|v|v.to_string()).unwrap_or(previous);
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
    // A read learned before custody is local suppression only. It
    // confers no receipt authority and must not set routed_mail.read_kind.
    let seen = seen || (e.to == me && c.query_row(
        "SELECT EXISTS(SELECT 1 FROM membership_reads WHERE id=? AND identity_key=? AND digest=?)",
        params![e.id,serde_json::json!([me,to,from,m.chat_key(me),m.thread.as_ref().map(|_| &thread_of)]).to_string(),digest],
        |r|r.get::<_,bool>(0))?);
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
    /// Confirm the freshly probed signing history before dispatching a
    /// routed deletion. An observed key must never enable an unpinned hub.
    /// Also reports whether local key trust changed (rotation/suspension) so
    /// the caller can emit a hub refresh event.
    pub(crate) fn confirm_delete_status(
        &self,
        hub: &str,
        id: &str,
        expected: &str,
        health: &crate::hub::Health,
    ) -> Result<(bool, bool)> {
        let obs = self.observe_route_keys_status(hub, health)?;
        let ok = health.ok
            && health.supports("delete")
            && health.hub_id.as_deref() == Some(expected)
            && self.delete_instance(hub, id)?.as_deref() == Some(expected);
        Ok((ok, obs.trust_changed))
    }

    /// None is ordinary legacy mail. Empty means routed without proof.
    pub(crate) fn delete_instance(&self, hub: &str, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            let instance: Option<String> = c.query_row(
                "SELECT COALESCE(c.uuid,'') FROM routed_mail r
             LEFT JOIN route_copies c ON c.id=r.id AND c.hub=? AND c.uuid=
                (SELECT value FROM meta WHERE key='hub.hub_id.' || c.hub)
             WHERE r.id=?",
                [hub, id],
                |r| r.get(0),
            )
            .optional()?;
            if let Some(uuid) = instance.as_deref() {
                if !trust::continuous(c,hub,uuid)? { return Ok(Some(String::new())) }
            }
            Ok(instance)
        })
    }

    pub fn route_evidence(&self, id: &str) -> Result<Vec<RouteEvidence>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT uuid,MIN(accepted),MIN(fetched),MIN(delivered),MIN(public_read),
                EXISTS(SELECT 1 FROM route_removed r WHERE r.id=c.id AND r.uuid=c.uuid AND r.hub IN ('',c.hub))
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
            let Some(uuid) = local_uuid(c,hub)? else { return Ok(vec![]) };
            if !trust::continuous(c,hub,&uuid)? { return Ok(vec![]) }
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
            let routed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?)",[id],|r|r.get(0))?;
            let uuid=local_uuid(&tx,hub)?;
            let instance=uuid.as_deref().unwrap_or_default();
            let enrolled=trust::enrolled(&tx,hub,instance)?;
            let allowed=enrolled || !trust::requires_pin(&tx,hub,instance)?;
            if allowed {
                tx.execute("DELETE FROM route_pending WHERE id=? AND hub=? AND (uuid='' OR uuid=?)",[id,hub,instance])?;
                if uuid.is_some() {
                    tx.execute("INSERT OR IGNORE INTO route_removed(id,uuid,hub) VALUES(?,?,?)",[id,instance,if enrolled {""} else {hub}])?;
                }
            } else if routed || store_route_pending::waiting(&tx,hub,id)?.is_some() {
                return Ok(None)
            }
            if routed {
                let Some(uuid)=uuid else {return Ok(None)};
                let removed=tx.execute("DELETE FROM message_hubs WHERE id=?1 AND hub IN (SELECT hub FROM route_copies WHERE id=?1 AND uuid=?2 AND (?3 OR hub=?4))",params![id,uuid,enrolled,hub])?;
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
            let Some(uuid) = local_uuid(c,hub)? else { return Ok(vec![]) };
            if !trust::continuous(c,hub,&uuid)? { return Ok(vec![]) }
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

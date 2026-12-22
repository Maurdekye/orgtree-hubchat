//! Bind a visible attachment to one enrolled, directly observed holder.
//! Nothing here authorizes publication. A consumer must still verify the
//! complete bytes and re-resolve this exact binding before exposing them.
use super::store_routes::{local_uuid, owner, trust};
use super::*;
use orgtree_mailhub_routing::wire::{canonical, parse_unique, sha256, Content, FileDigest};
use rusqlite::Result as Sql;
use serde_json::{json, Value};

const MAX_FILES: usize = 10; // Mail hub MAX_FILES_PER_MESSAGE
const MAX_PROOF: usize = 65_536;

#[derive(PartialEq, Eq)]
pub(crate) enum RouteFile {
    Legacy,
    Unavailable,
    Protected(FileBinding),
}

// Do not serialize or log these internal bindings. In particular the lookup
// handle is local to one endpoint and is NOT part of the signed digest.
#[derive(PartialEq, Eq)]
pub(crate) struct FileBinding {
    pub account: String,
    pub message_id: String,
    pub local_id: String,
    pub position: usize,
    pub hub: String,
    pub uuid: String,
    pub digest: String,
    pub fact_hash: String,
    pub witness_hash: String,
    pub handle: String,
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

// Raw Content fields that cannot safely be reconstructed from the displayed
// message. The remaining inputs come from the signed fact and the exact
// ordered descriptor vector retained on this direct copy.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Witness {
    account: String,
    endpoint: String,
    uuid: String,
    sender: String,
    recipient: String,
    conversation: String,
    thread_of: String,
    reference: Option<String>,
    kind: Option<String>,
    sent_at: String,
    thread_id: Option<String>,
    reply_to: Option<String>,
    meta: Value,
    body_sha256: String,
    locators_sha256: String,
    local_ids: Vec<String>,
}

fn valid_files(files: &[AttachmentMeta]) -> bool {
    (1..=MAX_FILES).contains(&files.len())
        && files.iter().enumerate().all(|(i, f)| {
            f.id.len() == 32
                && f.id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                && f.sha256
                    .as_deref()
                    .is_some_and(crate::pictures::valid_owner)
                && files[..i].iter().all(|prev| prev.id != f.id || prev == f)
        })
}

// Check every slot, not just the requested name. Equal files in two slots
// keep separate local IDs even when their remote handle is repeated.
fn positions(c: &Connection, id: &str, files: &[AttachmentMeta]) -> Sql<Option<Vec<String>>> {
    let mut st = c.prepare(
        "SELECT local_id, position, route_position, name, bytes
         FROM attachments WHERE message_id=? ORDER BY position LIMIT 11",
    )?;
    let mut rows = st.query([id])?;
    let mut ids = Vec::new();
    while let Some(r) = rows.next()? {
        let i = ids.len();
        let Some(f) = files.get(i) else {
            return Ok(None);
        };
        if r.get::<_, i64>(1)? != i as i64
            || r.get::<_, Option<i64>>(2)? != Some(i as i64)
            || r.get::<_, String>(3)? != f.name
            || u64::try_from(r.get::<_, i64>(4)?).ok() != Some(f.bytes)
        {
            return Ok(None);
        }
        ids.push(r.get(0)?);
    }
    Ok((ids.len() == files.len()).then_some(ids))
}

// Only called after store_routes::admit accepted this full original message
// (including sent echoes), within its transaction. Never backfill from an
// old displayed row, a carried fact, a download or an enrollment alone.
pub(super) fn remember(c: &Connection, hub: &str, me: &str, m: &SyncedMessage) -> Sql<()> {
    let e = &m.env;
    let id = &e.id;
    c.execute(
        "DELETE FROM route_file_proofs WHERE id=? AND hub=?",
        params![id, hub],
    )?;
    if m.body_bytes.is_some() || !valid_files(&e.attachments) {
        return Ok(());
    }
    let Some(uuid) = local_uuid(c, hub)? else {
        return Ok(());
    };
    // Enrolled admission required a valid direct signature under this pin.
    let current: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM meta WHERE key='identity.address' AND value=?)",
        [me],
        |r| r.get(0),
    )?;
    if !current || !trust::enrolled(c, hub, &uuid)? {
        return Ok(());
    }
    let Some(local_ids) = positions(c, id, &e.attachments)? else {
        return Ok(());
    };
    let Some(sent_at) = e.sent_at.clone() else {
        return Ok(());
    };
    let Some(conversation) = m.conversation.clone() else {
        return Ok(());
    };
    let thread_of = c.query_row("SELECT thread_of FROM routed_mail WHERE id=?", [id], |r| {
        r.get(0)
    })?;
    let locators = json!(e.attachments).to_string();
    if locators.len() > MAX_PROOF {
        return Ok(());
    }
    let w = Witness {
        account: me.into(),
        endpoint: hub.into(),
        uuid,
        sender: e.from.clone(),
        recipient: e.to.clone(),
        conversation,
        thread_of,
        reference: m.thread_ref.clone(),
        kind: e.kind.clone(),
        sent_at,
        thread_id: if m.thread.is_some() {
            None
        } else {
            e.thread_id.clone()
        },
        reply_to: e.reply_to.clone(),
        meta: e.meta.clone().unwrap_or(Value::Null),
        body_sha256: sha256(e.body.as_bytes()),
        locators_sha256: sha256(locators.as_bytes()),
        local_ids,
    };
    let Ok(raw) = canonical(&json!(w)) else {
        return Ok(());
    };
    if raw.len() > MAX_PROOF {
        return Ok(());
    }
    // An older ON CONFLICT path only refreshed the manifest. Replace the
    // entire holder vector on a verified replay, never mix positions.
    c.execute(
        "UPDATE route_copies SET locators=? WHERE id=? AND hub=?",
        params![locators, id, hub],
    )?;
    for (i, f) in e.attachments.iter().enumerate() {
        c.execute("UPDATE attachments SET hub_id=? WHERE message_id=? AND position=? AND hub=? AND hub_id IS NOT ?",
            params![f.id,id,i as i64,hub,f.id])?;
    }
    c.execute(
        "INSERT INTO route_file_proofs(id,hub,witness) VALUES(?,?,?)",
        params![id, hub, raw],
    )?;
    Ok(())
}

struct Direct {
    raw: Vec<u8>,
    uuid: String,
    accepted: String,
    fact: String,
    locators: String,
    digest: String,
    sender: String,
    recipient: String,
    peer: String,
    outgoing: bool,
    thread_of: String,
    refs: String,
}

fn direct(c: &Connection, id: &str, hub: &str) -> Sql<Option<Direct>> {
    c.query_row(
        "SELECT p.witness,d.uuid,d.accepted,d.fact,d.locators,r.digest,r.sender,r.recipient,
                m.peer,m.outgoing,r.thread_of,r.holder_refs
         FROM route_file_proofs p JOIN message_hubs h USING(id,hub)
         JOIN route_copies d USING(id,hub) JOIN routed_mail r USING(id)
         JOIN messages m USING(id) JOIN hubs u ON u.url=p.hub
         WHERE p.id=?1 AND p.hub=?2 AND r.hidden=0
         AND length(p.witness)<=?3 AND length(CAST(d.locators AS BLOB))<=?3
         AND length(CAST(d.fact AS BLOB))<=4096
         AND NOT EXISTS(SELECT 1 FROM meta WHERE key='hub.disabled.'||?2 AND value='yes')
         AND NOT EXISTS(SELECT 1 FROM route_removed WHERE id=?1 AND uuid=d.uuid AND hub IN ('',?2))
         AND EXISTS(SELECT 1 FROM route_trust t JOIN route_keys k ON k.uuid=t.uuid AND k.version=t.active
                    WHERE t.uuid=d.uuid AND t.suspended=0)",
         params![id, hub, MAX_PROOF as i64],
         |r| Ok(Direct {
            raw: r.get(0)?,
            uuid: r.get(1)?,
            accepted: r.get(2)?,
            fact: r.get(3)?,
            locators: r.get(4)?,
            digest: r.get(5)?,
            sender: r.get(6)?,
            recipient: r.get(7)?,
            peer: r.get(8)?,
            outgoing: r.get(9)?,
            thread_of: r.get(10)?,
            refs: r.get(11)?,
         }),
    ).optional()
}

impl Witness {
    fn current_thread(
        &self,
        c: &Connection,
        d: &Direct,
        peer: &str,
        peer_owner: &str,
    ) -> Sql<bool> {
        if self.thread_of != d.thread_of {
            return Ok(false);
        }
        if self.conversation == "main" {
            return Ok(d.peer == peer && d.thread_of.is_empty() && self.reference.is_none());
        }
        let Some(thread) = self
            .conversation
            .strip_prefix("thread:")
            .filter(|s| crate::chat::valid_thread(s))
        else {
            return Ok(false);
        };
        let Some(reference) = self.reference.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(false);
        };
        if d.peer != crate::chat::key(peer, Some(thread))
            || d.thread_of.is_empty()
            || store_threads::of(c, peer, thread)?.as_ref() != Some(&d.thread_of)
            || !parse_unique(d.refs.as_bytes()).is_ok_and(|v| v[d.uuid.as_str()] == reference)
        {
            return Ok(false);
        }
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM threads WHERE contact=? AND thread=? AND hub=?
                    AND id=? AND peer_owner=? AND stale=0)",
            params![peer, thread, self.endpoint, reference, peer_owner],
            |r| r.get(0),
        )
    }

    fn digest(&self, id: &str, from: &str, to: &str, files: &[AttachmentMeta]) -> Option<String> {
        let files = files
            .iter()
            .map(|f| {
                Some(FileDigest {
                    name: &f.name,
                    bytes: f.bytes,
                    sha256: f.sha256.as_deref()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Content {
            from_owner: from,
            to_owner: to,
            conversation: &self.conversation,
            id,
            kind: self.kind.as_deref(),
            sent_at: &self.sent_at,
            thread_id: self.thread_id.as_deref(),
            reply_to: self.reply_to.as_deref(),
            meta: &self.meta,
            body_sha256: &self.body_sha256,
            files: &files,
        }
        .digest()
        .ok()
    }
}

fn resolve(c: &Connection, me: &str, id: &str, local: &str, hub: &str) -> Sql<RouteFile> {
    use RouteFile::Unavailable;
    // A missing row, mismatch or invalidated account is never a legacy
    // source. Only an actual unmarked, non-routed row can take that path.
    let row: Option<(Option<i64>, bool)> = c
        .query_row(
            "SELECT route_position, EXISTS(SELECT 1 FROM routed_mail WHERE id=?1)
         FROM attachments a JOIN messages m ON m.id=a.message_id
         WHERE a.message_id=?1 AND a.local_id=?2 AND EXISTS(
           SELECT 1 FROM meta WHERE key='identity.address' AND value=?3)",
            [id, local, me],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((marker, routed)) = row else {
        return Ok(Unavailable);
    };
    if marker.is_none() && !routed {
        return Ok(RouteFile::Legacy);
    }
    let Some(position) = marker.and_then(|v| usize::try_from(v).ok()) else {
        return Ok(Unavailable);
    };
    let Some(d) = direct(c, id, hub)? else {
        return Ok(Unavailable);
    };
    if local_uuid(c, hub)?.as_ref() != Some(&d.uuid) || !trust::enrolled(c, hub, &d.uuid)? {
        return Ok(Unavailable);
    }
    let Ok(w) = serde_json::from_slice::<Witness>(&d.raw) else {
        return Ok(Unavailable);
    };
    if canonical(&json!(w)).ok().as_ref() != Some(&d.raw)
        || w.account != me
        || w.endpoint != hub
        || w.uuid != d.uuid
        || w.sender != d.sender
        || w.recipient != d.recipient
        || w.locators_sha256 != sha256(d.locators.as_bytes())
        || w.local_ids.get(position).map(String::as_str) != Some(local)
    {
        return Ok(Unavailable);
    }
    let Ok(files) = serde_json::from_str::<Vec<AttachmentMeta>>(&d.locators) else {
        return Ok(Unavailable);
    };
    if !valid_files(&files) || positions(c, id, &files)?.as_ref() != Some(&w.local_ids) {
        return Ok(Unavailable);
    }
    let (Some(from), Some(to)) = (owner(c, hub, &d.sender)?, owner(c, hub, &d.recipient)?) else {
        return Ok(Unavailable);
    };
    let (account, peer, peer_owner) = if d.outgoing {
        (&d.sender, &d.recipient, &to)
    } else {
        (&d.recipient, &d.sender, &from)
    };
    if account != me || peer == me || !w.current_thread(c, &d, peer, peer_owner)? {
        return Ok(Unavailable);
    }
    let Ok(f) = parse_unique(d.fact.as_bytes()) else {
        return Ok(Unavailable);
    };
    if f["hub_id"] != d.uuid
        || f["id"] != id
        || f["accepted_at"] != d.accepted
        || f["from_owner"] != from
        || f["to_owner"] != to
        || f["content_digest"] != d.digest
        || w.digest(id, &from, &to, &files).as_ref() != Some(&d.digest)
        || !trust::verified(c, &f)?
    {
        return Ok(Unavailable);
    }
    let file = &files[position];
    // A visible row can still be labelled with a different (even removed)
    // holder. Never substitute its handle for this endpoint. If this row
    // claims the selected endpoint its projection must agree too.
    let inconsistent: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachments WHERE local_id=? AND hub=? AND hub_id IS NOT ?)",
        params![local, hub, file.id],
        |r| r.get(0),
    )?;
    if inconsistent {
        return Ok(Unavailable);
    }
    let Some(hash) = file.sha256.clone() else {
        return Ok(Unavailable);
    };
    Ok(RouteFile::Protected(FileBinding {
        account: me.into(),
        message_id: id.into(),
        local_id: local.into(),
        position,
        hub: hub.into(),
        uuid: d.uuid,
        digest: d.digest,
        fact_hash: sha256(d.fact.as_bytes()),
        witness_hash: sha256(&d.raw),
        handle: file.id.clone(),
        name: file.name.clone(),
        bytes: file.bytes,
        sha256: hash,
    }))
}

impl Store {
    /// One consistent snapshot for one exact candidate, never a best-effort
    /// search. SQL errors are propagated to the caller, not downgraded.
    pub(crate) fn route_file(
        &self,
        me: &str,
        id: &str,
        local: &str,
        hub: &str,
    ) -> Result<RouteFile> {
        self.with(|c| {
            let tx = c.transaction()?;
            let result = resolve(&tx, me, id, local, hub)?;
            tx.commit()?;
            Ok(result)
        })
    }

    /// Read this file from `hub` from now on, if that hub has the same one (its verified copy of the message
    /// names it). What was downloaded so far is another hub's answer, so it starts again. The file's id there.
    pub(crate) fn move_file(&self, me: &str, id: &str, local: &str, hub: &str) -> Result<Option<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let RouteFile::Protected(f) = resolve(&tx, me, id, local, hub)? else { return Ok(None) };
            tx.execute("UPDATE attachments SET hub=?, hub_id=? WHERE local_id=?", [hub, &f.handle, local])?;
            tx.execute(
                "UPDATE download_jobs SET confirmed=0, validator=NULL, digest=NULL
                  WHERE local_id=? AND state NOT IN ('publishing','exporting','done')",
                [local],
            )?;
            tx.commit()?;
            Ok(Some(f.handle))
        })
    }

    /// `hub` no longer has this message's files.
    pub(crate) fn forget_files(&self, id: &str, hub: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM route_file_proofs WHERE id=? AND hub=?", [id, hub]).map(|_| ()))
    }
}

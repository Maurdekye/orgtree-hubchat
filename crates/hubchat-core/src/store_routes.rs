//! Direct copy custody for sync and history. Only an authenticated local
//! holder can supply locators or remove its own copy. Carried facts remain
//! reports unless their signature chains to a local pin.
#[path = "route_trust.rs"]
pub(super) mod trust;
#[path = "route_updates.rs"]
pub(super) mod updates;
pub use trust::SignedAcceptance;
pub(crate) use trust::{RouteAnnouncement, RouteKeyObservation};
pub(crate) use updates::RoutePage;
use super::*;
use orgtree_mailhub_routing::wire::{sha256, Content, FileDigest};
use rusqlite::Result as Sql;
use serde_json::Value;

/// Explicit authorization proof passed into SQLite route-custody operations.
/// Public Store methods pass `Unauthorized` so no external caller can bypass 2B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteReadAuth<'a> {
    Authorized { uuid: &'a str },
    Unauthorized,
}

/// Wire classifier for protected (routed) envelopes. Strictly aligned with
/// `store_routes::admit` (deliberately omits `thread_ref` so ordinary thread
/// envelopes without `content_digest` stay on the legacy path).
pub(crate) fn is_wire_protected(m: &SyncedMessage) -> bool {
    m.content_digest.is_some() || m.conversation.is_some() || !m.route_facts.is_null()
}

/// `m` without its multi-hub fields: an ordinary message from the one hub
/// that brought it (that hub's key is refused: `trust::single_hub`).
pub(crate) fn as_single_hub(mut m: SyncedMessage) -> SyncedMessage {
    m.conversation = None;
    m.content_digest = None;
    m.route_facts = Value::Null;
    m
}

/// Minimal metadata of a locally removed message row returned atomically from
/// `remove_synced_copy_tx` (eliminates pre-TX TOCTOU reads).
#[derive(Debug, Clone)]
pub(crate) struct RemovedMsg {
    pub peer: String,
    pub outgoing: bool,
    pub seen: bool,
    pub has_heavy_work: bool,
}

/// What came of removing one hub's copy (`Change::Deleted`). Refused: nothing changed
/// here, and the engine hears it again once there is a read grant.
#[derive(Debug)]
pub(crate) enum RemoveCopyOutcome {
    UnauthorizedRefused,
    SiblingSurvived {
        peer: Option<String>,
    },
    Removed {
        local_attachment_ids: Vec<String>,
        removed_row: Option<RemovedMsg>,
        #[allow(dead_code)]
        was_routed: bool,
    },
    NoOp,
}

type Logical = (String, String, String, String, bool, Option<String>);
pub(super) enum Admission {
    Legacy,
    Pending,
    Skip,
    Hidden,
    /// A message we sent to this hub ourselves: only its marks are news.
    Ours,
    Copy {
        anchor: String,
        replay: bool,
        seen: bool,
    },
}

pub(in crate::store) fn local_uuid(c: &Connection, hub: &str) -> Sql<Option<String>> {
    c.query_row(
        "SELECT value FROM meta WHERE key=?",
        [store_feeds::hub_id_key(hub)],
        |r| r.get(0),
    )
    .optional()
}

pub(in crate::store) fn owner(c: &Connection, hub: &str, address: &str) -> Sql<Option<String>> {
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
    c: &Connection,
    hub: &str,
    peer: &str,
    id: &str,
    digest: &str,
    auth: RouteReadAuth<'_>,
) -> Sql<Option<String>> {
    let RouteReadAuth::Authorized { uuid: auth_uuid } = auth else {
        return Ok(None);
    };
    let raw: Option<(String, String, Option<String>)> = c
        .query_row(
            "SELECT envelope,uuid,thread_of FROM route_pending WHERE hub=? AND id=? AND digest=? AND preview_seen=0",
            params![hub, id, digest],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((raw, recorded, original)) = raw else {
        return Ok(None);
    };
    let Ok(m) = serde_json::from_str::<SyncedMessage>(&raw) else {
        return Ok(None);
    };
    let e = &m.env;
    if e.id != id
        || e.from != crate::chat::contact(peer)
        || m.chat_key(&e.to) != peer
        || m.content_digest.as_deref() != Some(digest)
    {
        return Ok(None);
    }
    let (Some(uuid), Some(from), Some(to)) = (
        local_uuid(c, hub)?,
        owner(c, hub, &e.from)?,
        owner(c, hub, &e.to)?,
    ) else {
        return Ok(None);
    };
    if uuid != auth_uuid || !trust::enrolled(c, hub, &uuid)? {
        return Ok(None);
    }
    let Some((fact, _)) = validate(&m, &uuid, &from, &to) else {
        return Ok(None);
    };
    if (!recorded.is_empty() && recorded != uuid)
        || trust::direct_rejection(c, hub, &uuid, fact)?.is_some()
    {
        return Ok(None);
    }
    let Some((of, _)) = thread_binding(c, hub, &uuid, &e.to, &m, &from, &to)? else {
        return Ok(None);
    };
    if original.as_ref().is_some_and(|v| v != &of) {
        return Ok(None);
    }
    let identity =
        serde_json::json!([e.to, to, from, peer, m.thread.as_ref().map(|_| &of)]).to_string();
    Ok(Some(
        serde_json::json!({"identity":identity,"hub_id":uuid,"thread_ref":m.thread_ref})
            .to_string(),
    ))
}

pub(super) fn body_candidate(
    c: &Connection,
    hub: &str,
    me: &str,
    p: &PendingCopy,
    auth: RouteReadAuth<'_>,
) -> Sql<bool> {
    let RouteReadAuth::Authorized { uuid: auth_uuid } = auth else {
        return Ok(false);
    };
    let m = &p.message;
    let e = &m.env;
    let (Some(uuid), Some(from), Some(to)) = (
        local_uuid(c, hub)?,
        owner(c, hub, &e.from)?,
        owner(c, hub, &e.to)?,
    ) else {
        return Ok(false);
    };
    if uuid != auth_uuid || !trust::enrolled(c, hub, &uuid)? {
        return Ok(false);
    }
    if me != e.from && me != e.to {
        return Ok(false);
    }
    let Some((fact, _)) = validate(m, &uuid, &from, &to) else {
        return Ok(false);
    };
    if trust::direct_rejection(c, hub, &uuid, fact)?.is_some() {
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
    auth: RouteReadAuth<'_>,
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
    if !is_wire_protected(m) {
        let waiting: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM route_pending WHERE id=?1
                UNION ALL SELECT 1 FROM route_retired WHERE id=?1
                UNION ALL SELECT 1 FROM route_removed WHERE id=?1)",
            [&e.id],
            |r| r.get(0),
        )?;
        return Ok(if old.is_none() && !waiting {
            Admission::Legacy
        } else {
            Admission::Skip
        });
    }
    // Run structural, collision, and tombstone checks BEFORE authorization or
    // deferral so malformed/colliding/removed envelopes never park in route_pending.
    if exists && old.is_none() && e.from == me && store_legs::sent_as(c, &e.id, hub, m.content_digest.as_deref())? {
        return Ok(Admission::Ours);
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
    let digest = m.content_digest.as_deref().unwrap();
    if old
        .as_ref()
        .is_some_and(|(sender, recipient, hash, _, _, _)| {
            sender != &e.from || recipient != &e.to || hash != digest
        })
    {
        return Ok(Admission::Skip);
    }
    let local = local_uuid(c, hub)?;
    if let Some(u) = local.as_deref() {
        if c.query_row(
            "SELECT EXISTS(SELECT 1 FROM route_removed WHERE id=? AND uuid=? AND hub IN ('',?))",
            params![e.id, u, hub],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(Admission::Skip);
        }
    }
    if store_unsend::taken_back(c, hub, me, m)? {
        return Ok(Admission::Skip);
    }
    // Authorization gate: zero production `!requires_pin` bypass.
    let RouteReadAuth::Authorized { uuid: auth_uuid } = auth else {
        return Ok(Admission::Pending);
    };
    let Some(uuid) = local.filter(|u| u == auth_uuid) else {
        return Ok(Admission::Pending);
    };
    if !trust::enrolled(c, hub, &uuid)? {
        return Ok(Admission::Pending);
    }
    let (Some(from), Some(to)) = (owner(c, hub, &e.from)?, owner(c, hub, &e.to)?) else {
        return Ok(Admission::Pending);
    };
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

pub(super) fn read_grant_db_valid_tx(
    c: &Connection,
    hub: &str,
    uuid: &str,
    account: &str,
) -> Sql<bool> {
    let saved: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM hubs WHERE url=?1)
            AND EXISTS(SELECT 1 FROM meta WHERE key='identity.address' AND value=?2)
            AND NOT EXISTS(SELECT 1 FROM meta WHERE key=?3 AND value='yes')",
        params![hub, account, store_hub_enabled::disabled_key(hub)],
        |r| r.get(0),
    )?;
    if !saved {
        return Ok(false);
    }
    if local_uuid(c, hub)?.as_deref() != Some(uuid) {
        return Ok(false);
    }
    trust::enrolled(c, hub, uuid)
}

impl Store {
    pub(crate) fn read_grant_db_valid(
        &self,
        hub: &str,
        uuid: &str,
        account: &str,
    ) -> Result<bool> {
        self.with(|c| read_grant_db_valid_tx(c, hub, uuid, account))
    }

    /// Atomically observe `/healthz` signing keys (persisting rotations or
    /// suspensions) and verify DB-side `ReadGrant` eligibility in one TX.
    pub(crate) fn observe_and_verify_read_grant(
        &self,
        hub: &str,
        uuid: &str,
        account: &str,
        health: &crate::hub::Health,
    ) -> Result<(RouteKeyObservation, bool)> {
        self.with(|c| {
            let tx = c.transaction()?;
            let obs = trust::observe_route_keys_in_tx(&tx, hub, health)?;
            let valid = obs.verified && read_grant_db_valid_tx(&tx, hub, uuid, account)?;
            tx.commit()?;
            Ok((obs, valid))
        })
    }

    /// Execute `f` inside one SQLite transaction ONLY if the hub is saved,
    /// enabled, matches `account` and `uuid`, and is currently enrolled
    /// (`confirmed=1 AND suspended=0`). Returns `Ok(None)` without committing
    /// when DB-side authorization fails.
    pub(crate) fn commit_authorized_tx<T>(
        &self,
        hub: &str,
        uuid: &str,
        account: &str,
        f: impl FnOnce(&mut rusqlite::Transaction<'_>) -> Sql<T>,
    ) -> Result<Option<T>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            if !read_grant_db_valid_tx(&tx, hub, uuid, account)? {
                return Ok(None);
            }
            let out = f(&mut tx)?;
            tx.commit()?;
            Ok(Some(out))
        })
    }

    /// Confirm the freshly probed signing history before dispatching a
    /// routed deletion. An observed key must never enable an unpinned hub.
    /// Returns `(ok, observation)` so callers can clear cross-alias grants on
    /// suspension and emit a hub refresh event on trust change.
    pub(crate) fn confirm_delete_status(
        &self,
        hub: &str,
        id: &str,
        expected: &str,
        health: &crate::hub::Health,
    ) -> Result<(bool, RouteKeyObservation)> {
        let obs = self.observe_route_keys_status(hub, health)?;
        let ok = obs.verified
            && health.ok
            && !health.door_redacted
            && health.supports("delete")
            && health.supports(crate::engine::RETAINED_COPY_READS_V1)
            && health.hub_id.as_deref() == Some(expected)
            && self.delete_instance(hub, id)?.as_deref() == Some(expected);
        Ok((ok, obs))
    }

    /// None is ordinary legacy mail. Empty means routed without proof.
    pub(crate) fn delete_instance(&self, hub: &str, id: &str) -> Result<Option<String>> {
        self.with(|c| {
            let instance: Option<String> = c
                .query_row(
                    "SELECT COALESCE(c.uuid,'') FROM routed_mail r
             LEFT JOIN route_copies c ON c.id=r.id AND c.hub=? AND c.uuid=
                (SELECT value FROM meta WHERE key='hub.hub_id.' || c.hub)
             WHERE r.id=?",
                    [hub, id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(uuid) = instance.as_deref() {
                if !trust::enrolled(c, hub, uuid)? {
                    return Ok(Some(String::new()));
                }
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

    pub(crate) fn owed_deliveries_tx(
        c: &Connection,
        hub: &str,
        auth: RouteReadAuth<'_>,
    ) -> Sql<Vec<Ack>> {
        let RouteReadAuth::Authorized { uuid } = auth else {
            return Ok(vec![]);
        };
        if local_uuid(c, hub)?.as_deref() != Some(uuid) || !trust::enrolled(c, hub, uuid)? {
            return Ok(vec![]);
        }
        let mut st = c.prepare(
            "SELECT c.id,c.ack_at,c.ack_rr FROM route_copies c
            JOIN message_hubs h USING(id,hub)
            JOIN meta u ON u.key='hub.hub_id.'||c.hub AND u.value=c.uuid
            WHERE c.hub=?1 AND c.uuid=?2 AND c.ack_at IS NOT NULL AND c.ack_sent=0 ORDER BY c.id LIMIT 64",
        )?;
        let rows = st.query_map(params![hub, uuid], |r| {
            Ok((r.get(0)?, "delivered", r.get(1)?, r.get(2)?))
        })?;
        rows.collect()
    }

    #[cfg(test)]
    pub(crate) fn owed_deliveries(&self, hub: &str) -> Result<Vec<Ack>> {
        self.with(|c| {
            let Some(uuid) = local_uuid(c, hub)? else {
                return Ok(vec![]);
            };
            Self::owed_deliveries_tx(c, hub, RouteReadAuth::Authorized { uuid: &uuid })
        })
    }

    pub(crate) fn finish_deliveries_tx(
        tx: &Connection,
        hub: &str,
        uuid: &str,
        items: &[Ack],
    ) -> Sql<()> {
        for (id, _, at, _) in items {
            tx.execute(
                "UPDATE route_copies SET ack_sent=1 WHERE id=? AND hub=? AND uuid=? AND ack_at=?",
                params![id, hub, uuid, at],
            )?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn finish_deliveries(&self, hub: &str, items: &[Ack]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(uuid) = local_uuid(&tx, hub)? else {
                return Ok(());
            };
            if !trust::enrolled(&tx, hub, &uuid)? {
                return Ok(());
            }
            Self::finish_deliveries_tx(&tx, hub, &uuid, items)?;
            tx.commit()
        })
    }

    /// Atomically inspect message/route provenance and remove one synced copy.
    /// Under `Unauthorized`, never mutates `route_pending`, `route_removed`,
    /// `routed_mail`, `route_copies`, or protected `unread_members`; refuses any
    /// protected/route-table ID or unknown ID on a pin-required hub without
    /// writing tombstones or leaking UI events (Option B: no replay metadata).
    pub(crate) fn remove_synced_copy_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        id: &str,
        from: Option<&str>,
        auth: RouteReadAuth<'_>,
    ) -> Sql<RemoveCopyOutcome> {
        let sp = tx.savepoint()?;
        let routed: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?)",
            [id],
            |r| r.get(0),
        )?;
        let pending: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM route_pending WHERE id=?)",
            [id],
            |r| r.get(0),
        )?;
        let retired: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM route_retired WHERE id=?)",
            [id],
            |r| r.get(0),
        )?;
        let removed_tbl: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM route_removed WHERE id=?)",
            [id],
            |r| r.get(0),
        )?;
        let protected_unread: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM unread_members WHERE id=?1 AND digest IS NOT NULL)
                OR EXISTS(SELECT 1 FROM history_marks WHERE listed_id=?1 AND member_preview IS NOT NULL)",
            [id],
            |r| r.get(0),
        )?;
        let msg_row: Option<RemovedMsg> = sp
            .query_row(
                "SELECT peer, outgoing, seen, length(CAST(body AS BLOB)),
                    EXISTS(SELECT 1 FROM attachments WHERE message_id=messages.id)
                 FROM messages WHERE id=?",
                [id],
                |r| {
                    let body_len: i64 = r.get(3)?;
                    let has_att: bool = r.get(4)?;
                    Ok(RemovedMsg {
                        peer: r.get(0)?,
                        outgoing: r.get(1)?,
                        seen: r.get(2)?,
                        has_heavy_work: has_att
                            || (body_len.max(0) as u64) > crate::engine::BODY_INLINE_MAX,
                    })
                },
            )
            .optional()?;
        let uuid = local_uuid(&sp, hub)?;
        // A hub names the sender only of what somebody else sent us. Under the ID of our own
        // message, or of another person's, that is a different message.
        let foreign = msg_row.as_ref().is_some_and(|m| from.is_some_and(|f| m.outgoing || crate::chat::contact(&m.peer) != f));

        match auth {
            RouteReadAuth::Unauthorized => {
                if routed || pending || retired || removed_tbl || protected_unread {
                    return Ok(RemoveCopyOutcome::UnauthorizedRefused);
                }
                if let Some(removed_row) = msg_row {
                    if foreign || store_unsend::read_elsewhere(&sp, hub, id)? {
                        sp.commit()?;
                        return Ok(RemoveCopyOutcome::SiblingSurvived { peer: Some(removed_row.peer) });
                    }
                    let lids = attachment_ids(&sp, "a.message_id=?", id)?;
                    sp.execute("DELETE FROM messages WHERE id=?", [id])?;
                    sp.commit()?;
                    return Ok(RemoveCopyOutcome::Removed {
                        local_attachment_ids: lids,
                        removed_row: Some(removed_row),
                        was_routed: false,
                    });
                }
                let instance = uuid.as_deref().unwrap_or_default();
                if trust::requires_pin(&sp, hub, instance)? {
                    return Ok(RemoveCopyOutcome::UnauthorizedRefused);
                }
                Ok(RemoveCopyOutcome::NoOp)
            }
            RouteReadAuth::Authorized { uuid: auth_uuid } => {
                if uuid.as_deref() != Some(auth_uuid) || !trust::enrolled(&sp, hub, auth_uuid)? {
                    return Ok(RemoveCopyOutcome::UnauthorizedRefused);
                }
                if !routed && msg_row.is_some() && !foreign {
                    let ours = msg_row.as_ref().is_some_and(|m| m.outgoing);
                    if ours && store_unsend::read_elsewhere(&sp, hub, id)? {
                        sp.commit()?;
                        return Ok(RemoveCopyOutcome::SiblingSurvived { peer: msg_row.map(|m| m.peer) });
                    }
                    if ours {
                        sp.execute("INSERT OR IGNORE INTO route_removed(id,uuid,hub) VALUES(?,?,'')", [id, auth_uuid])?;
                    }
                    let lids = attachment_ids(&sp, "a.message_id=?", id)?;
                    sp.execute("DELETE FROM messages WHERE id=?", [id])?;
                    sp.commit()?;
                    return Ok(RemoveCopyOutcome::Removed {
                        local_attachment_ids: lids,
                        removed_row: msg_row,
                        was_routed: false,
                    });
                }
                sp.execute(
                    "DELETE FROM route_pending WHERE id=? AND hub=? AND (uuid='' OR uuid=?)",
                    [id, hub, auth_uuid],
                )?;
                sp.execute(
                    "INSERT INTO route_removed(id,uuid,hub,sender) VALUES(?1,?2,'',?3)
                     ON CONFLICT(id,uuid,hub) DO UPDATE SET sender=coalesce(sender,excluded.sender)",
                    params![id, auth_uuid, from],
                )?;
                if foreign {
                    sp.commit()?;
                    return Ok(RemoveCopyOutcome::SiblingSurvived { peer: msg_row.map(|m| m.peer) });
                }
                if routed {
                    // unsent, and nobody has read it: every hub's copy goes
                    let unsent: bool = sp.query_row(
                        "SELECT EXISTS(SELECT 1 FROM routed_mail r JOIN messages m USING(id) WHERE r.id=?1 AND CASE WHEN m.outgoing=1
                            THEN m.state<>'read' AND m.read_at IS NULL ELSE r.sender=?2 AND m.seen=0 AND r.read_kind IS NULL END)",
                        params![id, from],
                        |r| r.get(0),
                    )?;
                    if unsent {
                        sp.execute("DELETE FROM route_pending WHERE id=?", [id])?;
                        let lids = attachment_ids(&sp, "a.message_id=?", id)?;
                        sp.execute("DELETE FROM messages WHERE id=?", [id])?;
                        sp.commit()?;
                        return Ok(RemoveCopyOutcome::Removed { local_attachment_ids: lids, removed_row: msg_row, was_routed: true });
                    }
                    let removed = sp.execute(
                        "DELETE FROM message_hubs WHERE id=?1 AND hub IN (SELECT hub FROM route_copies WHERE id=?1 AND uuid=?2)",
                        params![id, auth_uuid],
                    )?;
                    if removed == 0 {
                        sp.commit()?;
                        return Ok(RemoveCopyOutcome::SiblingSurvived {
                            peer: msg_row.map(|m| m.peer),
                        });
                    }
                    let other: Option<(String, String)> = sp
                        .query_row(
                            "SELECT h.hub,c.locators FROM message_hubs h JOIN route_copies c USING(id,hub)
                             WHERE h.id=? ORDER BY h.hub LIMIT 1",
                            [id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    if let Some((next, files)) = other {
                        sp.execute(
                            "UPDATE messages SET hub=? WHERE id=? AND hub NOT IN (SELECT hub FROM message_hubs WHERE id=?)",
                            params![next, id, id],
                        )?;
                        let files: Vec<AttachmentMeta> =
                            serde_json::from_str(&files).map_err(|_| rusqlite::Error::InvalidQuery)?;
                        for (i, a) in files.iter().enumerate() {
                            sp.execute(
                                "UPDATE attachments SET hub=?,hub_id=? WHERE message_id=? AND position=?
                                 AND hub NOT IN (SELECT hub FROM message_hubs WHERE id=?)",
                                params![next, a.id, id, i as i64, id],
                            )?;
                        }
                        sp.commit()?;
                        return Ok(RemoveCopyOutcome::SiblingSurvived {
                            peer: msg_row.map(|m| m.peer),
                        });
                    }
                    let lids = attachment_ids(&sp, "a.message_id=?", id)?;
                    sp.execute("DELETE FROM messages WHERE id=?", [id])?;
                    sp.commit()?;
                    return Ok(RemoveCopyOutcome::Removed {
                        local_attachment_ids: lids,
                        removed_row: msg_row,
                        was_routed: true,
                    });
                }
                sp.commit()?;
                Ok(RemoveCopyOutcome::NoOp)
            }
        }
    }

    pub(crate) fn remove_synced_copy_with_auth(
        &self,
        hub: &str,
        id: &str,
        from: Option<&str>,
        auth: RouteReadAuth<'_>,
    ) -> Result<RemoveCopyOutcome> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::remove_synced_copy_tx(&mut tx, hub, id, from, auth)?;
            tx.commit()?;
            Ok(out)
        })
    }

    #[cfg(test)]
    pub(crate) fn remove_synced_copy(&self, hub: &str, id: &str) -> Result<Option<Vec<String>>> {
        self.take_back_synced_copy(hub, id, None)
    }

    #[cfg(test)]
    pub(crate) fn take_back_synced_copy(&self, hub: &str, id: &str, from: Option<&str>) -> Result<Option<Vec<String>>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let uuid = local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => RouteReadAuth::Authorized { uuid: u },
                None => RouteReadAuth::Unauthorized,
            };
            let out = Self::remove_synced_copy_tx(&mut tx, hub, id, from, auth)?;
            tx.commit()?;
            Ok(match out {
                RemoveCopyOutcome::Removed {
                    local_attachment_ids,
                    ..
                } => Some(local_attachment_ids),
                _ => None,
            })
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

    pub(crate) fn owed_route_reads_tx(
        c: &Connection,
        hub: &str,
        private: bool,
        auth: RouteReadAuth<'_>,
    ) -> Sql<Vec<(String, &'static str, String)>> {
        let RouteReadAuth::Authorized { uuid } = auth else {
            return Ok(vec![]);
        };
        if local_uuid(c, hub)?.as_deref() != Some(uuid) || !trust::enrolled(c, hub, uuid)? {
            return Ok(vec![]);
        }
        let mut st = c.prepare(
            "SELECT c.id,r.read_kind,r.read_time FROM route_copies c
            JOIN routed_mail r USING(id) JOIN message_hubs h USING(id,hub)
            JOIN meta u ON u.key='hub.hub_id.'||c.hub AND u.value=c.uuid
            WHERE c.hub=?1 AND c.uuid=?2 AND c.read_sent=0 AND c.public_read IS NULL AND c.private_seen IS NULL
            AND (r.read_kind='read' OR (?3 AND r.read_kind='seen')) ORDER BY c.id LIMIT 64",
        )?;
        let rows = st.query_map(params![hub, uuid, private], |r| {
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
    }

    #[cfg(test)]
    pub(crate) fn owed_route_reads(
        &self,
        hub: &str,
        private: bool,
    ) -> Result<Vec<(String, &'static str, String)>> {
        self.with(|c| {
            let Some(uuid) = local_uuid(c, hub)? else {
                return Ok(vec![]);
            };
            Self::owed_route_reads_tx(c, hub, private, RouteReadAuth::Authorized { uuid: &uuid })
        })
    }

    pub(crate) fn finish_route_reads_tx(
        tx: &Connection,
        hub: &str,
        uuid: &str,
        items: &[(String, &str, String)],
    ) -> Sql<()> {
        for (id, _, _) in items {
            tx.execute(
                "UPDATE route_copies SET read_sent=1 WHERE id=? AND hub=? AND uuid=?",
                params![id, hub, uuid],
            )?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn finish_route_reads(
        &self,
        hub: &str,
        items: &[(String, &str, String)],
    ) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(uuid) = local_uuid(&tx, hub)? else {
                return Ok(());
            };
            if !trust::enrolled(&tx, hub, &uuid)? {
                return Ok(());
            }
            Self::finish_route_reads_tx(&tx, hub, &uuid, items)?;
            tx.commit()
        })
    }
}

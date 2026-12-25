//! A scan is private staging, never a source of delivery or read authority.
//! The last complete projection remains visible until one transaction swaps it.
use super::*;
#[cfg(test)]
#[path = "membership_tests.rs"]
mod tests;
use rusqlite::Result as Sql;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

pub(crate) struct Membership {
    pub peer: String,
    scope: Value,
    identity: String,
    ticket: String,
    device: String,
    water: Option<(i64, i64)>,
    after: Option<String>,
    cursors: HashSet<String>,
    rows: BTreeMap<String, Option<String>>,
    pages: usize,
    complete: bool,
}

fn decimal(v: &Value) -> Option<i64> {
    let s = v.as_str()?;
    let n = s.parse::<i64>().ok()?;
    (n >= 0 && n.to_string() == s).then_some(n)
}

impl Membership {
    pub fn request(&self) -> Value {
        let mut q = self.scope.clone();
        q["after"] = json!(self.after);
        q["limit"] = json!(200);
        q
    }

    // Any error discards the entire scan. Each page is requested exactly once.
    pub fn push(&mut self, page: Value) -> Option<bool> {
        if self.complete || self.pages >= 25 {
            return None;
        }
        let scope = self.scope.as_object()?;
        if page.as_object()?.len() != scope.len() + 5
            || scope.iter().any(|(k, v)| page.get(k) != Some(v))
        {
            return None;
        }
        let water = (
            decimal(&page["mail_seq"])?,
            decimal(&page["retention_epoch"])?,
        );
        if self.water.replace(water).is_some_and(|w| w != water) {
            return None;
        }
        let routed = page["routed"].as_array()?;
        let legacy = page["legacy_ids"].as_array()?;
        let count = routed.len() + legacy.len();
        if count > 200 || count + self.rows.len() > 5000 {
            return None;
        }
        for row in routed {
            let id = row["id"].as_str()?;
            let digest = row["content_digest"].as_str()?;
            if row.as_object()?.len() != 2
                || !orgtree_mailhub_routing::wire::valid_route_id(id)
                || !crate::pictures::valid_owner(digest)
                || self.rows.insert(id.into(), Some(digest.into())).is_some()
            {
                return None;
            }
        }
        for row in legacy {
            let id = row.as_str()?;
            if id.is_empty() || id.contains('\0') || self.rows.insert(id.into(), None).is_some() {
                return None;
            }
        }
        self.pages += 1;
        match page.get("after")? {
            Value::Null => self.complete = true,
            Value::String(v)
                if count > 0
                    && !v.is_empty()
                    && v.len() <= 2048
                    && self.cursors.insert(v.clone()) =>
            {
                self.after = Some(v.clone())
            }
            _ => return None,
        }
        Some(self.complete)
    }
}

fn scope(c: &Connection, hub: &str, me: &str, peer: &str) -> Sql<Option<(Value, String)>> {
    let contact = crate::chat::contact(peer);
    let (Some(uuid), Some(from), Some(to)) = (
        store_routes::local_uuid(c, hub)?,
        store_routes::owner(c, hub, contact)?,
        store_routes::owner(c, hub, me)?,
    ) else {
        return Ok(None);
    };
    if !store_routes::trust::enrolled(c, hub, &uuid)?
        || !crate::pictures::valid_owner(&from)
        || !crate::pictures::valid_owner(&to)
    {
        return Ok(None);
    }
    let cursor: Option<String> = c
        .query_row(
            "SELECT value FROM meta WHERE key=?",
            [cursor_key(hub)],
            |r| r.get(0),
        )
        .optional()?;
    let Some(cursor) = cursor.filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let name = crate::chat::thread(peer);
    let (reference, incarnation) = if let Some(t) = name {
        let id:Option<String>=c.query_row("SELECT id FROM threads WHERE hub=? AND contact=? AND thread=? AND peer_owner=? AND stale=0",
            params![hub,contact,t,from],|r|r.get(0)).optional()?;
        let Some(of) = store_threads::of(c, contact, t)?.filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        if !decimal(&json!(id)).is_some_and(|n| n > 0) {
            return Ok(None);
        }
        (id, Some(of))
    } else {
        (None, None)
    };
    Ok(Some((
        json!({"hub_id":uuid,"slug":me,"to_owner":to,"with":contact,"from_owner":from,
        "thread":name,"thread_ref":reference,"sync_cursor":cursor}),
        json!([me, to, from, peer, incarnation]).to_string(),
    )))
}

pub(super) fn restore_preview_scopes(c: &Connection) -> Sql<()> {
    let rows = {
        let mut q=c.prepare("SELECT hub,peer,listed_id,member_preview FROM history_marks WHERE member_preview IS NOT NULL")?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        rows.collect::<Sql<Vec<_>>>()?
    };
    for (hub, peer, id, digest) in rows {
        // Migration/startup fails closed without a live ReadGrant.
        let scope = store_routes::preview_scope(
            c,
            &hub,
            &peer,
            &id,
            &digest,
            store_routes::RouteReadAuth::Unauthorized,
        )?;
        c.execute(
            "UPDATE history_marks SET preview_scope=? WHERE hub=? AND peer=?",
            params![scope, hub, peer],
        )?;
    }
    Ok(())
}

// Incomplete identity stays local to this pending envelope. Only proven
// identities enter the ledger consulted by other holders and admission.
pub(super) fn see_previews(c: &Connection, peer: &str) -> Sql<()> {
    c.execute("INSERT OR IGNORE INTO membership_reads(id,identity_key,digest)
        SELECT listed_id,json_extract(preview_scope,'$.identity'),member_preview
        FROM history_marks WHERE peer=? AND member_preview IS NOT NULL AND preview_scope IS NOT NULL",[peer])?;
    c.execute("UPDATE route_pending SET preview_seen=1 WHERE (hub,id,digest) IN
        (SELECT hub,listed_id,member_preview FROM history_marks WHERE peer=? AND member_preview IS NOT NULL)",[peer])?;
    Ok(())
}

pub(super) fn detach(c: &Connection, hub: &str) -> Sql<()> {
    c.execute("UPDATE history_marks SET member_status='detached',member_ticket=NULL,member_preview=NULL
        WHERE hub=? AND (member_scope IS NOT NULL OR member_ticket IS NOT NULL OR member_preview IS NOT NULL)",[hub])?;
    Ok(())
}

// Called in the roster write transaction, after the complete replacement,
// never in the temporary gap between deleting and reinserting identical rows.
pub(super) fn check_roster(c: &Connection, hub: &str) -> Sql<()> {
    c.execute("UPDATE history_marks SET member_status='detached',member_preview=NULL
        WHERE hub=? AND coalesce(member_scope,preview_scope) IS NOT NULL AND (
        NOT EXISTS(SELECT 1 FROM roster r JOIN meta m ON m.key='picture.peer.'||r.hub||char(10)||r.address
            WHERE r.hub=history_marks.hub AND r.address=json_extract(json_extract(coalesce(member_scope,preview_scope),'$.identity'),'$[0]')
            AND m.value=json_extract(json_extract(coalesce(member_scope,preview_scope),'$.identity'),'$[1]'))
        OR NOT EXISTS(SELECT 1 FROM roster r JOIN meta m ON m.key='picture.peer.'||r.hub||char(10)||r.address
            WHERE r.hub=history_marks.hub AND r.address=substr(history_marks.peer,1,instr(history_marks.peer||'/','/')-1)
            AND m.value=json_extract(json_extract(coalesce(member_scope,preview_scope),'$.identity'),'$[2]')))",[hub])?;
    Ok(())
}

impl Store {
    pub(crate) fn membership_session(&self, hub: &str, enabled: bool) -> Result<()> {
        self.with(|c| {
            if !enabled {
                // A list preview exists even on a hub that has never
                // supported snapshots. Only detach actual snapshot state.
                // The capability controls only snapshot authority. The
                // ordinary list still owns its pending preview. Identity
                // changes instead clear both in their write transaction.
                c.execute(
                    "UPDATE history_marks SET member_status='detached',member_ticket=NULL
                    WHERE hub=? AND (member_scope IS NOT NULL OR member_ticket IS NOT NULL)",
                    [hub],
                )?;
                return Ok(());
            }
            c.execute(
                "UPDATE history_marks SET member_ticket=NULL,member_due=0 WHERE hub=?",
                [hub],
            )?;
            Ok(())
        })
    }

    pub(crate) fn begin_membership_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        device: &str,
        now: u64,
    ) -> Sql<Option<Membership>> {
        let peer: Option<String> = tx
            .query_row(
                "SELECT peer FROM history_marks
            WHERE hub=? AND (old_unread>0 OR member_preview IS NOT NULL) AND member_due<=? ORDER BY member_due,peer LIMIT 1",
                params![hub, now],
                |r| r.get(0),
            )
            .optional()?;
        let Some(peer) = peer else { return Ok(None) };
        let ticket = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "UPDATE history_marks SET member_ticket=?,member_due=?,member_status=CASE WHEN member_status='detached' THEN 'detached' ELSE 'incomplete' END
            WHERE hub=? AND peer=?",
            params![ticket, now + 120_000, hub, peer],
        )?;
        let binding = scope(tx, hub, me, &peer)?;
        // Retain the estimate across a new cursor, never across a
        // replacement account, hub instance or thread occurrence.
        let previous: Option<String> = tx.query_row(
            "SELECT member_scope FROM history_marks WHERE hub=? AND peer=?",
            [hub, &peer],
            |r| r.get(0),
        )?;
        if previous.is_some() && binding.is_none() {
            tx.execute(
                "UPDATE history_marks SET member_status='detached',member_preview=NULL WHERE hub=? AND peer=?",
                [hub, &peer],
            )?;
        }
        if let (Some(raw), Some((scope, identity))) = (previous, binding.as_ref()) {
            let old: Value = serde_json::from_str(&raw).unwrap_or_default();
            if old["identity"] != *identity
                || old["hub_id"] != scope["hub_id"]
                || old["thread_ref"] != scope["thread_ref"]
            {
                tx.execute(
                    "UPDATE history_marks SET member_status='detached',member_preview=NULL WHERE hub=? AND peer=?",
                    [hub, &peer],
                )?;
                tx.execute(
                    "UPDATE history_marks SET member_ticket=?,member_due=? WHERE hub=? AND peer=?",
                    params![ticket, now + 120_000, hub, peer],
                )?;
            }
        }
        Ok(binding.map(|(scope, identity)| Membership {
            peer,
            scope,
            identity,
            ticket,
            device: device.into(),
            water: None,
            after: None,
            cursors: HashSet::new(),
            rows: BTreeMap::new(),
            pages: 0,
            complete: false,
        }))
    }

    #[cfg(test)]
    pub(crate) fn begin_membership(
        &self,
        hub: &str,
        me: &str,
        device: &str,
        now: u64,
    ) -> Result<Option<Membership>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::begin_membership_tx(&mut tx, hub, me, device, now)?;
            tx.commit()?;
            Ok(out)
        })
    }

    pub(crate) fn membership_current(
        &self,
        hub: &str,
        me: &str,
        device: &str,
        scan: &Membership,
    ) -> Result<bool> {
        self.with(|c| current(c, hub, me, device, scan))
    }

    pub(crate) fn publish_membership_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        device: &str,
        scan: &Membership,
        auth_uuid: &str,
    ) -> Sql<bool> {
        let sp = tx.savepoint()?;
        if !scan.complete
            || scan.scope["hub_id"].as_str() != Some(auth_uuid)
            || !current(&sp, hub, me, device, scan)?
        {
            return Ok(false);
        }
        let Some((seq, epoch)) = scan.water else {
            return Ok(false);
        };
        let peer = &scan.peer;
        let mut legacy = false;
        for (id, digest) in &scan.rows {
            if let Some(d) = digest {
                // Keep the original on collision, never convert a disputed
                // digest to an ordinary legacy contribution.
                let conflict: bool = sp.query_row(
                    "SELECT EXISTS(SELECT 1 FROM unread_members
                    WHERE id=?2 AND (peer<>?1 OR digest IS NULL OR digest<>?3 OR identity_key<>?4))
                    OR EXISTS(SELECT 1 FROM routed_mail WHERE id=?2 AND (digest<>?3 OR sender<>?5 OR recipient<>?6
                        OR thread_of<>coalesce(json_extract(?4,'$[4]'),'')))
                    OR EXISTS(SELECT 1 FROM messages WHERE id=?2 AND NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=?2))",
                    params![peer, id, d, scan.identity, crate::chat::contact(peer), me],
                    |r| r.get(0),
                )?;
                if conflict {
                    return Ok(false);
                }
            } else {
                legacy = true;
                if sp.query_row(
                    "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1) OR EXISTS(
                    SELECT 1 FROM unread_members WHERE id=?1 AND digest IS NOT NULL)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )? {
                    return Ok(false);
                }
            }
        }
        // Refresh an estimate's original evidence after a late pin or
        // roster. Omission at this watermark removes only that estimate.
        // It is neither a read nor proof that anyone else withdrew it.
        let preview: Option<(String, String)> = sp
            .query_row(
                "SELECT listed_id,member_preview FROM history_marks
                 WHERE hub=? AND peer=? AND member_preview IS NOT NULL",
                [hub, peer],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, digest)) = preview {
            match scan.rows.get(&id) {
                Some(Some(d)) if d == &digest => {
                    let binding = store_routes::preview_scope(
                        &sp,
                        hub,
                        peer,
                        &id,
                        &digest,
                        store_routes::RouteReadAuth::Authorized { uuid: auth_uuid },
                    )?;
                    sp.execute(
                        "UPDATE history_marks SET preview_scope=? WHERE hub=? AND peer=?",
                        params![binding, hub, peer],
                    )?;
                }
                Some(_) => return Ok(false), // the same ID with contradictory evidence
                None => {
                    sp.execute(
                        "UPDATE history_marks SET member_preview=NULL WHERE hub=? AND peer=?",
                        [hub, peer],
                    )?;
                }
            }
        }
        let mut cleared = HashSet::new();
        {
            let mut st = sp.prepare(
                "SELECT id,identity_key FROM unread_members WHERE hub=? AND peer=? AND cleared=1",
            )?;
            for pair in st.query_map([hub, peer], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                cleared.insert(pair?);
            }
        }
        sp.execute(
            "DELETE FROM unread_members WHERE hub=? AND peer=?",
            [hub, peer],
        )?;
        {
            let mut insert = sp.prepare(
                "INSERT INTO unread_members(hub,peer,id,identity_key,digest,cleared) VALUES(?,?,?,?,?,?)",
            )?;
            for (id, digest) in &scan.rows {
                let key = if digest.is_some() {
                    scan.identity.clone()
                } else {
                    json!([hub, scan.scope["hub_id"], scan.identity]).to_string()
                };
                let seen = cleared.contains(&(id.clone(), key.clone()));
                insert.execute(params![hub, peer, id, key, digest, seen])?;
            }
        }
        let status = if legacy { "provisional" } else { "exact" };
        sp.execute(
            "UPDATE history_marks SET member_ticket=NULL,member_scope=?,member_status=?,member_water=?
            WHERE hub=? AND peer=?",
            params![
                json!({"identity":scan.identity,"hub_id":scan.scope["hub_id"],"thread_ref":scan.scope["thread_ref"]}).to_string(),
                status,
                json!([seq, epoch]).to_string(),
                hub,
                peer
            ],
        )?;
        sp.commit()?;
        Ok(true)
    }

    #[cfg(test)]
    pub(crate) fn publish_membership(
        &self,
        hub: &str,
        me: &str,
        device: &str,
        scan: &Membership,
    ) -> Result<bool> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let Some(uuid) = store_routes::local_uuid(&tx, hub)? else {
                return Ok(false);
            };
            let ok = Self::publish_membership_tx(&mut tx, hub, me, device, scan, &uuid)?;
            tx.commit()?;
            Ok(ok)
        })
    }

    pub fn unread_coverage(&self, peer: &str) -> Result<String> {
        self.with(|c|c.query_row("SELECT CASE WHEN count(*)=0 THEN 'exact'
            WHEN max(member_preview IS NOT NULL OR member_status IN ('incomplete','detached')) THEN 'incomplete'
            WHEN count(member_scope)=0 AND EXISTS(
               SELECT 1 FROM messages l INDEXED BY messages_unread JOIN routed_mail r USING(id) JOIN message_hubs h USING(id)
               JOIN history_marks m ON m.peer=l.peer AND m.hub<>h.hub AND m.old_unread>0
               WHERE l.peer=?1 AND l.outgoing=0 AND l.seen=0) THEN 'provisional'
            WHEN count(member_scope)=0 THEN 'legacy'
            WHEN count(*)=1 AND (SELECT count(*) FROM hubs)=1 THEN 'exact'
            WHEN count(member_scope)<count(*) OR EXISTS(SELECT 1 FROM unread_members u JOIN history_marks h USING(hub,peer)
              WHERE u.peer=?1 AND u.digest IS NULL AND h.old_unread>0 AND u.cleared=0 AND NOT EXISTS(
              SELECT 1 FROM message_hubs x WHERE x.id=u.id AND x.hub=u.hub)) THEN 'provisional'
            ELSE 'exact' END FROM history_marks WHERE peer=?1 AND (old_unread>0 OR member_preview IS NOT NULL)",[peer],|r|r.get(0)))
    }
}

fn current(c: &Connection, hub: &str, me: &str, device: &str, scan: &Membership) -> Sql<bool> {
    if device != scan.device
        || !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM history_marks WHERE hub=? AND peer=? AND member_ticket=?)",
            params![hub, scan.peer, scan.ticket],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok(false);
    }
    Ok(scope(c, hub, me, &scan.peer)?.is_some_and(|(v, k)| v == scan.scope && k == scan.identity))
}

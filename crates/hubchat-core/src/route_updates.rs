//! Route metadata advances independently of mail, scoped to an enrolled
//! endpoint, account incarnation and device. Reset scans use keyset pages.
use super::*;
use orgtree_mailhub_routing::{settlement::Manifest, wire::valid_route_id};
use serde_json::json;
use std::{collections::BTreeMap, num::NonZeroU64};

fn index(m: &Value, field: &str) -> Option<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    if field == "outcomes" && m.get(field).is_none() {
        return Some(out);
    }
    for row in m[field].as_array()? {
        let uuid = row["hub_id"].as_str()?;
        if !uuid::Uuid::parse_str(uuid).is_ok_and(|u| u.to_string() == uuid)
            || out.insert(uuid.to_owned(), row.clone()).is_some()
        {
            return None;
        }
    }
    Some(out)
}

/// A carried seal describes only this holder's report. It cannot grant
/// cancellation authority, introduce a locator, or suppress direct evidence.
pub(in crate::store) fn merge(old: &Value, next: &Value) -> Option<Value> {
    let a = NonZeroU64::new(generation(&old["generation"])?)?;
    let b = NonZeroU64::new(generation(&next["generation"])?)?;
    let known = index(old, "facts")?;
    let mut incoming = index(next, "facts")?;
    let seal = next["settled"].as_bool()?;
    for (uuid, f) in &known {
        if incoming.get(uuid).is_some_and(|x| x != f) || seal && !incoming.contains_key(uuid) {
            return None;
        }
        incoming.insert(uuid.clone(), f.clone());
    }
    Manifest {
        generation: a,
        sealed: old["settled"].as_bool()?.then_some(&known),
    }
    .publish(b, &incoming, seal, false)
    .ok()?;
    let mut outcomes = index(old, "outcomes")?;
    for (uuid, row) in index(next, "outcomes")? {
        let state = row["state"].as_str()?;
        if !incoming.contains_key(&uuid) || !matches!(state, "cancelled" | "refused" | "pending") {
            return None;
        }
        if let Some(prior) = outcomes.get(&uuid) {
            let previous = prior["state"].as_str()?;
            if previous != state && (previous == "cancelled" || previous == "refused" && a == b) {
                if state == "pending" {
                    continue;
                }
                return None;
            }
        }
        outcomes.insert(uuid, row);
    }
    let mut result = next.clone();
    result["facts"] = json!(incoming.into_values().collect::<Vec<_>>());
    if !outcomes.is_empty() {
        result["outcomes"] = json!(outcomes.into_values().collect::<Vec<_>>())
    }
    Some(result)
}

#[derive(PartialEq, Debug)]
pub(crate) struct RoutePage {
    hub: String,
    uuid: String,
    me: String,
    device: String,
    scope: String,
    token: String,
    cursor: String,
    high: Option<String>,
    through: String,
}
impl RoutePage {
    pub(crate) fn request(&self) -> Option<&str> {
        self.high.is_none().then_some(&self.cursor)
    }
    pub(crate) fn resetting(&self) -> bool {
        self.high.is_some()
    }
    fn current(&self, c: &Connection) -> Sql<bool> {
        Ok(read(c, &self.hub, &self.uuid, &self.me, &self.device)?.as_ref() == Some(self))
    }
    fn save(&self, c: &Connection, cursor: &str, high: Option<&str>, through: &str) -> Sql<()> {
        c.execute(
            "INSERT OR REPLACE INTO route_cursors(hub,scope,cursor,high_water,through_id)
            VALUES(?,?,?,?,?)",
            params![self.hub, self.scope, cursor, high, through],
        )?;
        Ok(())
    }
    fn apply(&self, c: &Connection, id: &str, m: &Value) -> Sql<Option<Option<String>>> {
        if !valid_route_id(id) {
            return Ok(None);
        }
        let row: Option<(String, String, String, String)> = c
            .query_row(
                "SELECT fact,manifest,sender,recipient FROM route_copies JOIN routed_mail USING(id)
              WHERE id=? AND hub=? AND uuid=? AND hidden=0",
                [id, &self.hub, &self.uuid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        // Missing local IDs arrive via ordinary envelopes. Never create mail here.
        let Some((fact, manifest, from, to)) = row else {
            return Ok(Some(None));
        };
        let own: Value = serde_json::from_str(&fact).unwrap_or_default();
        let role = if from == self.me {
            "from_owner"
        } else if to == self.me {
            "to_owner"
        } else {
            return Ok(Some(None));
        };
        if owner(c, &self.hub, &self.me)?.as_deref() != own[role].as_str() {
            return Ok(Some(None));
        }
        let Some(rows) = index(m, "facts") else {
            return Ok(None);
        };
        if rows.get(&self.uuid) != Some(&own)
            || !trust::verified(c, &own)?
            || rows.values().any(|f| {
                ["id", "from_owner", "to_owner", "content_digest"]
                    .iter()
                    .any(|k| f[*k] != own[*k])
            })
        {
            return Ok(None);
        }
        let old: Value = serde_json::from_str(&manifest).unwrap_or_default();
        // Stale and conflicting reports never replace a retained set.
        if let Some(updated) = merge(&old, m) {
            if updated != old {
                c.execute(
                    "UPDATE route_copies SET manifest=? WHERE id=? AND hub=?",
                    params![updated.to_string(), id, self.hub],
                )?;
                let peer: Option<String> = c
                    .query_row("SELECT peer FROM messages WHERE id=?", [id], |r| r.get(0))
                    .optional()?;
                return Ok(Some(peer));
            }
        }
        Ok(Some(None))
    }
}

fn read(c: &Connection, hub: &str, uuid: &str, me: &str, device: &str) -> Sql<Option<RoutePage>> {
    if !trust::enrolled(c, hub, uuid)? || local_uuid(c, hub)?.as_deref() != Some(uuid) {
        return Ok(None);
    }
    let Some(token) = owner(c, hub, me)?.filter(|t| crate::pictures::valid_owner(t)) else {
        return Ok(None);
    };
    let scope = json!([uuid, me, token, device]).to_string();
    let (cursor, high, through) = c
        .query_row(
            "SELECT cursor,high_water,through_id FROM route_cursors
        WHERE hub=? AND scope=?",
            [hub, &scope],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .unwrap_or_default();
    Ok(Some(RoutePage {
        hub: hub.into(),
        uuid: uuid.into(),
        me: me.into(),
        device: device.into(),
        scope,
        token,
        cursor,
        high,
        through,
    }))
}

impl Store {
    pub(crate) fn route_page(
        &self,
        hub: &str,
        uuid: &str,
        me: &str,
        device: &str,
    ) -> Result<Option<RoutePage>> {
        self.with(|c| read(c, hub, uuid, me, device))
    }

    pub(crate) fn apply_route_page_with_peers_tx(
        tx: &mut rusqlite::Transaction<'_>,
        p: &RoutePage,
        page: &Value,
    ) -> Sql<(bool, Vec<String>)> {
        let (Some(cursor), Some(more), Some(reset), Some(changes)) = (
            page["cursor"].as_str(),
            page["more"].as_bool(),
            page["reset"].as_bool(),
            page["changes"].as_array(),
        ) else {
            return Ok((false, Vec::new()));
        };
        if p.resetting()
            || cursor.is_empty()
            || changes.len() > 64
            || reset && (more || !changes.is_empty())
            || !reset && (p.cursor.is_empty() || more && cursor == p.cursor)
        {
            return Ok((false, Vec::new()));
        }
        let sp = tx.savepoint()?;
        if !p.current(&sp)? {
            return Ok((false, Vec::new()));
        }
        let mut peers = std::collections::BTreeSet::new();
        for change in changes {
            let Some(id) = change["id"].as_str() else {
                return Ok((false, Vec::new()));
            };
            let Some(changed_peer) = p.apply(&sp, id, &change["route_facts"])? else {
                return Ok((false, Vec::new()));
            };
            if let Some(peer) = changed_peer {
                peers.insert(peer);
            }
        }
        if reset {
            p.save(&sp, &p.cursor, Some(cursor), "")?
        } else {
            p.save(&sp, cursor, None, "")?
        }
        sp.commit()?;
        Ok((more || reset, peers.into_iter().collect()))
    }

    /// Return true only when the next page should be requested immediately.
    #[cfg(test)]
    pub(crate) fn apply_route_page(&self, p: &RoutePage, page: &Value) -> Result<bool> {
        self.apply_route_page_with_peers(p, page)
            .map(|(more, _)| more)
    }

    /// Like `apply_route_page`, also returning distinct chat peers whose stored
    /// route manifest changed so open Message Info panels refresh without alerting.
    #[cfg(test)]
    pub(crate) fn apply_route_page_with_peers(
        &self,
        p: &RoutePage,
        page: &Value,
    ) -> Result<(bool, Vec<String>)> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::apply_route_page_with_peers_tx(&mut tx, p, page)?;
            tx.commit()?;
            Ok(out)
        })
    }

    pub(crate) fn due_route_refresh_tx(
        tx: &mut rusqlite::Transaction<'_>,
        p: &RoutePage,
        now: u64,
    ) -> Sql<Option<String>> {
        if p.resetting() || !p.current(tx)? {
            return Ok(None);
        }
        let id: Option<String> = tx
            .query_row(
                "SELECT id FROM route_copies c JOIN routed_mail r USING(id)
                 JOIN message_hubs h USING(id,hub)
                 WHERE c.hub=?1 AND c.uuid=?2 AND c.refresh_due<=?3 AND r.hidden=0
                 AND ((r.sender=?4 AND json_extract(c.fact,'$.from_owner')=?5)
                   OR (r.recipient=?4 AND json_extract(c.fact,'$.to_owner')=?5))
                 ORDER BY c.refresh_due,c.id LIMIT 1",
                params![p.hub, p.uuid, now, p.me, p.token],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = &id {
            tx.execute(
                "UPDATE route_copies SET refresh_due=? WHERE hub=? AND id=?",
                params![now.saturating_add(30_000), p.hub, id],
            )?;
        }
        Ok(id)
    }

    /// Lease one late admission per ordinary page. A lost reply, stale
    /// request or restart leaves the job eligible after the retry delay.
    #[cfg(test)]
    pub(crate) fn due_route_refresh(&self, p: &RoutePage, now: u64) -> Result<Option<String>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let id = Self::due_route_refresh_tx(&mut tx, p, now)?;
            tx.commit()?;
            Ok(id)
        })
    }

    pub(crate) fn finish_route_refresh_with_peer_tx(
        tx: &mut rusqlite::Transaction<'_>,
        p: &RoutePage,
        id: &str,
        now: u64,
        m: &Value,
    ) -> Sql<Option<String>> {
        let sp = tx.savepoint()?;
        if !p.current(&sp)? {
            return Ok(None);
        }
        // Compare the lease as well as the holder. A replay that made
        // the ID pending again must not lose its newer refresh.
        let won = sp.execute(
            "UPDATE route_copies SET refresh_due=NULL WHERE hub=? AND uuid=? AND id=? AND refresh_due=?",
            params![p.hub, p.uuid, id, now.saturating_add(30_000)],
        )?;
        if won == 1 {
            if let Some(changed_peer) = p.apply(&sp, id, m)? {
                sp.commit()?;
                return Ok(changed_peer);
            }
        }
        Ok(None)
    }

    #[cfg(test)]
    pub(crate) fn finish_route_refresh_with_peer(
        &self,
        p: &RoutePage,
        id: &str,
        now: u64,
        m: &Value,
    ) -> Result<Option<String>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let peer = Self::finish_route_refresh_with_peer_tx(&mut tx, p, id, now, m)?;
            tx.commit()?;
            Ok(peer)
        })
    }

    /// At most four authenticated GETs between ordinary sync pages. The
    /// endpoint and ID are from direct custody, never a third-party claim.
    pub(crate) fn reset_ids(&self, p: &RoutePage) -> Result<Vec<String>> {
        self.with(|c| {
            if !p.resetting() || !p.current(c)? {
                return Ok(vec![]);
            }
            let mut st = c.prepare(
                "SELECT id FROM route_copies JOIN routed_mail USING(id)
               WHERE hub=?1 AND uuid=?2 AND id>?3 AND hidden=0
                 AND ((sender=?4 AND json_extract(fact,'$.from_owner')=?5)
                   OR (recipient=?4 AND json_extract(fact,'$.to_owner')=?5))
               ORDER BY id LIMIT 4",
            )?;
            let rows = st.query_map(params![p.hub, p.uuid, p.through, p.me, p.token], |r| {
                r.get(0)
            })?;
            rows.collect()
        })
    }

    pub(crate) fn finish_reset_id_with_peer_tx(
        tx: &mut rusqlite::Transaction<'_>,
        p: &RoutePage,
        id: Option<&str>,
        manifest: Option<&Value>,
    ) -> Sql<(bool, Option<String>)> {
        let Some(high) = p.high.as_deref() else {
            return Ok((false, None));
        };
        let sp = tx.savepoint()?;
        if !p.current(&sp)? {
            return Ok((false, None));
        }
        let next: Option<String> = sp
            .query_row(
                "SELECT id FROM route_copies JOIN routed_mail USING(id)
           WHERE hub=?1 AND uuid=?2 AND id>?3 AND hidden=0
             AND ((sender=?4 AND json_extract(fact,'$.from_owner')=?5)
               OR (recipient=?4 AND json_extract(fact,'$.to_owner')=?5))
           ORDER BY id LIMIT 1",
                params![p.hub, p.uuid, p.through, p.me, p.token],
                |r| r.get(0),
            )
            .optional()?;
        if id != next.as_deref() {
            return Ok((false, None));
        }
        let mut changed_peer = None;
        if let Some(id) = id {
            if let Some(m) = manifest {
                let Some(peer) = p.apply(&sp, id, m)? else {
                    return Ok((false, None));
                };
                changed_peer = peer;
            }
            p.save(&sp, &p.cursor, Some(high), id)?;
        } else {
            p.save(&sp, high, None, "")?
        }
        sp.commit()?;
        Ok((true, changed_peer))
    }

    #[cfg(test)]
    pub(crate) fn finish_reset_id(
        &self,
        p: &RoutePage,
        id: Option<&str>,
        manifest: Option<&Value>,
    ) -> Result<bool> {
        self.finish_reset_id_with_peer(p, id, manifest)
            .map(|(ok, _)| ok)
    }

    #[cfg(test)]
    pub(crate) fn finish_reset_id_with_peer(
        &self,
        p: &RoutePage,
        id: Option<&str>,
        manifest: Option<&Value>,
    ) -> Result<(bool, Option<String>)> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::finish_reset_id_with_peer_tx(&mut tx, p, id, manifest)?;
            tx.commit()?;
            Ok(out)
        })
    }
}

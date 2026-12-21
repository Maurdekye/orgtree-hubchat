//! The operator supplies the initial pin independently. Health can extend
//! a pin, never create one. Shares public keys across enrolled aliases.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orgtree_mailhub_routing::wire::canonical;
use ring::signature::{UnparsedPublicKey, ED25519};
use serde_json::json;
use std::collections::BTreeMap;

fn key(s: &str) -> Option<[u8; 32]> {
    if s.len() != 43 {
        return None;
    }
    URL_SAFE_NO_PAD.decode(s).ok()?.try_into().ok()
}
fn verify(public: &str, signature: &Value, input: Value) -> Option<()> {
    let sig = signature.as_str().filter(|s| s.len() == 86)?;
    let bytes = URL_SAFE_NO_PAD.decode(sig).ok()?;
    UnparsedPublicKey::new(&ED25519, key(public)?)
        .verify(&canonical(&input).ok()?, &bytes)
        .ok()
}
fn uuid_ok(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s)
}

fn rotation(
    h: &crate::hub::Health,
    uuid: &str,
    version: &str,
    public: &str,
) -> Option<Vec<(String, String)>> {
    if h.hub_id.as_deref() != Some(uuid)
        || !h.ok
        || h.door_redacted
        || (h.secure && !h.token.as_ref().is_some_and(|t| t.valid))
    {
        return None;
    }
    let history = h.route_keys.as_array()?;
    let mut pinned = false;
    let mut last = 0;
    let mut prev = "";
    let mut output = Vec::new();
    for entry in history {
        let n = generation(&entry["version"])?;
        let pk = entry["public_key"].as_str()?;
        key(pk)?;
        if last >= n {
            return None;
        }
        if last == 0 {
            if entry.get("previous").is_some() || entry.get("endorsement").is_some() {
                return None;
            }
        } else if entry["previous"] != last.to_string() {
            return None;
        }
        if pinned {
            verify(
                prev,
                &entry["endorsement"],
                json!([
                    "mailhub/rotation/v1",
                    uuid,
                    last.to_string(),
                    n.to_string(),
                    pk
                ]),
            )?;
            output.push((n.to_string(), pk.to_owned()));
        } else if entry["version"] == version {
            if pk != public {
                return None;
            }
            pinned = true;
        }
        last = n;
        prev = pk;
    }
    (pinned && h.route_key["version"] == last.to_string() && h.route_key["public_key"] == prev)
        .then_some(output)
}

#[path = "route_enrollment.rs"]
pub(crate) mod enrollment;

fn write_pin(tx: &Connection, hub: &str, uuid: &str, version: &str, public: &str) -> Sql<bool> {
    let Some(n) = generation(&json!(version)) else {
        return Ok(false);
    };
    if key(public).is_none() || !uuid_ok(uuid) {
        return Ok(false);
    }

    if local_uuid(&tx, hub)?.as_deref() != Some(uuid) {
        return Ok(false);
    }
    let old: Option<(String, String)> = tx
        .query_row(
            "SELECT active,public_key FROM route_trust JOIN route_keys USING(uuid)
                WHERE uuid=? AND version=active",
            [uuid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((v, k)) = old {
        if n < v.parse::<u64>().unwrap_or(u64::MAX) {
            if !enrolled(&tx, hub, uuid)? {
                return Ok(false);
            }
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO route_keys VALUES(?,?,?)",
                [uuid, version, public],
            )?;

            return Ok(inserted == 1);
        }
        if version == v && k != public {
            return Ok(false);
        }
    }
    tx.execute("INSERT INTO route_endpoints(hub,uuid,confirmed) VALUES(?,?,1) ON CONFLICT(hub) DO UPDATE SET uuid=excluded.uuid,confirmed=1",[hub,uuid])?;
    tx.execute(
        "INSERT OR IGNORE INTO route_keys VALUES(?,?,?)",
        [uuid, version, public],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO route_trust VALUES(?,?,0)",
        [uuid, version],
    )?;
    Ok(true)
}

/// Outcome of observing `/healthz` route signing keys for a hub endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RouteKeyObservation {
    pub verified: bool,
    pub trust_changed: bool,
}

impl Store {
    /// Explicit confirmation of an independently checked endpoint and key.
    /// Reconfirmation may lift a suspension. Never replace an older key or
    /// regress the active version, even after removal and re-add.
    /// An independently checked missing older anchor is historical only.
    /// It cannot enroll an alias, lift suspension or replace any pin.
    #[cfg(test)]
    pub(crate) fn pin_route_key(
        &self,
        hub: &str,
        uuid: &str,
        version: &str,
        public: &str,
    ) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            if !write_pin(&tx, hub, uuid, version, public)? {
                return Ok(false);
            }
            tx.commit()?;
            Ok(true)
        })
    }

    #[cfg(test)]
    pub(crate) fn observe_route_keys(&self, hub: &str, h: &crate::hub::Health) -> Result<bool> {
        Ok(self.observe_route_keys_status(hub, h)?.verified)
    }

    /// Observe `/healthz` route signing keys and report both whether the
    /// endpoint is verified and whether local key trust/confirmation changed
    /// (key rotation, confirmation restore, or suspension) so open views
    /// refresh immediately.
    pub(crate) fn observe_route_keys_status(
        &self,
        hub: &str,
        h: &crate::hub::Health,
    ) -> Result<RouteKeyObservation> {
        self.with(|c| {
            let tx = c.transaction()?;
            // Once the endpoint presents signing material, even a later
            // response without keys cannot downgrade it to direct-only mode.
            let locked_keys = if !h.route_key.is_null() || !h.route_keys.is_null() {
                tx.execute(
                    "INSERT OR IGNORE INTO meta(key,value) VALUES(?, '1')",
                    [format!("route.keys_required.{hub}")],
                )? == 1
            } else {
                false
            };
            let row: Option<(String, String, String, bool)> = tx
                .query_row(
                    "SELECT uuid,active,public_key,confirmed<>0 FROM route_endpoints JOIN route_trust USING(uuid)
                    JOIN route_keys USING(uuid) WHERE hub=? AND version=active AND suspended=0",
                    [hub],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let Some((uuid, v, k, was_confirmed)) = row else {
                tx.commit()?;
                return Ok(RouteKeyObservation {
                    verified: false,
                    trust_changed: locked_keys,
                });
            };
            let history_ok = {
                let mut st =
                    tx.prepare("SELECT version,public_key FROM route_keys WHERE uuid=?")?;
                let known = st
                    .query_map([&uuid], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?
                    .collect::<Sql<BTreeMap<_, _>>>()?;
                let matches = h
                    .route_keys
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|entry| {
                        entry["version"]
                            .as_str()
                            .and_then(|v| known.get(v))
                            .is_some_and(|k| entry["public_key"] == k.as_str())
                    })
                    .count();
                matches == known.len()
            };
            if let Some(keys) = rotation(h, &uuid, &v, &k).filter(|_| history_ok) {
                let rotated = !keys.is_empty();
                for (next, public) in keys {
                    tx.execute(
                        "INSERT INTO route_keys VALUES(?,?,?)",
                        [&uuid, &next, &public],
                    )?;
                    tx.execute(
                        "UPDATE route_trust SET active=? WHERE uuid=?",
                        [&next, &uuid],
                    )?;
                }
                tx.execute(
                    "UPDATE route_endpoints SET confirmed=1 WHERE hub=? AND uuid=?",
                    [hub, &uuid],
                )?;
                tx.commit()?;
                Ok(RouteKeyObservation {
                    verified: true,
                    trust_changed: rotated || !was_confirmed,
                })
            } else {
                tx.execute(
                    "UPDATE route_endpoints SET confirmed=0 WHERE uuid=?",
                    [&uuid],
                )?;
                tx.execute("UPDATE route_trust SET suspended=1 WHERE uuid=?", [uuid])?;
                tx.commit()?;
                tracing::warn!("Delivery hub identity needs local confirmation");
                Ok(RouteKeyObservation {
                    verified: false,
                    trust_changed: true,
                })
            }
        })
    }
}

pub(in crate::store) fn enrolled(c: &Connection, hub: &str, uuid: &str) -> Sql<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_endpoints JOIN route_trust USING(uuid)
        WHERE hub=? AND uuid=? AND confirmed=1 AND suspended=0)",
        [hub, uuid],
        |r| r.get(0),
    )
}

pub(super) fn requires_pin(c: &Connection, hub: &str, uuid: &str) -> Sql<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_endpoints WHERE hub=?1)
            OR EXISTS(SELECT 1 FROM route_trust WHERE uuid=?2)
            OR EXISTS(SELECT 1 FROM meta WHERE key='route.keys_required.'||?1)",
        [hub, uuid],
        |r| r.get(0),
    )
}

pub(in crate::store) fn continuous(c: &Connection, hub: &str, uuid: &str) -> Sql<bool> {
    Ok(!requires_pin(c, hub, uuid)? || enrolled(c, hub, uuid)?)
}

pub(super) fn direct_rejection(
    c: &Connection,
    hub: &str,
    uuid: &str,
    f: &Value,
) -> Sql<Option<Admission>> {
    if !requires_pin(c, hub, uuid)? {
        return Ok(None);
    }
    let Some(version) = f["key_version"].as_str() else {
        return Ok(Some(Admission::Skip));
    };
    let known: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_keys WHERE uuid=? AND version=?)",
        [uuid, version],
        |r| r.get(0),
    )?;
    if !enrolled(c, hub, uuid)? || !known {
        return Ok(Some(Admission::Pending));
    }
    Ok((!verified(c, f)?).then_some(Admission::Skip))
}

pub(in crate::store) fn verified(c: &Connection, f: &Value) -> Sql<bool> {
    let Some(uuid) = f["hub_id"].as_str() else {
        return Ok(false);
    };
    let Some(version) = f["key_version"].as_str() else {
        return Ok(false);
    };
    let Some(at) = f["accepted_at"].as_str() else {
        return Ok(false);
    };
    let Some(name) = f["name"].as_str() else {
        return Ok(false);
    };
    if !uuid_ok(uuid)
        || name.len() > 128
        || name.chars().any(char::is_control)
        || name.contains("://")
        || at.len() != 24
        || humantime::parse_rfc3339(at).is_err()
        || !at.bytes().zip(b"0000-00-00T00:00:00.000Z").all(|(v, &p)| {
            if p == b'0' {
                v.is_ascii_digit()
            } else {
                v == p
            }
        })
    {
        return Ok(false);
    }
    let pk: Option<String> = c
        .query_row(
            "SELECT public_key FROM route_keys JOIN route_trust USING(uuid)
        WHERE uuid=? AND version=? AND suspended=0",
            [uuid, version],
            |r| r.get(0),
        )
        .optional()?;
    let Some(pk) = pk else { return Ok(false) };
    Ok(verify(
        &pk,
        &f["signature"],
        json!([
            "mailhub/fact/v1",
            uuid,
            name,
            f["id"],
            f["from_owner"],
            f["to_owner"],
            f["content_digest"],
            at,
            version
        ]),
    )
    .is_some())
}

/// Independently signed acceptance, with no holder authority. This is
/// deliberately separate from locally observed receipts, reads and deletes.
#[derive(Debug, Serialize)]
pub struct SignedAcceptance {
    pub hub_id: String,
    pub name: String,
    pub accepted_at: String,
}

impl Store {
    /// Verify at read time so later enrollment, rotation and suspension
    /// also apply to historical reports. A direct fact always takes priority.
    pub fn signed_acceptances(&self, id: &str) -> Result<Vec<SignedAcceptance>> {
        self.with(|c| {
            let mut st =
                c.prepare("SELECT fact,manifest FROM route_copies WHERE id=? ORDER BY hub")?;
            let mut facts = BTreeMap::new();
            let mut direct = BTreeMap::new();
            for row in st.query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (own, raw) = row?;
                let own: Value = serde_json::from_str(&own).unwrap_or_default();
                let m: Value = serde_json::from_str(&raw).unwrap_or_default();
                for f in m["facts"].as_array().into_iter().flatten() {
                    if ["id", "from_owner", "to_owner", "content_digest"]
                        .iter()
                        .any(|k| f[*k] != own[*k])
                        || !verified(c, f)?
                    {
                        continue;
                    }
                    facts
                        .entry(f["hub_id"].as_str().unwrap().to_owned())
                        .or_insert_with(|| f.clone());
                }
                if let Some(uuid) = own["hub_id"].as_str() {
                    direct.insert(uuid.to_owned(), own);
                }
            }
            for (uuid, f) in direct {
                facts.remove(&uuid);
                if verified(c, &f)? {
                    facts.insert(uuid, f);
                }
            }
            Ok(facts
                .into_iter()
                .map(|(hub_id, f)| SignedAcceptance {
                    hub_id,
                    name: f["name"].as_str().unwrap().to_owned(),
                    accepted_at: f["accepted_at"].as_str().unwrap().to_owned(),
                })
                .collect())
        })
    }
}

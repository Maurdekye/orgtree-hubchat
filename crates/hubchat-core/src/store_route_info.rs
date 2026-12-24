//! Retained delivery-hub projection for Message Info.
//!
//! Computes the deduplicated list of hubs that actually accepted a logical
//! message, together with read-time verification, completeness, and partial
//! unsend states. Deliberately excludes local URLs, credentials, file
//! locators, and device IDs, and never treats queued, failed, or proposed
//! hubs as accepted routes. Depends only on approved receiver-side schema 45
//! tables (`routed_mail`, `route_copies`, `route_removed`, `route_trust`,
//! `route_keys`, `route_endpoints`, `message_hubs`, `messages`, `hubs`, `meta`).
use super::store_routes::{generation, local_uuid, trust, updates};
use super::*;
use orgtree_mailhub_routing::wire::sha256;
use rusqlite::Result as Sql;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Trust / provenance state of one accepted delivery hub, evaluated fresh at
/// read time so later key enrollment, rotation, and suspension immediately
/// apply to historical records.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryVerification {
    /// Cryptographically verified against a locally pinned, non-suspended key.
    Verified,
    /// Directly observed on this device's own authenticated hub connection
    /// without a local signing-key pin.
    Observed,
    /// Carried only in another holder's manifest without local cryptographic
    /// verification; displayed as "Reported by sender".
    Reported,
    /// Signing-key verification for this hub UUID is suspended after an
    /// unexpected key change; verified attribution and alias merging pause.
    Suspended,
    /// Pre-routing legacy history backed by stored holders or single-route
    /// evidence (always incomplete).
    Legacy,
}

/// Per-hub unsend state surfaced when partial unsend affects a message.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryOutcome {
    Present,
    Pending,
    Cancelled,
    Refused,
}

/// One deduplicated hub that actually accepted this logical message.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DeliveryRoute {
    /// Canonical hub UUID when known; `None` for legacy pre-UUID hubs.
    pub hub_id: Option<String>,
    /// Stable opaque identifier for keying and equal-name disambiguation
    /// (canonical hub UUID for verified/enrolled routes, `local:<hash>`,
    /// `observed:<uuid>:<hash>`, or `suspended:<uuid>:<hash>`).
    pub key: String,
    /// Resolved sanitized display name: configured local name when known and
    /// trusted, otherwise the sanitized public display name recorded at
    /// acceptance.
    pub name: String,
    /// When this hub accepted the message (hub clock); `None` only on legacy
    /// rows without a reliable per-hub acceptance timestamp.
    pub accepted_at: Option<String>,
    /// Read-time trust / provenance state.
    pub verification: DeliveryVerification,
    /// True when this device observed acceptance directly on this hub.
    pub direct: bool,
    /// True when this device no longer holds a current copy on this hub
    /// (for example after removing the hub or withdrawing its copy).
    pub historical: bool,
    /// Per-hub partial-unsend state; omitted on ordinary messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<DeliveryOutcome>,
}

/// Shared Message Info route projection for outgoing and incoming messages.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MessageDelivery {
    /// Deduplicated accepted hubs, ordered earliest acceptance first, then key.
    /// Empty while no hub has accepted the message yet.
    pub routes: Vec<DeliveryRoute>,
    /// True only when a non-conflicting, continuous, non-suspended settled
    /// manifest accounts for every known route.
    pub complete: bool,
    /// True for pre-routing legacy messages (`complete` is always `false`).
    pub legacy: bool,
    /// True when partial unsend is recorded or in progress on at least one route.
    pub partial_unsend: bool,
    /// The names of the hubs that still get a copy from this device (store_legs.rs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
    /// True when some of the person's devices may never get it: no hub they are on takes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub short: bool,
    /// `short` because a file in it couldn't be read on this device any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
    /// True when one of our own devices doesn't get it, though a hub it didn't go to reaches that device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_short: bool,
}

fn valid_uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s)
}

fn valid_rfc3339(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_control) && humantime::parse_rfc3339(s).is_ok()
}

fn is_bidi_override(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
    )
}

fn valid_local_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi_override(c))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return None;
    }
    let mut bounded: String = trimmed.chars().take(128).collect();
    while bounded.len() > 128 {
        bounded.pop();
    }
    let out = bounded.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

fn sanitize_name(raw: Option<&str>) -> String {
    raw.and_then(valid_local_name)
        .unwrap_or_else(|| "Unnamed hub".to_owned())
}

fn sanitize_legacy_fallback_url(url: &str) -> String {
    let bare = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("wss://"))
        .or_else(|| url.strip_prefix("ws://"))
        .unwrap_or(url);
    sanitize_name(Some(bare))
}

fn local_opaque_key(url: &str) -> String {
    let digest = sha256(format!("hubchat/local-hub/v1\0{url}").as_bytes());
    format!("local:{}", &digest[..16])
}

fn trust_suspended(c: &Connection, uuid: &str) -> Sql<Option<bool>> {
    c.query_row(
        "SELECT suspended <> 0 FROM route_trust WHERE uuid=?",
        [uuid],
        |r| r.get(0),
    )
    .optional()
}

fn has_key_version(c: &Connection, uuid: &str, version: &str) -> Sql<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM route_keys WHERE uuid=? AND version=?)",
        [uuid, version],
        |r| r.get(0),
    )
}

fn hub_present(c: &Connection, url: &str) -> Sql<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM hubs WHERE url=?)",
        [url],
        |r| r.get(0),
    )
}

fn fact_bound(fact: &Value, msg_id: &str, digest: &str, uuid: &str) -> bool {
    fact["hub_id"].as_str() == Some(uuid)
        && fact["id"].as_str() == Some(msg_id)
        && fact["content_digest"].as_str() == Some(digest)
        && fact["from_owner"]
            .as_str()
            .is_some_and(crate::pictures::valid_owner)
        && fact["to_owner"]
            .as_str()
            .is_some_and(crate::pictures::valid_owner)
}

fn sig_shape_ok(f: &Value) -> bool {
    f["signature"].as_str().is_some_and(|s| {
        s.len() == 86
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn exact_hub_name(c: &Connection, uuid: &str, url: &str) -> Sql<Option<String>> {
    let name: Option<String> = c
        .query_row(
            "SELECT h.name FROM hubs h
             WHERE h.url=?1
               AND EXISTS(SELECT 1 FROM meta m WHERE m.key='hub.hub_id.'||h.url AND m.value=?2)",
            params![url, uuid],
            |r| r.get(0),
        )
        .optional()?;
    Ok(name.and_then(|n| valid_local_name(&n)))
}

/// Resolve the configured display name for a hub UUID using only verified
/// enrolled aliases (`route_endpoints.confirmed=1`, `route_trust.suspended=0`,
/// and matching `hub.hub_id.<url>`), ordered by:
/// 1. enabled alias before disabled alias,
/// 2. most recent valid local name observation (`last_ok_at` non-empty, then `DESC`),
/// 3. enrollment order (`added_at ASC`),
/// 4. deterministic URL (`url ASC`),
/// independent of incidental `route_copies` or `message_hubs` ordering.
fn enrolled_hub_name(c: &Connection, uuid: &str) -> Sql<Option<String>> {
    let mut st = c.prepare(
        "SELECT h.name FROM hubs h
         JOIN route_endpoints e ON e.hub=h.url AND e.uuid=?1 AND e.confirmed=1
         JOIN route_trust t ON t.uuid=e.uuid AND t.suspended=0
         JOIN meta m ON m.key='hub.hub_id.'||h.url AND m.value=?1
         ORDER BY
           NOT EXISTS(SELECT 1 FROM meta d WHERE d.key='hub.disabled.'||h.url AND d.value='yes') DESC,
           (h.last_ok_at IS NOT NULL AND h.last_ok_at <> '') DESC,
           h.last_ok_at DESC,
           h.added_at ASC,
           h.url ASC",
    )?;
    let rows = st.query_map([uuid], |r| r.get::<_, String>(0))?;
    for row in rows {
        let n = row?;
        if let Some(valid) = valid_local_name(&n) {
            return Ok(Some(valid));
        }
    }
    Ok(None)
}

fn parse_outcome(s: &str) -> Option<DeliveryOutcome> {
    match s {
        "pending" => Some(DeliveryOutcome::Pending),
        "cancelled" => Some(DeliveryOutcome::Cancelled),
        "refused" => Some(DeliveryOutcome::Refused),
        _ => None,
    }
}

struct DirectGroup {
    uuid: String,
    key: String,
    urls: Vec<String>,
    fact: Value,
    fact_conflict: bool,
    accepted_at: String,
    has_enrolled: bool,
    all_historical_verified: bool,
    verified: bool,
    suspended: bool,
}

struct ParsedManifest {
    source_label: String,
    source_continuous: bool,
    gen: u64,
    settled: bool,
    facts: BTreeMap<String, Value>,
    outcomes: BTreeMap<String, DeliveryOutcome>,
    has_forged_claim: bool,
}

fn parse_manifest(
    raw: &str,
    expected_id: &str,
    expected_from: &str,
    expected_to: &str,
    expected_digest: &str,
    own_uuid: &str,
    own_fact: &Value,
    source_label: String,
    source_continuous: bool,
) -> Option<ParsedManifest> {
    let m: Value = serde_json::from_str(raw).ok()?;
    let gen = generation(&m["generation"])?;
    let settled = m["settled"].as_bool()?;
    updates::merge(&m, &m)?;
    let mut facts = BTreeMap::new();
    for f in m["facts"].as_array()? {
        let uuid = f["hub_id"].as_str()?;
        let at = f["accepted_at"].as_str()?;
        if !valid_uuid(uuid)
            || !valid_rfc3339(at)
            || f["id"].as_str() != Some(expected_id)
            || f["from_owner"].as_str() != Some(expected_from)
            || f["to_owner"].as_str() != Some(expected_to)
            || f["content_digest"].as_str() != Some(expected_digest)
            || facts.insert(uuid.to_owned(), f.clone()).is_some()
        {
            return None;
        }
    }
    if facts.get(own_uuid) != Some(own_fact) {
        return None;
    }
    let mut outcomes = BTreeMap::new();
    if let Some(arr) = m.get("outcomes") {
        for row in arr.as_array()? {
            let uuid = row["hub_id"].as_str()?;
            let state = parse_outcome(row["state"].as_str()?)?;
            if !facts.contains_key(uuid) || outcomes.insert(uuid.to_owned(), state).is_some() {
                return None;
            }
        }
    }
    Some(ParsedManifest {
        source_label,
        source_continuous,
        gen,
        settled,
        facts,
        outcomes,
        has_forged_claim: false,
    })
}

fn routed_delivery(c: &Connection, msg: &Message, digest: &str) -> Sql<MessageDelivery> {
    let current_holders: BTreeSet<String> = {
        let mut st = c.prepare("SELECT hub FROM message_hubs WHERE id=?")?;
        let rows = st.query_map([&msg.id], |r| r.get::<_, String>(0))?;
        rows.collect::<Sql<_>>()?
    };

    let mut removed_instance = BTreeSet::<String>::new();
    let mut removed_endpoint = BTreeSet::<(String, String)>::new();
    {
        let mut st = c.prepare("SELECT uuid,hub FROM route_removed WHERE id=?")?;
        let rows = st.query_map([&msg.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (uuid, hub) = row?;
            if hub.is_empty() {
                removed_instance.insert(uuid);
            } else {
                removed_endpoint.insert((uuid, hub));
            }
        }
    }

    let copy_rows: Vec<(String, String, String, String, String)> = {
        let mut st = c.prepare(
            "SELECT hub,uuid,accepted,fact,manifest FROM route_copies
             WHERE id=? ORDER BY accepted ASC, hub ASC",
        )?;
        let rows = st.query_map([&msg.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        rows.collect::<Sql<_>>()?
    };

    let mut expected_owners: Option<(String, String)> = None;
    for (_, _, _, raw_fact, _) in &copy_rows {
        if let Ok(f) = serde_json::from_str::<Value>(raw_fact) {
            if let (Some(from_o), Some(to_o)) = (f["from_owner"].as_str(), f["to_owner"].as_str()) {
                expected_owners = Some((from_o.to_owned(), to_o.to_owned()));
                break;
            }
        }
    }

    // Step A: Direct local observations always take precedence over carried reports.
    let mut direct_groups = BTreeMap::<String, DirectGroup>::new();
    let mut direct_uuids = BTreeSet::<String>::new();

    for (hub, uuid, accepted, raw_fact, _) in &copy_rows {
        if !valid_uuid(uuid) {
            continue;
        }
        let Ok(fact) = serde_json::from_str::<Value>(raw_fact) else {
            continue;
        };
        let suspended = trust_suspended(c, uuid)? == Some(true);
        // Active copies merge across distinct URLs only with verified local
        // endpoint continuity (`route_endpoints.confirmed=1`, `suspended=0`).
        // Absent (removed from `hubs`) URLs with locally retained, verified,
        // unsuspended facts bound to this message and instance also group
        // under their canonical hub UUID for Message Info display only, while
        // active unconfirmed and suspended endpoints always stay isolated.
        let enrolled = !suspended && trust::enrolled(c, hub, uuid)?;
        let verified =
            !suspended && fact_bound(&fact, &msg.id, digest, uuid) && trust::verified(c, &fact)?;
        let historical_verified = !enrolled && !hub_present(c, hub)? && verified;
        let group_key = if enrolled || historical_verified {
            uuid.clone()
        } else if suspended {
            format!("suspended:{uuid}:{}", &local_opaque_key(hub)[6..])
        } else {
            format!("observed:{uuid}:{}", &local_opaque_key(hub)[6..])
        };
        direct_uuids.insert(uuid.clone());
        let at = if !accepted.is_empty() {
            accepted.clone()
        } else {
            fact["accepted_at"].as_str().unwrap_or_default().to_owned()
        };
        match direct_groups.get_mut(&group_key) {
            Some(g) => {
                if !g.urls.contains(hub) {
                    g.urls.push(hub.clone());
                }
                if g.fact != fact {
                    g.fact_conflict = true;
                }
                g.has_enrolled = g.has_enrolled || enrolled;
                g.all_historical_verified = g.all_historical_verified && historical_verified;
                g.verified = g.verified && verified;
                if !at.is_empty() && (g.accepted_at.is_empty() || at < g.accepted_at) {
                    g.accepted_at = at;
                }
            }
            None => {
                direct_groups.insert(
                    group_key.clone(),
                    DirectGroup {
                        uuid: uuid.clone(),
                        key: group_key,
                        urls: vec![hub.clone()],
                        fact,
                        fact_conflict: false,
                        accepted_at: at,
                        has_enrolled: enrolled,
                        all_historical_verified: historical_verified,
                        verified,
                        suspended,
                    },
                );
            }
        }
    }

    // Step B: Collect and validate all candidate manifests from retained copies.
    let mut manifests = Vec::<ParsedManifest>::new();
    if let Some((expected_from, expected_to)) = expected_owners.as_ref() {
        for (hub, uuid, _, raw_fact, raw_manifest) in &copy_rows {
            let Ok(own_fact) = serde_json::from_str::<Value>(raw_fact) else {
                continue;
            };
            let source_continuous =
                trust::enrolled(c, hub, uuid)? && trust::verified(c, &own_fact)?;
            if let Some(pm) = parse_manifest(
                raw_manifest,
                &msg.id,
                expected_from,
                expected_to,
                digest,
                uuid.as_str(),
                &own_fact,
                hub.clone(),
                source_continuous,
            ) {
                manifests.push(pm);
            }
        }
    }

    // Highest generation first; settled and richer manifests break ties.
    manifests.sort_by(|a, b| {
        b.gen
            .cmp(&a.gen)
            .then_with(|| b.settled.cmp(&a.settled))
            .then_with(|| b.facts.len().cmp(&a.facts.len()))
            .then_with(|| a.source_label.cmp(&b.source_label))
    });

    // Step C: Evaluate carried facts for hubs not directly observed here.
    // Pre-scan EVERY fact in EVERY manifest (including facts for directly
    // observed hubs) against BOTH local trust AND directly observed facts so
    // a forged or conflicting manifest cannot certify completeness, smuggle
    // unverified sibling routes, or inject unsend outcomes.
    for pm in &mut manifests {
        for (uuid, fact) in &pm.facts {
            let is_verified = trust::verified(c, fact)?;
            if !is_verified && trust_suspended(c, uuid)? == Some(false) {
                let ver_ok = fact["key_version"]
                    .as_str()
                    .is_some_and(|v| generation(&json!(v)).is_some());
                if !sig_shape_ok(fact) || !ver_ok {
                    pm.has_forged_claim = true;
                    break;
                }
                let ver = fact["key_version"].as_str().unwrap();
                if has_key_version(c, uuid, ver)? {
                    pm.has_forged_claim = true;
                    break;
                }
            }
            if direct_uuids.contains(uuid) {
                let matching_groups: Vec<&DirectGroup> =
                    direct_groups.values().filter(|g| g.uuid == *uuid).collect();
                let verified_direct: Vec<&DirectGroup> = matching_groups
                    .iter()
                    .copied()
                    .filter(|g| g.verified && !g.fact_conflict)
                    .collect();
                let agrees = if !verified_direct.is_empty() {
                    is_verified && verified_direct.iter().all(|g| g.fact == *fact)
                } else {
                    !matching_groups.is_empty()
                        && matching_groups
                            .iter()
                            .all(|g| !g.fact_conflict && g.fact == *fact)
                };
                if !agrees {
                    pm.has_forged_claim = true;
                    break;
                }
            }
        }
    }

    struct Carried {
        fact: Value,
        verification: DeliveryVerification,
    }
    let mut carried_by_uuid = BTreeMap::<String, Carried>::new();
    let mut carried_conflict = false;

    for pm in &manifests {
        for (uuid, fact) in &pm.facts {
            if direct_uuids.contains(uuid) {
                continue;
            }
            let verification = if trust::verified(c, fact)? {
                DeliveryVerification::Verified
            } else if pm.has_forged_claim || !pm.source_continuous {
                continue;
            } else {
                match trust_suspended(c, uuid)? {
                    Some(true) => DeliveryVerification::Suspended,
                    Some(false) | None => DeliveryVerification::Reported,
                }
            };

            match carried_by_uuid.get_mut(uuid) {
                Some(existing) => {
                    if existing.fact != *fact {
                        if existing.verification != DeliveryVerification::Verified
                            && verification == DeliveryVerification::Verified
                        {
                            existing.fact = fact.clone();
                            existing.verification = verification;
                        } else if existing.verification == verification {
                            carried_conflict = true;
                        }
                    } else if existing.verification != DeliveryVerification::Verified
                        && verification == DeliveryVerification::Verified
                    {
                        existing.verification = verification;
                    }
                }
                None => {
                    carried_by_uuid.insert(
                        uuid.clone(),
                        Carried {
                            fact: fact.clone(),
                            verification,
                        },
                    );
                }
            }
        }
    }

    // Step D: Merge partial-unsend outcomes monotonically across valid manifests.
    let mut merged_outcomes = BTreeMap::<String, (u64, DeliveryOutcome)>::new();
    for pm in manifests.iter().rev() {
        if pm.has_forged_claim || !pm.source_continuous {
            continue;
        }
        for (uuid, &next_state) in &pm.outcomes {
            match merged_outcomes.get(uuid).copied() {
                Some((_, DeliveryOutcome::Cancelled)) => {}
                Some((old_gen, DeliveryOutcome::Refused))
                    if old_gen == pm.gen && next_state == DeliveryOutcome::Pending => {}
                _ => {
                    merged_outcomes.insert(uuid.clone(), (pm.gen, next_state));
                }
            }
        }
    }

    // Build final deduplicated DeliveryRoute rows.
    let mut routes = Vec::<DeliveryRoute>::new();

    for g in direct_groups.values() {
        let verification = if g.suspended {
            DeliveryVerification::Suspended
        } else if g.verified && !g.fact_conflict {
            DeliveryVerification::Verified
        } else {
            DeliveryVerification::Observed
        };
        // Suspended endpoints and active unconfirmed endpoints claiming a
        // pinned UUID keep only their recorded public name; unpinned direct
        // copies may use only their own exact configured URL (never cross-URL
        // alias reuse); canonical enrolled or verified-historical groups
        // resolve strictly from currently active verified enrolled aliases
        // (`enrolled_hub_name`, never removed or unconfirmed hubs), falling
        // back to the recorded public name when no enrolled alias remains.
        let pin_known = trust_suspended(c, &g.uuid)?.is_some();
        let name = if g.suspended {
            sanitize_name(g.fact["name"].as_str())
        } else if g.has_enrolled || (g.all_historical_verified && g.verified && !g.fact_conflict) {
            enrolled_hub_name(c, &g.uuid)?.unwrap_or_else(|| sanitize_name(g.fact["name"].as_str()))
        } else if pin_known {
            sanitize_name(g.fact["name"].as_str())
        } else {
            g.urls
                .first()
                .map(|url| exact_hub_name(c, &g.uuid, url))
                .transpose()?
                .flatten()
                .unwrap_or_else(|| sanitize_name(g.fact["name"].as_str()))
        };
        let historical = !g.urls.iter().any(|u| current_holders.contains(u));
        let locally_cancelled = removed_instance.contains(&g.uuid)
            || (!g.urls.is_empty()
                && g.urls
                    .iter()
                    .all(|u| removed_endpoint.contains(&(g.uuid.clone(), u.clone()))));
        let outcome = if locally_cancelled {
            Some(DeliveryOutcome::Cancelled)
        } else {
            merged_outcomes.get(&g.uuid).map(|(_, o)| *o)
        };
        routes.push(DeliveryRoute {
            hub_id: Some(g.uuid.clone()),
            key: g.key.clone(),
            name,
            accepted_at: (!g.accepted_at.is_empty()).then(|| g.accepted_at.clone()),
            verification,
            direct: true,
            historical,
            outcome,
        });
    }

    for (uuid, entry) in carried_by_uuid {
        // Never bind an unverified or suspended carried claim to a local hub name.
        let name = if entry.verification == DeliveryVerification::Verified {
            enrolled_hub_name(c, &uuid)?
                .unwrap_or_else(|| sanitize_name(entry.fact["name"].as_str()))
        } else {
            sanitize_name(entry.fact["name"].as_str())
        };
        let outcome = if removed_instance.contains(&uuid) {
            Some(DeliveryOutcome::Cancelled)
        } else {
            merged_outcomes.get(&uuid).map(|(_, o)| *o)
        };
        routes.push(DeliveryRoute {
            hub_id: Some(uuid.clone()),
            key: uuid,
            name,
            accepted_at: entry.fact["accepted_at"].as_str().map(str::to_owned),
            verification: entry.verification,
            direct: false,
            historical: false,
            outcome,
        });
    }

    let partial_unsend = routes.iter().any(|r| {
        matches!(
            r.outcome,
            Some(DeliveryOutcome::Cancelled | DeliveryOutcome::Pending | DeliveryOutcome::Refused)
        )
    });
    if partial_unsend {
        for r in &mut routes {
            if r.outcome.is_none() {
                r.outcome = Some(DeliveryOutcome::Present);
            }
        }
    }

    // Step E: Strict completeness evaluation (never inferred from hub count).
    let any_suspended_route = routes
        .iter()
        .any(|r| r.verification == DeliveryVerification::Suspended);
    let any_direct_conflict = direct_groups.values().any(|g| g.fact_conflict);
    let all_route_uuids: BTreeSet<&str> =
        routes.iter().filter_map(|r| r.hub_id.as_deref()).collect();
    let max_gen = manifests
        .iter()
        .filter(|m| !m.has_forged_claim && m.source_continuous)
        .map(|m| m.gen)
        .max();
    let complete = if routes.is_empty()
        || carried_conflict
        || any_suspended_route
        || any_direct_conflict
        || all_route_uuids.len() != routes.len()
    {
        false
    } else if let Some(top_gen) = max_gen {
        let top_settled: Vec<&ParsedManifest> = manifests
            .iter()
            .filter(|m| m.gen == top_gen && m.settled && !m.has_forged_claim && m.source_continuous)
            .collect();
        if let Some(first) = top_settled.first() {
            let covers_direct = direct_uuids.iter().all(|u| first.facts.contains_key(u));
            let covers_all = all_route_uuids.iter().all(|u| first.facts.contains_key(*u));
            let exact_count = first.facts.len() == routes.len();
            let consistent_top = top_settled.iter().all(|m| m.facts == first.facts);
            covers_direct && covers_all && exact_count && consistent_top
        } else {
            false
        }
    } else {
        false
    };

    // Step F: Deterministic earliest-first ordering.
    routes.sort_by(|a, b| {
        a.accepted_at
            .is_none()
            .cmp(&b.accepted_at.is_none())
            .then_with(|| a.accepted_at.as_deref().cmp(&b.accepted_at.as_deref()))
            .then_with(|| a.key.cmp(&b.key))
    });

    Ok(MessageDelivery {
        routes,
        complete,
        legacy: false,
        partial_unsend,
        waiting: Vec::new(),
        short: false,
        unreadable: false,
        own_short: false,
    })
}

fn legacy_delivery(c: &Connection, msg: &Message) -> Sql<MessageDelivery> {
    let holders: Vec<String> = {
        let mut st = c.prepare("SELECT hub FROM message_hubs WHERE id=? ORDER BY hub ASC")?;
        let rows = st.query_map([&msg.id], |r| r.get::<_, String>(0))?;
        rows.collect::<Sql<_>>()?
    };

    // Never list a queued, sending, or failed outgoing candidate hub.
    let unaccepted_outgoing =
        msg.outgoing && matches!(msg.state.as_str(), "queued" | "sending" | "failed");

    let sources: Vec<(String, bool)> = if !holders.is_empty() {
        holders.into_iter().map(|u| (u, false)).collect()
    } else if !unaccepted_outgoing {
        match msg.hub.as_deref().filter(|u| !u.is_empty()) {
            Some(url) => vec![(url.to_owned(), true)],
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };

    struct LegacyGroup {
        hub_id: Option<String>,
        key: String,
        urls: Vec<String>,
        historical: bool,
    }
    let mut groups = BTreeMap::<String, LegacyGroup>::new();
    for (url, hist) in sources {
        let uuid = local_uuid(c, &url)?.filter(|u| valid_uuid(u));
        // Only verified local endpoint continuity may merge legacy URLs.
        let enrolled = match uuid.as_deref() {
            Some(u) => trust::enrolled(c, &url, u)?,
            None => false,
        };
        let key = match uuid.as_deref() {
            Some(u) if enrolled => u.to_owned(),
            _ => local_opaque_key(&url),
        };
        match groups.get_mut(&key) {
            Some(g) => {
                if !g.urls.contains(&url) {
                    g.urls.push(url);
                }
                g.historical = g.historical && hist;
            }
            None => {
                groups.insert(
                    key.clone(),
                    LegacyGroup {
                        hub_id: uuid.filter(|_| enrolled),
                        key,
                        urls: vec![url],
                        historical: hist,
                    },
                );
            }
        }
    }

    let single = groups.len() == 1;
    let received_at = msg
        .received_at
        .as_deref()
        .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        .map(str::to_owned);

    let mut routes = Vec::<DeliveryRoute>::with_capacity(groups.len());
    for g in groups.into_values() {
        let name = match g.hub_id.as_deref() {
            Some(uuid) => enrolled_hub_name(c, uuid)?,
            None => g
                .urls
                .first()
                .map(|url| {
                    c.query_row("SELECT name FROM hubs WHERE url=?", [url], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()
                })
                .transpose()?
                .flatten()
                .and_then(|n| valid_local_name(&n)),
        }
        .unwrap_or_else(|| sanitize_legacy_fallback_url(&g.urls[0]));
        let matches_primary = msg
            .hub
            .as_deref()
            .is_some_and(|h| g.urls.iter().any(|u| u == h));
        let accepted_at = if single || matches_primary {
            received_at.clone()
        } else {
            // one of several hubs we sent it through: its own acceptance (store_legs.rs)
            let mut at = None;
            for url in &g.urls {
                at = at.or(c
                    .query_row(
                        "SELECT json_extract(fact,'$.accepted_at') FROM send_legs WHERE id=? AND hub=? AND state='accepted'",
                        [&msg.id, url],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()?
                    .flatten());
            }
            at
        };
        routes.push(DeliveryRoute {
            hub_id: g.hub_id,
            key: g.key,
            name,
            accepted_at,
            verification: DeliveryVerification::Legacy,
            direct: true,
            historical: g.historical,
            outcome: None,
        });
    }

    routes.sort_by(|a, b| {
        a.accepted_at
            .is_none()
            .cmp(&b.accepted_at.is_none())
            .then_with(|| a.accepted_at.as_deref().cmp(&b.accepted_at.as_deref()))
            .then_with(|| a.key.cmp(&b.key))
    });

    Ok(MessageDelivery {
        routes,
        complete: false,
        legacy: true,
        partial_unsend: false,
        waiting: Vec::new(),
        short: false,
        unreadable: false,
        own_short: false,
    })
}

impl Store {
    /// Compute retained delivery-hub info for `msg` at read time.
    pub(crate) fn message_delivery(&self, msg: &Message) -> Result<MessageDelivery> {
        self.with(|c| {
            let routed: Option<String> = c
                .query_row(
                    "SELECT digest FROM routed_mail WHERE id=?",
                    [&msg.id],
                    |r| r.get(0),
                )
                .optional()?;
            let mut info = match routed {
                Some(digest) => routed_delivery(c, msg, &digest),
                None => legacy_delivery(c, msg),
            }?;
            if msg.outgoing {
                let mut st = c.prepare("SELECT h.name,h.url FROM send_legs l JOIN hubs h ON h.url=l.hub WHERE l.id=? AND l.state='open' ORDER BY l.rank")?;
                let rows = st.query_map([&msg.id], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)))?;
                for row in rows {
                    let (name, url) = row?;
                    info.waiting.push(name.and_then(|n| valid_local_name(&n)).unwrap_or_else(|| sanitize_legacy_fallback_url(&url)));
                }
            }
            if msg.outgoing {
                info.short = c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM send_short WHERE id=?1) OR EXISTS(SELECT 1 FROM send_legs WHERE id=?1 AND state='refused')",
                    [&msg.id],
                    |r| r.get(0),
                )?;
                info.own_short = c.query_row("SELECT EXISTS(SELECT 1 FROM send_own_short WHERE id=?)", [&msg.id], |r| r.get(0))?;
                info.unreadable = info.short
                    && c.query_row(
                        "SELECT EXISTS(SELECT 1 FROM send_legs WHERE id=? AND state='refused' AND json_extract(request,'$.unreadable') IS NOT NULL)",
                        [&msg.id],
                        |r| r.get(0),
                    )?;
            }
            Ok(info)
        })
    }
}

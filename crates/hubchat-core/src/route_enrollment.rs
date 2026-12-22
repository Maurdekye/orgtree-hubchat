//! Display only a fingerprint. Compare the complete expected state under
//! the same SQLite transaction that commits the locally authorized pin.
use super::*;
use crate::store::store_hub_enabled::disabled_key;

#[derive(Clone, PartialEq)]
pub(crate) struct PinState {
    pub uuid: String,
    active: Option<(String, bool)>,
    endpoint: Option<(String, bool)>,
    keys: BTreeMap<String, String>,
    pub confirmed_ms: Option<u64>,
    required: bool,
}

fn state(c: &Connection, hub: &str, account: &str) -> Sql<Option<PinState>> {
    let saved: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM hubs WHERE url=?)
        AND EXISTS(SELECT 1 FROM meta WHERE key='identity.address' AND value=?)
        AND NOT EXISTS(SELECT 1 FROM meta WHERE key=? AND value='yes')",
        params![hub, account, disabled_key(hub)],
        |r| r.get(0),
    )?;
    let Some(uuid) = local_uuid(c, hub)?.filter(|v| saved && uuid_ok(v)) else {
        return Ok(None);
    };
    let active = c
        .query_row(
            "SELECT active,suspended FROM route_trust WHERE uuid=?",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let endpoint = c
        .query_row(
            "SELECT uuid,confirmed FROM route_endpoints WHERE hub=?",
            [hub],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut st = c.prepare("SELECT version,public_key FROM route_keys WHERE uuid=?")?;
    let keys = st
        .query_map([&uuid], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Sql<BTreeMap<_, _>>>()?;
    let confirmed_ms = c
        .query_row(
            "SELECT value FROM meta WHERE key=?",
            [format!("route.verified.{uuid}.{hub}")],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|x| x.parse().ok());
    let required = requires_pin(c, hub, &uuid)?;
    Ok(Some(PinState {
        uuid,
        active,
        endpoint,
        keys,
        confirmed_ms,
        required,
    }))
}

#[derive(Clone, Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub hub_id: String,
    pub version: String,
    pub role: String,
    pub fingerprint: String,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Offer {
    history: Value,
    secure: bool,
    member_token_id: Option<String>,
    pub choices: Vec<Comparison>,
}

impl PinState {
    pub fn status(&self) -> &'static str {
        match (&self.active, &self.endpoint) {
            (Some((_, true)), _) => "suspended",
            (_, Some((uuid, _))) if uuid != &self.uuid => "suspended",
            (Some(_), Some((_, true))) => "verified",
            _ if self.required => "unverified",
            _ => "legacy",
        }
    }

    /// Strict secure-member-only comparison offer. Requires `secure: true`,
    /// a saved access token, a valid member probe with a valid non-empty
    /// control-free `token.id`, and binds that member ID into `Offer`.
    pub fn offer(&self, h: &crate::hub::Health, has_token: bool) -> Option<Offer> {
        self.offer_inner(h, has_token, false)
    }

    /// Test-only explicit fixture opt-out for legacy open-mode comparison hubs.
    #[cfg(test)]
    pub(crate) fn offer_open_fixture_for_test(
        &self,
        h: &crate::hub::Health,
        has_token: bool,
    ) -> Option<Offer> {
        self.offer_inner(h, has_token, true)
    }

    fn offer_inner(
        &self,
        h: &crate::hub::Health,
        has_token: bool,
        allow_open: bool,
    ) -> Option<Offer> {
        if !h.ok
            || h.door_redacted
            || !h.supports(crate::engine::RETAINED_COPY_READS_V1)
        {
            return None;
        }
        let member_token_id = if h.secure {
            if !has_token {
                return None;
            }
            let tok = h.token.as_ref()?;
            let id = tok.id.as_deref()?;
            if !tok.valid
                || tok.kind.as_deref() != Some("member")
                || !crate::hub::valid_member_token_id(id)
            {
                return None;
            }
            Some(id.to_owned())
        } else {
            if !allow_open || h.token.as_ref().is_some_and(|t| !t.valid) {
                return None;
            }
            None
        };
        let list = h.route_keys.as_array()?;
        let first = list.first()?;
        // Structural consistency and forward endorsements never establish a pin.
        rotation(
            h,
            &self.uuid,
            first["version"].as_str()?,
            first["public_key"].as_str()?,
        )?;
        if self.keys.iter().any(|(v, k)| {
            !list
                .iter()
                .any(|entry| entry["version"] == v.as_str() && entry["public_key"] == k.as_str())
        }) {
            return None;
        }
        let current = generation(&h.route_key["version"])?;
        if let Some((v, _)) = &self.active {
            // Endorsed rotation belongs to observe_route_keys. A manual
            // confirmation may never jump over a known newer version.
            if v.parse::<u64>().ok()? > current || !self.keys.contains_key(v) {
                return None;
            }
        }
        let mut choices = vec![];
        for entry in list {
            let version = entry["version"].as_str()?;
            let historical = generation(&entry["version"])? != current;
            if historical
                && (self.status() != "verified"
                    || self.keys.contains_key(version)
                    || self.active.as_ref()?.0 != h.route_key["version"].as_str()?)
            {
                continue;
            }
            let public = entry["public_key"].as_str()?;
            let raw = key(public)?;
            if URL_SAFE_NO_PAD.encode(raw) != public {
                return None;
            }
            choices.push(Comparison {
                hub_id: self.uuid.clone(),
                version: version.into(),
                role: if historical { "historical" } else { "current" }.into(),
                fingerprint: format!(
                    "ed25519-sha256:{}",
                    orgtree_mailhub_routing::wire::sha256(&raw)
                ),
            });
        }
        Some(Offer {
            history: h.route_keys.clone(),
            secure: h.secure,
            member_token_id,
            choices,
        })
    }
}

impl Store {
    pub(crate) fn enrollment_state(&self, hub: &str, account: &str) -> Result<Option<PinState>> {
        self.with(|c| state(c, hub, account))
    }

    pub(crate) fn confirm_enrollment(
        &self,
        hub: &str,
        account: &str,
        expected: &PinState,
        offer: &Offer,
        choice: &Comparison,
        now: u64,
        valid: impl Fn() -> bool,
    ) -> Result<bool> {
        if !offer.choices.contains(choice) {
            return Ok(false);
        }
        let Some(public) = offer
            .history
            .as_array()
            .and_then(|xs| xs.iter().find(|e| e["version"] == choice.version))
            .and_then(|e| e["public_key"].as_str())
        else {
            return Ok(false);
        };
        self.with(|c| {
            let tx = c.transaction()?;
            if state(&tx, hub, account)?.as_ref() != Some(expected) || !valid() {
                return Ok(false);
            }
            if !write_pin(&tx, hub, &expected.uuid, &choice.version, public)? {
                return Ok(false);
            }
            if choice.role == "current" {
                tx.execute(
                    "INSERT OR REPLACE INTO meta(key,value) VALUES(?,?)",
                    params![
                        format!("route.verified.{}.{hub}", expected.uuid),
                        now.to_string()
                    ],
                )?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO meta(key,value) VALUES(?,?)",
                params![pin_source_key(&expected.uuid), format!("{PIN_COMPARED} {now}")],
            )?;
            if !valid() {
                return Ok(false);
            }
            tx.commit()?;
            Ok(true)
        })
    }
}

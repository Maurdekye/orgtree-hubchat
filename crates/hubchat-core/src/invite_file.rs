//! Shareable `.mailhub-invite` v1 file parsing, validation, and pre-redeem hub resolution.
//!
//! Keeps invite secrets redacted in `Debug` and supports:
//! - Canonical v1 JSON (`format: "orgtree-mailhub-invite"`, `version: 1`, `invite: "mhi1_..."`,
//!   optional `hubs` / `hub`, optional `hub_name`, `hub_id`, `label`, `expires_at`).
//! - Address-less files (`hubs` omitted or empty) for "connect first" import.
//! - Legacy Mail hub 2.10.0 `orgtree-mailhub invite create --json` output (no `format`,
//!   `invite: "mhi1_..."`) as an address-less fallback.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::hub::{Health, HubAddress, HubClient};

/// Maximum accepted `.mailhub-invite` file size in bytes (16 KiB).
pub const MAX_INVITE_FILE_BYTES: usize = 16 * 1024;
pub const INVITE_FILE_FORMAT: &str = "orgtree-mailhub-invite";
pub const INVITE_FILE_VERSION: u32 = 1;
pub const MAX_INVITE_HUBS: usize = 8;

/// Whether a file's name says it is an invite file, in any letter case (`isInviteFileName` in src/lib/inviteFile.ts).
pub fn is_invite_name(name: &str) -> bool {
    InviteKind::of(name) == Some(InviteKind::Hub)
}

/// The invite files a chat shows as cards, by their names: to a mail hub, and Orgtree's own two, to single organizations
/// and to all of another computer's Orgtree (docs/orgtree-invites.md; `isOrgtreeInviteName` in src/lib/orgtreeInvite.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteKind {
    Hub,
    Org,
    Full,
}

impl InviteKind {
    pub fn ext(self) -> &'static str {
        match self {
            InviteKind::Hub => ".mailhub-invite",
            InviteKind::Org => ".org-invite",
            InviteKind::Full => ".orgtree-invite",
        }
    }

    /// In any letter case.
    pub fn of(name: &str) -> Option<InviteKind> {
        let name = name.trim().to_ascii_lowercase();
        [InviteKind::Hub, InviteKind::Org, InviteKind::Full].into_iter().find(|k| name.ends_with(k.ext()))
    }
}

/// Parsed `.mailhub-invite` file. `Debug` always redacts `invite`.
#[derive(Clone, PartialEq, Eq)]
pub struct InviteFile {
    pub version: u32,
    pub invite: String,
    pub hubs: Vec<String>,
    pub hub_name: Option<String>,
    pub hub_id: Option<String>,
    pub label: Option<String>,
    pub expires_at: Option<String>,
    pub legacy_admin_json: bool,
}

impl fmt::Debug for InviteFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InviteFile")
            .field("version", &self.version)
            .field("invite", &"<redacted>")
            .field("hubs", &self.hubs)
            .field("hub_name", &self.hub_name)
            .field("hub_id", &self.hub_id)
            .field("label", &self.label)
            .field("expires_at", &self.expires_at)
            .field("legacy_admin_json", &self.legacy_admin_json)
            .finish()
    }
}

/// Safe UI preview of a `.mailhub-invite` file (never carries the raw invite code).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InviteFilePreview {
    pub hubs: Vec<String>,
    pub hub_name: Option<String>,
    pub hub_id: Option<String>,
    pub label: Option<String>,
    pub expires_at: Option<String>,
    pub legacy_admin_json: bool,
}

/// Result returned to shells after redeeming and joining a `.mailhub-invite` file.
/// Never carries the raw minted access token.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcceptInviteFileResult {
    pub url: String,
    pub hub_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub_id: Option<String>,
    pub token_id: String,
    pub kind: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_hint: Option<String>,
    pub already_connected: bool,
    pub re_enabled: bool,
}

/// Result of probing a `.mailhub-invite` file's hub without redeeming or persisting anything
/// (used during device linking where credentials stay ephemeral until confirmation).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProbeInviteFileResult {
    pub url: String,
    pub hub_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub max_attachment_bytes: u64,
    pub secure: bool,
    pub features: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invite_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

fn sanitize_text(raw: Option<&str>, max_chars: usize) -> Option<String> {
    let s = raw?;
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(max_chars).collect())
    }
}

fn validate_hub_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid("Invite file contains an empty hub address.".into()));
    }
    if trimmed.len() > 255 {
        return Err(Error::Invalid("Invite file hub address is too long.".into()));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Error::Invalid("Invite file hub address contains invalid whitespace or control characters.".into()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(Error::Invalid("Invite file hub address must start with http:// or https://.".into()));
    }
    if trimmed.contains('?') || trimmed.contains('#') {
        return Err(Error::Invalid("Invite file hub address cannot include a query or fragment.".into()));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| Error::Invalid("Invite file contains an invalid hub address.".into()))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::Invalid("Invite file hub address cannot include credentials.".into()));
    }
    if parsed.path() != "" && parsed.path() != "/" {
        return Err(Error::Invalid("Invite file hub address cannot include a path.".into()));
    }
    Ok(HubAddress::parse(trimmed)?.to_string())
}

fn validate_invite_code(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 6 || trimmed.len() > 256 || !trimmed.starts_with("mhi1_") {
        return Err(Error::Invalid("Invite file does not contain a valid mhi1_ invite code.".into()));
    }
    if !trimmed.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err(Error::Invalid("Invite file invite code contains invalid characters.".into()));
    }
    Ok(trimmed.to_owned())
}

fn parse_expires_at(val: Option<&serde_json::Value>) -> Option<String> {
    match val {
        Some(serde_json::Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.len() > 64 || !trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Some(serde_json::Value::Number(n)) => n.as_i64().map(|secs| secs.to_string()),
        _ => None,
    }
}

/// True when a browser page (Hubchat Web) may call `url` (`https://` or local loopback `http://`).
pub fn page_can_reach_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return url.starts_with("https://");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

impl InviteFile {
    /// Parse a `.mailhub-invite` v1 JSON document or legacy Mail hub 2.10.0
    /// `invite create --json` output.
    pub fn parse(raw: &str) -> Result<Self> {
        if raw.len() > MAX_INVITE_FILE_BYTES {
            return Err(Error::Invalid(format!(
                "Invite file is too large (maximum {} KiB).",
                MAX_INVITE_FILE_BYTES / 1024
            )));
        }
        let text = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim();
        if text.is_empty() {
            return Err(Error::Invalid("Invite file is empty.".into()));
        }
        let val: serde_json::Value = serde_json::from_str(text)
            .map_err(|_| Error::Invalid("Not a valid .mailhub-invite file (expected JSON).".into()))?;
        let obj = val
            .as_object()
            .ok_or_else(|| Error::Invalid("Not a valid .mailhub-invite file (expected a JSON object).".into()))?;

        let format_val = obj.get("format");
        let legacy_admin_json = match format_val {
            None | Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::String(s)) if s == INVITE_FILE_FORMAT => false,
            Some(_) => {
                return Err(Error::Invalid(
                    "Not a recognized mail hub invite file (unexpected format field).".into(),
                ));
            }
        };

        let version = if legacy_admin_json {
            INVITE_FILE_VERSION
        } else {
            let v = obj
                .get("version")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| Error::Invalid("Invite file is missing a valid version number.".into()))?;
            if v == 0 {
                return Err(Error::Invalid("Invite file has an invalid version number.".into()));
            }
            if v > u64::from(INVITE_FILE_VERSION) {
                return Err(Error::Invalid(format!(
                    "This invite file uses a newer format (version {v}). Update Hubchat to open it."
                )));
            }
            v as u32
        };

        let invite_raw = obj
            .get("invite")
            .and_then(|v| v.as_str())
            .ok_or_else(|| Error::Invalid("Invite file is missing its invite code.".into()))?;
        let invite = validate_invite_code(invite_raw)?;

        let mut hubs = Vec::new();
        if !legacy_admin_json {
            if let Some(hubs_val) = obj.get("hubs") {
                if !hubs_val.is_null() {
                    let arr = hubs_val
                        .as_array()
                        .ok_or_else(|| Error::Invalid("Invite file `hubs` field must be an array.".into()))?;
                    if arr.len() > MAX_INVITE_HUBS {
                        return Err(Error::Invalid(format!(
                            "Invite file lists too many hub addresses (maximum {MAX_INVITE_HUBS})."
                        )));
                    }
                    for item in arr {
                        let s = item
                            .as_str()
                            .ok_or_else(|| Error::Invalid("Invite file `hubs` entries must be strings.".into()))?;
                        let norm = validate_hub_url(s)?;
                        if !hubs.contains(&norm) {
                            hubs.push(norm);
                        }
                    }
                }
            } else if let Some(single) = obj.get("hub").and_then(|v| v.as_str()) {
                let norm = validate_hub_url(single)?;
                hubs.push(norm);
            }
        }

        let hub_name = if legacy_admin_json {
            None
        } else {
            sanitize_text(obj.get("hub_name").and_then(|v| v.as_str()), 64)
        };
        let hub_id = if legacy_admin_json {
            None
        } else {
            obj.get("hub_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| (0x21..=0x7e).contains(&b)))
                .map(str::to_owned)
        };
        let label = sanitize_text(obj.get("label").and_then(|v| v.as_str()), 128);
        let expires_at = parse_expires_at(obj.get("expires_at"));

        Ok(Self {
            version,
            invite,
            hubs,
            hub_name,
            hub_id,
            label,
            expires_at,
            legacy_admin_json,
        })
    }

    pub fn preview(&self) -> InviteFilePreview {
        InviteFilePreview {
            hubs: self.hubs.clone(),
            hub_name: self.hub_name.clone(),
            hub_id: self.hub_id.clone(),
            label: self.label.clone(),
            expires_at: self.expires_at.clone(),
            legacy_admin_json: self.legacy_admin_json,
        }
    }
}

/// Resolve and pre-flight verify the hub for an invite file before redeeming.
///
/// - Uses `hub_address` when supplied (address-less "connect first" or explicit hub modal);
///   otherwise tries `file.hubs` in order.
/// - Enforces `allow_http == false` (Hubchat Web HTTPS-only) before making network requests.
/// - Checks `health.hub_id` ONLY when `file.hub_id` is present; skips when absent so an
///   address-less file can be attempted against any hub (the hub decides without spending).
/// - Requires the hub to advertise `secure_hubs` before attempting redemption.
pub async fn resolve_invite_hub(
    file: &InviteFile,
    hub_address: Option<&str>,
    allow_http: bool,
    timeout: Duration,
) -> Result<(HubAddress, Health)> {
    let explicit = hub_address.map(str::trim).filter(|s| !s.is_empty());
    let mut candidates: Vec<HubAddress> = if let Some(addr_in) = explicit {
        HubAddress::candidates(addr_in)?
    } else if !file.hubs.is_empty() {
        let mut out = Vec::with_capacity(file.hubs.len());
        for h in &file.hubs {
            out.push(HubAddress::parse(h)?);
        }
        out
    } else {
        return Err(Error::Invalid(
            "This invite file has no hub address. Enter the hub address first.".into(),
        ));
    };

    if !allow_http {
        candidates.retain(|c| page_can_reach_url(c.as_str()));
        if candidates.is_empty() {
            return Err(Error::Invalid(
                "Hubchat Web can only reach a hub over HTTPS. Ask the hub's owner for its https:// address.".into(),
            ));
        }
    }

    let mut first_err: Option<(String, Error)> = None;
    let mut chosen: Option<(HubAddress, Health)> = None;
    let per_try = if candidates.len() > 1 {
        timeout.min(Duration::from_secs(10))
    } else {
        timeout
    };

    for cand in candidates {
        let client = HubClient::new(cand.clone());
        match crate::rt::time::timeout(per_try, client.healthz()).await {
            Ok(Ok(health)) => {
                chosen = Some((cand, health));
                break;
            }
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some((cand.to_string(), e));
                }
            }
            Err(_) => {
                if first_err.is_none() {
                    first_err = Some((
                        cand.to_string(),
                        Error::Invalid(format!("no answer within {} s", per_try.as_secs())),
                    ));
                }
            }
        }
    }

    let (addr, health) = match chosen {
        Some(pair) => pair,
        None => {
            let (url, err) = first_err.unwrap_or_else(|| {
                (String::new(), Error::Invalid("no hub address answered".into()))
            });
            return Err(Error::Invalid(format!("Couldn't reach {url}: {err}")));
        }
    };

    if let Some(expected_id) = file.hub_id.as_deref() {
        if health.hub_id.as_deref() != Some(expected_id) {
            let expected_name = file.hub_name.as_deref().unwrap_or("another hub");
            return Err(Error::Invalid(format!(
                "This invite is for a different hub (\"{expected_name}\"), not \"{}\" — it does not match and was not spent.",
                health.name
            )));
        }
    }

    if !health.supports("secure_hubs") {
        return Err(Error::Invalid(format!(
            "{} ({}) does not support secure-hub invites (requires Mail hub 2.10 or newer).",
            health.name, addr
        )));
    }

    Ok((addr, health))
}

/// Probe a `.mailhub-invite` file without redeeming or persisting anything (for device linking).
pub async fn probe_invite_file(
    raw: &str,
    hub_address: Option<&str>,
    allow_http: bool,
) -> Result<(InviteFile, ProbeInviteFileResult)> {
    let file = InviteFile::parse(raw)?;
    let (addr, health) = resolve_invite_hub(&file, hub_address, allow_http, Duration::from_secs(20)).await?;
    let probe = ProbeInviteFileResult {
        url: addr.to_string(),
        hub_name: health.name.clone(),
        hub_id: health.hub_id.clone(),
        version: health.version.clone(),
        max_attachment_bytes: health.max_attachment_bytes(),
        secure: health.secure,
        features: health.features.clone(),
        invite_label: file.label.clone(),
        expires_at: file.expires_at.clone(),
    };
    Ok((file, probe))
}

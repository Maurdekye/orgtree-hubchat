//! Client for the mail hub protocol as served today (orgtree engine/mailhub,
//! app.py). One `HubClient` per hub. Every call except `healthz` authenticates
//! with `X-Org-Auth: <slug>:<secret>`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::{Error, Identity, Result};

/// The hub's default port when an `http` address names none.
pub const DEFAULT_PORT: u16 = 7370;
/// The ports a bare host is tried on, in order: the main port, a Docker
/// hub's relay-only door (host port), the relay-only door itself.
pub const DISCOVERY_PORTS: [u16; 3] = [DEFAULT_PORT, 7378, 7371];
/// Upload cap assumed for a hub that does not advertise one (today's hub).
pub const LEGACY_MAX_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
/// The hub caps a long poll at 55 s; we ask for that and allow slack on top.
pub const POLL_WAIT_SECS: u64 = 55;
/// Decoded response byte ceiling for operator-comparison `/healthz` probes.
/// Ordinary `healthz()` keeps its existing decoder untouched.
pub(crate) const COMPARISON_HEALTH_MAX_BYTES: usize = 64 * 1024;

/// Strict member token ID validator for secure-member comparison probes.
/// Requires non-empty, no surrounding whitespace, and no control characters.
/// Never treats `token.label` as identity or authority.
pub(crate) fn valid_member_token_id(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && !id.chars().any(char::is_control)
}

/// A normalised hub base URL: no scheme means http, http without a port means
/// :7370, https is left alone (a tunnelled hub listens on 443).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubAddress(String);

impl HubAddress {
    pub fn parse(input: &str) -> Result<Self> {
        let mut a = input.trim().trim_end_matches('/').to_owned();
        if a.is_empty() {
            return Err(Error::Invalid("enter a hub address".into()));
        }
        if !a.contains("://") {
            a = format!("http://{a}");
        }
        let mut u =
            Url::parse(&a).map_err(|e| Error::Invalid(format!("not a hub address: {e}")))?;
        match u.scheme() {
            "http" | "https" => {}
            s => return Err(Error::Invalid(format!("unsupported scheme {s}"))),
        }
        if u.host_str().is_none_or(str::is_empty) {
            return Err(Error::Invalid("the address has no host".into()));
        }
        // a typed :80 is kept (the URL itself drops a scheme's default port)
        if u.scheme() == "http" && u.port().is_none() && !has_port(&a) {
            let _ = u.set_port(Some(DEFAULT_PORT));
        }
        Ok(Self(u.as_str().trim_end_matches('/').to_owned()))
    }

    /// Where to look for a hub the user typed (user 23:46Z: no port to
    /// enter). A bare host, without scheme or port, is tried as the main port
    /// 7370, then 7378 (a Docker hub's relay-only door), then 7371 (the door
    /// itself, Orgtree's included), then https (a tunnel), in that order of
    /// preference; anything else is used as typed.
    pub fn candidates(input: &str) -> Result<Vec<Self>> {
        let typed = Self::parse(input)?;
        let t = input.trim().trim_end_matches('/');
        let authority = t.split(['/', '?', '#']).next().unwrap_or("");
        if t.contains("://") || has_port(t) || authority.len() != t.len() {
            return Ok(vec![typed]);
        }
        let mut all: Vec<Self> = DISCOVERY_PORTS
            .iter()
            .map(|p| Self::parse(&format!("http://{authority}:{p}")))
            .collect::<Result<_>>()?;
        all.push(Self::parse(&format!("https://{authority}"))?);
        Ok(all)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn join(&self, path: &str) -> String {
        format!("{}{}", self.0, path)
    }
}

/// The address names a port (`host:8000`, `http://[::1]:7371/x`).
fn has_port(addr: &str) -> bool {
    let rest = addr.split_once("://").map_or(addr, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.rsplit_once(':').is_some_and(|(h, p)| {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && !h.ends_with(':')
    })
}

impl std::fmt::Display for HubAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

// ---------------------------------------------------------------- wire types

#[path = "hub_pictures.rs"]
mod hub_pictures;
pub(crate) use hub_pictures::{picture_http, picture_redirected, picture_refused, read_picture_wire, PICTURE_WHOLE};

/// Secure-hub access token wrapper: never exposed in Debug output and wiped on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretToken(String);

impl SecretToken {
    pub fn new(raw: impl Into<String>) -> Option<Self> {
        let s = raw.into();
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(Self(trimmed.to_owned()))
        }
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn hint(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        if chars.len() <= 4 {
            "••••".to_owned()
        } else {
            let tail: String = chars[chars.len() - 4..].iter().collect();
            format!("••••{tail}")
        }
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(self.0.as_bytes());
        h.finalize().into()
    }
}

impl std::fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretToken([redacted])")
    }
}

impl Drop for SecretToken {
    fn drop(&mut self) {
        // SAFETY: zeroing the String's backing UTF-8 bytes with 0x00 leaves valid UTF-8.
        let bytes = unsafe { self.0.as_bytes_mut() };
        for b in bytes.iter_mut() {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

/// Token probe echo returned by `GET /healthz` on Mail hub 2.10.0+ when
/// `X-Hub-Token` is sent.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct TokenProbe {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, alias = "role", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Result of `POST /api/tokens/redeem` (one-time invite redemption).
/// `Debug` redacts `token`.
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct RedeemedToken {
    pub token: String,
    pub id: String,
    #[serde(default, alias = "role")]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_hint: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub expires_at: Option<String>,
}

impl std::fmt::Debug for RedeemedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedeemedToken")
            .field("token", &"[redacted]")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("label", &self.label)
            .field("token_hint", &self.token_hint)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Health {
    pub ok: bool,
    pub name: String,
    #[serde(default)]
    pub retention_days: Option<i64>,
    /// Advertised by hubs that support large uploads (mail hub v2.0 and the
    /// raised-limit hub). Absent means the legacy 25 MiB.
    #[serde(default)]
    pub max_attachment_bytes: Option<u64>,
    /// Mail hub v2.0: protocol version and the additions it supports
    /// ("person", "profile", "reply_to", "sync", ...). Absent on older hubs.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
    /// How many addresses the hub holds (with the name and version, tells
    /// whether two addresses lead to the same hub).
    #[serde(default)]
    pub orgs: Option<u64>,
    /// The hub's clock in unix ms when it answered (v2.0.1, lazy_history).
    #[serde(default)]
    pub now: Option<i64>,
    /// Mail hub v2.0.1 (feature "door"), on the main port only: where its
    /// relay-only door listens. Absent when no door runs.
    #[serde(default)]
    pub door: Option<DoorAt>,
    /// Mail hub 2.4.0 (feature "translate"), on the main port only: whether
    /// it translates (`state`: off, ok, no_key, key_refused) and its spend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<serde_json::Value>,
    /// Mail hub 2.10.0 (`secure_hubs`): whether access tokens are enforced.
    #[serde(default)]
    pub secure: bool,
    /// Mail hub 2.10.0 (`secure_hubs`): stable opaque hub UUID for deduplication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_id: Option<String>,
    /// The hub's short name in feed mentions, and its earlier ones (admitted callers only).
    /// Absent before Mail hub 2.14.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former_slugs: Vec<String>,
    #[serde(default, skip_serializing)]
    pub route_key: serde_json::Value,
    #[serde(default, skip_serializing)]
    pub route_keys: serde_json::Value,
    /// Mail hub 2.11.0 (`feeds`): the largest page of posts the hub hands out
    /// (`HUB_MAX_FEED_HISTORY`); absent is unknown, never a default (A1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_feed_history: Option<u32>,
    /// Mail hub 2.10.0 (`secure_hubs`): true when `door` was withheld from an
    /// unauthenticated `/healthz` probe.
    #[serde(default)]
    pub door_redacted: bool,
    /// Mail hub 2.10.0 (`secure_hubs`): present when the request carried `X-Hub-Token`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<TokenProbe>,
}

/// Where a hub's relay-only door listens: `bind` is an IP address, and
/// 0.0.0.0 or :: mean every address of the hub's computer.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct DoorAt {
    pub port: u16,
    pub bind: String,
    /// Mail hub v2.0.2: the door's outside address as its operator typed it
    /// (HUB_PUBLIC_ADVERTISE: `host:port` or a URL), unchecked by the hub.
    #[serde(default)]
    pub advertise: Option<String>,
}

impl Health {
    pub(crate) fn names(&self) -> crate::hub_names::HubNames {
        crate::hub_names::HubNames::heard(self.slug.as_deref(), &self.former_slugs)
    }

    pub fn supports(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    /// Whether this hub translates (off, ok, no_key, key_refused); None from
    /// a hub without the feature, or through its door (which doesn't say).
    pub fn translation_state(&self) -> Option<String> {
        if !self.supports("translate") {
            return None;
        }
        let state = self.translation.as_ref()?.get("state")?.as_str()?;
        ["off", "ok", "no_key", "key_refused"].contains(&state).then(|| state.to_owned())
    }

    pub fn max_attachment_bytes(&self) -> u64 {
        self.max_attachment_bytes
            .unwrap_or(LEGACY_MAX_ATTACHMENT_BYTES)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Profile {
    /// "chat" or "org" today; anything else is stored as "org" by today's hub.
    pub kind: String,
    pub org_name: String,
    pub username: String,
    pub blurb: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct RosterEntry {
    pub slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture_owner: Option<String>,
    #[serde(default)]
    pub org_name: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub blurb: String,
    #[serde(default)]
    pub online: bool,
    /// Online, but no one can answer now (Mail hub 2.3.0): an org none of
    /// whose org-inbox holders can start a turn, a person away from Hubchat
    /// on all their devices for an hour. Hubs before 2.3.0 never say it.
    #[serde(default)]
    pub busy: bool,
    /// On Do not disturb (Mail hub 2.3.0): an org whose outside mail is set
    /// to Do not disturb, a part of busy. Hubs before it never say it.
    #[serde(default)]
    pub dnd: bool,
    #[serde(default)]
    pub last_seen: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<crate::pictures::PictureMeta>,
    /// The language this address reads in (Mail hub 2.4.0+ for people; 2.8.0
    /// `client_kinds` for all client kinds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Active now as the row was sent (Mail hub 2.6.0, feature
    /// `last_active`): a snapshot; a sync answer's `active_now` is the truth
    /// whenever it comes.
    #[serde(default)]
    pub active: bool,
    /// When they were last active (Mail hub 2.6.0): a person, Hubchat last in
    /// front; an org, an agent in charge of its org mailbox last finished a
    /// turn; an agent session, its last message sent. None: never, or not
    /// known, or a hub before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<String>,
    /// When the name, about line and kind were set (Mail hub 2.6.1 `profile_at`
    /// and 2.8.0 `client_kinds`, unix ms): `None` from a hub before it,
    /// `Some(None)` when it has no time for the field.
    #[serde(default, deserialize_with = "present_ms", skip_serializing_if = "Option::is_none")]
    pub name_at: Option<Option<i64>>,
    #[serde(default, deserialize_with = "present_ms", skip_serializing_if = "Option::is_none")]
    pub about_at: Option<Option<i64>>,
    #[serde(default, deserialize_with = "present_ms", skip_serializing_if = "Option::is_none")]
    pub kind_at: Option<Option<i64>>,
}

/// A time a hub may send as a number, as null, or not at all.
fn present_ms<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<i64>>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Null => Some(None),
        serde_json::Value::Number(n) => Some(n.as_i64()),
        _ => None,
    })
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Registered {
    pub name: String,
    #[serde(default)]
    pub retention_days: Option<i64>,
    #[serde(default)]
    pub roster: Vec<RosterEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct AttachmentMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub id: String,
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Envelope {
    pub id: String,
    pub from: String,
    pub to: String,
    pub body: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub sent_at: Option<String>,
    pub received_at: String,
    /// v2 (G3): the id of the message this one answers.
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentMeta>,
    /// Question cards and multi-reply (docs/question-cards.md), as the
    /// sender wrote it: untrusted until crate::questions has checked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Receipt {
    pub id: String,
    /// received | fetched | delivered | read
    pub state: String,
    #[serde(default)]
    pub fetched_at: Option<String>,
    #[serde(default)]
    pub delivered_at: Option<String>,
    #[serde(default)]
    pub read_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PollResult {
    pub name: String,
    /// v2: the hub's version (absent on v1 hubs).
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub messages: Vec<Envelope>,
    #[serde(default)]
    pub receipts: Vec<Receipt>,
    #[serde(default)]
    pub roster: Vec<RosterEntry>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Outgoing {
    /// Client-minted id: makes a retried send idempotent.
    pub id: String,
    pub to: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// `/api/threads/send` only: the hub's id of the thread this was
    /// written for. A thread made later under the same name has another id
    /// and does not take the message (422 `unknown_thread`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_ref: Option<String>,
    /// Only sent to hubs that list "reply_to" in /healthz features.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// v2 (G6): the body was uploaded like a file; `body` is then empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_part: Option<String>,
    /// Question cards and multi-reply: only to hubs that list "meta".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Value>,
}

impl Outgoing {
    pub fn new(to: &str, body: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            to: to.into(),
            body: body.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SendResult {
    pub id: String,
    pub received_at: String,
    #[serde(default)]
    pub duplicate: bool,
}

/// Transfer progress: bytes done of total. Called often; keep it cheap.
pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// Set to cancel an in-flight transfer.
#[derive(Clone)]
pub struct CancelFlag(Arc<tokio::sync::watch::Sender<bool>>);

impl Default for CancelFlag {
    fn default() -> Self {
        Self(Arc::new(tokio::sync::watch::channel(false).0))
    }
}

impl CancelFlag {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }
    pub(crate) fn same(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }

    /// Short synchronous publication only. The watch read lock serializes this
    /// action with cancel's send_replace; never await or cancel this flag here.
    pub(crate) fn while_active<T>(&self, action: impl FnOnce() -> T) -> Option<T> {
        let cancelled = self.0.borrow();
        if *cancelled { None } else { Some(action()) }
    }

    pub(crate) async fn cancelled(&self) {
        let mut changes = self.0.subscribe();
        loop {
            if *changes.borrow_and_update() {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
    /// Cancellation also interrupts waiting for headers, a stalled body or
    /// a completion response, not just the arrival of the next data chunk.
    pub(crate) async fn run<T>(
        &self,
        work: impl std::future::Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.cancelled() => Err(Error::Cancelled),
            result = work => result,
        }
    }
}

// -------------------------------------------------------------------- client

#[derive(Default)]
struct Credentials {
    token: Option<SecretToken>,
    bound: bool,
    generation: u64,
}

/// Hold through the synchronous pin transaction only. Never acquire the
/// async stream mutex here: a long poll may own it for nearly a minute.
pub(crate) struct ComparisonGuard<'a> {
    credentials: std::sync::MutexGuard<'a, Credentials>,
    #[cfg(not(target_arch = "wasm32"))]
    connection: std::sync::MutexGuard<'a, u64>,
}

impl ComparisonGuard<'_> {
    pub(crate) fn stamp(&self) -> (u64, u64) {
        #[cfg(not(target_arch = "wasm32"))]
        let epoch = *self.connection;
        // Web has no stream. Engine shutdown fences worker handover.
        #[cfg(target_arch = "wasm32")]
        let epoch = 0;
        (self.credentials.generation, epoch)
    }
}

#[derive(Clone)]
pub struct HubClient {
    addr: HubAddress,
    pub(crate) http: reqwest::Client,
    session_stop: CancelFlag,
    /// how `sync` is carried (the stream or the long poll); copies share it
    pub(crate) carrier: std::sync::Arc<crate::stream::Carrier>,
    /// Optional per-hub access token (`X-Hub-Token`); shared across clones so
    /// token updates and rotations apply immediately to every in-flight handle.
    access_token: std::sync::Arc<std::sync::Mutex<Credentials>>,
    #[cfg(test)]
    comparison_parse_entries:
        std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>>>,
}

impl HubClient {
    pub fn new(addr: HubAddress) -> Self {
        // the certificates a hub may present: the public list and the device's own roots (`tls.rs`)
        #[cfg(not(target_arch = "wasm32"))]
        let builder = crate::tls::http()
            .connect_timeout(Duration::from_secs(10))
            .tcp_keepalive(Duration::from_secs(30));
        // a browser owns its connections: every request carries its own time limit
        #[cfg(target_arch = "wasm32")]
        let builder = reqwest::Client::builder();
        let http = builder.build().expect("http client");
        Self {
            addr,
            http,
            session_stop: CancelFlag::default(),
            carrier: Default::default(),
            access_token: Default::default(),
            #[cfg(test)]
            comparison_parse_entries: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_comparison_parse_counter(
        &self,
        counter: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    ) {
        *self.comparison_parse_entries.lock().unwrap() = counter;
    }

    /// Configure a standalone client. Engine-owned clients, including
    /// auxiliary clones, accept changes only via Engine::set_hub_token.
    pub fn with_access_token(self, token: Option<String>) -> Self {
        self.set_access_token(token);
        self
    }

    /// Standalone only, as for with_access_token. An attempted override
    /// on a bound handle invalidates a comparison even if later restored.
    pub fn set_access_token(&self, token: Option<String>) {
        let mut cell = self.access_token.lock().unwrap();
        cell.generation = cell.generation.wrapping_add(1);
        if !cell.bound {
            cell.token = token.and_then(SecretToken::new);
        }
    }

    pub(crate) fn set_saved_token(&self, token: Option<String>) {
        let mut cell = self.access_token.lock().unwrap();
        cell.generation = cell.generation.wrapping_add(1);
        cell.token = token.and_then(SecretToken::new);
    }

    /// Strict comparison guard: requires a bound client and an actual present
    /// saved hub token matching the client's current token (never `None == None`).
    pub(crate) fn comparison_guard(
        &self,
        saved: Option<&SecretToken>,
    ) -> Option<ComparisonGuard<'_>> {
        self.comparison_guard_inner(saved, false)
    }

    /// Guard for reads on the signed-in session: a secure hub needs the saved
    /// member token, an open hub none (the signed org identity is the login).
    pub(crate) fn read_guard(
        &self,
        saved: Option<&SecretToken>,
        secure: bool,
    ) -> Option<ComparisonGuard<'_>> {
        self.comparison_guard_inner(saved, !secure)
    }

    /// Test-only explicit opt-out for legacy open-mode comparison fixtures.
    /// Still requires an actual saved token whenever `secure == true`.
    #[cfg(test)]
    pub(crate) fn comparison_guard_open_fixture_for_test(
        &self,
        saved: Option<&SecretToken>,
        secure: bool,
    ) -> Option<ComparisonGuard<'_>> {
        self.comparison_guard_inner(saved, !secure)
    }

    fn comparison_guard_inner(
        &self,
        saved: Option<&SecretToken>,
        allow_open_without_token: bool,
    ) -> Option<ComparisonGuard<'_>> {
        let credentials = self.access_token.lock().unwrap();
        if !credentials.bound || credentials.token.as_ref() != saved {
            return None;
        }
        if !allow_open_without_token && (saved.is_none() || credentials.token.is_none()) {
            return None;
        }
        Some(ComparisonGuard {
            credentials,
            #[cfg(not(target_arch = "wasm32"))]
            connection: self.carrier.connection_guard(),
        })
    }

    pub(crate) fn access_token_str(&self) -> Option<String> {
        self.access_token
            .lock()
            .unwrap()
            .token
            .as_ref()
            .map(|t| t.expose().to_owned())
    }

    pub fn has_access_token(&self) -> bool {
        self.access_token.lock().unwrap().token.is_some()
    }

    pub fn access_token_hint(&self) -> Option<String> {
        self.access_token
            .lock()
            .unwrap()
            .token
            .as_ref()
            .map(SecretToken::hint)
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn access_token_fingerprint(&self) -> Option<[u8; 32]> {
        self.access_token
            .lock()
            .unwrap()
            .token
            .as_ref()
            .map(SecretToken::fingerprint)
    }

    pub(crate) fn apply_hub_token(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.access_token_str() {
            Some(tok) => req.header("X-Hub-Token", tok),
            None => req,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn address_str(&self) -> &str { self.addr.as_str() }

    /// How the continuous sync is carried now, for the hub's status.
    pub async fn transport(&self) -> crate::stream::TransportStatus { self.carrier.status().await }

    /// Keep the carrier's cached `/healthz` metadata aligned with `Engine::session`.
    pub(crate) async fn note_health(&self, health: &Health) { self.carrier.note_health(health).await; }

    /// Open the stream now, when it is what `sync` would use.
    pub(crate) async fn open_stream(&self, me: &Identity) { self.carrier.open_early(self, me).await; }

    /// Carry `sync` by long polling for a while.
    pub(crate) async fn leave_stream(&self) { self.carrier.leave().await; }

    /// Monotonic counter incremented when the stream carrier drops or reconnects.
    pub(crate) async fn carrier_epoch(&self) -> u64 { self.carrier.epoch().await }

    /// Copied clients share the originating runtime cancellation generation.
    pub(crate) fn bind_stop(mut self, stop: CancelFlag) -> Self {
        self.access_token.lock().unwrap().bound = true;
        self.session_stop = stop;
        self
    }
    pub(crate) fn detached(mut self) -> Self { self.session_stop = CancelFlag::default(); self }
    pub fn session_cancelled(&self) -> bool { self.session_stop.is_cancelled() }
    pub(crate) fn session_commit<T>(&self, action: impl FnOnce() -> T) -> Option<T> {
        self.session_stop.while_active(action)
    }
    pub fn session_work<'a, T: 'a>(&'a self, work: impl std::future::Future<Output=Result<T>> + 'a) -> impl std::future::Future<Output=Result<T>> + 'a {
        // Box before constructing the guard future: nested upload/control calls
        // must not multiply large inline future frames on worker stacks.
        let work = Box::pin(work);
        async move {
            self.session_stop.run(work).await.map_err(|e| if self.session_cancelled() { Error::FilePaused } else { e })
        }
    }

    pub fn address(&self) -> &HubAddress {
        &self.addr
    }

    /// Probe: is something there, and is it a mail hub? Sends `X-Hub-Token`
    /// when configured so a secure hub returns unredacted metadata and a
    /// `token` validity echo.
    pub async fn healthz(&self) -> Result<Health> {
        self.session_work(async {
            let wire = crate::diag::Wire::start(self.addr.as_str(), "GET", "/healthz");
            let resp = match self
                .apply_hub_token(
                    self.http
                        .get(self.addr.join("/healthz"))
                        .timeout(Duration::from_secs(10)),
                )
                .send()
                .await
            {
                Ok(resp) => resp,
                Err(e) => {
                    let e = Error::from(e);
                    wire.failed(&e);
                    return Err(e);
                }
            };
            wire.status(resp.status().as_u16());
            if !resp.status().is_success() {
                return Err(Error::NotAHub(format!(
                    "/healthz answered {}",
                    resp.status()
                )));
            }
            let text = resp.text().await?;
            let h: Health = serde_json::from_str(&text)
                .map_err(|_| Error::NotAHub("unexpected /healthz reply".into()))?;
            if !h.ok {
                return Err(Error::NotAHub("/healthz is not ok".into()));
            }
            Ok(h)
        })
        .await
    }

    /// Strict secure-member-only comparison health probe: exact HTTP 200,
    /// decoded body capped at `COMPARISON_HEALTH_MAX_BYTES` before parsing,
    /// unique-key JSON, explicit `secure: true`, `retained_copy_reads_v1`,
    /// non-redacted metadata, and raw/typed valid member `token.id`.
    pub(crate) async fn comparison_health(&self) -> Result<Health> {
        self.probe_comparison_health(false).await
    }

    /// The same strict probe on the signed-in session, open hubs included: a
    /// secure hub's answer still has to name our valid member token.
    pub(crate) async fn signed_in_health(&self) -> Result<Health> {
        self.probe_comparison_health(true).await
    }

    /// Test-only explicit fixture opt-out for legacy open-mode comparison hubs.
    /// Enforces the exact same 200 / 64 KiB / unique-key / R1 / redaction
    /// checks and still applies full strict member-ID validation whenever
    /// `secure: true`.
    #[cfg(test)]
    pub(crate) async fn comparison_health_open_fixture_for_test(&self) -> Result<Health> {
        self.probe_comparison_health(true).await
    }

    async fn probe_comparison_health(&self, allow_open: bool) -> Result<Health> {
        self.session_work(async {
            if !allow_open && !self.has_access_token() {
                return Err(Error::NotAHub("incomplete verification health".into()));
            }
            let wire = crate::diag::Wire::start(self.addr.as_str(), "GET", "/healthz");
            let resp = match self
                .apply_hub_token(
                    self.http
                        .get(self.addr.join("/healthz"))
                        .timeout(Duration::from_secs(10)),
                )
                .send()
                .await
            {
                Ok(resp) => resp,
                Err(e) => {
                    let e = Error::from(e);
                    wire.failed(&e);
                    return Err(e);
                }
            };
            wire.status(resp.status().as_u16());
            if resp.status() != reqwest::StatusCode::OK {
                return Err(Error::NotAHub(format!(
                    "/healthz answered {}",
                    resp.status()
                )));
            }
            if resp
                .content_length()
                .is_some_and(|len| len > COMPARISON_HEALTH_MAX_BYTES as u64)
            {
                return Err(Error::BodyTooLarge(COMPARISON_HEALTH_MAX_BYTES as u64));
            }
            let mut stream = resp.bytes_stream();
            let mut raw_bytes = Vec::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                if raw_bytes.len().saturating_add(chunk.len()) > COMPARISON_HEALTH_MAX_BYTES {
                    return Err(Error::BodyTooLarge(COMPARISON_HEALTH_MAX_BYTES as u64));
                }
                raw_bytes.extend_from_slice(&chunk);
            }
            #[cfg(test)]
            if let Some(counter) = self.comparison_parse_entries.lock().unwrap().as_ref() {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            let raw = orgtree_mailhub_routing::wire::parse_unique(&raw_bytes)
                .map_err(|_| Error::NotAHub("invalid verification health".into()))?;
            let Some(raw_obj) = raw.as_object() else {
                return Err(Error::NotAHub("unexpected /healthz reply".into()));
            };
            let h: Health = serde_json::from_value(raw.clone())
                .map_err(|_| Error::NotAHub("unexpected /healthz reply".into()))?;
            let raw_secure = raw_obj.get("secure").and_then(serde_json::Value::as_bool);
            if raw_obj.get("ok").and_then(serde_json::Value::as_bool) != Some(true)
                || !h.ok
                || raw_secure != Some(h.secure)
                || (!allow_open && !h.secure)
                || h.door_redacted
                || raw_obj
                    .get("door_redacted")
                    .is_some_and(|v| v.as_bool() != Some(false))
                || !h.supports(crate::engine::RETAINED_COPY_READS_V1)
            {
                return Err(Error::NotAHub("incomplete verification health".into()));
            }
            if h.secure {
                let Some(tok) = raw_obj.get("token").and_then(serde_json::Value::as_object) else {
                    return Err(Error::NotAHub("incomplete verification health".into()));
                };
                let Some(typed_tok) = h.token.as_ref() else {
                    return Err(Error::NotAHub("incomplete verification health".into()));
                };
                let raw_valid = tok.get("valid").and_then(serde_json::Value::as_bool);
                let raw_kind = tok.get("kind").and_then(serde_json::Value::as_str);
                let raw_id = tok.get("id").and_then(serde_json::Value::as_str);
                if !self.has_access_token()
                    || raw_valid != Some(true)
                    || !typed_tok.valid
                    || raw_kind != Some("member")
                    || typed_tok.kind.as_deref() != Some("member")
                    || raw_id.is_none_or(|id| !valid_member_token_id(id))
                    || typed_tok.id.as_deref() != raw_id
                {
                    return Err(Error::NotAHub("incomplete verification health".into()));
                }
            }
            // an open hub asks for no token, so what it thinks of an old one
            // still saved for it decides nothing
            Ok(h)
        })
        .await
    }

    /// Register (or refresh) our address. 403 = the id.tag is held by another
    /// secret, which cannot happen for a tag derived from our own secret
    /// unless the hash prefix collides with someone else's id.
    pub async fn register(&self, me: &Identity, profile: &Profile) -> Result<Registered> {
        self.register_timed(me, profile, None, None).await
    }

    /// `register` with when the name and the about line were set (Mail hub
    /// 2.6.1, feature `profile_at`: it keeps the newest of each; older hubs
    /// ignore the times).
    pub async fn register_timed(&self, me: &Identity, profile: &Profile, name_at: Option<i64>, about_at: Option<i64>) -> Result<Registered> {
        self.session_work(async {
        #[derive(Serialize)]
        struct Req<'a> {
            slug: String,
            kind: &'a str,
            org_name: &'a str,
            username: &'a str,
            blurb: &'a str,
            client_kinds: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            name_at: Option<i64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            about_at: Option<i64>,
        }
        let req = Req {
            slug: me.address(),
            kind: &profile.kind,
            org_name: &profile.org_name,
            username: &profile.username,
            blurb: &profile.blurb,
            client_kinds: true,
            name_at,
            about_at,
        };
        self.post_json(me, "/api/register", &req, Duration::from_secs(20))
            .await
        }).await
    }

    /// v2 (G2): change our display name / about line. Only on hubs that
    /// list "profile" in their features.
    pub async fn set_profile(&self, me: &Identity, name: &str, about: &str) -> Result<()> {
        self.set_profile_timed(me, Some(name), Some(about), None, None).await.map(|_| ())
    }

    /// `set_profile` with each field's set time (Mail hub 2.6.1, feature
    /// `profile_at`). The hub keeps the newest of each field and answers with
    /// our entry as it now stands: the winners, which may not be what we sent.
    /// A field given as `None` is not sent (the hub leaves it alone).
    pub async fn set_profile_timed(&self, me: &Identity, name: Option<&str>, about: Option<&str>, name_at: Option<i64>, about_at: Option<i64>) -> Result<Option<RosterEntry>> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            profile: Option<RosterEntry>,
        }
        let mut body = serde_json::json!({ "client_kinds": true });
        if let Some(v) = name { body["name"] = v.into(); }
        if let Some(v) = about { body["about"] = v.into(); }
        if let Some(t) = name_at { body["name_at"] = t.into(); }
        if let Some(t) = about_at { body["about_at"] = t.into(); }
        let r: R = self.post_json(me, "/api/profile", &body, Duration::from_secs(20)).await?;
        Ok(r.profile.filter(|p| !p.slug.is_empty()))
        }).await
    }

    pub async fn unregister(&self, me: &Identity) -> Result<()> {
        self.session_work(async {
        let _: serde_json::Value = self
            .post_json(
                me,
                "/api/unregister",
                &serde_json::json!({}),
                Duration::from_secs(20),
            )
            .await?;
        Ok(())
        }).await
    }

    /// Long poll: returns as soon as there are messages or receipts for us,
    /// or after `wait_secs` (max 55) with just the roster.
    pub async fn poll(&self, me: &Identity, wait_secs: u64) -> Result<PollResult> {
        self.session_work(async {
        let wait = wait_secs.min(POLL_WAIT_SECS);
        let path = format!("/api/poll?wait={wait}");
        self.post_json(
            me,
            &path,
            &serde_json::json!({ "client_kinds": true }),
            Duration::from_secs(wait + 20),
        )
        .await
        }).await
    }

    /// Take custody: the hub stops offering these ids (state -> fetched).
    pub async fn ack(&self, me: &Identity, ids: &[String]) -> Result<u64> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            acked: u64,
        }
        let r: R = self
            .post_json(
                me,
                "/api/ack",
                &serde_json::json!({ "ids": ids }),
                Duration::from_secs(20),
            )
            .await?;
        Ok(r.acked)
        }).await
    }

    pub async fn send(&self, me: &Identity, msg: &Outgoing) -> Result<SendResult> {
        self.session_work(async {
        #[derive(Serialize)]
        struct Req<'a> {
            from: String,
            #[serde(flatten)]
            msg: &'a Outgoing,
        }
        self.post_json(
            me,
            "/api/send",
            &Req {
                from: me.address(),
                msg,
            },
            Duration::from_secs(60),
        )
        .await
        }).await
    }

    /// Tell senders we delivered/read their messages. `state` is
    /// "delivered", "read" or "seen"; `at` is an ISO timestamp.
    pub async fn receipts(&self, me: &Identity, items: &[(String, &str, String)]) -> Result<u64> {
        let flagged: Vec<(String, &str, String, Option<bool>)> = items
            .iter()
            .map(|(id, state, at)| (id.clone(), *state, at.clone(), None))
            .collect();
        self.receipts_with_flags(me, &flagged).await
    }

    /// Like `receipts`, with optional `read_receipts` boolean per entry
    /// (sent on `delivered` receipts so Mail hub 2.9.0+ records whether read
    /// receipts were OFF at delivery, ending the cancel window there).
    pub async fn receipts_with_flags(
        &self,
        me: &Identity,
        items: &[(String, &str, String, Option<bool>)],
    ) -> Result<u64> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            recorded: u64,
        }
        let list: Vec<_> = items
            .iter()
            .map(|(id, state, at, rr)| {
                let mut obj = serde_json::json!({"id": id, "state": state, "at": at});
                if let Some(on) = rr {
                    obj["read_receipts"] = serde_json::json!(on);
                }
                obj
            })
            .collect();
        let r: R = self
            .post_json(
                me,
                "/api/receipts",
                &serde_json::json!({ "receipts": list }),
                Duration::from_secs(20),
            )
            .await?;
        Ok(r.recorded)
        }).await
    }

    pub async fn roster(&self, me: &Identity) -> Result<Vec<RosterEntry>> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            roster: Vec<RosterEntry>,
        }
        let resp = self
            .apply_hub_token(
                self.http
                    .get(self.addr.join("/api/roster?client_kinds=1"))
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(20)),
            )
            .send()
            .await?;
        Ok(check(resp).await?.json::<R>().await?.roster)
        }).await
    }

    /// Stream a file to the hub without reading it into memory. Returns the
    /// attachment id to put in `Outgoing::attachments`.
    pub async fn upload_file(
        &self,
        me: &Identity,
        path: &Path,
        name: &str,
        progress: Option<Progress>,
        cancel: CancelFlag,
    ) -> Result<AttachmentMeta> {
        self.session_work(async {
        let file = crate::rt::fs::File::open(path).await?;
        self.upload(me, file, name, progress, cancel).await
        }).await
    }

    /// Stream an already-open file (on Android: the descriptor behind a
    /// content:// URI) to the hub.
    pub async fn upload(
        &self,
        me: &Identity,
        file: crate::rt::fs::File,
        name: &str,
        progress: Option<Progress>,
        cancel: CancelFlag,
    ) -> Result<AttachmentMeta> {
        self.session_work(async {
        let stop = cancel.clone();
        stop.run(async move {
            let total = file.metadata().await?.len();
            let mut done = 0u64;
            let stream =
                tokio_util::io::ReaderStream::with_capacity(file, 256 * 1024).map(move |chunk| {
                    if cancel.is_cancelled() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "cancelled",
                        ));
                    }
                    if let Ok(c) = &chunk {
                        done += c.len() as u64;
                        if let Some(p) = &progress {
                            p(done, total);
                        }
                    }
                    chunk
                });
            #[derive(Deserialize)]
            struct R {
                id: String,
                bytes: u64,
            }
            let mut url = Url::parse(&self.addr.join("/api/attachments"))
                .map_err(|e| Error::Invalid(e.to_string()))?;
            url.query_pairs_mut().append_pair("name", name);
            let resp = self
                .apply_hub_token(
                    self.http
                        .post(url)
                        .header("X-Org-Auth", me.auth_header())
                        .header(reqwest::header::CONTENT_LENGTH, total)
                        .body(stream_body(stream).await?),
                )
                .send()
                .await?;
            let r: R = check(resp).await?.json().await?;
            if r.id.is_empty() || r.bytes != total {
                return Err(Error::Invalid(
                    "hub returned inconsistent upload completion".into(),
                ));
            }
            Ok(AttachmentMeta { sha256: None,
                id: r.id,
                name: name.to_owned(),
                bytes: r.bytes,
            })
        })
        .await
        }).await
    }

    /// Ask the hub for a copy of a file it stores, as this identity's own
    /// (feature `attachment-copy`, Mail hub 2.6.1): a new attachment to list
    /// in a send, with no bytes passing through this device. Allowed to
    /// whoever may download `attachment_id`.
    pub async fn copy_attachment(&self, me: &Identity, attachment_id: &str) -> Result<AttachmentMeta> {
        #[derive(Deserialize)]
        struct R {
            id: String,
            bytes: u64,
            #[serde(default)]
            name: String,
        }
        let r: R = self
            .post_json(me, "/api/attachments/copy", &serde_json::json!({ "from": attachment_id }), Duration::from_secs(30))
            .await?;
        if r.id.is_empty() {
            return Err(Error::Invalid("hub returned no id for the copy".into()));
        }
        Ok(AttachmentMeta { sha256: None, id: r.id, name: r.name, bytes: r.bytes })
    }

    /// Download an attachment to `dest` (written to `dest.part`, renamed when
    /// complete). 410 = the hub no longer has the file.
    pub async fn download_file(
        &self,
        me: &Identity,
        attachment_id: &str,
        dest: &Path,
        progress: Option<Progress>,
        cancel: CancelFlag,
    ) -> Result<u64> {
        let part = dest.with_extension(match dest.extension() {
            Some(e) => format!("{}.part", e.to_string_lossy()),
            None => "part".into(),
        });
        let stop = cancel.clone();
        let result = self.session_work(stop
            .run(async {
                let resp = self
                    .apply_hub_token(
                        self.http
                            .get(self.addr.join(&format!("/api/attachments/{attachment_id}")))
                            .header("X-Org-Auth", me.auth_header()),
                    )
                    .send()
                    .await?;
                let resp = check(resp).await?;
                let total = resp.content_length().unwrap_or(0);
                let mut out = crate::rt::fs::File::create(&part).await?;
                let mut done = 0u64;
                let mut body = resp.bytes_stream();
                while let Some(chunk) = body.next().await {
                    if cancel.is_cancelled() {
                        drop(out);
                        let _ = crate::rt::fs::remove_file(&part).await;
                        return Err(Error::Cancelled);
                    }
                    let chunk = chunk.map_err(|e| Error::Unreachable(e.to_string()))?;
                    out.write_all(&chunk).await?;
                    done += chunk.len() as u64;
                    if let Some(p) = &progress {
                        p(done, total.max(done));
                    }
                }
                out.flush().await?;
                out.sync_data().await?;
                drop(out);
                Ok(done)
            })).await;
        match result {
            Ok(done) => {
                // The complete flushed file now wins the cancellation race.
                // Never publish it inside a future that can return Cancelled.
                crate::rt::fs::rename(&part, dest).await?;
                Ok(done)
            }
            Err(e) => {
                if matches!(e, Error::Cancelled | Error::FilePaused) {
                    let _ = crate::rt::fs::remove_file(&part).await;
                }
                Err(e)
            }
        }
    }

    /// Redeem a one-time invite (`mhi1_...`) for a member access token via
    /// `POST /api/tokens/redeem`. Never sends `X-Hub-Token` or `X-Org-Auth`.
    pub async fn redeem_invite(&self, invite: &str, label: Option<&str>) -> Result<RedeemedToken> {
        let invite = invite.trim();
        if invite.is_empty() {
            return Err(Error::Invalid("invite code is empty".into()));
        }
        self.session_work(async {
            let wire = crate::diag::Wire::start(self.addr.as_str(), "POST", "/api/tokens/redeem");
            let mut body = serde_json::json!({ "invite": invite });
            if let Some(l) = label.map(str::trim).filter(|l| !l.is_empty()) {
                body["label"] = serde_json::Value::String(l.to_owned());
            }
            // Deliberately do NOT attach X-Hub-Token or X-Org-Auth on redeem,
            // and never follow HTTP redirects (which could forward the bearer invite).
            #[cfg(not(target_arch = "wasm32"))]
            let http = crate::tls::http()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(Error::from)?;
            #[cfg(target_arch = "wasm32")]
            let http = &self.http;
            let resp = match http
                .post(self.addr.join("/api/tokens/redeem"))
                .json(&body)
                .timeout(Duration::from_secs(20))
                .send()
                .await
            {
                Ok(resp) => resp,
                Err(e) => {
                    let e = Error::from(e);
                    wire.failed(&e);
                    return Err(e);
                }
            };
            let status = resp.status().as_u16();
            if resp.status().is_redirection() {
                let err = Error::Invalid(
                    "Hub redirected the invite request; redirects are not allowed when redeeming an invite.".into(),
                );
                wire.failed(&err);
                return Err(err);
            }
            let answer: Result<RedeemedToken> = async { Ok(check(resp).await?.json::<RedeemedToken>().await?) }.await;
            wire.answered(status, &answer);
            answer
        })
        .await
    }

    pub(crate) async fn post_json<B: Serialize + ?Sized, R: serde::de::DeserializeOwned>(
        &self,
        me: &Identity,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<R> {
        self.session_work(async {
        let wire = crate::diag::Wire::start(self.addr.as_str(), "POST", path);
        let resp = match self
            .apply_hub_token(
                self.http
                    .post(self.addr.join(path))
                    .header("X-Org-Auth", me.auth_header())
                    .json(body)
                    .timeout(timeout),
            )
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(e) => {
                let e = Error::from(e);
                wire.failed(&e);
                return Err(e);
            }
        };
        let status = resp.status().as_u16();
        let answer: Result<R> = async { Ok(check(resp).await?.json::<R>().await?) }.await;
        wire.answered(status, &answer);
        answer
        }).await
    }
}

/// The body of an upload, sent piece by piece as `stream` gives it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn stream_body<S>(stream: S) -> Result<reqwest::Body>
where
    S: futures_util::Stream<Item = std::io::Result<bytes::Bytes>> + Send + 'static,
{
    Ok(reqwest::Body::wrap_stream(stream))
}

/// The most a page holds in memory for one request body.
#[cfg(target_arch = "wasm32")]
const WEB_BODY_MAX: usize = 64 * 1024 * 1024;

/// A page cannot send a body piece by piece through this client: the pieces
/// are gathered and sent as one. A resumable upload asks for 8 MiB at a time;
/// a hub that takes a file only whole gets at most `WEB_BODY_MAX`.
#[cfg(target_arch = "wasm32")]
pub(crate) async fn stream_body<S>(stream: S) -> Result<reqwest::Body>
where
    S: futures_util::Stream<Item = std::io::Result<bytes::Bytes>> + 'static,
{
    futures_util::pin_mut!(stream);
    let mut all = Vec::new();
    while let Some(piece) = stream.next().await {
        let piece = piece?;
        if all.len() + piece.len() > WEB_BODY_MAX {
            return Err(Error::Invalid("This file is too large to send from Hubchat Web through this hub.".into()));
        }
        all.extend_from_slice(&piece);
    }
    Ok(reqwest::Body::from(all))
}

/// Parse an HTTP error status + body into `Error::HubToken` (for 403 JSON
/// responses whose `"code"` starts with `"hub_token_"`) or `Error::Hub`.
pub(crate) fn parse_hub_error(status: u16, text: String) -> Error {
    let parsed = serde_json::from_str::<serde_json::Value>(&text).ok();
    let detail = parsed
        .as_ref()
        .and_then(|v| {
            v.get("detail").map(|d| {
                d.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| d.to_string())
            })
        })
        .unwrap_or(text);
    if status == 403 {
        if let Some(code) = parsed
            .as_ref()
            .and_then(|v| v.get("code"))
            .and_then(|c| c.as_str())
            .filter(|c| c.starts_with("hub_token_"))
        {
            return Error::HubToken {
                code: code.to_owned(),
                detail,
            };
        }
    }
    Error::Hub { status, detail }
}

/// Turn an HTTP error status into `Error::HubToken` or `Error::Hub` with the hub's `detail`.
pub(crate) async fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let text = resp.text().await.unwrap_or_default();
    Err(parse_hub_error(status.as_u16(), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_hub_addresses() {
        let n = |s: &str| HubAddress::parse(s).unwrap().as_str().to_owned();
        assert_eq!(n("hub.office.lan"), "http://hub.office.lan:7370");
        assert_eq!(n("10.0.4.2:8000/"), "http://10.0.4.2:8000");
        assert_eq!(n("http://x"), "http://x:7370");
        assert_eq!(n("https://hub.example.com"), "https://hub.example.com");
        assert!(HubAddress::parse("  ").is_err());
        assert!(HubAddress::parse("ftp://x").is_err());
    }

    #[test]
    fn a_bare_host_is_looked_for_on_the_known_ports() {
        let c = |s: &str| -> Vec<String> {
            HubAddress::candidates(s)
                .unwrap()
                .iter()
                .map(|a| a.as_str().to_owned())
                .collect()
        };
        assert_eq!(
            c("star-hub"),
            [
                "http://star-hub:7370",
                "http://star-hub:7378",
                "http://star-hub:7371",
                "https://star-hub"
            ]
        );
        assert_eq!(c(" 100.64.1.2/ ").len(), 4);
        // an explicit port or URL is used as typed
        assert_eq!(c("star-hub:7378"), ["http://star-hub:7378"]);
        assert_eq!(c("star-hub:80"), ["http://star-hub"]);
        assert_eq!(c("http://star-hub"), ["http://star-hub:7370"]);
        assert_eq!(
            c("https://xyz.trycloudflare.com"),
            ["https://xyz.trycloudflare.com"]
        );
        assert_eq!(c("[::1]:7371"), ["http://[::1]:7371"]);
        assert_eq!(c("star-hub/some/path"), ["http://star-hub:7370/some/path"]);
        assert!(HubAddress::candidates(" ").is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn client_kinds_opt_in_is_sent_on_kind_reading_endpoints() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let log = log.clone();
                tokio::spawn(async move {
                    let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                    let (head, body) = loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&buf[..at]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        while buf.len() < at + 4 + len {
                            let n = stream.read(&mut chunk).await.unwrap_or(0);
                            if n == 0 {
                                return;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        break (head, String::from_utf8_lossy(&buf[at + 4..at + 4 + len]).to_string());
                    };
                    let target = head.split(' ').nth(1).unwrap_or("").to_string();
                    let path = target.split('?').next().unwrap_or("");
                    log.lock().unwrap().push((target.clone(), body));
                    let json = match path {
                        "/healthz" => r#"{"ok":true,"name":"ck-proof","version":"2.8.0","features":["sync","profile","directory","client_kinds"]}"#,
                        "/api/register" => r#"{"name":"ck-proof","roster":[]}"#,
                        "/api/profile" => r#"{"profile":{"slug":"me.000000","kind":"person"}}"#,
                        "/api/poll" => r#"{"name":"ck-proof","messages":[],"receipts":[],"roster":[]}"#,
                        "/api/roster" => r#"{"roster":[]}"#,
                        "/api/sync" => r#"{"name":"ck-proof","cursor":"1-0-0","changes":[],"roster":[],"more":false}"#,
                        "/api/directory" => r#"{"entries":[]}"#,
                        _ => r#"{"detail":"not found"}"#,
                    };
                    let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len());
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let me = Identity::generate("ck-optin").unwrap();
        let client = HubClient::new(HubAddress::parse(&url).unwrap());
        let profile = Profile { kind: "person".into(), org_name: "Me".into(), username: "me".into(), blurb: String::new() };

        client.register_timed(&me, &profile, None, None).await.unwrap();
        client.set_profile_timed(&me, Some("Me"), None, None, None).await.unwrap();
        client.poll(&me, 0).await.unwrap();
        client.roster(&me).await.unwrap();
        client.sync_with(&me, "dev1", "Dev", None, false, 0, None, None).await.unwrap();
        client.own_entry(&me).await.unwrap();
        task.abort();

        let reqs = seen.lock().unwrap().clone();
        let body_of = |prefix: &str| -> serde_json::Value {
            let b = reqs.iter().find(|(t, _)| t.starts_with(prefix)).map(|(_, b)| b.clone()).unwrap_or_default();
            serde_json::from_str(&b).unwrap_or(serde_json::Value::Null)
        };
        assert_eq!(body_of("/api/register")["client_kinds"], serde_json::json!(true), "/api/register must declare client_kinds");
        assert_eq!(body_of("/api/profile")["client_kinds"], serde_json::json!(true), "/api/profile must declare client_kinds");
        assert_eq!(body_of("/api/poll")["client_kinds"], serde_json::json!(true), "/api/poll must declare client_kinds");
        assert_eq!(body_of("/api/sync")["client_kinds"], serde_json::json!(true), "/api/sync must declare client_kinds");
        assert!(
            reqs.iter().any(|(t, _)| t.starts_with("/api/roster") && t.contains("client_kinds=1")),
            "/api/roster must pass client_kinds=1: {reqs:?}"
        );
        assert!(
            reqs.iter().any(|(t, _)| t.starts_with("/api/directory") && t.contains("client_kinds=1")),
            "/api/directory must pass client_kinds=1: {reqs:?}"
        );
    }
}

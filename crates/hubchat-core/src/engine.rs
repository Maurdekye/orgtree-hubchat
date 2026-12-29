//! The sync engine: one connection task per hub (register, long poll, ack,
//! receipts, roster) and one sender task that drains the outgoing queue.
//! Everything lands in the `Store`; the shell is told what changed through
//! `Host::event` and re-reads what it shows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tokio::sync::Notify;

use crate::hub::{CancelFlag, Outgoing, Profile};
use crate::store::{chats_key, clock_key, cursor_key, directory_refresh_key, later_key, start_key, Message, NewOutgoing, Store};
use crate::{Error, HubAddress, HubClient, Identity, Result};

/// First line of a reply's wire body (see `Engine::wire_body`).
pub const QUOTE_PREFIX: &str = "> ";

/// Remove the one-line quote a Hubchat reply carries, when the message also
/// names what it answers (so the quote is shown from the referenced message).
pub fn strip_quote(body: &str) -> &str {
    match body
        .strip_prefix(QUOTE_PREFIX)
        .and_then(|r| r.split_once('\n'))
    {
        Some((_, rest)) => rest,
        None => body,
    }
}

/// Bodies longer than this go to v2 hubs as an uploaded part (the hub takes
/// up to 32 MiB of JSON per send).
pub const BODY_INLINE_MAX: u64 = 16 * 1024 * 1024;

/// Files at least this big go through v2's resumable uploads.
pub const RESUMABLE_MIN: u64 = 8 * 1024 * 1024;

/// Long bodies (v2, G6) are fetched whole up to this size.
pub const LONG_BODY_FETCH_MAX: u64 = 64 * 1024 * 1024;

/// HTTP status codes on `/api/roster` during a required one-shot directory
/// refresh that represent transient/retryable failures rather than a hub that
/// permanently lacks the endpoint.
fn is_retryable_refresh_status(code: u16) -> bool {
    matches!(code, 401 | 408 | 429) || (code >= 500 && code != 501)
}

/// Back-off between reconnects (design F7: 8, 16, 32 s, then 32 s).
const BACKOFF: [u64; 3] = [8, 16, 32];

/// How long scrolling back waits for a hub that is still connecting.
const CONNECTING_GRACE: Duration = Duration::from_secs(4);

/// Messages per history page when scrolling back.
const HISTORY_PAGE: u32 = 50;
/// A hub connected later fills in each chat this device already has back to
/// what the chat shows, at most FILL_PAGES pages of FILL_PAGE per chat; the
/// rest pages in as the user scrolls back.
const FILL_PAGES: usize = 10;
const FILL_PAGE: u32 = 200;
/// Fill-in passes (docket hubchat-reliably-fetch-dm-history-from-every-con,
/// user 2026-11-29): one runs after each connect's catch-up, on a wake
/// (`retry_now`) and every FILL_EVERY while connected; passes of one hub are
/// at least FILL_SPACING apart (a trigger meanwhile waits, it isn't lost).
const FILL_EVERY: Duration = Duration::from_secs(30 * 60);
const FILL_SPACING: Duration = Duration::from_secs(20);
/// Re-fetch walks a chat's whole history on each hub, at most this many
/// pages of FILL_PAGE per hub per press.
const REFETCH_PAGES: usize = 100;

/// What one `refetch_chat` call did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Refetched {
    /// Messages new to this device.
    pub added: usize,
    /// Hubs that couldn't be asked (down, or the connection failed).
    pub unreachable: Vec<String>,
    /// Hubs whose history was longer than one press walks.
    pub more: Vec<String>,
}

/// What one `load_older` call did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct OlderPage {
    /// Messages new to this device.
    pub added: usize,
    /// Hubs with still older messages of this chat.
    pub more: Vec<String>,
    /// Hubs this device started from now on that couldn't be asked
    /// (offline): their older messages are not loaded yet.
    pub unreachable: Vec<String>,
}

/// One older page from one hub (`Engine::history_page`).
struct PageStep {
    /// Messages new to this device.
    added: usize,
    /// Existing messages that gained a new hub copy in `message_hubs`.
    holders_changed: bool,
    /// The chat's start on that hub is reached.
    done: bool,
    /// Hub clock, unix ms: the oldest message loaded through that hub.
    oldest_ms: Option<i64>,
}

/// A hub timestamp (RFC 3339, `Z`) in unix ms.
fn hub_ms(t: &str) -> Option<i64> {
    let st = humantime::parse_rfc3339_weak(t).ok()?;
    st.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as i64)
}

pub fn now() -> String {
    humantime::format_rfc3339_millis(crate::rt::system_now()).to_string()
}

/// What the engine reports to the shell. The shell re-reads the store.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A chat's messages or unread count changed.
    Chat { peer: String },
    /// An unread incoming message was removed (e.g. cancelled by its sender):
    /// the shell clears the OS notification when unread drops to zero, or
    /// silently replaces it with the remaining newest unread message.
    UnreadRemoved { owner: String, peer: String },
    /// A hub this device just connected filled in older messages of a chat
    /// it already had, possibly between rows on screen: the shell re-reads
    /// the chat's whole loaded range, not only its newest rows.
    ChatFilled { peer: String },
    /// A new incoming message (the shell decides whether to notify).
    Incoming {
        /// Immutable identity of the engine that received this message.
        owner: String,
        peer: String,
        id: String,
        /// The conversation the message was accepted into: a thread's `Thread.of`, read together with the
        /// message's chat when it was accepted (`Store::notice_target`). Empty for a plain chat, and for a
        /// thread's message whose conversation could not be proven then. It stays with the message while its
        /// notification waits (a translation), so a reply is never tied to a thread that took the name since.
        #[serde(skip_serializing_if = "String::is_empty")]
        of: String,
        preview: String,
        /// Another of our devices was in use when it came (user 23:50Z):
        /// no notification here.
        quiet: bool,
    },
    /// A hub's connection state changed.
    Hub { url: String },
    /// The merged directory changed.
    Directory,
    /// Our name or about line changed on another of our devices and is ours
    /// now (engine_profile).
    Profile,
    /// A typing heartbeat from `peer` came (hub feature `typing`): it is
    /// writing to us. The window shows it while the last one came within a
    /// second, by its own clock. Shown in the chat only: never a
    /// notification.
    Typing { peer: String },
    /// Our status changed: picked here, or picked on another of our devices
    /// and heard from a hub (`engine_status`).
    Status,
    /// The thread catalog changed (Mail hub 2.7.0, `engine_threads`): a
    /// thread was made, closed, reopened or removed, or what the other side
    /// reports for one moved. The shell re-reads the threads.
    Threads,
    /// A close or reopen picked on this device was not applied: the thread
    /// had changed on the hub since (`open` is the state it has). The shell
    /// says so once.
    ThreadKept { peer: String, open: bool },
    /// A peer added a reaction on a message (only emitted when live sync adds
    /// a new non-self reaction and `settings.notify_reactions` is enabled;
    /// removals, self-reactions, catch-up, reset and history never emit this).
    Reaction {
        owner: String,
        peer: String,
        message_id: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        of: String,
        actor: String,
        emoji: String,
        quiet: bool,
    },
    /// A queued local reaction was terminally refused by a hub (403/404/422)
    /// and reverted from optimistic UI.
    ReactionFailed {
        peer: String,
        message_id: String,
        reason: String,
    },
    /// Local immutable-copy preparation, before queue admission.
    Preparing {
        message_id: String,
        peer: String,
        name: String,
        done: u64,
        total: u64,
    },
    /// Upload or download progress for one attachment.
    Transfer {
        local_id: String,
        message_id: String,
        upload: bool,
        done: u64,
        total: u64,
    },
    /// Upload or download progress for one feed file (Mail hub 2.11.0 feeds):
    /// the window's `transfer` event with the feed's key, `message_id` being
    /// the post's id and `local_id` the file's (`FeedFile.local_id`).
    #[serde(rename = "transfer")]
    FeedTransfer {
        local_id: String,
        message_id: String,
        upload: bool,
        done: u64,
        total: u64,
        feed: String,
    },
    /// The feed list changed (engine_feeds): a feed joined or left, or its
    /// state, name, picture, unread count or last post changed.
    Feeds,
    /// A feed's posts or numbers changed: the window re-reads its timeline.
    /// `full`: rows may have changed anywhere (a reset or rebuild).
    Feed {
        key: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        full: bool,
        /// The viewing room met a hole (K66 V5.3): the copy isn't current and
        /// the feed isn't followed; a window being read asks `feedOpen` now,
        /// otherwise at its next return. At most once per feed in 10 s.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        stale: bool,
    },
    /// New posts in a subscribed feed that may notify (the shell decides by
    /// the notification settings, DND and what is on screen). `count` > 1:
    /// one summary; `catch_up`: what came while Hubchat was off, at most one
    /// per feed. Never for own posts, reactions, removals, names, pictures,
    /// mentions or a subscribe's backlog.
    FeedIncoming {
        owner: String,
        key: String,
        post_id: String,
        from: String,
        count: u64,
        preview: String,
        quiet: bool,
        catch_up: bool,
    },
    /// The hub's operator removed a feed (410 / `gone`). Said once.
    FeedGone { key: String },
    /// An answer `feedRefs` gave changed: the window re-asks for its chips.
    FeedRefs,
}

/// The platform side: events, opening picked files, where downloads go.
pub trait Host: Send + Sync + 'static {
    fn event(&self, ev: Event);
    /// File admission, completion or controls changed durable lifetime demand.
    /// Called without a database lease; ordinary incoming mail does not call it.
    fn file_work_changed(&self) {}
    /// Deliver or replace this device's failure notice. Success means the OS
    /// accepted it (or notifications were explicitly disabled). Replay uses the
    /// stable key; no database lease is held during this call.
    fn transfer_failed(&self, _notice: &crate::store::TransferFailure) -> std::io::Result<()> { Ok(()) }

    /// Open an attachment source: a path, or on Android a content:// URI.
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File>;
    /// Folder for downloaded attachments.
    fn download_dir(&self) -> PathBuf;
    /// Idempotent platform publication, called on a blocking worker. `key` is
    /// stable across retries/restarts. Keep the source until this returns and
    /// the core commits the destination. A repeated key must return the same
    /// published file (or retry its incomplete copy), never create a duplicate.
    /// None means this platform already uses the final Downloads directory.
    fn publish_download(&self, _key: &str, _path: &std::path::Path, _name: &str)
        -> std::io::Result<Option<String>> { Ok(None) }
    /// Best-effort removal of the platform's replay receipt, after the core
    /// committed the exported pointer. A failed cleanup must not fail a save.
    fn download_export_committed(&self, _key: &str) -> std::io::Result<()> { Ok(()) }
    /// Remove only abandoned private platform work; never remove public bytes.
    /// Desktop destinations are public, so the default deliberately does nothing.
    fn download_export_abandoned(&self, _key:&str, _source:&str)->std::io::Result<()> { Ok(()) }
    /// Private, persistent storage. Shells override this with their app-data folder.
    fn staging_dir(&self) -> PathBuf {
        self.download_dir().join(".hubchat-outbox")
    }
    /// Best-effort cleanup of a private temporary attachment source (such as an
    /// Android camera capture) once `Engine::admit_for` has committed its own
    /// staged copy. Never removes user files or captures still referenced by an
    /// unsent draft.
    fn release_staged_source(&self, _source: &str) {}
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum HubState {
    Connecting,
    Connected,
    /// Reachable but refused us, or not a hub. Needs the user.
    Refused,
    /// Hub enforces access tokens (`secure = true`) and has no valid token yet.
    /// Paused without reconnect backoff until a token is supplied or `/healthz`
    /// reports the hub is open/valid again.
    TokenRequired,
    Disconnected,
    Disabled,
}

#[derive(Debug, Clone, Serialize)]
pub struct HubStatus {
    pub url: String,
    pub name: String,
    pub state: HubState,
    pub error: Option<String>,
    /// Unix ms of the next reconnect attempt while disconnected.
    pub retry_at_ms: Option<u64>,
    pub max_attachment_bytes: u64,
    /// What the hub advertises in /healthz `features` (empty on older hubs).
    pub features: Vec<String>,
    /// The hub's software version as it reports it; None = unknown (v1 hubs).
    pub version: Option<String>,
    /// Unix ms when the last poll or sync answer was fully taken in.
    pub answered_ms: Option<u64>,
    /// Unix ms since which a poll or sync has been waiting for its answer
    /// (the hub parks one while it has no news).
    pub waiting_since_ms: Option<u64>,
    /// The hub's clock minus ours, in ms (hubs that report `now`): its
    /// received times are its own clock.
    pub clock_offset_ms: Option<i64>,
    /// Whether the hub translates (Mail hub 2.4.0): off, ok, no_key or
    /// key_refused; None when it doesn't say (no feature, or its door).
    pub translation: Option<String>,
    /// Persisted `hub.reactions.<url>` flag from the last `/healthz` read,
    /// allowing offline reaction queueing while connecting/disconnected.
    pub supports_reactions_cached: bool,
    /// Mail hub 2.10.0 (`secure_hubs`): whether this hub currently requires an access token.
    #[serde(default)]
    pub secure: bool,
    /// Whether this device currently holds a saved/in-memory token for this hub.
    #[serde(default)]
    pub has_token: bool,
    /// Non-secret suffix hint (`••••xxxx`) when a token is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_hint: Option<String>,
    /// Structured `hub_token_*` error code while in `TokenRequired`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_error: Option<String>,
    /// The hub's own id from /healthz (Mail hub feeds), kept per URL once it
    /// answered (`Store::hub_feeds`); feeds name the hub by it.
    pub hub_id: Option<String>,
    /// The hub's short name (hub_names.rs), kept per URL; None: it announces none.
    pub slug: Option<String>,
    /// The hub's `max_feed_history` (Mail hub 2.11.0); None: unknown.
    pub max_feed_history: Option<u32>,
}

struct HubRuntime {
    client: HubClient,
    status: HubStatus,
    retry_now: Arc<Notify>,
    /// Start the session over at once (a check: Android's periodic mode).
    kick: Arc<Notify>,
    /// Run a fill-in pass (`fill_loop`).
    fill: Arc<Notify>,
    stop: CancelFlag,
    /// Per-hub live read authorization grant for protected (routed) mail.
    read_grant: Option<engine_enrollment::ReadGrant>,
}

/// After this many answers in a row that came too late for their read grant,
/// sync stops asking for them again.
const CUT_SHORT_MAX: u32 = 3;

/// A request the hub hasn't answered for this long is parked: the hub
/// answers at once when it has news, so there is none.
const PARKED_AFTER_MS: u64 = 5000;

/// How a single connected hub session ended cleanly.
#[derive(Debug)]
enum SessionEnd {
    Stopped,
    /// The hub's version or `/healthz` capabilities changed mid-session: re-enter
    /// `session()` immediately with zero `Disconnected` flicker and reset failures.
    Reprobe(Option<crate::hub::Health>),
}

fn version_differs(seen: Option<&str>, session: Option<&str>) -> bool {
    matches!(seen, Some(v) if !v.is_empty() && Some(v) != session)
}

fn health_changed(prev: &crate::hub::Health, next: &crate::hub::Health) -> bool {
    prev.features != next.features
        || prev.version != next.version
        || prev.hub_id != next.hub_id
        || prev.names() != next.names()
        || prev.route_key != next.route_key
        || prev.route_keys != next.route_keys
        || prev.name != next.name
        || prev.max_attachment_bytes != next.max_attachment_bytes
        || prev.translation_state() != next.translation_state()
        || prev.secure != next.secure
        || prev.token != next.token
        || prev.door_redacted != next.door_redacted
}

const DEFAULT_TOKEN_RECHECK: Duration = Duration::from_secs(300);

fn token_code_detail(code: Option<&str>) -> String {
    match code {
        Some("hub_token_required") => "Hub requires an access token".into(),
        Some("hub_token_revoked") => "Access token has been revoked".into(),
        Some("hub_token_expired") => "Access token has expired".into(),
        Some("hub_token_scope") => "Access token does not have permission for this action".into(),
        _ => "Invalid hub access token".into(),
    }
}

pub struct Engine {
    /// Multi-hub copies may be read on hubs that advertise them: `true` in
    /// `Engine::new`, off only in tests of the off state.
    shell_route_enrollment: bool,
    /// Test-only explicit fixture opt-out for legacy pre-F1 open-mode comparison
    /// fixtures (`secure: false`). Production builds have no open-mode branch,
    /// and ordinary test constructors (`Engine::new` and
    /// `new_with_route_enrollment_for_test`) keep this strictly `false`.
    #[cfg(test)]
    allow_open_comparison_fixture: bool,
    enrollment: Mutex<engine_enrollment::Gate>,
    /// Who can be reached through which hub, as the hubs last said. In memory only.
    book: Mutex<orgtree_mailhub_routing::sender::Book>,
    /// Hubs that are connected but not recognised again yet, and since when (engine_legs.rs).
    unsettled: Mutex<HashMap<String, u64>>,
    /// Hubs that had said who is there before this start (`restore_people`).
    kept_hubs: Mutex<std::collections::HashSet<String>>,
    /// What was last kept of who is on a hub, and when (`keep_people`).
    people: Mutex<HashMap<String, (u64, Vec<(String, bool)>)>>,
    /// The hubs whose list of our own devices the `book` was told (`heed_own_devices`).
    own_told: Mutex<std::collections::HashSet<String>>,
    /// The hubs whose owed copies are being sent now, and whether it is those with files.
    finishing: Mutex<std::collections::HashSet<(String, bool)>>,
    /// How many answers in a row weren't taken in because the read grant went meanwhile, by hub.
    cut_short: Mutex<HashMap<String, u32>>,
    born: crate::rt::Instant,
    legs_wake: Notify,
    /// The same for messages with files, which have a loop of their own.
    file_legs_wake: Notify,
    /// Monotonic sequence identifying each freshly minted per-hub `ReadGrant`.
    next_read_grant_seq: std::sync::atomic::AtomicU64,
    store: Arc<Store>,
    me: Identity,
    profile: Mutex<Profile>,
    host: Arc<dyn Host>,
    hubs: Mutex<HashMap<String, HubRuntime>>,
    /// Per-hub access tokens loaded from the platform secret store (memory only, never in SQLite).
    tokens: Mutex<HashMap<String, crate::hub::SecretToken>>,
    /// Low-frequency `/healthz` recheck interval while a hub is in `TokenRequired`.
    token_recheck_interval: Mutex<Duration>,
    queue_changed: Notify,
    body_changed: Notify,
    picture_changed: tokio::sync::watch::Sender<()>,
    /// Set by shutdown(): the sender stops; hub tasks were stopped one by one.
    stopped: std::sync::atomic::AtomicBool,
    transfers: Mutex<HashMap<String, CancelFlag>>,
    send_writers: Mutex<std::collections::HashSet<String>>,
    /// Message ids whose cancel is racing an active send worker (`engine_cancel_send`).
    cancelling: Mutex<std::collections::HashSet<String>>,
    /// Notified whenever a `SendWriter` finishes so `cancel_message` wakes immediately.
    send_done: Arc<Notify>,
    download_publication: tokio::sync::Mutex<()>,
    file_slots: Arc<transfer_slots::TransferSlots>,
    preview_slots: tokio::sync::Semaphore,
    /// K68: the picture requests for feeds this device holds no row for, two
    /// on their way at once on the device (not shared with `preview_slots`).
    pub(crate) unlisted_picture_slots: tokio::sync::Semaphore,
    /// K68: one such request per feed at a time (key -> its gate).
    pub(crate) unlisted_picture_gates: Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    read_receipts: std::sync::atomic::AtomicBool,
    /// This installation's (device_id, device_name) for v2 sync.
    device: Mutex<(String, String)>,
    /// This device is in use (focused, recently touched): our other devices
    /// keep quiet while it is (user 23:50Z).
    active: std::sync::atomic::AtomicBool,
    /// The foreground thread open in the window, if any
    /// (`(contact, thread, orig_of)`), reported with each hub's originating
    /// `thread_ref` to hubs with `client_kinds` on `/api/devices/active`.
    open_thread: Mutex<Option<(String, String, Option<String>)>>,
    /// The drafts our user is writing now, for typing heartbeats
    /// (`engine_typing`; memory only).
    composing: engine_typing::Composing,
    /// Android push mode parks hub loops between foreground use and wake checks.
    suspended: tokio::sync::watch::Sender<bool>,
    files_paused: tokio::sync::watch::Sender<bool>,
    /// A status was picked here: each hub's sync, parked or not, tells its
    /// hub at once (`engine_status`).
    status_wake: Notify,
    /// New mail whose notification waits for its translation, and what
    /// wakes the wait (engine_translation).
    held: Mutex<Vec<engine_translation::Held>>,
    translation_wake: Notify,
    /// One history page at a time per hub and chat: scrolling back, a fill-in
    /// pass and Re-fetch may ask at once (`history_page`).
    paging: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Re-fetch's walk per hub and press: (pages, rows per page).
    refetch_limits: Mutex<(usize, u32)>,
    /// The time the last message queued here was stamped with, unix ms (`stamp`).
    last_stamp: Mutex<u64>,
    /// Each feed window's load in flight and its last failure, by feed key
    /// (engine_feeds `feed_open`; memory only).
    feed_loads: Mutex<HashMap<String, engine_feeds::FeedLoad>>,
    /// The feed keys whose picture this device is fetching for itself now
    /// (engine_feeds_write `fetch_owed_feed_pictures`; memory only).
    feed_pictures_fetching: Mutex<std::collections::HashSet<String>>,
    /// The viewing room (K66; engine_feeds_view; memory only): the feed on
    /// screen, each followed feed's fetch and back-off, the hubs that
    /// refused `feeds_view`; and what wakes the parked syncs when it changes.
    feed_room: Mutex<engine_feeds_view::Room>,
    room_wake: tokio::sync::watch::Sender<u64>,
    /// This engine, for background work started where only `&self` is at
    /// hand (the sync loop's feed news and connect).
    this: std::sync::Weak<Engine>,
    /// `feedRefs`' answers by (mention, via), kept for the window's life
    /// (engine_feeds; memory only).
    feed_refs: Mutex<HashMap<engine_feeds::RefAsk, (engine_feeds::RefHubs, engine_feeds::FeedRef)>>,
}

struct SendWriter<'a> {
    writers: &'a Mutex<std::collections::HashSet<String>>,
    done: &'a Notify,
    id: String,
}
impl Drop for SendWriter<'_> {
    fn drop(&mut self) {
        self.writers.lock().unwrap().remove(&self.id);
        self.done.notify_waiters();
    }
}

struct ReadGrantGuard<'a> {
    engine: &'a Engine,
    url: &'a str,
    grant_seq: Option<u64>,
}
impl Drop for ReadGrantGuard<'_> {
    fn drop(&mut self) {
        if let Some(seq) = self.grant_seq {
            self.engine.clear_read_grant(self.url, seq);
        }
    }
}

#[path="engine_enrollment.rs"]
mod engine_enrollment;
pub(crate) use engine_enrollment::RETAINED_COPY_READS_V1;
pub use engine_enrollment::Verification;

/// A hub's clock minus ours after an answer. The hub read its clock at some moment between question and answer, so the
/// answer gives bounds; when it held the request open, its middle says little. What is `known` stays while it is within
/// them and otherwise moves just inside: the estimate gets better with every quick answer and never wanders between two.
fn clock_offset(known: Option<i64>, hub_now: i64, asked: u64, answered: u64) -> i64 {
    let (least, most) = (hub_now - answered as i64, hub_now - asked as i64);
    match known {
        // our clock was put back meanwhile: no bounds
        Some(known) if least > most => known,
        Some(known) => known.clamp(least - 1, most + 1),
        None => least + (most - least) / 2,
    }
}

fn unix_ms() -> u64 {
    crate::rt::system_now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Engine {
    pub fn new(
        store: Arc<Store>,
        me: Identity,
        profile: Profile,
        host: Arc<dyn Host>,
    ) -> Arc<Self> {
        Self::new_inner(
            store,
            me,
            profile,
            host,
            true,
            #[cfg(test)]
            false,
        )
    }

    #[cfg(test)]
    pub(crate) fn new_with_route_enrollment_for_test(
        store: Arc<Store>,
        me: Identity,
        profile: Profile,
        host: Arc<dyn Host>,
        shell_route_enrollment: bool,
    ) -> Arc<Self> {
        Self::new_inner(store, me, profile, host, shell_route_enrollment, false)
    }

    #[cfg(test)]
    pub(crate) fn new_with_route_enrollment_open_fixture_for_test(
        store: Arc<Store>,
        me: Identity,
        profile: Profile,
        host: Arc<dyn Host>,
        shell_route_enrollment: bool,
    ) -> Arc<Self> {
        Self::new_inner(store, me, profile, host, shell_route_enrollment, true)
    }

    fn new_inner(
        store: Arc<Store>,
        me: Identity,
        profile: Profile,
        host: Arc<dyn Host>,
        shell_route_enrollment: bool,
        #[cfg(test)] allow_open_comparison_fixture: bool,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            shell_route_enrollment,
            #[cfg(test)]
            allow_open_comparison_fixture,
            enrollment: Mutex::new(Default::default()),
            book: Mutex::new(Default::default()),
            unsettled: Mutex::default(),
            finishing: Mutex::default(),
            kept_hubs: Mutex::default(),
            people: Mutex::default(),
            cut_short: Mutex::default(),
            own_told: Mutex::default(),
            born: crate::rt::Instant::now(),
            legs_wake: Notify::new(),
            file_legs_wake: Notify::new(),
            next_read_grant_seq: std::sync::atomic::AtomicU64::new(1),
            feed_pictures_fetching: Mutex::new(std::collections::HashSet::new()),
            feed_room: Mutex::new(Default::default()),
            room_wake: tokio::sync::watch::channel(0).0,
            store,
            me,
            profile: Mutex::new(profile),
            host,
            hubs: Mutex::new(HashMap::new()),
            tokens: Mutex::new(HashMap::new()),
            token_recheck_interval: Mutex::new(DEFAULT_TOKEN_RECHECK),
            queue_changed: Notify::new(),
            body_changed: Notify::new(),
            picture_changed: tokio::sync::watch::channel(()).0,
            stopped: std::sync::atomic::AtomicBool::new(false),
            transfers: Mutex::new(HashMap::new()),
            send_writers: Mutex::new(std::collections::HashSet::new()),
            cancelling: Mutex::new(std::collections::HashSet::new()),
            send_done: Arc::new(Notify::new()),
            download_publication: tokio::sync::Mutex::new(()),
            file_slots: Arc::new(transfer_slots::TransferSlots::default()),
            preview_slots: tokio::sync::Semaphore::new(2),
            unlisted_picture_slots: tokio::sync::Semaphore::new(2),
            unlisted_picture_gates: Mutex::new(std::collections::HashMap::new()),
            read_receipts: std::sync::atomic::AtomicBool::new(true),
            active: std::sync::atomic::AtomicBool::new(false),
            open_thread: Mutex::new(None),
            composing: Default::default(),
            suspended: tokio::sync::watch::channel(false).0,
            files_paused: tokio::sync::watch::channel(false).0,
            status_wake: Notify::new(),
            held: Mutex::new(Vec::new()),
            translation_wake: Notify::new(),
            paging: Mutex::new(HashMap::new()),
            refetch_limits: Mutex::new((REFETCH_PAGES, FILL_PAGE)),
            last_stamp: Mutex::new(0),
            feed_loads: Mutex::new(HashMap::new()),
            feed_refs: Mutex::new(HashMap::new()),
            device: Mutex::new((
                format!("hc-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
                "Hubchat".into(),
            )),
        })
    }

    pub fn me(&self) -> &Identity {
        &self.me
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Seed per-hub access tokens from the platform secret store before `start()`.
    pub fn load_hub_tokens(&self, map: HashMap<String, String>) {
        if map.is_empty() {
            return;
        }
        let mut updated = Vec::with_capacity(map.len());
        for (raw_url, raw_tok) in map {
            let url = HubAddress::parse(&raw_url)
                .map(|a| a.to_string())
                .unwrap_or(raw_url);
            updated.push((url, crate::hub::SecretToken::new(raw_tok)));
        }
        let mut admission = self.enrollment.lock().unwrap();
        admission.credentials_changed();
        let mut hubs = self.hubs.lock().unwrap();
        let mut tokens = self.tokens.lock().unwrap();
        for (url, secret) in updated {
            let has_token = secret.is_some();
            let hint = secret.as_ref().map(crate::hub::SecretToken::hint);
            let raw_opt = secret.as_ref().map(|t| t.expose().to_owned());
            if let Some(tok) = secret {
                tokens.insert(url.clone(), tok);
            }
            if let Some(rt) = hubs.get_mut(&url) {
                let tok = raw_opt.or_else(|| tokens.get(&url).map(|t| t.expose().to_owned()));
                rt.client.set_saved_token(tok);
                rt.read_grant = None;
                if has_token {
                    rt.status.has_token = true;
                    rt.status.token_hint = hint;
                }
            }
        }
    }

    pub fn hub_token_for(&self, url: &str) -> Option<String> {
        let norm = HubAddress::parse(url)
            .map(|a| a.to_string())
            .unwrap_or_else(|_| url.to_owned());
        self.tokens
            .lock()
            .unwrap()
            .get(&norm)
            .map(|t| t.expose().to_owned())
    }

    /// Set (`Some`) or clear (`None`) the access token for `url`, immediately
    /// updating live hub clients, clearing cached Web Push state so push
    /// re-registers under the new token (P1), and waking paused sessions.
    pub fn set_hub_token(&self, url: &str, token: Option<String>) -> Result<()> {
        let norm = HubAddress::parse(url)?.to_string();
        let secret = token.and_then(crate::hub::SecretToken::new);
        let has_token = secret.is_some();
        let hint = secret.as_ref().map(crate::hub::SecretToken::hint);
        let raw_opt = secret.as_ref().map(|t| t.expose().to_owned());
        let wake = {
            let mut admission = self.enrollment.lock().unwrap();
            admission.credentials_changed();
            let mut hubs = self.hubs.lock().unwrap();
            {
                let mut tokens = self.tokens.lock().unwrap();
                match secret {
                    Some(t) => {
                        tokens.insert(norm.clone(), t);
                    }
                    None => {
                        tokens.remove(&norm);
                    }
                }
            }
            if let Some(rt) = hubs.get_mut(&norm) {
                rt.client.set_saved_token(raw_opt);
                rt.read_grant = None;
                rt.status.has_token = has_token;
                rt.status.token_hint = hint;
                if has_token {
                    rt.status.token_error = None;
                }
                Some((rt.retry_now.clone(), rt.kick.clone()))
            } else {
                None
            }
        };
        // P1: force Web Push re-registration on this hub when a token is stored or changed
        // so Mail hub updates `admitted_by_token_id` on its push subscription row.
        let _ = self.store.delete_meta(&format!("webpush.said.{norm}"));
        if let Some((retry_now, kick)) = wake {
            retry_now.notify_one();
            kick.notify_one();
        }
        self.status_wake.notify_waiters();
        self.queue_changed.notify_one();
        self.host.event(Event::Hub { url: norm });
        Ok(())
    }

    pub fn clear_all_hub_tokens(&self) {
        let mut admission = self.enrollment.lock().unwrap();
        admission.credentials_changed();
        let mut hubs = self.hubs.lock().unwrap();
        self.tokens.lock().unwrap().clear();
        for rt in hubs.values_mut() {
            rt.client.set_saved_token(None);
            rt.read_grant = None;
            rt.status.has_token = false;
            rt.status.token_hint = None;
        }
    }

    pub fn set_token_recheck_interval(&self, interval: Duration) {
        *self.token_recheck_interval.lock().unwrap() = interval;
    }

    pub(crate) fn hub_stop_flag(&self, url: &str) -> Option<CancelFlag> {
        self.hubs.lock().unwrap().get(url).map(|h| h.stop.clone())
    }

    pub(crate) fn note_hub_token_failure(&self, url: &str, err: &Error) {
        let code = err.token_code().map(str::to_owned);
        let kick = {
            let mut hubs = self.hubs.lock().unwrap();
            let Some(rt) = hubs.get_mut(url) else {
                return;
            };
            rt.read_grant = None;
            rt.status.state = HubState::TokenRequired;
            rt.status.secure = true;
            rt.status.error = Some(err.to_string());
            rt.status.token_error = code;
            rt.status.retry_at_ms = None;
            rt.status.waiting_since_ms = None;
            rt.kick.clone()
        };
        self.host.event(Event::Hub { url: url.to_owned() });
        self.host.event(Event::Directory);
        kick.notify_one();
    }

    /// Start a task per stored hub plus the sender. Call once, inside a runtime.
    pub fn start(self: &Arc<Self>) -> Result<()> {
        self.restore_people()?;
        let hubs = self.store.hubs()?;
        tracing::info!(hubs = hubs.len(), enabled = hubs.iter().filter(|h| h.enabled).count(), "engine starting");
        for h in hubs {
            if !h.enabled { continue; }
            if let Ok(a) = HubAddress::parse(&h.url) {
                self.spawn_hub(a, h.name, h.max_attachment_bytes);
            }
        }
        let me = self.clone();
        crate::diag::spawn_engine(async move { me.sender_loop().await });
        let me = self.clone();
        crate::diag::spawn_engine(async move { me.legs_loop(false).await });
        let me = self.clone();
        crate::diag::spawn_engine(async move { me.legs_loop(true).await });
        let me = self.clone();
        crate::diag::spawn_engine(async move { me.body_loop().await });
        // notifications that wait for their translation (engine_translation)
        let me = self.clone();
        crate::rt::spawn(async move { me.held_loop().await });
        // in use: say so again before the hub's 90 s run out
        let me = self.clone();
        crate::rt::spawn(async move {
            loop {
                crate::rt::time::sleep(Duration::from_secs(60)).await;
                if me.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                if !*me.suspended.borrow() && me.active.load(std::sync::atomic::Ordering::Relaxed) {
                    me.report_active(true).await;
                }
            }
        });
        Ok(())
    }

    /// The UI says whether this device is in use (focused, touched in the
    /// last few minutes). A change is told to every hub that can carry it.
    pub fn set_active(self: &Arc<Self>, on: bool) {
        if !on {
            // no longer in use: nobody here is writing (typing)
            self.composing_ends();
        }
        if self.active.swap(on, std::sync::atomic::Ordering::Relaxed) != on {
            let me = self.clone();
            crate::rt::spawn(async move { me.report_active(on).await });
        }
    }

    /// Record which thread (if any) is open in the foreground window so hubs
    /// with `client_kinds` can track per-thread "active now" / "last seen".
    pub fn set_active_thread(self: &Arc<Self>, chat: Option<&str>) {
        let next = chat
            .map(crate::chat::split)
            .and_then(|(contact, thread)| {
                thread
                    .filter(|t| !contact.is_empty() && crate::chat::valid_thread(t))
                    .map(|t| {
                        let of = self.store.thread_of(contact, t).ok().flatten();
                        (contact.to_owned(), t.to_owned(), of)
                    })
            });
        let changed = {
            let mut cur = self.open_thread.lock().unwrap();
            if *cur == next {
                false
            } else {
                *cur = next;
                true
            }
        };
        if changed && self.active.load(std::sync::atomic::Ordering::Relaxed) {
            let me = self.clone();
            crate::rt::spawn(async move { me.report_active(true).await });
        }
    }

    /// Tell each hub with the "active" feature (best effort: a hub that
    /// misses it lets the last word expire after 90 s). Hubs with
    /// `client_kinds` also get the open foreground thread with that hub's
    /// originating `thread_ref` while active (skipped on hubs that do not hold
    /// that thread or after the conversation was dissolved and recreated).
    async fn report_active(&self, on: bool) {
        let (device_id, _) = self.device();
        let thread = if on { self.open_thread.lock().unwrap().clone() } else { None };
        let hub_refs: HashMap<String, String> = match &thread {
            Some((w, t, orig_of)) => {
                let cur_of = self.store.thread_of(w, t).ok().flatten();
                let same_conv = match (orig_of.as_deref(), cur_of.as_deref()) {
                    (Some(a), Some(b)) => a == b,
                    (Some(_), None) => false,
                    (None, _) => true,
                };
                if same_conv {
                    let pinned = self.store.send_hub(w).ok().flatten();
                    self.store
                        .thread_hubs(w, t)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|on_hub| !on_hub.id.is_empty() && pinned.as_deref().is_none_or(|p| p == on_hub.hub))
                        .map(|on_hub| (on_hub.hub, on_hub.id))
                        .collect()
                } else {
                    HashMap::new()
                }
            }
            None => HashMap::new(),
        };
        let clients: Vec<(String, HubClient, bool)> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, h)| h.status.features.iter().any(|f| f == "active"))
            .map(|(url, h)| (url.clone(), h.client.clone(), h.status.features.iter().any(|f| f == "client_kinds")))
            .collect();
        for (url, c, ck) in clients {
            let pair = if ck {
                thread.as_ref().and_then(|(w, t, _)| {
                    hub_refs.get(&url).map(|id| (w.as_str(), t.as_str(), Some(id.as_str())))
                })
            } else {
                None
            };
            let _ = c.set_active_in(&self.me, &device_id, on, pair).await;
        }
    }

    /// Name this installation for v2 hubs (stable id, shown name). Call
    /// before start().
    pub fn set_device(&self, id: &str, name: &str) {
        let mut gate = self.enrollment.lock().unwrap();
        gate.pending = None;
        let mut hubs = self.hubs.lock().unwrap();
        for rt in hubs.values_mut() {
            rt.read_grant = None;
        }
        *self.device.lock().unwrap() = (id.to_owned(), name.to_owned());
    }

    pub fn device(&self) -> (String, String) {
        self.device.lock().unwrap().clone()
    }

    /// Suspend ongoing hub requests while Android relies on push. Changing
    /// this wakes existing loops; a newly added hub sees the current value.
    pub fn set_suspended(&self, on: bool) {
        if on {
            self.composing_ends();
        }
        self.suspended.send_if_modified(|current| {
            if *current == on {
                false
            } else {
                *current = on;
                true
            }
        });
        self.queue_changed.notify_one();
    }

    /// Register a capability on every configured hub. The caller must keep
    /// the normal background connection until this succeeds everywhere.
    /// Errors deliberately contain no endpoint or upstream response body.
    pub async fn register_push(&self, endpoint: &str, p256dh: &str, auth: &str) -> Result<()> {
        let clients: Vec<HubClient> = self
            .hubs
            .lock()
            .unwrap()
            .values()
            .map(|h| h.client.clone())
            .collect();
        if clients.is_empty() {
            return Err(Error::Invalid(
                "Connect to a hub before enabling push.".into(),
            ));
        }
        let (device_id, _) = self.device();
        for client in clients {
            let health = client.healthz().await.map_err(|_| {
                Error::Invalid(
                    "A hub is unreachable; background connection remains enabled.".into(),
                )
            })?;
            if !health.supports("unifiedpush") {
                return Err(Error::Invalid(
                    "A hub needs an update before it can send UnifiedPush notifications.".into(),
                ));
            }
            let notify_on = self.store.meta("settings.notify").ok().flatten().as_deref() != Some("off");
            let reactions = notify_on && self.store.notify_reactions();
            client.register_push_with_reactions(&self.me, &device_id, endpoint, p256dh, auth, reactions).await
                .map_err(|_| Error::Invalid("A hub could not register push. Check its endpoint policy and device registration.".into()))?;
        }
        Ok(())
    }

    pub async fn unregister_push(&self) -> Result<()> {
        let clients: Vec<HubClient> = self
            .hubs
            .lock()
            .unwrap()
            .values()
            .map(|h| h.client.clone())
            .collect();
        let (device_id, _) = self.device();
        let mut failed = false;
        for client in clients {
            failed |= client.unregister_push(&self.me, &device_id).await.is_err();
        }
        if failed {
            Err(Error::Invalid(
                "A hub is unreachable; push removal will be retried.".into(),
            ))
        } else {
            Ok(())
        }
    }

    pub fn set_read_receipts(&self, on: bool) {
        self.read_receipts
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn profile(&self) -> Profile {
        self.profile.lock().unwrap().clone()
    }

    /// Change the display name and about line everywhere: through
    /// POST /api/profile on hubs that support it, by registering again on
    /// older hubs (which refresh the fields on re-registration).
    pub async fn set_profile(&self, name: &str, about: &str) -> Result<()> {
        // each changed field gets this moment as its time and is owed to
        // every saved hub (engine_profile); connected hubs are told now
        self.stamp_profile(name, about)?;
        let hubs: Vec<(HubClient, String, Vec<String>)> = self
            .hubs
            .lock()
            .unwrap()
            .values()
            .filter(|h| h.status.state == HubState::Connected)
            .map(|h| (h.client.clone(), h.client.address().as_str().to_owned(), h.status.features.clone()))
            .collect();
        for (client, url, features) in hubs {
            if let Err(e) = self.tell_profile(&client, &url, &features).await {
                // Not fatal: still owed, so the hub's next sync or register carries it.
                let _ = e;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ hubs

    /// Add a hub (it is kept even while unreachable) and connect to it.
    pub fn add_hub(self: &Arc<Self>, input: &str) -> Result<HubAddress> {
        let addr = HubAddress::parse(input)?;
        self.store.add_hub(addr.as_str(), &now())?;
        if self.store.hub_enabled(addr.as_str())? && !self.hubs.lock().unwrap().contains_key(addr.as_str()) {
            self.spawn_hub(addr.clone(), String::new(), None);
        }
        Ok(addr)
    }

    /// Parse, verify, redeem, and join a `.mailhub-invite` file in one step.
    ///
    /// Returns `(result, minted_token)` so the shell can persist the token to the
    /// platform secret store. Never mutates existing saved hubs or tokens on error.
    pub async fn accept_hub_invite_file(
        self: &Arc<Self>,
        raw: &str,
        hub_address: Option<&str>,
        allow_http: bool,
    ) -> Result<(crate::invite_file::AcceptInviteFileResult, String)> {
        let file = crate::invite_file::InviteFile::parse(raw)?;
        let (addr, health) = crate::invite_file::resolve_invite_hub(
            &file,
            hub_address,
            allow_http,
            Duration::from_secs(20),
        )
        .await?;
        let norm = addr.to_string();
        let device_label = {
            let (_, dname) = self.device();
            let trimmed = dname.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        };
        let redeemed = match HubClient::new(addr.clone())
            .redeem_invite(&file.invite, device_label.as_deref())
            .await
        {
            Ok(r) => r,
            Err(Error::Hub { status, detail }) if matches!(status, 401 | 403 | 404) => {
                let low = detail.to_ascii_lowercase();
                if low.contains("not found") || low.contains("unknown") || low.contains("invalid") {
                    return Err(Error::Invalid(format!(
                        "{} refused this invite (wrong hub or unknown invite — the invite was not spent).",
                        health.name
                    )));
                }
                return Err(Error::Invalid(format!(
                    "{} refused this invite: {detail}",
                    health.name
                )));
            }
            Err(Error::Hub { status, detail }) if matches!(status, 409 | 410) => {
                return Err(Error::Invalid(format!(
                    "{} could not redeem this invite: {detail}",
                    health.name
                )));
            }
            Err(e) => return Err(e),
        };

        let existing = self.store.hubs()?;
        let already_connected = existing.iter().any(|h| h.url == norm);
        let was_disabled = already_connected && !self.store.hub_enabled(&norm)?;

        // Update live token + clear webpush.said.<url> + wake TokenRequired before spawning.
        self.set_hub_token(&norm, Some(redeemed.token.clone()))?;
        if !already_connected {
            self.add_hub(&norm)?;
        } else if was_disabled {
            self.set_hub_enabled(&norm, true)?;
        }

        let res = crate::invite_file::AcceptInviteFileResult {
            url: norm,
            hub_name: health.name,
            hub_id: health.hub_id,
            token_id: redeemed.id,
            kind: redeemed.kind,
            label: redeemed.label,
            token_hint: redeemed.token_hint,
            already_connected,
            re_enabled: was_disabled,
        };
        Ok((res, redeemed.token))
    }

    /// Remove a hub; with `unregister` also take our address off it.
    pub async fn remove_hub(&self, url: &str, unregister: bool) -> Result<()> {
        let rt = {
            let mut gate=self.enrollment.lock().unwrap();
            gate.pending=None;
            self.hubs.lock().unwrap().remove(url)
        };
        if let Some(rt) = rt {
            let rt = HubRuntime { client: rt.client.detached(), ..rt };
            rt.stop.cancel();
            rt.retry_now.notify_one();
            rt.kick.notify_one();
            if rt.status.features.iter().any(|f| f == "unifiedpush") {
                let _ = rt.client.unregister_push(&self.me, &self.device().0).await;
            }
            // a browser's notifications: off this hub, or a new subscription is due
            self.forget_web_push(&rt.client, url).await;
            // deletes it still owes go now or never (best effort)
            if rt.status.state == HubState::Connected {
                let _ = self
                    .send_queued_deletes(&rt.client, url, &rt.status.features, u64::MAX, None)
                    .await;
            }
            if unregister {
                let _ = rt.client.unregister(&self.me).await;
            }
        } else if unregister && self.store.hubs()?.iter().any(|h| h.url == url) {
            // Explicit removal is still allowed to unregister a disabled hub;
            // disabling itself never uses this unbound cleanup client.
            if let Ok(address) = HubAddress::parse(url) {
                let _ = HubClient::new(address)
                    .with_access_token(self.hub_token_for(url))
                    .unregister(&self.me)
                    .await;
            }
        }
        let _ = self.set_hub_token(url, None);
        let held_peers = self.store.peers_with_messages_on_hub(url)?;
        let touched = self.store.remove_hub(url)?;
        self.recheck_feed_refs();
        self.host.event(Event::Hub { url: url.into() });
        self.host.event(Event::Directory);
        // its threads went with it: the list of threads, and each chat whose rows moved (a thread no other hub
        // held leaves its mail in the main conversation and what was unsent in a chat of its own), are read
        // again now, not at the next restart (review 2026-12-04, HC-21). Any chat whose messages lost this hub
        // in `message_hubs` also reloads in full so loaded older rows refresh their holdings.
        if !touched.is_empty() {
            self.host.event(Event::Threads);
        }
        let mut filled: std::collections::BTreeSet<String> = touched.into_iter().collect();
        filled.extend(held_peers);
        for key in filled {
            self.host.event(Event::ChatFilled { peer: key });
        }
        // a chat pinned to it is on Automatic now: its waiting messages can go
        self.queue_changed.notify_one();
        Ok(())
    }

    /// One check, for Android's periodic mode (design D6): start every hub's
    /// session over, then wait (up to `timeout`) until each has taken in an
    /// answer or has a request parked (no news), and nothing deliverable waits
    /// to be sent. Hubs paused in `TokenRequired` or `Refused` count as done
    /// immediately and held sends targeting only such hubs do not spin the
    /// periodic wakeup.
    pub async fn check_now(&self, timeout: Duration) -> bool {
        let start = unix_ms();
        {
            for rt in self.hubs.lock().unwrap().values() {
                if rt.status.state != HubState::TokenRequired {
                    rt.kick.notify_one();
                }
            }
            self.queue_changed.notify_one();
        }
        let deadline = crate::rt::time::Instant::now() + timeout;
        loop {
            let now_ms = unix_ms();
            let (hubs_done, blocked_urls, all_blocked) = {
                let hubs = self.hubs.lock().unwrap();
                let done = hubs.values().all(|h| {
                    let s = &h.status;
                    matches!(s.state, HubState::Refused | HubState::TokenRequired)
                        || s.answered_ms.is_some_and(|t| t >= start)
                        || s
                            .waiting_since_ms
                            .is_some_and(|t| t >= start && now_ms.saturating_sub(t) >= PARKED_AFTER_MS)
                });
                let blocked: std::collections::HashSet<String> = hubs
                    .iter()
                    .filter(|(_, h)| matches!(h.status.state, HubState::Refused | HubState::TokenRequired | HubState::Disabled))
                    .map(|(u, _)| u.clone())
                    .collect();
                let all_b = !hubs.is_empty() && blocked.len() == hubs.len();
                (done, blocked, all_b)
            };
            let queue_empty = match self.store.queued() {
                Ok(q) if q.is_empty() => true,
                Ok(_) if all_blocked => true,
                Ok(q) => q.iter().all(|m| {
                    let contact = crate::chat::contact(&m.peer);
                    if let Ok(Some(pin)) = self.store.send_hub(contact) {
                        return blocked_urls.contains(&pin)
                            || !self.store.hub_enabled(&pin).unwrap_or(false);
                    }
                    let reaching = self.store.hubs_reaching(contact).unwrap_or_default();
                    !reaching.is_empty()
                        && reaching
                            .iter()
                            .all(|(u, _)| blocked_urls.contains(u) || !self.store.hub_enabled(u).unwrap_or(false))
                }),
                Err(_) => true,
            };
            if hubs_done && queue_empty {
                return true;
            }
            if crate::rt::time::Instant::now() >= deadline {
                return false;
            }
            crate::rt::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Start every hub's session over now (and look at the outgoing queue):
    /// after a freeze a parked request may sit on a connection long gone.
    pub fn kick(&self) {
        for rt in self.hubs.lock().unwrap().values() {
            rt.kick.notify_one();
        }
        self.queue_changed.notify_one();
    }

    /// The app came forward: every hub looks for what this device lacks
    /// (`fill_loop`; a pass ran less than FILL_SPACING ago waits for it).
    pub fn fill_now(&self) {
        for rt in self.hubs.lock().unwrap().values() {
            rt.fill.notify_one();
        }
    }

    pub fn retry_now(&self) {
        let _ = self.store.wake_transfer_retries(None);
        self.body_changed.notify_one();
        for rt in self.hubs.lock().unwrap().values() {
            rt.retry_now.notify_one();
            // a wake also looks for what this device lacks (`fill_loop`)
            rt.fill.notify_one();
        }
        self.queue_changed.notify_one();
    }

    /// Send a message that is not part of any chat (device linking): through
    /// a connected hub whose roster lists `to`, without storing it.
    pub async fn send_unlisted(&self, to: &str, body: &str) -> Result<String> {
        let reaching = self.store.hubs_reaching(to)?;
        let connected = self.connected_hubs();
        let (url, client, _) = pick_hub(&connected, &reaching, None)
            .filter(|_| !reaching.is_empty())
            .ok_or_else(|| {
                Error::Invalid("none of your connected hubs can reach that device".into())
            })?;
        let sent = client.send(&self.me, &Outgoing::new(to, body)).await?;
        // Hubs that keep history (v2) would keep our copy and sync it to our
        // other devices: delete it now (the recipient keeps its own copy
        // until it takes it).
        let keeps_history = self
            .hubs
            .lock()
            .unwrap()
            .get(&url)
            .is_some_and(|h| h.status.features.iter().any(|f| f == "delete"));
        if keeps_history {
            let _ = client.delete_message(&self.me, &sent.id).await;
        }
        Ok(url)
    }

    // ------------------------------------------------------- setup codes

    /// Join a setup link's hub and message its org with the code: add the
    /// hub, wait (up to `wait`) until we are registered there, learn who it
    /// holds, then queue the first message and remember the code until the
    /// org answers. Returns the org's address (the chat to open).
    pub async fn setup_join(
        self: &Arc<Self>,
        link: &crate::setup::SetupLink,
        name: &str,
        wait: Duration,
    ) -> Result<String> {
        let (org, _token) = self.setup_join_with_token(link, name, wait).await?;
        Ok(org)
    }

    /// `setup_join`, also redeeming a `v=2` setup link's one-time invite and
    /// returning `(org_address, redeemed_token)` so the shell persists the
    /// redeemed token ONLY when setup succeeds. If any step after redemption
    /// fails, any prior working token for that hub is restored in memory.
    pub async fn setup_join_with_token(
        self: &Arc<Self>,
        link: &crate::setup::SetupLink,
        name: &str,
        wait: Duration,
    ) -> Result<(String, Option<String>)> {
        let parsed_addr = HubAddress::parse(&link.hub)?;
        let url = parsed_addr.to_string();
        let prev_token = self.hub_token_for(&url);
        let redeemed_token = if let Some(invite) = &link.invite {
            let device_label = {
                let (_, dname) = self.device();
                let trimmed = dname.trim();
                if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
            };
            let minted = HubClient::new(parsed_addr.clone())
                .redeem_invite(invite, device_label.as_deref())
                .await?;
            self.set_hub_token(&url, Some(minted.token.clone()))?;
            Some(minted.token)
        } else {
            None
        };

        let result: Result<String> = async {
            let _addr = self.add_hub(&url)?;
            let deadline = crate::rt::time::Instant::now() + wait;
            let client = loop {
                let check = {
                    let hubs = self.hubs.lock().unwrap();
                    hubs.get(&url).map(|h| (h.status.state.clone(), h.status.error.clone(), h.client.clone()))
                };
                match check {
                    Some((HubState::Connected, _, c)) => break c,
                    Some((HubState::TokenRequired, err, _)) => {
                        return Err(Error::HubToken {
                            code: "hub_token_required".into(),
                            detail: err.unwrap_or_else(|| "Hub requires an access token".into()),
                        });
                    }
                    Some((HubState::Refused, err, _)) => {
                        return Err(Error::Invalid(
                            err.unwrap_or_else(|| format!("{}'s hub refused the connection", link.pc)),
                        ));
                    }
                    _ => {}
                }
                if crate::rt::time::Instant::now() >= deadline {
                    return Err(Error::Invalid(format!("couldn't join {}'s hub", link.pc)));
                }
                crate::rt::time::sleep(Duration::from_millis(200)).await;
            };
            // A v1 hub sends its roster with the next poll answer, up to a minute
            // away: ask now, so the first message goes through this hub.
            let roster = client.roster(&self.me).await?;
            self.admit_roster_batch(&client, &roster, true, &[], None, None, None)?;
            if !roster.iter().any(|r| r.slug == link.org) {
                return Err(Error::Invalid(format!("{} isn't on {}'s hub", link.orgname, link.pc)));
            }
            let state = crate::setup::SetupState {
                outcome: None,
                code: link.code.clone(),
                orgname: link.orgname.clone(),
                pc: link.pc.clone(),
                sent_at: now(),
                at: None,
                reply_id: None,
            };
            self.store.set_meta(
                &crate::setup::meta_key(&link.org),
                &serde_json::to_string(&state).map_err(|e| Error::Invalid(e.to_string()))?,
            )?;
            self.send(NewOutgoing {
                id: uuid::Uuid::new_v4().to_string(),
                peer: link.org.clone(),
                body: crate::setup::first_message(&link.orgname, name, &link.code),
                kind: None,
                reply_to: None,
                attachments: Vec::new(),
            })
            .await?;
            Ok(link.org.clone())
        }
        .await;

        match result {
            Ok(org) => Ok((org, redeemed_token)),
            Err(e) => {
                if redeemed_token.is_some() {
                    let _ = self.set_hub_token(&url, prev_token);
                }
                Err(e)
            }
        }
    }

    /// Where a setup with `org` stands, if one was started.
    pub fn setup_state(&self, org: &str) -> Option<crate::setup::SetupState> {
        let raw = self.store.meta(&crate::setup::meta_key(org)).ok()??;
        serde_json::from_str(&raw).ok()
    }

    /// An incoming message: if it is the org's answer to our pending setup
    /// code, record the outcome (only from that org, naming our code).
    fn note_setup_reply(&self, from: &str, id: &str, body: &str) {
        // asked for every message, a read mark too: no database read for the others
        if !body.contains(crate::setup::REPLY_LINE) {
            return;
        }
        let Some(mut st) = self.setup_state(from) else {
            return;
        };
        if st.outcome.is_some() {
            return;
        }
        let Some(outcome) = crate::setup::reply_outcome(body, &st.code) else {
            return;
        };
        st.outcome = Some(outcome);
        st.at = Some(now());
        st.reply_id = Some(id.to_owned());
        if let Ok(v) = serde_json::to_string(&st) {
            let _ = self.store.set_meta(&crate::setup::meta_key(from), &v);
        }
    }

    /// Stop every hub connection and the sender (switching identity). The
    /// engine is not usable afterwards.
    pub fn shutdown(&self) {
        {
            let mut gate=self.enrollment.lock().unwrap();
            gate.pending=None;
            self.stopped.store(true,std::sync::atomic::Ordering::Relaxed);
        }
        tracing::info!("engine shutting down");
        self.set_files_paused(true);
        for (_, rt) in self.hubs.lock().unwrap().drain() {
            rt.stop.cancel();
            rt.retry_now.notify_one();
            rt.kick.notify_one();
        }
        for c in self.transfers.lock().unwrap().values() {
            c.cancel();
        }
        self.queue_changed.notify_one();
        self.body_changed.notify_one();
    }

    /// Leaving this device (Sign out of this device, or switching to another
    /// identity): every saved hub (`only`: just those addresses, the ones a
    /// sign-out that stopped partway couldn't tell), connected or not, is
    /// asked to forget this device's push registration and to take it off
    /// the address's device list, signed with the key while it is still
    /// here. Older hubs answer 404: nothing to do. All hubs at once, at most
    /// `budget` in all. Never unregisters the address: the other devices
    /// still use it. The answer: the hubs that weren't told (unreachable,
    /// refused, out of time); an error when the saved hubs can't be read
    /// (then nobody knows which were told).
    pub async fn leave_hubs(&self, only: Option<&[String]>, budget: Duration) -> Result<Vec<Unreached>> {
        let hubs: Vec<_> = self.store.hubs()?.into_iter().filter(|h| only.is_none_or(|o| o.contains(&h.url))).collect();
        let (device_id, _) = self.device();
        let told: Mutex<Vec<String>> = Mutex::new(Vec::new());
        // clients of their own: the running sessions' are stopped with the engine
        let each = hubs.iter().filter_map(|h| {
            HubAddress::parse(&h.url).ok().map(|a| {
                let client = HubClient::new(a).with_access_token(self.hub_token_for(&h.url));
                (h.url.clone(), client)
            })
        }).map(|(url, client)| {
            let (told, me, device_id) = (&told, &self.me, &device_id);
            async move {
                let push = client.unregister_push(me, device_id).await;
                let device = client.sign_out_device(me, device_id).await;
                if push.is_ok() && device.is_ok() {
                    told.lock().unwrap().push(url);
                }
            }
        });
        tokio::select! {
            _ = futures_util::future::join_all(each) => {}
            _ = crate::rt::time::sleep(budget) => {}
        }
        let told = told.into_inner().unwrap_or_default();
        Ok(hubs
            .into_iter()
            .filter(|h| !told.contains(&h.url))
            .map(|h| Unreached { name: if h.name.trim().is_empty() { h.url.clone() } else { h.name }, url: h.url })
            .collect())
    }

    pub fn hub_statuses(&self) -> Vec<HubStatus> {
        let saved = self.store.hubs().unwrap_or_default();
        let hubs = self.hubs.lock().unwrap();
        let mut v: Vec<_> = hubs.values().map(|h| h.status.clone()).collect();
        for h in saved.into_iter().filter(|h| !h.enabled) {
            v.retain(|s| s.url != h.url);
            let supports_reactions_cached = self.store.hub_supports_reactions(&h.url).unwrap_or(false);
            let tok = self.tokens.lock().unwrap().get(&h.url).cloned();
            let kept = self.store.hub_feeds(&h.url).unwrap_or_default();
            let slug = self.store.hub_names(&h.url).unwrap_or_default().slug;
            v.push(HubStatus { url: h.url, name: h.name, state: HubState::Disabled, error: None,
                retry_at_ms: None, max_attachment_bytes: h.max_attachment_bytes.unwrap_or(crate::hub::LEGACY_MAX_ATTACHMENT_BYTES),
                features: Vec::new(), version: None, answered_ms: None, waiting_since_ms: None, translation: None, clock_offset_ms: None, supports_reactions_cached,
                secure: false, has_token: tok.is_some(), token_hint: tok.as_ref().map(crate::hub::SecretToken::hint), token_error: None,
                hub_id: kept.0, slug, max_feed_history: kept.2 });
        }
        v.sort_by(|a, b| a.url.cmp(&b.url));
        v
    }

    fn spawn_hub(self: &Arc<Self>, addr: HubAddress, name: String, max: Option<u64>) {
        let mut hubs = self.hubs.lock().unwrap();
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed) || hubs.contains_key(addr.as_str()) || !self.store.hub_enabled(addr.as_str()).unwrap_or(false) { return; }
        let stop = CancelFlag::default();
        let saved_tok = self.tokens.lock().unwrap().get(addr.as_str()).cloned();
        let has_token = saved_tok.is_some();
        let token_hint = saved_tok.as_ref().map(crate::hub::SecretToken::hint);
        let kept = self.store.hub_feeds(addr.as_str()).unwrap_or_default();
        let client = HubClient::new(addr.clone())
            .with_access_token(saved_tok.as_ref().map(|t| t.expose().to_owned()))
            .bind_stop(stop.clone());
        let rt = HubRuntime {
            client,
            status: HubStatus {
                url: addr.to_string(),
                name,
                state: HubState::Connecting,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: max.unwrap_or(crate::hub::LEGACY_MAX_ATTACHMENT_BYTES),
                features: Vec::new(),
                version: None,
                answered_ms: None,
                waiting_since_ms: None,
                translation: None,
                clock_offset_ms: self
                    .store
                    .meta(&clock_key(&addr.to_string()))
                    .ok()
                    .flatten()
                    .and_then(|v| v.parse().ok()),
                supports_reactions_cached: self
                    .store
                    .hub_supports_reactions(addr.as_str())
                    .unwrap_or(false),
                secure: false,
                has_token,
                token_hint,
                token_error: None,
                hub_id: kept.0,
                slug: self.store.hub_names(addr.as_str()).unwrap_or_default().slug,
                max_feed_history: kept.2,
            },
            retry_now: Arc::new(Notify::new()),
            kick: Arc::new(Notify::new()),
            fill: Arc::new(Notify::new()),
            stop,
            read_grant: None,
        };
        let (client, retry, kick, fill, stop) = (
            rt.client.clone(),
            rt.retry_now.clone(),
            rt.kick.clone(),
            rt.fill.clone(),
            rt.stop.clone(),
        );
        hubs.insert(addr.to_string(), rt);
        drop(hubs);
        let me = self.clone();
        let (fill_client, fill_stop) = (client.clone(), stop.clone());
        crate::diag::spawn_engine(async move { me.hub_loop(client, retry, kick, stop).await });
        let me = self.clone();
        crate::rt::spawn(async move { me.fill_loop(fill_client, fill, fill_stop).await });
    }

    fn connected_hubs(&self) -> Vec<(String, HubClient, u64)> {
        self.hubs
            .lock()
            .unwrap()
            .values()
            .filter(|h| h.status.state == HubState::Connected)
            .map(|h| {
                (
                    h.status.url.clone(),
                    h.client.clone(),
                    h.status.max_attachment_bytes,
                )
            })
            .collect()
    }

    async fn hub_loop(
        self: Arc<Self>,
        client: HubClient,
        retry: Arc<Notify>,
        kick: Arc<Notify>,
        stop: CancelFlag,
    ) {
        let url = client.address().to_string();
        let mut failures = 0usize;
        let mut prefetched: Option<crate::hub::Health> = None;
        let mut suspended = self.suspended.subscribe();
        while !stop.is_cancelled() {
            if *suspended.borrow_and_update() {
                prefetched = None;
                self.mark_for(&url, &stop, |s| s.waiting_since_ms = None);
                tokio::select! {
                    _ = suspended.changed() => {},
                    _ = kick.notified() => {},
                }
                continue;
            }
            self.invalidate_comparison(&url);
            self.clear_read_grant_for_stop(&url, &stop);
            let initial = prefetched.take();
            let outcome = tokio::select! {
                r = stop.run(self.session(&client, &url, &stop, initial)) => Some(r),
                _ = suspended.changed() => None,
                // a check: start over now (after a freeze the parked request
                // may be on a connection that is long gone)
                _ = kick.notified() => None,
            };
            self.invalidate_comparison(&url);
            self.clear_read_grant_for_stop(&url, &stop);
            self.hub_lost(&url);
            let Some(outcome) = outcome else {
                failures = 0;
                prefetched = None;
                self.hub_restarts(&url);
                self.mark_for(&url, &stop, |s| s.waiting_since_ms = None);
                // If an out-of-band send/transfer already marked this hub `TokenRequired`,
                // enter the token-hold pause loop instead of hammering `/api/register`.
                let token_held = self
                    .hubs
                    .lock()
                    .unwrap()
                    .get(&url)
                    .is_some_and(|h| h.stop.same(&stop) && h.status.state == HubState::TokenRequired);
                if token_held {
                    if let Some(h) = self.wait_token_hold(&client, &retry, &mut suspended, &stop).await {
                        prefetched = Some(h);
                    }
                    if stop.is_cancelled() {
                        return;
                    }
                    self.set_status_for(&url, &stop, |s| {
                        s.state = HubState::Connecting;
                        s.retry_at_ms = None;
                    });
                }
                continue;
            };
            match outcome {
                Ok(SessionEnd::Stopped) => return, // stopped
                Ok(SessionEnd::Reprobe(next_health)) => {
                    failures = 0;
                    self.hub_restarts(&url);
                    prefetched = next_health;
                    self.mark_for(&url, &stop, |s| s.waiting_since_ms = None);
                    continue;
                }
                Err(e) if e.is_hub_token() => {
                    if stop.is_cancelled() {
                        return;
                    }
                    failures = 0;
                    crate::diag::failure(&format!("hub {} paused for access token", crate::diag::tag("hub", &url)), &e);
                    let code = e.token_code().map(str::to_owned);
                    self.set_status_for(&url, &stop, |s| {
                        s.state = HubState::TokenRequired;
                        s.secure = true;
                        s.error = Some(e.to_string());
                        s.token_error = code;
                        s.retry_at_ms = None;
                        s.waiting_since_ms = None;
                    });
                    self.host.event(Event::Directory);
                    if let Some(h) = self.wait_token_hold(&client, &retry, &mut suspended, &stop).await {
                        prefetched = Some(h);
                    }
                    if stop.is_cancelled() {
                        return;
                    }
                    self.set_status_for(&url, &stop, |s| {
                        s.state = HubState::Connecting;
                        s.retry_at_ms = None;
                    });
                }
                Err(e) => {
                    if stop.is_cancelled() {
                        return;
                    }
                    let refused = matches!(e, Error::NotAHub(_)) || matches!(e.status(), Some(403));
                    let wait = BACKOFF[failures.min(BACKOFF.len() - 1)];
                    failures += 1;
                    crate::diag::failure(&format!("hub {} session ended, next try in {wait} s (failure {failures})", crate::diag::tag("hub", &url)), &e);
                    self.set_status_for(&url, &stop, |s| {
                        s.state = if refused {
                            HubState::Refused
                        } else {
                            HubState::Disconnected
                        };
                        s.error = Some(e.to_string());
                        s.retry_at_ms = Some(unix_ms() + wait * 1000);
                    });
                    self.host.event(Event::Directory); // presence there is now unknown
                    tokio::select! {
                        _ = crate::rt::time::sleep(Duration::from_secs(wait)) => {}
                        _ = retry.notified() => { failures = 0; }
                        _ = kick.notified() => { failures = 0; }
                        _ = suspended.changed() => { failures = 0; }
                    }
                    self.set_status_for(&url, &stop, |s| {
                        s.state = HubState::Connecting;
                        s.retry_at_ms = None;
                    });
                }
            }
        }
    }

    /// Pause a hub in `TokenRequired` without backoff hammering. Wakes immediately
    /// when a token is saved or the user clicks Try again (`retry`), or automatically
    /// on the low-frequency `/healthz` recheck if the hub is open again or accepts
    /// our current token.
    async fn wait_token_hold(
        &self,
        client: &HubClient,
        retry: &Arc<Notify>,
        suspended: &mut tokio::sync::watch::Receiver<bool>,
        stop: &CancelFlag,
    ) -> Option<crate::hub::Health> {
        loop {
            if stop.is_cancelled() {
                return None;
            }
            let recheck = *self.token_recheck_interval.lock().unwrap();
            tokio::select! {
                _ = retry.notified() => {
                    return None;
                }
                _ = suspended.changed() => {
                    let _ = *suspended.borrow_and_update();
                }
                _ = crate::rt::time::sleep(recheck) => {
                    if *suspended.borrow() || stop.is_cancelled() {
                        continue;
                    }
                    if let Ok(h) = stop.run(client.healthz()).await {
                        let still_blocked = h.secure && !h.token.as_ref().is_some_and(|t| t.valid);
                        if !still_blocked {
                            return Some(h);
                        }
                    }
                }
            }
        }
    }

    /// One connected session: probe, register, then poll until an error or
    /// mid-session capability change (`SessionEnd::Reprobe`).
    async fn session(
        &self,
        client: &HubClient,
        url: &str,
        stop: &CancelFlag,
        prefetched: Option<crate::hub::Health>,
    ) -> Result<SessionEnd> {
        let health = match prefetched {
            Some(h) => h,
            None => {
                let asked = unix_ms();
                let h = client.healthz().await?;
                self.clock_reading(url, stop, h.now, asked, unix_ms())?;
                h
            }
        };
        if stop.is_cancelled() {
            return Ok(SessionEnd::Stopped);
        }
        self.mark_for(url, stop, |s| {
            s.secure = health.secure;
            s.has_token = client.has_access_token();
            s.token_hint = client.access_token_hint();
        });
        if health.secure {
            if let Some(tp) = &health.token {
                if !tp.valid {
                    let code = tp.code.clone().unwrap_or_else(|| "hub_token_invalid".into());
                    let detail = token_code_detail(Some(&code));
                    return Err(Error::HubToken { code, detail });
                }
            } else if !client.has_access_token() {
                return Err(Error::HubToken {
                    code: "hub_token_required".into(),
                    detail: "Hub requires an access token".into(),
                });
            }
        }
        client.note_health(&health).await;
        // a hub without profile times is read first, so this register never
        // puts an old name back (engine_profile)
        self.read_own_entry(client, url, &health.features).await?;
        let mut profile = self.profile.lock().unwrap().clone();
        // Older hubs store any kind but org/chat as "org": a person registers
        // as "chat" there (coordinator ruling 2026-10-08).
        if profile.kind == "person" && !health.supports("person") {
            profile.kind = "chat".into();
        }
        let (name_at, about_at) = self.profile_times();
        client.register_timed(&self.me, &profile, name_at, about_at).await?;
        self.profile_registered(url)?;
        if stop.is_cancelled() {
            return Ok(SessionEnd::Stopped);
        }
        let max = health.max_attachment_bytes();
        self.store
            .hub_ok(url, &health.name, health.max_attachment_bytes, &now())?;
        let supports_reactions = health.supports(crate::reactions::FEATURE);
        self.store.set_hub_client_kinds(url, health.supports("client_kinds"))?;
        self.store.set_hub_reactions(url, supports_reactions)?;
        self.store.set_hub_thread_pictures(url, health.supports(crate::hub_threads::FEATURE_PICTURES))?;
        // the feeds record (alpha finding #1): every feed route, the drain and the window read it
        let feeds = health.supports(crate::hub_feeds::FEATURE);
        let references = feeds && health.supports(crate::hub_feeds::FEATURE_REFERENCES);
        let refs_changed = self.store.set_hub_feed_references(url, references)?;
        let names_changed = self.store.set_hub_names(url, &health.names())?;
        if self.store.set_hub_feeds(url, health.hub_id.as_deref(), feeds, health.max_feed_history)? || refs_changed || names_changed {
            self.host.event(Event::Feeds);
            self.recheck_feed_refs();
        }
        self.store.wake_transfer_retries(Some(url))?;
        self.body_changed.notify_one();
        self.unsettled.lock().unwrap().insert(url.to_owned(), self.route_now());
        self.set_status_for(url, stop, |s| {
            s.name = health.name.clone();
            s.state = HubState::Connected;
            s.error = None;
            s.retry_at_ms = None;
            s.max_attachment_bytes = max;
            s.features = health.features.clone();
            s.version = health.version.clone();
            s.translation = health.translation_state();
            s.supports_reactions_cached = supports_reactions;
            s.secure = health.secure;
            s.has_token = client.has_access_token();
            s.token_hint = client.access_token_hint();
            s.token_error = None;
            s.hub_id = health.hub_id.clone();
            s.slug = health.names().slug;
            s.max_feed_history = health.max_feed_history;
        });
        self.queue_changed.notify_one();
        // Optional image requests run concurrently and are dropped with this
        // session; a slow image hub never holds up mail admission/polling.
        if health.supports("profile_pictures") {
            tokio::select! {
                result = self.mail_session(client, url, stop, &profile, &health) => result,
                _ = self.picture_session(client) => Ok(SessionEnd::Stopped),
            }
        } else {
            self.mail_session(client, url, stop, &profile, &health).await
        }
    }

    /// Re-read `/healthz` after a version change, stream reconnect, or
    /// mid-session read-grant invalidation. Returns `Some(fresh)` whenever
    /// `force_reprobe` is true or capabilities/version/metadata changed.
    async fn reprobe_health(
        &self,
        client: &HubClient,
        url: &str,
        stop: &CancelFlag,
        current: &crate::hub::Health,
        force_reprobe: bool,
    ) -> Result<Option<crate::hub::Health>> {
        let asked = unix_ms();
        let fresh = client.healthz().await?;
        self.clock_reading(url, stop, fresh.now, asked, unix_ms())?;
        if stop.is_cancelled() {
            return Ok(None);
        }
        client.note_health(&fresh).await;
        if force_reprobe || health_changed(current, &fresh) {
            Ok(Some(fresh))
        } else {
            Ok(None)
        }
    }

    /// Migration 17's repair, once per saved hub: a hub resuming a saved sync
    /// position fetches its whole directory and replaces its rows, which
    /// brings back contacts an earlier removal of the same address dropped
    /// (user 2026-10-13). A first sync or a v1 poll sends the whole roster
    /// anyway. Sync changes after it still apply on top.
    async fn refresh_directory_once(&self, client: &HubClient, url: &str, health: &crate::hub::Health) -> Result<()> {
        let due = directory_refresh_key(url);
        if self.store.meta(&due)?.is_none() {
            return Ok(());
        }
        if health.supports("sync") && self.store.meta(&cursor_key(url))?.is_some() {
            match client.roster(&self.me).await {
                Ok(roster) => self.admit_roster_batch(client, &roster, true, &[], None, None, None)?,
                // Permanent refusals (e.g. 404/405/403/501) keep what sync
                // brings; retryable HTTP statuses (503, 5xx, 429, 408, 401)
                // and network failures keep the pending flag and end the session
                // so the next connect retries the full roster refresh.
                Err(e) if e.status().is_some_and(|code| !is_retryable_refresh_status(code)) => {}
                Err(e) => return Err(e),
            }
        }
        self.store.delete_meta(&due)
    }

    async fn mail_session(&self, client: &HubClient, url: &str, stop: &CancelFlag, profile: &Profile, health: &crate::hub::Health) -> Result<SessionEnd> {
        tokio::select! {
            end = self.mail_session_alone(client, url, stop, profile, health) => end,
            // where our own devices are, beside the mail: it never holds it up
            _ = self.follow_own_devices(client, url, &health.features) => unreachable!("it never ends"),
        }
    }

    async fn mail_session_alone(&self, client: &HubClient, url: &str, stop: &CancelFlag, profile: &Profile, health: &crate::hub::Health) -> Result<SessionEnd> {
        self.refresh_directory_once(client, url, health).await?;
        if health.supports("sync") {
            return self
                .sync_session(client, url, stop, profile, health)
                .await;
        }
        let mut session_version = health.version.clone();
        let mut registered_again = false;
        while !stop.is_cancelled() {
            self.send_queued_deletes(client, url, &health.features, unix_ms(), None)
                .await?;
            self.mark_for(url, stop, |s| s.waiting_since_ms = Some(unix_ms()));
            let p = match client.poll(&self.me, crate::hub::POLL_WAIT_SECS).await {
                Ok(p) => p,
                Err(e) if e.status() == Some(401) && !registered_again => {
                    // The hub forgot us (pruned roster): register again.
                    client.register(&self.me, &profile).await?;
                    registered_again = true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            registered_again = false;
            if stop.is_cancelled() {
                break;
            }
            let ver_changed = version_differs(p.version.as_deref(), session_version.as_deref());
            if !ver_changed && p.version.is_some() {
                let v = p.version.clone();
                self.set_status_for(url, stop, |s| s.version = v);
            }
            self.admit_roster_batch(client,&p.roster,true,&[],None,None,None)?;
            let mut read_closed = false;
            for r in &p.receipts {
                self.store.apply_receipt(r)?;
                if r.state == "read" {
                    read_closed = true;
                }
                if let Some(m) = self.store.message(&r.id)? {
                    self.host.event(Event::Chat { peer: m.peer });
                }
            }
            if read_closed {
                self.clean_staging().await;
            }
            if p.messages.is_empty() {
                self.answered(url, stop);
                if ver_changed {
                    if let Some(fresh) = self.reprobe_health(client, url, stop, health, false).await? {
                        return Ok(SessionEnd::Reprobe(Some(fresh)));
                    }
                    session_version = p.version.clone();
                    let v = p.version.clone();
                    self.set_status_for(url, stop, |s| s.version = v);
                }
                continue;
            }
            let t = now();
            let mut ids = Vec::new();
            let mut delivered = Vec::new();
            for m in &p.messages {
                // Poll custody stops redelivery even for an isolated collision.
                // Only accepted legacy envelopes can earn a delivery receipt.
                ids.push(m.id.clone());
                // A sealed identity for a device being linked is no chat.
                if m.body.starts_with(crate::link::LINK_MESSAGE_PREFIX) {
                    if !self.store.routed_or_pending(&m.id)? { delivered.push(m.id.clone()); }
                    continue;
                }
                // Persist first, then ack: the hub keeps it until we have it.
                let Some((inserted, hub_added_to_existing)) = self.store.insert_incoming_outcome(url, m, &t)? else { continue; };
                if inserted {
                    self.note_setup_reply(&m.from, &m.id, &m.body);
                    // markdown syntax is for the chat; a notification gets plain words
                    let (text, qa) = crate::questions::incoming(&m.body, m.kind.as_deref(), m.reply_to.as_deref(), m.meta.as_ref());
                    let preview = match qa.forward {
                        Some(_) => crate::forward::notice(&crate::text::plain_preview(&text, 140)),
                        None => crate::text::plain_preview(&m.body, 140),
                    };
                    self.host.event(self.incoming_event(m.from.clone(), m.id.clone(), String::new(), preview, false));
                }
                if hub_added_to_existing {
                    self.host.event(Event::ChatFilled {
                        peer: m.from.clone(),
                    });
                }
                self.host.event(Event::Chat {
                    peer: m.from.clone(),
                });
                delivered.push(m.id.clone());
            }
            client.ack(&self.me, &ids).await?;
            let rr = self.read_receipts.load(std::sync::atomic::Ordering::Relaxed);
            let rec: Vec<_> = delivered
                .iter()
                .map(|id| (id.clone(), "delivered", t.clone(), Some(rr)))
                .collect();
            if !rec.is_empty() { client.receipts_with_flags(&self.me, &rec).await?; }
            self.answered(url, stop);
            if ver_changed {
                if let Some(fresh) = self.reprobe_health(client, url, stop, health, false).await? {
                    return Ok(SessionEnd::Reprobe(Some(fresh)));
                }
                session_version = p.version.clone();
                let v = p.version.clone();
                self.set_status_for(url, stop, |s| s.version = v);
            }
        }
        Ok(SessionEnd::Stopped)
    }

    /// A poll or sync answer is fully taken in.
    fn answered(&self, url: &str, stop: &CancelFlag) {
        self.mark_for(url, stop, |s| {
            s.answered_ms = Some(unix_ms());
            s.waiting_since_ms = None;
        });
    }

    /// Change a hub's progress markers: no event (they move on every poll).
    /// v2 hubs: every device gets everything through sync (G1), history
    /// included (a first sync starts from the beginning).
    async fn sync_session(
        &self,
        client: &HubClient,
        url: &str,
        stop: &CancelFlag,
        profile: &Profile,
        health: &crate::hub::Health,
    ) -> Result<SessionEnd> {
        let features = &health.features;
        // Always observe `/healthz` route signing keys inside `try_mint_read_grant`
        // so passive `route.keys_required.<url>` latching and existing-pin
        // suspension run even when default-off or unauthorized. Protected
        // reads require a freshly minted per-hub `ReadGrant`.
        client.open_stream(&self.me).await;
        let mut again = engine_enrollment::AskAgain::default();
        let mut grant = again.hear(self.mint_read_grant(url, stop, health).await?);
        self.hub_settled(url)?;
        if grant.is_none() {
            self.release_single_hub(client, url).await?;
        }
        if stop.is_cancelled() {
            return Ok(SessionEnd::Stopped);
        }
        let mut announce = self.grant_begins(url, features, grant.as_ref())?;
        let mut counted = false;
        let mut routes_more = false;
        let mut grant_guard = ReadGrantGuard {
            engine: self,
            url,
            grant_seq: grant.as_ref().map(|g| g.grant_seq),
        };
        let mut needs_reprobe = false;
        let mut route_more = false;
        let mut session_version = health.version.clone();
        let mut carrier_epoch = client.carrier_epoch().await;
        let key = cursor_key(url);
        let start_key = start_key(url);
        // lazy history: a device new to this hub starts from now and pages
        // older mail in as the user scrolls back
        let lazy = features.iter().any(|f| f == "lazy_history");
        let me = self.me.address();
        let (device_id, device_name) = self.device();
        let mut cursor = self.store.meta(&key)?;
        // back to where something was refused, now that it can be taken in
        let refused = crate::store::refused_key(url);
        let mut going_back = false;
        if grant.is_some() {
            if let Some(from) = self.store.meta(&refused)? {
                cursor = Some(from);
                going_back = true;
            }
        }
        // History (from the beginning, until a page without `more`) is not
        // news: it raises no notifications.
        let mut catching_up = cursor.is_none();
        // this session's catch-up ended: a fill-in pass runs (`fill_loop`)
        let mut caught_up = false;
        let mut registered_again = false;
        // typing heartbeats for us (hub feature `typing`, 2026-10-13): asked
        // on every sync, the last answer's mark sent back
        let typing_wanted = features.iter().any(|f| f == "typing");
        let mut typing_seen: Option<u64> = None;
        // thread news (hub feature `threads`, Mail hub 2.7.0): asked on every
        // sync with the last answer's thread cursor, "" from the start
        let threads_wanted = features.iter().any(|f| f == crate::hub_threads::FEATURE);
        let mut thread_cursor = if threads_wanted { Some(self.store.meta(&crate::store::threads_cursor_key(url))?.unwrap_or_default()) } else { None };
        // a thread snapshot that started over is under way (`hear_thread_news`)
        let mut thread_snapshot = false;
        let mut threads_more = false;
        // reaction news (hub feature `reactions`, Mail hub 2.9.0): opt-in per-hub
        // cursor; initial catch-up (no saved cursor yet) is always silent.
        let reactions_wanted = features.iter().any(|f| f == crate::reactions::FEATURE);
        let saved_rx_cursor = if reactions_wanted {
            self.store.meta(&crate::store::reactions_cursor_key(url))?
        } else {
            None
        };
        let mut reactions_catching_up = reactions_wanted && saved_rx_cursor.is_none();
        let mut reactions_more = false;
        let mut reaction_cursor = if reactions_wanted {
            Some(saved_rx_cursor.unwrap_or_default())
        } else {
            None
        };
        // feed news (hub feature `feeds`, Mail hub 2.11.0, A6): an opt-in
        // per-hub cursor, "" for a snapshot of this account's feed state;
        // the session's first answer also drains what came while away
        let feeds_wanted = features.iter().any(|f| f == crate::hub_feeds::FEATURE);
        let mut feeds_cursor = if feeds_wanted { Some(self.store.meta(&crate::store::feeds_news_key(url))?.unwrap_or_default()) } else { None };
        let mut feeds_more = false;
        let mut feeds_caught_up = false;
        // the viewing room (engine_feeds_view, K66): what wakes this sync when
        // the feed on screen changes, and this connection's last early request
        let mut room = self.room_watch();
        let mut early_at: Option<u64> = None;
        while !stop.is_cancelled() {
            if let Some(seq) = grant
                .as_ref()
                .filter(|g| !self.grant_still_valid(g).unwrap_or(false))
                .map(|g| g.grant_seq)
            {
                self.clear_read_grant(url, seq);
                grant = None;
                grant_guard.grant_seq = None;
                needs_reprobe = true;
            }
            if needs_reprobe && grant.is_none() && !registered_again {
                // Without it nothing this hub sends could be taken in.
                return self.start_over(client, url, stop, health).await;
            }
            if grant.is_none() && !needs_reprobe && again.wait().is_some_and(|d| d.is_zero()) {
                // the request for the grant failed before
                let mint = match self.reprobe_health(client, url, stop, health, false).await {
                    Ok(Some(fresh)) => return Ok(SessionEnd::Reprobe(Some(fresh))),
                    Ok(None) => self.mint_read_grant(url, stop, health).await?,
                    Err(e) if e.is_hub_token() => return Err(e),
                    Err(_) => engine_enrollment::Mint::Later,
                };
                grant = again.hear(mint);
                if stop.is_cancelled() {
                    return Ok(SessionEnd::Stopped);
                }
                if let Some(g) = &grant {
                    grant_guard.grant_seq = Some(g.grant_seq);
                    announce = self.grant_begins(url, features, grant.as_ref())?;
                    counted = false;
                    if let Some(from) = self.store.meta(&refused)? {
                        cursor = Some(from);
                        going_back = true;
                    }
                }
            }
            self.send_queued_deletes(client, url, features, unix_ms(), grant.as_ref())
                .await?;
            // our status, when this hub is owed it (engine_status); a pick
            // made while the sync below is parked brings it back here
            let status_wake = self.status_wake.notified();
            tokio::pin!(status_wake);
            status_wake.as_mut().enable();
            self.tell_status(client, url, features).await?;
            // and the language we read in (engine_translation)
            self.tell_language(client, url, features).await?;
            // and our name and about line (engine_profile)
            self.tell_profile(client, url, features).await?;
            // and where a browser's notifications go (engine_webpush)
            self.tell_web_push(client, url, features).await?;
            // and the blocks picked here (engine_blocks)
            self.tell_blocks(client, url, features).await?;
            // move open threads onto this hub when pinned here (engine_threads)
            let roster_ready = cursor.is_some() || !self.store.hub_roster_empty(url)?;
            self.tell_thread_moves(client, url, features, roster_ready).await?;
            // and the copies of threads made here that this hub still owes
            self.tell_thread_copies(client, url, features, roster_ready).await?;
            // and the threads closed or reopened here (engine_threads)
            self.tell_threads(client, url, features).await?;
            // and the reactions queued here (engine_reactions)
            self.tell_reactions(client, url, features).await?;
            // the marks an older version lost (engine_legs)
            if let Err(e) = self.catch_up_marks(client, url).await {
                crate::diag::failure(&format!("reading old marks on {}", crate::diag::tag("hub", url)), &e);
            }
            let next_move_wait: Option<Duration> = self
                .store
                .next_thread_move_at(url)?
                .into_iter()
                .chain(self.store.next_thread_copy_at(url)?)
                .min()
                .map(|at| Duration::from_millis((at - (unix_ms() as i64)).max(50) as u64))
                .into_iter()
                .chain(again.wait().map(|d| d.max(Duration::from_millis(50))))
                .min();
            let first_page = cursor.is_none();
            // the feed on screen, when this connection follows it (V5.1)
            room.borrow_and_update();
            if let Some(seq) = grant
                .as_ref()
                .filter(|g| !self.grant_still_valid(g).unwrap_or(false))
                .map(|g| g.grant_seq)
            {
                self.clear_read_grant(url, seq);
                grant = None;
                grant_guard.grant_seq = None;
                needs_reprobe = true;
            }
            let mut route = match grant.as_ref() {
                Some(g) => self.store.route_page(url, &g.hub_id, &me, &device_id)?,
                None => None,
            };
            if let (Some(g), Some(page)) = (grant.clone(), route.as_ref().filter(|p| p.resetting()))
            {
                // Bound reset work between ordinary mail requests. A failed
                // GET leaves the saved high water untouched for a later retry.
                route_more = false;
                let ids = self.store.reset_ids(page)?;
                if ids.is_empty() {
                    match self.commit_authorized_read(&g, |tx| {
                        crate::store::Store::finish_reset_id_with_peer_tx(tx, page, None, None)
                    })? {
                        Some((ok, _)) => route_more = ok,
                        None => {
                            self.clear_read_grant(url, g.grant_seq);
                            grant = None;
                            grant_guard.grant_seq = None;
                            needs_reprobe = true;
                            route = None;
                        }
                    }
                }
                for id in ids {
                    let Some(current) = route.as_ref() else { break };
                    if stop.is_cancelled() {
                        return Ok(SessionEnd::Stopped);
                    }
                    if !self.grant_still_valid(&g)? {
                        self.clear_read_grant(url, g.grant_seq);
                        grant = None;
                        grant_guard.grant_seq = None;
                        needs_reprobe = true;
                        route = None;
                        break;
                    }
                    let result = match client.route_manifest(&self.me, &id).await {
                        Ok(value) => value,
                        Err(e) if e.is_hub_token() => {
                            self.note_hub_token_failure(url, &e);
                            return Err(e);
                        }
                        Err(_) => {
                            route_more = false;
                            break;
                        }
                    };
                    let Some((ok, changed_peer)) = self.commit_authorized_read(&g, |tx| {
                        crate::store::Store::finish_reset_id_with_peer_tx(
                            tx,
                            current,
                            Some(&id),
                            result.as_ref(),
                        )
                    })?
                    else {
                        self.clear_read_grant(url, g.grant_seq);
                        grant = None;
                        grant_guard.grant_seq = None;
                        needs_reprobe = true;
                        route = None;
                        break;
                    };
                    if !ok {
                        break;
                    }
                    if let Some(peer) = changed_peer {
                        self.host.event(Event::Chat { peer });
                    }
                    route_more = true;
                    route = self.store.route_page(url, &g.hub_id, &me, &device_id)?;
                }
                if grant.is_some() {
                    route = self.store.route_page(url, &g.hub_id, &me, &device_id)?;
                }
            } else if let (Some(g), Some(page)) = (grant.clone(), route.as_ref()) {
                let now = unix_ms();
                match self.commit_authorized_read(&g, |tx| {
                    crate::store::Store::due_route_refresh_tx(tx, page, now)
                })? {
                    Some(Some(id)) => {
                        if stop.is_cancelled() {
                            return Ok(SessionEnd::Stopped);
                        }
                        if self.grant_still_valid(&g)? {
                            match client.route_manifest(&self.me, &id).await {
                                Ok(Some(manifest)) => {
                                    match self.commit_authorized_read(&g, |tx| {
                                        crate::store::Store::finish_route_refresh_with_peer_tx(
                                            tx, page, &id, now, &manifest,
                                        )
                                    })? {
                                        Some(Some(peer)) => {
                                            self.host.event(Event::Chat { peer });
                                        }
                                        Some(None) => {}
                                        None => {
                                            self.clear_read_grant(url, g.grant_seq);
                                            grant = None;
                                            grant_guard.grant_seq = None;
                                            needs_reprobe = true;
                                            route = None;
                                        }
                                    }
                                }
                                Ok(None) => {}
                                Err(e) if e.is_hub_token() => {
                                    self.note_hub_token_failure(url, &e);
                                    return Err(e);
                                }
                                Err(_) => {}
                            }
                        } else {
                            self.clear_read_grant(url, g.grant_seq);
                            grant = None;
                            grant_guard.grant_seq = None;
                            needs_reprobe = true;
                            route = None;
                        }
                    }
                    Some(None) => {}
                    None => {
                        self.clear_read_grant(url, g.grant_seq);
                        grant = None;
                        grant_guard.grant_seq = None;
                        needs_reprobe = true;
                        route = None;
                    }
                }
            }
            let mut sync_grant = grant.clone();
            if let Some(seq) = sync_grant
                .as_ref()
                .filter(|g| !self.grant_still_valid(g).unwrap_or(false))
                .map(|g| g.grant_seq)
            {
                self.clear_read_grant(url, seq);
                grant = None;
                sync_grant = None;
                grant_guard.grant_seq = None;
                needs_reprobe = true;
                route = None;
            }
            let view = self.feeds_view_for(url, features);
            // Only a hub whose copies we can check may count this device.
            let asking = announce.as_ref().zip(sync_grant.as_ref()).map(|(a, g)| {
                let push = features.iter().any(|f| f == "push_ids_v1");
                let (day, now) = (self.route_day(), self.route_now());
                self.book.lock().unwrap().ask(&g.hub_id, g.grant_seq, a.device(), push, day, now)
            });
            let announced = asking.is_some();
            self.mark_for(url, stop, |s| s.waiting_since_ms = Some(unix_ms()));
            let asked = unix_ms();
            let sync = client
                .sync_route_page(
                    &self.me,
                    &device_id,
                    &device_name,
                    cursor.as_deref(),
                    lazy,
                    // While catching up, don't park: a live message arriving
                    // during the history fetch must still count as news.
                    // A hub counts this device once a receive has finished, so
                    // the first announced one doesn't park either.
                    if (announced && (!counted || routes_more)) || catching_up || reactions_catching_up || reactions_more || threads_more || feeds_more || route_more {
                        0
                    } else {
                        crate::hub::POLL_WAIT_SECS
                    },
                    typing_wanted.then(|| typing_seen.map(serde_json::Value::from).unwrap_or(serde_json::Value::Bool(true))),
                    thread_cursor.as_deref(),
                    reaction_cursor.as_deref(),
                    feeds_cursor.as_deref(),
                    view.as_ref(),
                    if sync_grant.is_some() {
                        route.as_ref().and_then(crate::store::RoutePage::request)
                    } else {
                        None
                    },
                    asking.as_ref().map(|(members, _)| members),
                );
            let r = tokio::select! {
                r = sync => r,
                // asked again once the hub is told
                _ = &mut status_wake => continue,
                // asked again early to name a feed it doesn't (V5.5)
                _ = self.view_restart(url, features, view.as_ref(), &mut room, &mut early_at) => continue,
                _ = async {
                    match next_move_wait {
                        Some(d) => crate::rt::time::sleep(d).await,
                        None => std::future::pending::<()>().await,
                    }
                } => continue,
            };
            let r = match r {
                Ok(r) => r,
                // registering again helps only once: a device signed out on
                // this hub stays refused (no spinning against the hub).
                // Clear any active ReadGrant and require reprobe once sync recovers;
                // a second consecutive 401 returns Err(401) to hub_loop for backoff.
                Err(e) if e.status() == Some(401) && !registered_again => {
                    if let Some(g) = grant.take() {
                        self.clear_read_grant(url, g.grant_seq);
                        grant_guard.grant_seq = None;
                        needs_reprobe = true;
                    }
                    client.register(&self.me, profile).await?;
                    registered_again = true;
                    continue;
                }
                // The announcement is optional: refused, sync goes on without
                // it from the same cursor, and senders use one hub.
                Err(e) if e.status() == Some(422) && announced => {
                    tracing::warn!("The hub refused the multi-hub announcement");
                    announce = None;
                    continue;
                }
                // V5.6: a hub that refuses `feeds_view` is asked without it
                Err(e) if e.status() == Some(422) && view.is_some() => {
                    self.room_refused(url);
                    continue;
                }
                Err(e) if e.status() == Some(422) && cursor.is_some() => {
                    // "cursor is not a sync cursor from this hub": start over.
                    // `forget_hub_messages` preserves previously admitted
                    // `routed_mail` custody while resetting ordinary rows.
                    let had_grant = grant.is_some();
                    if let Some(g) = grant.take() {
                        self.clear_read_grant(url, g.grant_seq);
                        grant_guard.grant_seq = None;
                    }
                    self.store.forget_hub_messages(url)?;
                    self.store.delete_meta(&key)?;
                    cursor = None;
                    catching_up = true;
                    if reactions_wanted {
                        reaction_cursor = Some(String::new());
                        reactions_catching_up = true;
                        reactions_more = false;
                    }
                    if had_grant {
                        return Ok(SessionEnd::Reprobe(None));
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            registered_again = false;
            counted = announced;
            let answered = unix_ms();
            let heard_at = self.route_now();
            let epoch_now = client.carrier_epoch().await;
            let reconnected = epoch_now != carrier_epoch;
            if reconnected {
                // the hub may have restarted meanwhile, and then its answer names nobody yet
                self.hub_lost(url);
            }
            routes_more = asking
                .as_ref()
                .is_some_and(|(_, asked)| self.book.lock().unwrap().heard(asked, r.routes.as_ref(), r.push_dedup.as_ref(), heard_at));
            if let Some((_, g)) = asking.as_ref().zip(sync_grant.as_ref()).filter(|_| r.routes.is_some() && !routes_more) {
                self.keep_people(&g.hub_id)?;
            }
            if stop.is_cancelled() {
                break;
            }
            let ver_changed = version_differs(r.version.as_deref(), session_version.as_deref());
            if let Some(seq) = sync_grant
                .as_ref()
                .filter(|g| {
                    reconnected
                        || (ver_changed && self.cut_short(url) < CUT_SHORT_MAX)
                        || r.reset
                        || !self.grant_still_valid(g).unwrap_or(false)
                })
                .map(|g| g.grant_seq)
            {
                self.clear_read_grant(url, seq);
                grant = None;
                sync_grant = None;
                grant_guard.grant_seq = None;
                needs_reprobe = true;
                route = None;
            }
            if needs_reprobe && sync_grant.is_none() && !r.reset && !r.typing_only {
                // The grant went while this answer was on its way. That can
                // happen every time (a proxy that ends each stream, an old
                // /healthz kept in between): then mail goes on without it.
                let cut = self.cut_short(url) + 1;
                self.cut_short.lock().unwrap().insert(url.to_owned(), cut);
                if cut <= CUT_SHORT_MAX {
                    if cut == CUT_SHORT_MAX {
                        client.leave_stream().await;
                    }
                    return self.start_over(client, url, stop, health).await;
                }
            }
            // what this answer brings and can't be taken in without a grant
            let mut missed = false;
            // thread news first (engine_threads): the threads this answer's
            // mail is in are known before it is stored
            if let Some(news) = &r.threads {
                let was_due = self.store.meta(&crate::store::threads_cursor_key(url))?.is_none();
                thread_snapshot = self.hear_thread_news(url, news, thread_snapshot)?;
                if !thread_snapshot {
                    self.store.set_meta(&crate::store::threads_cursor_key(url), &news.cursor)?;
                    if was_due {
                        // the hub's threads are known now: stored mail is sorted into them
                        self.wake_fill(url);
                    }
                }
                threads_more = news.more;
                thread_cursor = Some(news.cursor.clone());
            }
            // feed news (engine_feeds_drain): acted on before its cursor moves
            if let Some(news) = &r.feeds {
                self.hear_feed_news(url, news).await;
                self.store.set_meta(&crate::store::feeds_news_key(url), &news.cursor)?;
                feeds_more = news.more;
                feeds_cursor = Some(news.cursor.clone());
            }
            // the room's hints (engine_feeds_view, V2)
            if let Some(hints) = &r.feeds_view {
                self.hear_view_hints(url, hints);
            }
            if feeds_wanted && !feeds_caught_up {
                feeds_caught_up = true;
                self.feeds_on_connect(url).await;
            } else if feeds_wanted {
                // feed news work that failed earlier and is due now (A6)
                self.retry_feed_news(url).await;
            }
            // nothing but typing heartbeats (the hub answered from memory):
            // tell the window and sync again after PACE, storing nothing;
            // check for hub upgrade/reconnect/invalidation BEFORE sleeping so
            // a typing_only answer triggers unconditional reprobe when needed.
            if r.typing_only {
                if let Some(rows) = &r.typing {
                    self.typing_beats(rows, &std::collections::BTreeSet::new());
                }
                typing_seen = r.typing_seq.or(typing_seen);
                if needs_reprobe || ver_changed || reconnected {
                    carrier_epoch = epoch_now;
                    if let Some(fresh) = self
                        .reprobe_health(client, url, stop, health, needs_reprobe)
                        .await?
                    {
                        return Ok(SessionEnd::Reprobe(Some(fresh)));
                    }
                    if ver_changed {
                        session_version = r.version.clone();
                        let v = r.version.clone();
                        self.set_status_for(url, stop, |s| s.version = v);
                    }
                    if stop.is_cancelled() {
                        break;
                    }
                }
                tokio::select! {
                    _ = crate::rt::time::sleep(engine_typing::PACE) => {}
                    _ = stop.cancelled() => {}
                }
                continue;
            }
            if !ver_changed && !reconnected && r.version.is_some() {
                let v = r.version.clone();
                self.set_status_for(url, stop, |s| s.version = v);
            }
            // an answer parked for long says too little about the hub's clock
            if answered.saturating_sub(asked) < 2000 {
                self.clock_reading(url, stop, r.now, asked, answered)?;
            }
            if r.reset {
                self.store.forget_hub_messages(url)?;
            }
            // our status as the hub keeps it, before this answer's mail, so
            // its notifications follow it (engine_status)
            // who we block and who blocks us there (engine_blocks)
            self.hub_said_blocks(url, r.blocks.as_deref(), r.blocked_by.as_deref())?;
            // who is in lockdown there, and our own (Mail hub 2.6.0): only an answer with presence says it
            if r.online.is_some() && self.store.hear_locked(url, r.locked.as_ref(), r.lockdown.as_ref())? {
                self.view_forgotten(url);
                self.host.event(Event::Directory);
            }
            // which threads the other side is active in now (Mail hub 2.8.0,
            // feature `client_kinds`): with the presence sets
            if threads_wanted && r.online.is_some() && self.store.hear_thread_active(url, r.thread_active.as_ref())? {
                self.host.event(Event::Threads);
            }
            if let Some(s) = r.status.as_deref() {
                self.hub_said_status(url, s, r.reset)?;
            }
            if let Some(l) = &r.language {
                self.hub_said_language_at(url, l.as_deref(), r.language_at, r.reset)?;
            }
            // where this device's copy of the hub's mail begins: older mail
            // comes page by page (load_older)
            if first_page && r.start.as_deref() == Some("now") {
                self.start_from(url, r.now)?;
            } else if first_page {
                self.store.delete_meta(&start_key)?;
                self.store.delete_meta(&chats_key(url))?;
            } else if r.reset && self.store.meta(&start_key)?.is_some() {
                // a device that started from now starts over from now
                self.start_from(url, r.now)?;
            }
            let start_ms: Option<i64> = self.store.meta(&start_key)?.and_then(|v| v.parse().ok());
            self.admit_roster_batch(client,&r.roster,first_page&&!r.roster.is_empty(),&r.roster_removed,r.online.as_deref(),r.busy.as_deref(),r.dnd.as_deref())?;
            if let Some(active) = r.active_now.as_deref() {
                self.admit_active_now(client, active)?;
            }
            let t = now();
            let rr = self.read_receipts.load(std::sync::atomic::Ordering::Relaxed);
            let cancel_send_hub = features.iter().any(|f| f == crate::hub_v2::CANCEL_SEND);
            let mut to_deliver: Vec<(String, &str, String, Option<bool>)> = Vec::new();
            let mut peers = std::collections::BTreeSet::new();
            let mut filled_peers = std::collections::BTreeSet::new();
            let mut unread_removed = std::collections::BTreeSet::new();
            let mut read_closed = false;
            // who wrote to us in this answer: their message wins over a
            // typing row in the same answer
            let mut just_wrote = std::collections::BTreeSet::new();
            let mut r = r;
            if sync_grant.is_none() {
                for ch in &mut r.changes {
                    if let crate::hub_v2::Change::Message(m) = ch {
                        let plain = match self.single_hub_view(url, m, None)? {
                            std::borrow::Cow::Owned(plain) => plain,
                            std::borrow::Cow::Borrowed(_) => continue,
                        };
                        **m = plain;
                    }
                }
            }
            // what became of the next messages: they are saved several at a time
            let mut stored = std::collections::VecDeque::new();
            for (at, ch) in r.changes.iter().enumerate() {
                match ch {
                    crate::hub_v2::Change::Message(m) => {
                        // A sealed identity on its way to a device being
                        // linked (ours, synced back): no chat.
                        if m.env.body.starts_with(crate::link::LINK_MESSAGE_PREFIX) {
                            continue;
                        }
                        // a change to mail from before this device's start
                        // (a receipt, say) for a message not paged in yet:
                        // it comes with its page, not on its own. Read on
                        // another device, it is one fewer unread here
                        // (engine_read_sync)
                        if let Some(start) = start_ms {
                            if hub_ms(&m.env.received_at).is_some_and(|t| t <= start)
                                && self.store.message(&m.env.id)?.is_none()
                            {
                                missed |= sync_grant.is_none()
                                    && m.read_by_reader()
                                    && (crate::store::is_wire_protected(m) || self.store.is_any_route_table_id(&m.env.id)?);
                                if let Some(key) =
                                    self.read_elsewhere(url, &me, m, sync_grant.as_ref())?
                                {
                                    peers.insert(key);
                                }
                                continue;
                            }
                        }
                        let delivery = crate::store::Delivery {
                            at: &t,
                            public_reads: rr,
                            notify: !catching_up,
                            quiet: !r.active.is_empty(),
                            latch_unread: !catching_up && !rr && cancel_send_hub,
                        };
                        let protected = crate::store::is_wire_protected(m);
                        let offset = self.offset(url);
                        if stored.is_empty() {
                            // saved together with the ordinary ones right after it
                            let run: Vec<_> = r.changes[at..]
                                .iter()
                                .map_while(|ch| match ch {
                                    crate::hub_v2::Change::Message(m) => Some(&**m),
                                    _ => None,
                                })
                                .enumerate()
                                .take_while(|(n, m)| {
                                    *n == 0
                                        || crate::store::is_wire_protected(m) == protected
                                            && !m.env.body.starts_with(crate::link::LINK_MESSAGE_PREFIX)
                                            && start_ms.is_none_or(|start| hub_ms(&m.env.received_at).is_none_or(|t| t > start))
                                })
                                .map(|(_, m)| m)
                                .take(crate::store::STORED_AT_ONCE)
                                .collect();
                            stored = match sync_grant.as_ref().filter(|_| protected) {
                                Some(g) => {
                                    let out = self.commit_authorized_read(g, |tx| {
                                        crate::store::Store::upsert_live_run_tx(
                                            tx,
                                            url,
                                            &me,
                                            &run,
                                            offset,
                                            delivery,
                                            crate::store::RouteReadAuth::Authorized { uuid: &g.hub_id },
                                        )
                                    })?;
                                    match out {
                                        Some(out) => out.into(),
                                        None => return self.start_over(client, url, stop, health).await,
                                    }
                                }
                                None => self.store.upsert_live_run(url, &me, &run, offset, delivery)?.into(),
                            };
                        }
                        let Some(outcome) = stored.pop_front() else {
                            return Err(Error::Store("a message was not stored".into()));
                        };
                        if !outcome.accepted {
                            missed |= outcome.withheld;
                            if m.body_bytes.is_some() && (!protected || sync_grant.is_some()) {
                                self.body_changed.notify_one();
                            }
                            continue;
                        }
                        let fresh = outcome.fresh_unread;
                        if outcome.hub_added_to_existing {
                            filled_peers.insert(outcome.peer);
                        }
                        self.body_changed.notify_one();
                        let incoming = m.env.from != me;
                        if !incoming && m.read_at.is_some() {
                            read_closed = true;
                        }
                        if incoming {
                            just_wrote.insert(m.chat_key(&me));
                        }
                        if !incoming && (!m.env.attachments.is_empty() || m.env.body.len() as u64 > BODY_INLINE_MAX) {
                            self.host.file_work_changed();
                        }
                        // not only a new one: the app may have ended between saving it and noting it, and the hub sends it again
                        if incoming {
                            self.note_setup_reply(&m.env.from, &m.env.id, &m.env.body);
                        }
                        // Tell the hub our Read receipts setting on delivery (Mail hub 2.9.0):
                        // also latch silently on a second no-rr device receiving a live unread message.
                        if incoming && m.content_digest.is_none() && (m.delivered_at.is_none() || (fresh && !catching_up && !rr && !m.read_by_reader() && cancel_send_hub)) {
                            to_deliver.push((m.env.id.clone(), "delivered", t.clone(), Some(rr)));
                        }
                        let (notify, quiet) = outcome
                            .deferred_live
                            .unwrap_or((!catching_up, !r.active.is_empty()));
                        if fresh
                            && notify
                            && (!protected
                                || sync_grant
                                    .as_ref()
                                    .is_some_and(|g| self.grant_still_valid(g).unwrap_or(false)))
                        {
                            // now, or once its translation came (engine_translation)
                            self.notice_incoming(url, m, quiet);
                        } else if m.translation.as_ref().is_some_and(|t| t.status != "pending") {
                            self.translation_came();
                        }
                        peers.insert(m.chat_key(&me));
                    }
                    crate::hub_v2::Change::Deleted { id, from, thread } => {
                        to_deliver.retain(|(mid, _, _, _)| mid != id);
                        // unsent here just now: another hub may still say that it was read
                        while self.is_cancelling(id) {
                            crate::rt::time::sleep(Duration::from_millis(50)).await;
                        }
                        // Without a grant a withdrawal of a protected message is
                        // refused and changes nothing here. The place is noted
                        // (`missed`), and sync goes back to it with a grant.
                        let auth_res = if let Some(g) = sync_grant.as_ref() {
                            Some(
                                self.commit_authorized_read(g, |tx| {
                                    crate::store::Store::remove_synced_copy_tx(
                                        tx,
                                        url,
                                        id,
                                        from.as_deref(),
                                        crate::store::RouteReadAuth::Authorized {
                                            uuid: &g.hub_id,
                                        },
                                    )
                                })?,
                            )
                        } else {
                            None
                        };
                        let outcome = match auth_res {
                            Some(Some(out)) => out,
                            Some(None) => return self.start_over(client, url, stop, health).await,
                            None => self.store.remove_synced_copy_with_auth(
                                url,
                                id,
                                from.as_deref(),
                                crate::store::RouteReadAuth::Unauthorized,
                            )?,
                        };
                        match outcome {
                            crate::store::RemoveCopyOutcome::UnauthorizedRefused => missed = true,
                            crate::store::RemoveCopyOutcome::SiblingSurvived { peer } => {
                                if let Some(peer) = peer {
                                    filled_peers.insert(peer);
                                }
                            }
                            crate::store::RemoveCopyOutcome::Removed {
                                local_attachment_ids,
                                removed_row,
                                ..
                            } => {
                                self.drop_held(id);
                                if let Some(m) = removed_row {
                                    self.cancel_transfers(&local_attachment_ids);
                                    if m.has_heavy_work {
                                        self.host.file_work_changed();
                                    }
                                    if !m.outgoing && !m.seen {
                                        unread_removed.insert(m.peer.clone());
                                    }
                                    filled_peers.insert(m.peer.clone());
                                    peers.insert(m.peer);
                                }
                            }
                            crate::store::RemoveCopyOutcome::NoOp => {
                                if let Some(sender) = from.as_deref().filter(|s| *s != me) {
                                    let key = crate::chat::key(
                                        sender,
                                        thread
                                            .as_deref()
                                            .filter(|t| crate::chat::valid_thread(t)),
                                    );
                                    let uncounted = if let Some(g) = sync_grant.as_ref() {
                                        self.commit_authorized_read(g, |tx| {
                                            crate::store::Store::uncount_change_tx(
                                                tx,
                                                url,
                                                &key,
                                                id,
                                                true,
                                                None,
                                                crate::store::RouteReadAuth::Authorized {
                                                    uuid: &g.hub_id,
                                                },
                                            )
                                        })?
                                        .unwrap_or(false)
                                    } else {
                                        self.store.uncount_change_with_auth(
                                            url,
                                            &key,
                                            id,
                                            true,
                                            None,
                                            crate::store::RouteReadAuth::Unauthorized,
                                        )?
                                    };
                                    if uncounted {
                                        unread_removed.insert(key.clone());
                                        peers.insert(key);
                                    }
                                }
                            }
                        }
                    }
                    crate::hub_v2::Change::Other => {}
                }
            }
            // while sync goes back, a waiting copy may be about to be withdrawn
            let retry_invalid = if let Some(g) = sync_grant.as_ref().filter(|_| !going_back || !r.more) {
                if !self.retry_inline_copies(url, g)? {
                    Some(g.grant_seq)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(seq) = retry_invalid {
                self.clear_read_grant(url, seq);
                grant = None;
                sync_grant = None;
                grant_guard.grant_seq = None;
                needs_reprobe = true;
                route = None;
            }
            if read_closed {
                self.clean_staging().await;
            }
            for p in filled_peers {
                self.host.event(Event::ChatFilled { peer: p });
            }
            for p in peers {
                self.host.event(Event::Chat { peer: p });
            }
            for p in unread_removed {
                self.host.event(Event::UnreadRemoved {
                    owner: me.clone(),
                    peer: p,
                });
            }
            // reaction news AFTER message changes so new messages in this
            // batch already exist in SQLite before their reactions land.
            if let Some(news) = &r.reactions {
                let silent = catching_up || reactions_catching_up || news.reset || r.reset;
                let rx_peers = self.hear_reaction_news(url, news, silent, !r.active.is_empty())?;
                for p in rx_peers {
                    self.host.event(Event::ChatFilled { peer: p });
                }
                self.store.set_meta(&crate::store::reactions_cursor_key(url), &news.cursor)?;
                reaction_cursor = Some(news.cursor.clone());
                reactions_more = news.more;
                if !news.more {
                    reactions_catching_up = false;
                }
            }
            if let Some(rows) = &r.typing {
                self.typing_beats(rows, &just_wrote);
            }
            typing_seen = r.typing_seq.or(typing_seen);
            if !to_deliver.is_empty() {
                client.receipts_with_flags(&self.me, &to_deliver).await?;
            }
            if let Some(g) = sync_grant.clone() {
                if !self.grant_still_valid(&g)? {
                    self.clear_read_grant(url, g.grant_seq);
                    grant = None;
                    sync_grant = None;
                    grant_guard.grant_seq = None;
                    needs_reprobe = true;
                    route = None;
                } else {
                    let owed = self.commit_authorized_read(&g, |tx| {
                        crate::store::Store::owed_deliveries_tx(
                            tx,
                            url,
                            crate::store::RouteReadAuth::Authorized { uuid: &g.hub_id },
                        )
                    })?;
                    match owed {
                        Some(owed) => {
                            if !owed.is_empty() {
                                if let Err(e) = client.receipts_with_flags(&self.me, &owed).await {
                                    if e.is_hub_token() {
                                        self.note_hub_token_failure(url, &e);
                                    }
                                    return Err(e);
                                }
                                if self
                                    .commit_authorized_read(&g, |tx| {
                                        crate::store::Store::finish_deliveries_tx(
                                            tx,
                                            url,
                                            &g.hub_id,
                                            &owed,
                                        )
                                    })?
                                    .is_none()
                                {
                                    self.clear_read_grant(url, g.grant_seq);
                                    grant = None;
                                    sync_grant = None;
                                    grant_guard.grant_seq = None;
                                    needs_reprobe = true;
                                    route = None;
                                }
                            }
                        }
                        None => {
                            self.clear_read_grant(url, g.grant_seq);
                            grant = None;
                            sync_grant = None;
                            grant_guard.grant_seq = None;
                            needs_reprobe = true;
                            route = None;
                        }
                    }
                    if let Some(g2) = sync_grant.clone() {
                        // Read failures leave durable per-holder debt, independent of
                        // delivery acknowledgements and the ordinary sync cursor.
                        if !self
                            .flush_route_reads(client, url, g2.features.private_read, &g2)
                            .await?
                        {
                            self.clear_read_grant(url, g2.grant_seq);
                            grant = None;
                            sync_grant = None;
                            grant_guard.grant_seq = None;
                            needs_reprobe = true;
                            route = None;
                        }
                    }
                }
            }
            if missed {
                let Some(from) = cursor.as_deref() else {
                    return Err(Error::Store("messages wait for the hub's key check".into()));
                };
                if self.store.meta(&refused)?.is_none() {
                    self.store.set_meta(&refused, from)?;
                }
            } else if going_back && !r.more {
                self.store.delete_meta(&refused)?;
            }
            going_back &= r.more;
            if sync_grant.is_some() {
                self.cut_short.lock().unwrap().remove(url);
            }
            // Persist the cursor only after everything before it is stored.
            self.store.set_meta(&key, &r.cursor)?;
            cursor = Some(r.cursor);
            let route_apply = if let (Some(g), Some(page)) = (
                sync_grant.as_ref(),
                route.as_ref().filter(|p| !p.resetting()),
            ) {
                Some((
                    g.grant_seq,
                    self.commit_authorized_read(g, |tx| {
                        crate::store::Store::apply_route_page_with_peers_tx(
                            tx,
                            page,
                            &r.route_updates,
                        )
                    })?,
                ))
            } else {
                None
            };
            match route_apply {
                Some((_, Some((more, route_peers)))) => {
                    route_more = more;
                    for peer in route_peers {
                        self.host.event(Event::Chat { peer });
                    }
                }
                Some((seq, None)) => {
                    route_more = false;
                    self.clear_read_grant(url, seq);
                    grant = None;
                    sync_grant = None;
                    grant_guard.grant_seq = None;
                    needs_reprobe = true;
                }
                None => {
                    route_more = false;
                }
            }
            if !r.more {
                catching_up = false;
                if self.store.meta(&chats_key(url))?.is_some() {
                    self.take_chat_list(client, url, sync_grant.as_ref())
                        .await?;
                    if sync_grant.is_none() && again.wait().is_some() {
                        // some of it may need the grant: once more then
                        self.store.set_meta(&chats_key(url), "1")?;
                    }
                }
                if let Some(g) = sync_grant.as_ref() {
                    self.refresh_membership(client, url, Some(g)).await?;
                }
                if !caught_up {
                    caught_up = true;
                    self.wake_fill(url);
                }
                self.answered(url, stop);
            }
            if let Some(seq) = sync_grant
                .as_ref()
                .or(grant.as_ref())
                .filter(|g| !self.grant_still_valid(g).unwrap_or(false))
                .map(|g| g.grant_seq)
            {
                self.clear_read_grant(url, seq);
                grant = None;
                sync_grant = None;
                grant_guard.grant_seq = None;
                needs_reprobe = true;
            }
            if needs_reprobe || ver_changed || reconnected {
                carrier_epoch = epoch_now;
                if let Some(fresh) = self
                    .reprobe_health(client, url, stop, health, needs_reprobe)
                    .await?
                {
                    return Ok(SessionEnd::Reprobe(Some(fresh)));
                }
                if ver_changed {
                    session_version = r.version.clone();
                    let v = r.version.clone();
                    self.set_status_for(url, stop, |s| s.version = v);
                }
            }
        }
        Ok(SessionEnd::Stopped)
    }

    /// The read grant went while an answer was on its way or being taken in.
    /// The rest of that answer isn't used and the cursor stays, so the next
    /// session hears it again with a grant of its own.
    async fn start_over(
        &self,
        client: &HubClient,
        url: &str,
        stop: &CancelFlag,
        health: &crate::hub::Health,
    ) -> Result<SessionEnd> {
        let fresh = self.reprobe_health(client, url, stop, health, true).await?;
        Ok(fresh.map_or(SessionEnd::Stopped, |h| SessionEnd::Reprobe(Some(h))))
    }

    fn cut_short(&self, url: &str) -> u32 {
        self.cut_short.lock().unwrap().get(url).copied().unwrap_or(0)
    }

    /// What starts with a read grant: this device's announcement, where the
    /// hub takes one. Without a grant, what must not go on.
    fn grant_begins(
        &self,
        url: &str,
        features: &[String],
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<Option<crate::store::RouteAnnouncement>> {
        self.store.membership_session(url, grant.is_some_and(|g| g.features.unread_membership))?;
        if grant.is_none() {
            return Ok(None);
        }
        self.body_changed.notify_one();
        if !features.iter().any(|f| f == engine_enrollment::DEVICE_ROUTES_V1) {
            return Ok(None);
        }
        Ok(Some(self.store.next_route_announcement(&self.me.address())?))
    }

    /// A hub's `now` against our clock around the request (`clock_offset`).
    fn clock_reading(&self, url: &str, stop: &CancelFlag, hub_now: Option<i64>, asked: u64, answered: u64) -> Result<()> {
        let Some(hub_now) = hub_now else {
            return Ok(());
        };
        let mut hubs = self.hubs.lock().unwrap();
        let Some(h) = hubs.get_mut(url).filter(|h| h.stop.same(stop) && !stop.is_cancelled()) else { return Err(Error::FilePaused); };
        let offset = clock_offset(h.status.clock_offset_ms, hub_now, asked, answered);
        if h.status.clock_offset_ms != Some(offset) {
            self.store.set_meta(&clock_key(url), &offset.to_string())?;
            h.status.clock_offset_ms = Some(offset);
        }
        Ok(())
    }

    /// This device's copy of `url`'s mail begins at `hub_now` (hub clock):
    /// whatever was paged back from it before starts again from there.
    fn start_from(&self, url: &str, hub_now: Option<i64>) -> Result<()> {
        // an answer without `now` (none should come): our clock, corrected
        let t = hub_now.unwrap_or_else(|| {
            let offset = self
                .hubs
                .lock()
                .unwrap()
                .get(url)
                .and_then(|h| h.status.clock_offset_ms);
            unix_ms() as i64 + offset.unwrap_or(0)
        });
        self.store.clear_history_marks(url)?;
        // a device already in use fills back a chat only this hub carried
        // (`whole_chat`); a new device starts from now
        let later = self.store.any_chat_shown()?;
        self.store.set_meta(&later_key(url), if later { "1" } else { "0" })?;
        // its chat list is still to be taken in (take_chat_list)
        self.store.set_meta(&chats_key(url), "1")?;
        self.store.set_meta(&start_key(url), &t.to_string())
    }

    /// A device that started from now has none of its chats yet: the hub's
    /// chat list brings each chat's newest message and unread count (the
    /// rest pages in as the user scrolls back). Once per start: what comes
    /// after it comes through sync.
    async fn take_chat_list(
        &self,
        client: &HubClient,
        url: &str,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<()> {
        // a hub with threads lists each contact's main conversation here and
        // its threads apart, each with its own newest message and count
        let threads = self.has_threads(url);
        let list = if threads { client.main_conversations(&self.me).await? } else { client.conversations(&self.me).await? };
        let me = self.me.address();
        let offset = self.offset(url);
        for c in &list {
            let mut listed = None;
            let mut preview: Option<&str> = None;
            let mut holder_filled = None;
            let mut rejected_protected = false;
            let last = c.last.as_ref().map(|m| self.single_hub_view(url, m, grant)).transpose()?;
            if let Some(m) = last.as_deref() {
                if !m.env.body.starts_with(crate::link::LINK_MESSAGE_PREFIX) {
                    let protected = crate::store::is_wire_protected(m);
                    let outcome = self.listed_copy(url, &me, m, offset, grant)?;
                    if outcome.accepted {
                        if outcome.hub_added_to_existing {
                            holder_filled = Some(outcome.peer);
                        }
                        self.body_changed.notify_one();
                        listed = Some(m.env.id.as_str());
                    } else if protected {
                        if grant.is_some_and(|g| self.grant_still_valid(g).unwrap_or(false)) {
                            if m.body_bytes.is_some() {
                                self.body_changed.notify_one();
                            }
                            listed = Some(m.env.id.as_str());
                            preview = m.content_digest.as_deref();
                        } else {
                            rejected_protected = true;
                        }
                    } else {
                        listed = Some(m.env.id.as_str());
                    }
                }
            }
            if !rejected_protected {
                // the newest one counts here already when it is unread
                let listed_unread = c
                    .last
                    .as_ref()
                    .is_some_and(|m| listed.is_some() && m.env.from != me && !m.read_by_reader());
                // and so do those that sync brought before this list
                let unread = c.unread - i64::from(listed_unread) - self.store.unread_held(url, &c.with, listed)?;
                let preview_digest = if listed_unread { preview } else { None };
                let recorded = if let Some(g) = grant.filter(|_| preview_digest.is_some()) {
                    self.commit_authorized_read(g, |tx| {
                        crate::store::Store::set_list_unread_tx(
                            tx,
                            url,
                            &c.with,
                            unread,
                            listed,
                            preview_digest,
                            crate::store::RouteReadAuth::Authorized { uuid: &g.hub_id },
                        )
                    })?
                    .is_some()
                } else {
                    self.store.set_list_unread_with_auth(
                        url,
                        &c.with,
                        unread,
                        listed,
                        None,
                        crate::store::RouteReadAuth::Unauthorized,
                    )?;
                    true
                };
                if let Some(peer) = holder_filled {
                    self.host.event(Event::ChatFilled { peer });
                }
                if recorded {
                    self.host.event(Event::Chat { peer: c.with.clone() });
                }
            }
        }
        if threads {
            self.take_thread_list(client, url, grant).await?;
        }
        // the chats this device already has fill in after the catch-up
        // (`fill_loop`), as on every connect
        self.store.delete_meta(&chats_key(url))?;
        Ok(())
    }

    /// Ask hub `url`'s fill-in loop for a pass.
    fn wake_fill(&self, url: &str) {
        if let Some(h) = self.hubs.lock().unwrap().get(url) {
            h.fill.notify_one();
        }
    }

    /// One hub's fill-in passes (docket hubchat-reliably-fetch-dm-history-
    /// from-every-con, user 2026-11-29 "improve the robustness of fetching
    /// messages from secondary hubs"): after each connect's catch-up, on a
    /// wake and every FILL_EVERY, at least FILL_SPACING apart. A pass that
    /// fails or is cut short leaves its page marks, so the next one goes on
    /// from there.
    async fn fill_loop(self: Arc<Self>, client: HubClient, wake: Arc<Notify>, stop: CancelFlag) {
        let url = client.address().to_string();
        let mut last: Option<crate::rt::Instant> = None;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = wake.notified() => {}
                _ = crate::rt::time::sleep(FILL_EVERY) => {}
            }
            if let Some(wait) = last.map(|t| FILL_SPACING.saturating_sub(t.elapsed())).filter(|w| !w.is_zero()) {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = crate::rt::time::sleep(wait) => {}
                }
            }
            let connected = self
                .hubs
                .lock()
                .unwrap()
                .get(&url)
                .is_some_and(|h| h.stop.same(&stop) && h.status.state == HubState::Connected);
            if !connected || *self.suspended.borrow() || self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                continue; // the next connect's catch-up wakes it again
            }
            last = Some(crate::rt::Instant::now());
            if let Err(e) = stop.run(self.fill_pass(&client, &url)).await {
                if stop.is_cancelled() {
                    return;
                }
                crate::diag::failure(&format!("filling in chats from {}", crate::diag::tag("hub", &url)), &e);
            }
        }
    }

    /// Every chat this device has already shown gets hub `url`'s messages
    /// from the range it shows (`fill_target`), most recent chats first. A
    /// hub this device syncs from the beginning has them all already.
    async fn fill_pass(&self, client: &HubClient, url: &str) -> Result<()> {
        // thread mail an older build stored flat, sorted once (engine_threads)
        self.refile(client, url).await?;
        if self.store.meta(&start_key(url))?.is_none() {
            return Ok(());
        }
        let later = self.added_later(url)?;
        for c in self.store.chats()? {
            if later && self.whole_chat(url, &c.peer)? {
                // the other hubs page it back too, so its floor can go
                let others: Vec<(String, HubClient)> = self
                    .hubs
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(u, h)| u.as_str() != url && h.status.state == HubState::Connected)
                    .map(|(u, h)| (u.clone(), h.client.clone()))
                    .collect();
                for (u, other) in others {
                    if let Err(e) = self.fill_in(&other, &u, &c.peer, i64::MIN).await {
                        crate::diag::failure(&format!("filling in a chat from {}", crate::diag::tag("hub", &u)), &e);
                    }
                }
            }
            if let Some(target) = self.fill_target(&c.peer)? {
                self.fill_in(client, url, &c.peer, target).await?;
            }
        }
        Ok(())
    }

    /// Where a chat this device has already shown starts on screen (our
    /// clock, unix ms): its history floor, or its oldest stored message when
    /// it shows everything. None: never shown here (a new device's chats,
    /// or one only on the chat list), so it keeps paging in lazily.
    fn fill_target(&self, peer: &str) -> Result<Option<i64>> {
        if self.store.meta(&format!("history.whole.{peer}"))?.is_some() {
            return Ok(Some(i64::MIN));
        }
        match self.store.meta(&format!("history.floor.{peer}"))?.as_deref() {
            None => Ok(None),
            Some("all") => Ok(self.store.oldest_at(peer)?.as_deref().and_then(hub_ms)),
            Some(f) => Ok(f.parse::<i64>().ok()),
        }
    }

    /// Whether hub `url` started from now on a device already in use
    /// (coordinator ruling 2026-11-29: "not everything on a new device is
    /// fine; only the newest message after connecting a hub to a device you
    /// already use isn't"). A hub started before 1.4.5 kept no record: it
    /// counts when a chat has been shown here and another hub syncs from
    /// the beginning or started from now earlier.
    fn added_later(&self, url: &str) -> Result<bool> {
        match self.store.meta(&later_key(url))?.as_deref() {
            Some(v) => return Ok(v == "1"),
            None => {}
        }
        let Some(start) = self.store.meta(&start_key(url))?.and_then(|v| v.parse::<i64>().ok()) else {
            return Ok(false);
        };
        let mut later = false;
        if self.store.any_chat_shown()? {
            let others: Vec<String> = self.hubs.lock().unwrap().keys().filter(|u| u.as_str() != url).cloned().collect();
            for u in others {
                match self.store.meta(&start_key(&u))?.and_then(|v| v.parse::<i64>().ok()) {
                    Some(s) => later |= s < start,
                    None => later |= self.store.meta(&cursor_key(&u))?.is_some(),
                }
            }
        }
        self.store.set_meta(&later_key(url), if later { "1" } else { "0" })?;
        Ok(later)
    }

    /// A chat whose history on this device starts at hub `url`'s start-
    /// from-now point (every message here came only through it, e.g. the
    /// newest one from its chat list) fills back to its start from every
    /// hub, at most FILL_PAGES a pass, going on from the page marks. Once
    /// marked, it stays marked (`history.whole.<peer>`).
    fn whole_chat(&self, url: &str, peer: &str) -> Result<bool> {
        let key = format!("history.whole.{peer}");
        if self.store.meta(&key)?.is_some() {
            return Ok(false);
        }
        if !self.store.chat_only_via(peer, url)? {
            return Ok(false);
        }
        self.store.set_meta(&key, "1")?;
        Ok(true)
    }

    /// A hub this device connected after it already had the chat with
    /// `peer` (docket hubchat-after-connecting-a-second-hub-a-contact-s,
    /// 2026-11-28): its older messages back to `target` (our clock), the
    /// range the chat already covers, page in now, not only once the user
    /// scrolls past everything this device holds. A hub that stops
    /// answering leaves the rest to scrolling back.
    async fn fill_in(&self, client: &HubClient, url: &str, peer: &str, target: i64) -> Result<()> {
        let Some(start) = self.store.meta(&start_key(url))?.and_then(|v| v.parse::<i64>().ok()) else {
            return Ok(());
        };
        // a thread this hub does not hold: nothing of it is there
        if self.scope_on(url, peer)?.is_none() {
            return Ok(());
        }
        // A page can bring nothing new and still show messages this device
        // already had (the history floor drops), so any page tells the window.
        let mut paged = false;
        for _ in 0..FILL_PAGES {
            let mark = self.store.history_mark(url, peer)?.unwrap_or_default();
            // done, or already back to the range the chat shows: no request
            if mark.done || mark.oldest_ms.unwrap_or(start) - self.offset(url) <= target {
                break;
            }
            let Some(step) = self.history_page(url, client, peer, start, &mark, FILL_PAGE).await? else {
                break;
            };
            paged = true;
            let reached = step.oldest_ms.is_some_and(|t| t - self.offset(url) <= target);
            if step.done || reached {
                break;
            }
        }
        if paged {
            self.host.event(Event::ChatFilled { peer: peer.into() });
        }
        Ok(())
    }

    /// The hub's clock minus ours (0 when unknown).
    fn offset(&self, url: &str) -> i64 {
        self.hubs
            .lock()
            .unwrap()
            .get(url)
            .and_then(|h| h.status.clock_offset_ms)
            .unwrap_or(0)
    }

    /// A page of a chat as the user sees it (`Store::chat`), without what
    /// lies below the history floor: no message shows up later between
    /// messages already on screen.
    pub fn chat(
        &self,
        peer: &str,
        before: Option<(&str, &str)>,
        from: Option<(&str, &str)>,
        limit: u32,
    ) -> Result<Vec<Message>> {
        let mut v = self.store.chat(peer, before, from, limit)?;
        if let Some(floor) = self.history_floor(peer)? {
            v.retain(|m| m.created_at >= floor);
        }
        Ok(v)
    }

    /// Hide only this device's DM list entry; keep its history and files.
    /// The contact and its threads go together (user 2026-12-03: "Close DM"
    /// keeps its meaning); `peer` may be any of its chats.
    pub fn close_dm(&self, peer: &str) -> Result<()> {
        let contact = crate::chat::contact(peer);
        self.store.close_dm(contact)?;
        self.host.event(Event::Chat { peer: contact.to_owned() });
        Ok(())
    }

    pub fn open_dm(&self, peer: &str) -> Result<()> {
        let contact = crate::chat::contact(peer);
        if self.store.open_dm(contact)? {
            self.host.event(Event::Chat { peer: contact.to_owned() });
        }
        Ok(())
    }

    /// How far back the chat with `peer` may show (our clock, the store's
    /// time form): as far as every hub that still has older messages has
    /// loaded. None: no limit. A hub that is down doesn't hold the rest
    /// back (its messages fill in when it is back), and the floor never
    /// rises again: what was on screen stays.
    pub fn history_floor(&self, peer: &str) -> Result<Option<String>> {
        self.history_floor_with(peer, || self.floor_now(peer))
    }

    fn history_floor_with(&self, peer: &str, candidate: impl FnOnce() -> Result<Option<i64>>) -> Result<Option<String>> {
        let key = format!("history.floor.{peer}");
        // "all": the chat once showed everything, so it always will (a hub
        // that was down doesn't bring a floor back when it reconnects)
        if self.store.meta(&key)?.as_deref() == Some("all") {
            return Ok(None);
        }
        // Remote/history reads finish outside the connection lock. Admission
        // may lower the floor meanwhile: filter using the atomic merge winner.
        let candidate = candidate()?;
        let floor = self.store.merge_history_floor(peer, candidate)?;
        Ok(floor.and_then(|ms| {
            let st = SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(u64::try_from(ms).ok()?))?;
            Some(humantime::format_rfc3339_millis(st).to_string())
        }))
    }

    /// The floor as the hubs stand now, unix ms on our clock.
    fn floor_now(&self, peer: &str) -> Result<Option<i64>> {
        let hubs: Vec<(String, bool, i64)> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .map(|(u, h)| {
                (
                    u.clone(),
                    matches!(
                        h.status.state,
                        HubState::Disconnected | HubState::Refused | HubState::TokenRequired
                    ),
                    h.status.clock_offset_ms.unwrap_or(0),
                )
            })
            .collect();
        let mut floor: Option<i64> = None;
        for (url, down, offset) in hubs {
            if down {
                continue;
            }
            let Some(start) = self
                .store
                .meta(&start_key(&url))?
                .and_then(|v| v.parse::<i64>().ok())
            else {
                continue;
            };
            // a hub that cannot hold this chat (a thread it does not list)
            // has nothing older of it
            if self.scope_on(&url, peer)?.is_none() {
                continue;
            }
            let mark = self.store.history_mark(&url, peer)?.unwrap_or_default();
            if mark.done {
                continue;
            }
            let t = mark.oldest_ms.unwrap_or(start) - offset;
            floor = Some(floor.map_or(t, |f| f.max(t)));
        }
        Ok(floor)
    }

    // ---------------------------------------------------------- history

    /// Scrolling back: one older page of the chat with `peer` from every
    /// hub this device started from now on, stored by id (one row per id,
    /// whichever hubs hold it). A hub that isn't connected is named in
    /// `unreachable` and pages in when it is back.
    pub async fn load_older(&self, peer: &str) -> Result<OlderPage> {
        let hubs: Vec<(String, HubClient)> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .map(|(u, h)| (u.clone(), h.client.clone()))
            .collect();
        let mut out = OlderPage::default();
        let mut holders_changed = false;
        for (url, client) in hubs {
            let Some(start) = self
                .store
                .meta(&start_key(&url))?
                .and_then(|v| v.parse::<i64>().ok())
            else {
                continue; // synced from the beginning: it has everything
            };
            if self.scope_on(&url, peer)?.is_none() {
                continue; // it does not hold this thread
            }
            let mark = self.store.history_mark(&url, peer)?.unwrap_or_default();
            if mark.done {
                continue;
            }
            if !self.connected_soon(&url).await {
                out.unreachable.push(url);
                continue;
            }
            let Some(step) = self.history_page(&url, &client, peer, start, &mark, HISTORY_PAGE).await? else {
                // the connection failed: as good as offline
                out.unreachable.push(url);
                continue;
            };
            out.added += step.added;
            holders_changed |= step.holders_changed;
            if !step.done {
                out.more.push(url);
            }
        }
        if holders_changed {
            self.host.event(Event::ChatFilled { peer: peer.into() });
        }
        if out.added > 0 {
            self.host.event(Event::Chat { peer: peer.into() });
        }
        Ok(out)
    }

    /// Re-fetch (docket hubchat-reliably-fetch-dm-history-from-every-con,
    /// user 2026-11-29 "add a re-fetch button in the dm to check all active
    /// hubs for old messages"): every connected hub's whole history of the
    /// chat with `peer`, from now back to its start (at most REFETCH_PAGES
    /// pages per hub), stored by id whatever this device's page marks say.
    /// A hub this device started from now then counts as paged that far.
    pub async fn refetch_chat(&self, peer: &str) -> Result<Refetched> {
        let hubs: Vec<(String, HubClient)> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .map(|(u, h)| (u.clone(), h.client.clone()))
            .collect();
        let mut out = Refetched::default();
        let mut holders_changed = false;
        for (url, client) in hubs {
            if !self.connected_soon(&url).await {
                out.unreachable.push(url);
                continue;
            }
            match self.refetch_from(&url, &client, peer).await {
                Ok(Some((added, changed, done))) => {
                    out.added += added;
                    holders_changed |= changed;
                    if !done {
                        out.more.push(url);
                    }
                }
                Ok(None) => out.unreachable.push(url),
                Err(e) => {
                    crate::diag::failure(&format!("re-fetching a chat from {}", crate::diag::tag("hub", &url)), &e);
                    out.unreachable.push(url);
                }
            }
        }
        if out.added > 0 || holders_changed {
            self.host.event(Event::ChatFilled { peer: peer.into() });
        }
        self.host.event(Event::Chat { peer: peer.into() });
        Ok(out)
    }

    /// Tests: a shorter Re-fetch walk (pages per hub and press, rows per
    /// page), so a long history needs few rows.
    #[doc(hidden)]
    pub fn set_refetch_limits(&self, pages: usize, page: u32) {
        *self.refetch_limits.lock().unwrap() = (pages.max(1), page.max(1));
    }

    /// One hub's part of `refetch_chat`: (new messages, holders changed, start reached).
    /// None: the connection failed.
    async fn refetch_from(&self, url: &str, client: &HubClient, peer: &str) -> Result<Option<(usize, bool, bool)>> {
        // a thread this hub does not hold: nothing to fetch, and its start is reached
        let Some(scope) = self.scope_on(url, peer)? else { return Ok(Some((0, false, true))) };
        let lock = self.paging.lock().unwrap().entry(format!("{url} {peer}")).or_default().clone();
        let _one = lock.lock().await;
        let me = self.me.address();
        let offset = self.offset(url);
        let start: Option<i64> = self.store.meta(&start_key(url))?.and_then(|v| v.parse().ok());
        let mark = self.store.history_mark(url, peer)?.unwrap_or_default();
        // older than what this device had paged from the hub: those unread
        // ones were counted as not loaded (`old_unread`)
        let paged_to = mark.oldest_ms.or(start);
        // from a day past the hub's now (nothing newer is left out), or on
        // from where the last press stopped short of the start
        let resume_key = format!("refetch.resume.{url} {peer}");
        let mut before = match self.store.meta(&resume_key)? {
            Some(c) => crate::hub_v2::Before::Cursor(c),
            None => crate::hub_v2::Before::Time(unix_ms() as i64 + offset + 86_400_000),
        };
        let (mut added, mut holders_changed, mut oldest, mut old_unread) = (0usize, false, None::<i64>, mark.old_unread);
        let mut cursor = None;
        let mut done = false;
        let (pages, per_page) = *self.refetch_limits.lock().unwrap();
        let with_reactions = self.has_reactions(url);
        for _ in 0..pages {
            let grant = self.snapshot_read_grant(url);
            let page = match client.history_in_with_reactions(&self.me, crate::chat::contact(peer), scope, &before, per_page, with_reactions).await {
                Ok(p) => p,
                Err(e) if e.status().is_some() => {
                    // a stale place to go on from: the next press begins anew
                    self.store.delete_meta(&resume_key)?;
                    return Err(e);
                }
                Err(_) => return Ok(None),
            };
            oldest = page.messages.iter().filter_map(|m| hub_ms(&m.env.received_at)).chain(oldest).min();
            for (m, missing, outcome) in self.save_page(url, &page.messages, scope, grant.as_ref(), with_reactions)? {
                if !outcome.accepted { continue; }
                let t = hub_ms(&m.env.received_at);
                if missing {
                    added += 1;
                    if m.env.from != me
                        && !m.read_by_reader()
                        && mark.listed_id.as_deref() != Some(m.env.id.as_str())
                        && paged_to.zip(t).is_some_and(|(p, t)| t < p)
                    {
                        old_unread -= 1;
                    }
                }
                if outcome.hub_added_to_existing {
                    holders_changed = true;
                }
            }
            cursor = page.before.clone();
            match page.before {
                Some(c) => before = crate::hub_v2::Before::Cursor(c),
                None => {
                    done = true;
                    break;
                }
            }
        }
        // the next press goes on from here; after the start, it begins anew
        match (&cursor, done) {
            (Some(c), false) => self.store.set_meta(&resume_key, c)?,
            _ => self.store.delete_meta(&resume_key)?,
        }
        // a hub started from now: what this walk reached counts as paged
        if start.is_some() && !mark.done && (done || oldest.zip(paged_to).is_some_and(|(o, p)| o < p)) {
            self.store.set_history_mark(
                url,
                peer,
                &crate::store::HistoryMark {
                    before: if done { None } else { cursor },
                    oldest_ms: oldest.or(mark.oldest_ms),
                    done,
                    old_unread: old_unread.max(0),
                    listed_id: mark.listed_id.clone(),
                },
            )?;
        }
        Ok(Some((added, holders_changed, done)))
    }

    /// The next older page of the chat with `peer` from hub `url`, after
    /// `mark` (this device's copy of that hub begins at `start`, hub clock):
    /// stored by id, the mark moved on. None: the connection failed.
    async fn history_page(&self, url: &str, client: &HubClient, peer: &str, start: i64, mark: &crate::store::HistoryMark, limit: u32) -> Result<Option<PageStep>> {
        let lock = self.paging.lock().unwrap().entry(format!("{url} {peer}")).or_default().clone();
        let _one = lock.lock().await;
        // another caller may have moved the mark on while this one waited
        let fresh = self.store.history_mark(url, peer)?.unwrap_or_default();
        let mark = if fresh.before != mark.before || fresh.done != mark.done { &fresh } else { mark };
        if mark.done {
            return Ok(Some(PageStep { added: 0, holders_changed: false, done: true, oldest_ms: mark.oldest_ms }));
        }
        // a thread this hub does not hold: its start is reached
        let Some(scope) = self.scope_on(url, peer)? else {
            return Ok(Some(PageStep { added: 0, holders_changed: false, done: true, oldest_ms: mark.oldest_ms }));
        };
        let me = self.me.address();
        let before = match &mark.before {
            Some(c) => crate::hub_v2::Before::Cursor(c.clone()),
            // the start's own millisecond too: sync may not bring it
            None => crate::hub_v2::Before::Time(start + 1),
        };
        let with_reactions = self.has_reactions(url);
        let grant = self.snapshot_read_grant(url);
        let page = match client.history_in_with_reactions(&self.me, crate::chat::contact(peer), scope, &before, limit, with_reactions).await {
            Ok(p) => p,
            Err(e) if e.status().is_some() => return Err(e),
            Err(_) => return Ok(None),
        };
        let mut added = 0;
        let mut holders_changed = false;
        let mut oldest = mark.oldest_ms;
        let mut old_unread = mark.old_unread;
        oldest = page.messages.iter().filter_map(|m| hub_ms(&m.env.received_at)).chain(oldest).min();
        for (m, missing, outcome) in self.save_page(url, &page.messages, scope, grant.as_ref(), with_reactions)? {
            if !outcome.accepted { continue; }
            if missing {
                added += 1;
            }
            if outcome.hub_added_to_existing {
                holders_changed = true;
            }
            // an unread one this hub's chat list counted is now here
            if m.env.from != me
                && !m.read_by_reader()
                && mark.listed_id.as_deref() != Some(m.env.id.as_str())
            {
                old_unread -= 1;
            }
        }
        let done = page.before.is_none();
        self.store.set_history_mark(
            url,
            peer,
            &crate::store::HistoryMark {
                before: page.before,
                oldest_ms: oldest,
                done,
                old_unread: old_unread.max(0),
                listed_id: mark.listed_id.clone(),
            },
        )?;
        Ok(Some(PageStep { added, holders_changed, done, oldest_ms: oldest }))
    }

    /// The hub is connected, or becomes so within a few seconds (right
    /// after start it is still connecting: not "down" for that moment).
    async fn connected_soon(&self, url: &str) -> bool {
        let t0 = crate::rt::Instant::now();
        loop {
            let state = self.hubs.lock().unwrap().get(url).map(|h| h.status.state.clone());
            match state {
                Some(HubState::Connected) => return true,
                Some(HubState::Connecting) if t0.elapsed() < CONNECTING_GRACE => {
                    crate::rt::time::sleep(Duration::from_millis(100)).await;
                }
                _ => return false,
            }
        }
    }

    // ---------------------------------------------------------- sending

    pub async fn send(&self, msg: NewOutgoing) -> Result<()> {
        self.send_with(msg, crate::questions::ReplyMeta::default()).await
    }

    /// Send with what a multi-reply answers and the options it picks on
    /// question cards (docs/question-cards.md).
    pub async fn send_with(&self, msg: NewOutgoing, reply: crate::questions::ReplyMeta) -> Result<()> {
        self.send_from(msg, reply, None).await
    }

    /// `send_with` from a chat's window: `of` is the thread the message was written in (`Thread.of`, as the
    /// window held it when Send was pressed). A thread that went since, with another under its name, takes
    /// nothing: the message is refused here, before anything is copied or queued.
    pub async fn send_from(&self, msg: NewOutgoing, reply: crate::questions::ReplyMeta, of: Option<String>) -> Result<()> {
        self.send_from_with_question(msg, reply, None, of).await
    }

    /// `send_from` with optional outgoing question preset options (Hubchat 1.8.0 Options attachment).
    pub async fn send_from_with_question(
        &self,
        mut msg: NewOutgoing,
        mut reply: crate::questions::ReplyMeta,
        question: Option<crate::questions::QuestionMeta>,
        of: Option<String>,
    ) -> Result<()> {
        let (contact, thread) = crate::chat::split(&msg.peer);
        if contact == self.me.address() {
            return Err(Error::Invalid("that's you".into()));
        }
        // ONE admission, taken here and carried to the queue: the conversation and its hubs' ids as they are
        // now, checked against the one the window sent the message from. Nothing reads them again later
        // (review 2026-12-04: a second read in `admit_with` could see another thread).
        let admitted = self.admission(&msg.peer)?;
        if let (Some(a), Some(of)) = (admitted.as_ref(), of.as_deref()) {
            if a.of != of {
                return Err(Error::Invalid(crate::chat::THREAD_CHANGED.into()));
            }
        }
        // a thread none of our hubs holds could never go: said now, not left waiting
        if let Some(t) = thread {
            if !crate::chat::valid_thread(t) || self.store.thread_hubs(contact, t)?.is_empty() {
                return Err(Error::Invalid("None of your hubs has this thread any more.".into()));
            }
        }
        let validated_question = match question {
            Some(q) => {
                if msg.kind.as_deref() != Some("question") {
                    return Err(Error::Invalid("Question options require a question message.".into()));
                }
                Some(crate::questions::validate_question(&q).map_err(Error::Invalid)?)
            }
            None => None,
        };
        // its draft is done: no more typing heartbeats for it
        self.composing_sent(&msg.peer);
        // the first message answered is the reply_to older clients read; a
        // pick counts only on a message this one replies to
        let mut seen = std::collections::HashSet::new();
        reply.replies.retain(|id| seen.insert(id.clone()));
        if let Some(first) = reply.replies.first() {
            msg.reply_to = Some(first.clone());
        }
        if reply.replies.len() < 2 {
            reply.replies.clear();
        }
        let set: Vec<&String> = if reply.replies.is_empty() { msg.reply_to.iter().collect() } else { reply.replies.iter().collect() };
        reply.answers.retain(|a| set.contains(&&a.question) && !a.picked.is_empty());
        // Every target belongs to this chat, regardless of sender. Validate before
        // staging files/admission, including restored or malicious drafts.
        if set.len()>crate::questions::MAX_REPLIES { return Err(Error::Invalid("A multi-reply can answer at most 50 messages.".into())); }
        for id in set.iter().filter(|_| set.len()>1) {
            let Some(target) = self.store.message(id)? else { return Err(Error::Invalid("A reply target is unavailable; remove it before sending.".into())); };
            if target.peer != msg.peer {
                return Err(Error::Invalid("A multi-reply can only answer messages in this chat.".into()));
            }
        }
        if !crate::questions::fits_with_question(&reply, validated_question.as_ref()) {
            return Err(Error::Invalid("This message carries too many options or answers at once. Shorten the options or send it as two messages.".into()));
        }
        let meta = crate::questions::Meta {
            replies: reply.replies,
            answers: reply.answers,
            question: validated_question,
            ..Default::default()
        }
        .stored();
        self.admit_for(msg, meta, &[], admitted).await
    }

    /// The thread a send or a forward to chat `peer` is admitted for, as it is now (None: a main conversation).
    /// Taken ONCE, at the start of the send, and carried to the queue (`admit_for`).
    pub(super) fn admission(&self, peer: &str) -> Result<Option<crate::store::Admitted>> {
        match crate::chat::split(peer) {
            (contact, Some(thread)) => Ok(Some(self.store.thread_admitted(contact, thread)?.ok_or_else(|| Error::Invalid("None of your hubs has this thread any more.".into()))?)),
            _ => Ok(None),
        }
    }

    /// `now()` for a message queued here, never the millisecond of the one
    /// queued last (or an earlier one, while the clock is within a second of
    /// it): the queue and the chat go by this time, which is kept to the
    /// millisecond, so messages queued in one burst (several forwarded at
    /// once, then their note) keep the order they were asked in.
    fn stamp(&self) -> String {
        let mut last = self.last_stamp.lock().unwrap();
        let mut ms = unix_ms();
        if ms <= *last && *last - ms < 1000 {
            ms = *last + 1;
        }
        *last = ms;
        humantime::format_rfc3339_millis(SystemTime::UNIX_EPOCH + Duration::from_millis(ms)).to_string()
    }

    /// Take a message into the outgoing queue with what it keeps as `meta` and files that are on a hub already
    /// (`ReadyFile`), admitted now (tests; a send and a forward take their admission at their start).
    #[cfg(test)]
    async fn admit_with(&self, msg: NewOutgoing, meta: Option<String>, ready: &[crate::store::ReadyFile]) -> Result<()> {
        let of = self.admission(&msg.peer)?;
        self.admit_for(msg, meta, ready, of).await
    }

    /// Take a message into the outgoing queue: its files copied first, then one transaction. `of` is the
    /// admission its send or forward took at its start (`admission`): the queueing transaction takes the
    /// message only while the thread is still that conversation, and with the hub ids of that moment, so a
    /// send never lands in a thread made under the name meanwhile (review 2026-12-04, second batch).
    pub(super) async fn admit_for(&self, msg: NewOutgoing, meta: Option<String>, ready: &[crate::store::ReadyFile], of: Option<crate::store::Admitted>) -> Result<()> {
        // Copy/hash on the blocking pool; no network and no SQLite lock during I/O.
        // Admission and ownership of the snapshot then commit without an await.
        let prepared = crate::staging::prepare_task(self.host.clone(), msg).await?;
        // before the message is there: the worker may take it at once, and then goes by what is owed
        self.spread_for(&prepared.message.peer, of.as_ref().map(|o| o.of.as_str()));
        if !self.store.queue_prepared_for(
            &prepared.message,
            &self.stamp(),
            &prepared.digests,
            &prepared.paths,
            meta.as_deref(),
            ready,
            of.as_ref(),
        )? {
            // (`prepared` is dropped uncommitted: its staged copies go with it)
            return Err(Error::Invalid(crate::chat::THREAD_CHANGED.into()));
        }
        let msg = prepared.commit();
        for a in &msg.attachments {
            self.host.release_staged_source(&a.source);
        }
        if !msg.attachments.is_empty() || msg.body.len() as u64 > BODY_INLINE_MAX {
            self.host.file_work_changed();
        }
        self.host.event(Event::Chat {
            peer: msg.peer.clone(),
        });
        self.queue_changed.notify_one();
        Ok(())
    }

    /// Where a chat's messages go (the hub picker): the contact's pinned hub if any,
    /// the Automatic choice, the hubs that can carry this chat, and (for threads) all
    /// of our hubs whose directory lists the contact.
    pub fn send_route(&self, peer: &str) -> Result<SendRoute> {
        let r = self.route(peer, &self.connected_hubs())?;
        let contact = crate::chat::contact(peer);
        let busy = self.store.busy_hubs(contact)?;
        let dnd = self.store.dnd_hubs(contact)?;
        let to_route_hubs = |rows: Vec<(String, bool)>| {
            let mut list: Vec<RouteHub> = rows
                .into_iter()
                .map(|(url, online)| RouteHub { busy: online && busy.contains(&url), dnd: online && dnd.contains(&url), url, online })
                .collect();
            list.sort_by(|a, b| a.url.cmp(&b.url));
            list
        };
        let hubs = to_route_hubs(r.reaching);
        let contact_hubs = if crate::chat::thread(peer).is_some() {
            to_route_hubs(self.store.hubs_reaching(contact)?)
        } else {
            Vec::new()
        };
        let thread_move = if let (Some(thread), Some(pin)) = (crate::chat::thread(peer).filter(|t| !crate::chat::is_gone(t)), r.pinned.as_deref()) {
            if !hubs.iter().any(|h| h.url == pin) {
                self.store.thread_move_for(contact, thread, pin)?.map(|mv| {
                    let state = if mv.state == "refused" {
                        "refused".to_owned()
                    } else if self.hubs.lock().unwrap().get(pin).is_some_and(|h| h.status.state == HubState::Connected) {
                        "moving".to_owned()
                    } else {
                        "waiting".to_owned()
                    };
                    ThreadMoveStatus { hub: pin.to_owned(), state, error: mv.last_error }
                })
            } else {
                None
            }
        } else {
            None
        };
        Ok(SendRoute {
            pinned: r.pinned,
            automatic: r.automatic.map(|(u, _, _)| u),
            next: r.next.map(|(u, _, _)| u),
            hubs,
            contact_hubs,
            thread_move,
        })
    }

    /// Pin a contact (its main chat and all its threads) to one of our hubs,
    /// or back to Automatic with None. Pinning to a hub automatically queues
    /// moves for all open threads of the contact not yet held on that hub
    /// (active thread first; closed threads stay untouched until reopened).
    pub fn set_send_hub(&self, peer: &str, hub: Option<&str>) -> Result<()> {
        let contact = crate::chat::contact(peer);
        let active_thread = crate::chat::thread(peer).filter(|t| !crate::chat::is_gone(t));
        self.store.set_send_hub(contact, hub)?;
        match hub {
            Some(target) => {
                self.store.queue_thread_moves_for_pin(contact, target, active_thread)?;
            }
            None => {
                self.store.cancel_thread_moves_for_contact(contact, None)?;
            }
        }
        self.store.wake_contact_send_retries(contact)?;
        let mut notify = std::collections::BTreeSet::new();
        notify.insert(contact.to_owned());
        notify.insert(peer.to_owned());
        for t in self.store.threads()? {
            if t.contact == contact {
                notify.insert(t.key);
            }
        }
        self.host.event(Event::Threads);
        for key in notify {
            self.host.event(Event::Chat { peer: key.clone() });
            self.host.event(Event::ChatFilled { peer: key });
        }
        self.queue_changed.notify_one();
        self.status_wake.notify_waiters();
        Ok(())
    }

    /// The contact's priority hub is used while it is connected and lists the
    /// peer. Otherwise the message goes through others that are known to reach
    /// them (`priority_route`); with no such hub, or people without multi-hub
    /// delivery, it waits for that hub (user 2026-10-09 08:41Z).
    fn route(&self, peer: &str, connected: &[(String, HubClient, u64)]) -> Result<Route> {
        self.route_among(peer, connected, None)
    }

    /// `route`, among `only` of the hubs that reach the chat (a queued thread message: the hubs that still
    /// hold the thread it was queued for, `Store::thread_send_hubs`). A priority hub that is
    /// not among them counts as one that is away.
    fn route_among(&self, peer: &str, connected: &[(String, HubClient, u64)], only: Option<&[String]>) -> Result<Route> {
        // a thread's messages go only through a hub that holds the thread
        let mut reaching = self.reaching(peer)?;
        if let Some(only) = only {
            reaching.retain(|(u, _)| only.contains(u));
        }
        let last = self.store.last_send_hub(peer)?;
        let pinned = self.store.send_hub(peer)?;
        let automatic = pick_hub(connected, &reaching, last.as_deref());
        let (next, known) = match &pinned {
            Some(p) => self.priority_route(peer, p, connected, &reaching)?,
            None => (automatic.clone(), false),
        };
        Ok(Route {
            pinned,
            automatic,
            next,
            reaching,
            known,
        })
    }

    /// Put a failed message back in the queue; resumable sessions keep their bytes.
    pub fn retry(&self, id: &str) -> Result<()> {
        let writers = self.send_writers.lock().unwrap();
        if writers.contains(id) { return Err(Error::Invalid("the previous transfer is still stopping; retry shortly".into())); }
        if let Some(m) = self.store.message(id)? {
            if !m.outgoing || m.state != "failed" {
                return Err(Error::Invalid(
                    "only failed outgoing messages can be retried".into(),
                ));
            }
            // what is left of a removed thread goes nowhere: not into the main conversation, and not
            // into a thread made later under the same name
            if crate::chat::thread(&m.peer).is_some_and(crate::chat::is_gone) {
                return Err(Error::Invalid(crate::chat::THREAD_GONE.into()));
            }
            self.store.retry_send(id)?;
            drop(writers);
            self.host.file_work_changed();
            self.host.event(Event::Chat { peer: m.peer });
            self.queue_changed.notify_one();
        }
        Ok(())
    }

    pub fn cancel_transfer(&self, local_id: &str) -> Result<()> {
        let _writers = self.send_writers.lock().unwrap();
        let transfers = self.transfers.lock().unwrap();
        match self.store.cancel_download(local_id)? {
            Some(false) => return Ok(()),
            Some(true) => { if let Some(c)=transfers.get(local_id) {c.cancel();} }
            None => {
                let (_,lids)=self.store.cancel_upload(local_id)?;
                for id in lids {if let Some(c)=transfers.get(&id) {c.cancel();}}
            }
        }
        drop(transfers); drop(_writers);
        self.host.file_work_changed();
        if let Some(peer) = self.store.transfer_peer(local_id)? {
            self.host.event(Event::Chat { peer });
        }
        Ok(())
    }

    pub async fn remove_attachment(&self, message_id:&str, local_id:&str) -> Result<()> {
        let peer={
            let writers=self.send_writers.lock().unwrap();
            if writers.contains(message_id) {return Err(Error::Invalid("the previous transfer is still stopping; try again shortly".into()));}
            self.store.remove_held_attachment(message_id,local_id)?
        };
        self.host.file_work_changed();
        self.host.event(Event::Chat{peer});
        self.queue_changed.notify_one();
        self.clean_staging().await;
        Ok(())
    }

    async fn clean_staging(&self) {
        crate::staging::collect_task(self.host.staging_dir(), self.store.clone()).await;
    }

    #[cfg(test)]
    async fn send_one(&self, id: &str) -> Result<bool> {
        let Some(m) = self.store.message(id)? else { return Ok(false) };
        let Some(route) = self.route_of(&m, &self.connected_hubs())? else { return Ok(false) };
        self.send_one_on(id, route).await
    }

    /// The hub a queued message goes through next. One with a file that is
    /// only a copy on a hub (a forward made there, engine_forward.rs) goes
    /// through that hub and waits while it is away: the file exists nowhere
    /// else, not even on this device. Every other message: the chat's route.
    pub(super) fn route_of(&self, m: &Message, connected: &[(String, HubClient, u64)]) -> Result<Option<(String, HubClient, u64)>> {
        let next = self.free_route_of(m, connected)?;
        // handed to a hub already: its plan stays (docs/multi-hub.md)
        Ok(self.begun_route(m, next.as_ref().map(|r| r.0.as_str()), connected)?.unwrap_or(next))
    }

    fn free_route_of(&self, m: &Message, connected: &[(String, HubClient, u64)]) -> Result<Option<(String, HubClient, u64)>> {
        let only = m.attachments.iter().find(|a| a.state == "uploaded" && a.staged_path.is_none() && a.source.is_none()).and_then(|a| a.hub.as_deref());
        if let Some(hub) = only {
            // Re-check the contact's current pin at drain time: never bypass the pin
            // to send a hub-only forward through another hub.
            if self.store.send_hub(&m.peer)?.as_deref().is_some_and(|p| p != hub) {
                return Ok(None);
            }
            // a hub that was removed since: the usual route, which says the file is missing
            if self.hubs.lock().unwrap().contains_key(hub) {
                return Ok(connected.iter().find(|(u, _, _)| u == hub).cloned());
            }
        }
        // A queued thread message goes through a hub that still holds, under the id it was queued with, the
        // thread it was written for: a copy made later under the name is not chosen while an original one can
        // take it. With none left the chat's route stands, and the worker ends the message there.
        if crate::chat::thread(&m.peer).is_some() {
            let originals = self.store.thread_send_hubs(&m.id)?;
            if !originals.is_empty() {
                return Ok(self.route_among(&m.peer, connected, Some(&originals))?.next);
            }
        }
        Ok(self.route(&m.peer, connected)?.next)
    }

    /// The scheduler has reserved a file slot when this message needs one.
    async fn send_one_on(&self, id: &str, route: (String, HubClient, u64)) -> Result<bool> {
        use crate::diag;
        let hub = diag::tag("hub", &route.0);
        diag::traced_with(
            "engine.send",
            || format!("msg={}, hub={hub}", diag::tag("msg", id)),
            self.send_one_on_inner(id, route),
            |handled| (if *handled { "handled" } else { "requeued" }).into(),
        )
        .await
    }

    async fn send_one_on_inner(&self, id: &str, (mut url,mut client,mut max):(String,HubClient,u64)) -> Result<bool> {
        if client.session_cancelled() { return Ok(false); }
        let Some(m) = self.store.message(id)? else { return Ok(false) };
        // the priority hub as it is now, checked again before each step below
        let pin = self.store.send_hub(&m.peer)?;
        if pin.as_deref().is_some_and(|p| p != url) && self.route_of(&m, &self.connected_hubs())?.is_none_or(|r| r.0 != url) {
            return Ok(false);
        }
        let known = match &pin {
            Some(_) => self.route(&m.peer, &self.connected_hubs())?.known,
            None => false,
        };
        let changed = |url: &str| -> Result<bool> {
            let now = self.store.send_hub(&m.peer)?;
            Ok(now != pin && now.is_some_and(|p| p != url))
        };
        let (m,_writer)={
            let mut writers=self.send_writers.lock().unwrap();
            // A duplicate launch is handled without changing the active worker's queue state.
            if writers.contains(id) || self.is_cancelling(id) {return Ok(true);}
            let Some(m)=self.store.message(id)? else{return Ok(false)};
            if !m.outgoing || !matches!(m.state.as_str(),"queued"|"sending") {return Ok(false)}
            if changed(&url)? {
                return Ok(false);
            }
            self.store.set_state(id,"sending",None)?;
            writers.insert(id.to_owned());
            (m,SendWriter{writers:&self.send_writers,done:&self.send_done,id:id.to_owned()})
        };
        // Several hubs, planned once: the same requests until each has answered. When every one said no,
        // the message goes once more through one hub, whose answer the person sees.
        let (mut open, planned) = self.store.legs_of(id)?;
        if !planned {
            self.wait_for_thread_copies(&m.peer).await?;
            match self.plan_send(&m, &(url.clone(), client.clone(), max))? {
                engine_legs::Plan::Usual => {}
                engine_legs::Plan::Through(other) => (url, client, max) = other,
                engine_legs::Plan::Several => open = true,
                engine_legs::Plan::Wait => {
                    self.store.requeue_send(id)?;
                    return Ok(false);
                }
            }
        }
        if open {
            let taken = self.send_legs(&m, None).await?;
            if !taken {
                self.store.requeue_send(id)?;
            }
            return Ok(taken);
        }
        let total: u64 = m.body.len() as u64 + m.attachments.iter().map(|a| a.bytes).sum::<u64>();
        if !m.attachments.is_empty() && total > max {
            self.fail(
                &m.peer,
                id,
                &format!("too large for hub {url}: limit {max} bytes"),
            )?;
            return Ok(true);
        }
        let needs_file = m.body.len() as u64 > BODY_INLINE_MAX
            || m.attachments.iter().any(|a| a.state != "uploaded" || a.hub.as_deref() != Some(&url));
        if needs_file && self.file_work_paused() {
            self.store.requeue_send(id)?;
            return Err(Error::FilePaused);
        }
        let m = match self.snapshot_legacy(m, &url).await {
            Ok(message) => message,
            Err(error) => {
                if self.store.message(id)?.is_none_or(|m| m.state == "failed") {
                    return Ok(true);
                }
                return Err(error);
            }
        };
        if needs_file && self.file_work_paused() {
            self.store.requeue_send(id)?;
            return Err(Error::FilePaused);
        }
        let mut hub_ids = Vec::new();
        for a in &m.attachments {
            if changed(&url)? {
                self.store.requeue_send(id)?;
                return Ok(false);
            }
            // ids are per hub: after a route change the file goes up again
            if a.state == "uploaded" && a.hub.as_deref() == Some(url.as_str()) {
                if let Some(h) = &a.hub_id {
                    hub_ids.push(h.clone());
                    continue;
                }
            }
            let Some(source) = a.staged_path.as_ref().or(a.source.as_ref()) else {
                let why = "attachment source is missing; retry or explicitly remove the file";
                self.store
                    .set_attachment(&a.local_id, "failed", None, None, Some(why))?;
                self.fail(&m.peer, id, why)?;
                return Ok(true);
            };
            let file = match open_source_file(self.host.as_ref(), source).await {
                Ok(f) => f,
                Err(e) => {
                    self.store.set_attachment(
                        &a.local_id,
                        "failed",
                        None,
                        None,
                        Some(&e.to_string()),
                    )?;
                    self.fail(&m.peer, id, &format!("can't read {}: {e}", a.name))?;
                    return Ok(true);
                }
            };
            let cancel = CancelFlag::default();
            {
                let _writers=self.send_writers.lock().unwrap();
                let mut transfers=self.transfers.lock().unwrap();
                self.store.begin_upload(&a.local_id)?;
                transfers.insert(a.local_id.clone(),cancel.clone());
            }
            self.host.event(Event::Chat { peer: m.peer.clone() });
            let host = self.host.clone();
            let (lid, mid) = (a.local_id.clone(), m.id.clone());
            let progress: crate::hub::Progress = Arc::new(move |done, total| {
                host.event(Event::Transfer {
                    local_id: lid.clone(),
                    message_id: mid.clone(),
                    upload: true,
                    done,
                    total,
                })
            });
            let resumable = a.bytes >= RESUMABLE_MIN
                && self
                    .hubs
                    .lock()
                    .unwrap()
                    .get(&url)
                    .is_some_and(|h| h.status.features.iter().any(|f| f == "uploads"));
            let r = self.file_request(async {
              if resumable {
                self.upload_resumable(&client, &url, a, file, progress, cancel.clone())
                    .await
            } else {
                client
                    .upload(&self.me, file, &a.name, Some(progress), cancel.clone())
                    .await
              }
            }).await;
            self.transfers.lock().unwrap().remove(&a.local_id);
            match r {
                Ok(meta) => {
                    self.store
                        .complete_upload(&a.local_id, &meta.id, &url)?;
                    hub_ids.push(meta.id);
                }
                Err(Error::FilePaused) => {
                    self.store.pause_upload(&a.local_id)?;
                    self.store.requeue_send(id)?;
                    self.host.event(Event::Chat { peer:m.peer.clone() });
                    return Err(Error::FilePaused);
                }
                Err(_) if cancel.is_cancelled()
                    && (self.stopped.load(std::sync::atomic::Ordering::Relaxed) || *self.suspended.borrow()) =>
                {
                    // Lifecycle suspension is resumable, not a failed user action.
                    self.store.pause_upload(&a.local_id)?;
                    self.store.requeue_send(id)?;
                    self.host.event(Event::Chat { peer:m.peer.clone() });
                    return Ok(false);
                }
                Err(e)
                    if resumable
                        && !cancel.is_cancelled()
                        && (matches!(e, Error::Unreachable(_)) || e.status().is_some_and(|s| matches!(s,408|409|429|500..=599))) =>
                {
                    // The connection dropped mid-file: the hub keeps what it
                    // got. Wait for the network and continue from there.
                    crate::diag::failure("upload interrupted", &e);
                    self.store.set_attachment(
                        &a.local_id,
                        "pending",
                        None,
                        None,
                        Some(&e.file_message()),
                    )?;
                    self.store.requeue_send(id)?;
                    self.host.event(Event::Chat {
                        peer: m.peer.clone(),
                    });
                    return Ok(false);
                }
                Err(e) => {
                    if self.is_cancelling(id) {
                        let _ = self.store.requeue_send(id);
                        return Ok(true);
                    }
                    crate::diag::failure("upload failed", &e);
                    let what = if cancel.is_cancelled() {
                        "cancelled"
                    } else {
                        "failed"
                    };
                    self.store.set_attachment(
                        &a.local_id,
                        what,
                        None,
                        None,
                        Some(&e.file_message()),
                    )?;
                    self.fail(&m.peer, id, &format!("upload {what}: {}", a.name))?;
                    return Ok(true);
                }
            }
        }
        let reply_field = self
            .hubs
            .lock()
            .unwrap()
            .get(&url)
            .is_some_and(|h| h.status.features.iter().any(|f| f == "reply_to"));
        let meta_field = self
            .hubs
            .lock()
            .unwrap()
            .get(&url)
            .is_some_and(|h| h.status.features.iter().any(|f| f == crate::questions::FEATURE));
        let (mut body, meta) = self.wire_body(&m, meta_field)?;
        let mut body_part = None;
        let long_ok = self
            .hubs
            .lock()
            .unwrap()
            .get(&url)
            .is_some_and(|h| h.status.features.iter().any(|f| f == "long_messages"));
        if long_ok && body.len() as u64 > BODY_INLINE_MAX {
            if changed(&url)? {
                self.store.requeue_send(id)?;
                return Ok(false);
            }
            match self.file_request(client.upload_body(&self.me, std::mem::take(&mut body))).await {
                Err(Error::FilePaused) => {
                    self.store.requeue_send(id)?;
                    return Err(Error::FilePaused);
                }
                Ok(part) => body_part = Some(part),
                Err(e) if matches!(e.status(), Some(413) | Some(422)) => {
                    self.fail(&m.peer, id, &e.to_string())?;
                    return Ok(true);
                }
                Err(_) => {
                    self.store.requeue_send(id)?;
                    return Ok(false);
                }
            }
        }
        // a message in a thread names it and takes the thread route, which
        // only a hub with threads has: it can never go out as a plain one
        let (contact, thread) = crate::chat::split(&m.peer);
        // the hub's id of that thread goes with the message, so a thread made later under the same name
        // never takes it; a thread this hub no longer holds, or what is left of a removed one, takes
        // nothing at all (it stops here, before any request)
        // The row is read again first: while its files were on their way the thread may have been removed (the
        // row is then what is left of it, stopped) and another made under the same name. `m` is the row as it
        // was taken, so the name alone would pick the new thread's id (review 2026-12-04). No await lies
        // between this check and the id's lookup.
        // Row and destination are read TOGETHER, in one step of the store (a sync on another thread could
        // change the catalog between two), and the id is the one the message was queued with: the hub must
        // still hold THAT thread (second batch, finding 2).
        let thread_ref = match thread {
            None => None,
            Some(t) => match self.store.thread_send_ref(id, &m.peer, &url)? {
                crate::store::SendRef::As(on) if crate::chat::valid_thread(t) => Some(on),
                crate::store::SendRef::NotMine => return Ok(true),
                // this hub's copy is not the thread it was queued for, but another hub still holds that one:
                // back to the queue, whose route picks among those
                // (not one with a file that exists only on this hub: it can go through no other, `route_of`
                // would hand it back here for ever, so it ends here; review 2026-12-04, HC-19)
                _ if !self.store.thread_send_hubs(id)?.is_empty()
                    && !m.attachments.iter().any(|a| a.state == "uploaded" && a.staged_path.is_none() && a.source.is_none() && a.hub.as_deref() == Some(url.as_str())) =>
                {
                    self.store.requeue_send(id)?;
                    return Ok(false);
                }
                _ => {
                    self.fail(&m.peer, id, if crate::chat::is_gone(t) { crate::chat::THREAD_GONE } else { "This hub no longer has this thread. The message was not sent anywhere else." })?;
                    return Ok(true);
                }
            },
        };
        let out = Outgoing {
            id: m.id.clone(),
            to: contact.to_owned(),
            body,
            body_part,
            reply_to: if reply_field {
                m.reply_to.clone()
            } else {
                None
            },
            kind: m.kind.clone(),
            thread_id: thread.map(str::to_owned),
            thread_ref,
            sent_at: m.sent_at.clone(),
            attachments: hub_ids,
            meta,
        };
        if self.is_cancelling(id) {
            let _ = self.store.requeue_send(id);
            return Ok(true);
        }
        if changed(&url)? {
            self.store.requeue_send(id)?;
            return Ok(false);
        }
        if pin.is_some() {
            self.store.hand_over(id, &url, known)?;
        }
        let sent = match thread {
            Some(_) => client.send_in_thread(&self.me, &out).await,
            None => client.send(&self.me, &out).await,
        };
        // a clear answer, or never reached: the next try may go another way
        if pin.is_some() && sent.as_ref().err().is_none_or(Error::surely_not_taken) {
            self.store.not_handed(id)?;
        }
        match sent {
            Ok(r) => {
                if !self.store.mark_sent(id, &url, &r.received_at)? {
                    // deleted while it was on its way: the hub's copy goes too
                    self.store.queue_deletes(&url, std::slice::from_ref(&m.id), &now())?;
                    self.send_deletes_now(std::slice::from_ref(&url)).await;
                }
                self.clean_staging().await;
                self.host.event(Event::Chat { peer: m.peer });
                Ok(true)
            }
            Err(_) if self.is_cancelling(id) => {
                let _ = self.store.requeue_send(id);
                Ok(true)
            }
            Err(e) if e.is_hub_token() => {
                // U7-A / C3: hold outgoing sends in queue when a hub token is missing/revoked/expired/wrong-scope.
                self.store.requeue_send(id)?;
                self.note_hub_token_failure(&url, &e);
                Ok(false)
            }
            Err(e) if matches!(e.status(), Some(422) | Some(413) | Some(403)) => {
                self.fail(&m.peer, id, &e.to_string())?;
                Ok(true)
            }
            // a hub that has no thread route any more (an older one in its place)
            Err(e) if thread.is_some() && e.status() == Some(404) => {
                self.fail(&m.peer, id, "This hub does not take messages in threads (it needs Mail hub 2.7.0 or later).")?;
                Ok(true)
            }
            Err(_) => {
                // Network trouble: back to the queue, the hub task reconnects.
                self.store.requeue_send(id)?;
                Ok(false)
            }
        }
    }

    /// The body as sent, and its meta: a reply starts with a quote line of
    /// each message it answers (and what it picked or skipped on a question
    /// card), so clients without reply_to or meta (Orgtree, older hubs)
    /// still see the context. On receipt `strip_quote` or the meta's
    /// fallback range removes it again (docs/question-cards.md).
    fn wire_body(&self, m: &crate::store::Message, meta_field: bool) -> Result<(String, Option<serde_json::Value>)> {
        // a forward: its plain first line, then the text; it answers nothing
        if let Some(f) = &m.qa.forward {
            return Ok(crate::forward::wire(&m.body, f, meta_field));
        }
        let ids: Vec<String> = if m.qa.replies.len() > 1 { m.qa.replies.clone() } else { m.reply_to.iter().cloned().collect() };
        let held = ids.iter().map(|id| self.store.message(id)).collect::<Result<Vec<_>>>()?;
        // a voice note answers a card as text does: it isn't skipped
        let spoken = m.attachments.iter().any(|a| crate::media::is_voice_note(&a.name));
        let quoted: Vec<crate::questions::Quoted> = ids
            .iter()
            .zip(&held)
            .map(|(id, q)| crate::questions::Quoted {
                id,
                body: q.as_ref().map_or("", |q| q.body.as_str()),
                card: !spoken && q.as_ref().is_some_and(|q| !q.outgoing && q.kind.as_deref() == Some("question")),
            })
            .collect();
        Ok(crate::questions::outgoing_with_question(
            &m.body,
            &quoted,
            &m.qa.answers,
            m.qa.question.as_ref(),
            meta_field,
        ))
    }

    /// v2 hubs: upload in a resumable session; a retry continues where the
    /// hub's copy ends (the session id lives in the attachment's hub_id).
    async fn upload_resumable(
        &self,
        client: &HubClient,
        url: &str,
        a: &crate::store::Attachment,
        file: crate::rt::fs::File,
        progress: crate::hub::Progress,
        cancel: CancelFlag,
    ) -> Result<crate::hub::AttachmentMeta> {
        let stop = cancel.clone();
        stop.run(async move {
            // a session on this hub only (the route may have changed)
            let existing = a
                .hub_id
                .clone()
                .filter(|_| a.state != "uploaded" && a.hub.as_deref() == Some(url));
            if file.metadata().await?.len() != a.bytes {
                return Err(Error::Invalid(
                    "attachment source changed size; select it again".into(),
                ));
            }
            let existing = match existing {
                Some(id) => match client.upload_state(&self.me, &id).await {
                    Ok(_) => Some(id),
                    Err(e) if matches!(e.status(), Some(404 | 410)) => None,
                    Err(e) => return Err(e), // Preserve the session on transient/auth failures.
                },
                None => None,
            };
            let upload_id = match existing {
                Some(id) => id,
                None => {
                    let st = client.open_upload_checked(&self.me, &a.name, a.bytes, a.source_sha256.as_deref()).await?;
                    if st.id.is_empty()
                        || st.bytes != a.bytes
                        || st.offset > a.bytes
                        || (st.complete && st.offset != a.bytes)
                    {
                        return Err(Error::Invalid(
                            "hub returned inconsistent new upload state".into(),
                        ));
                    }
                    self.store
                        .set_upload(&a.local_id, "uploading", &st.id, url)?;
                    st.id
                }
            };
            let store = self.store.clone();
            let lid = a.local_id.clone();
            let hub = url.to_owned();
            let session = upload_id.clone();
            let confirmed: crate::hub_v2::UploadCheckpoint = Arc::new(move |st| {
                store.upload_checkpoint(&lid, &hub, &session, st.offset)?;
                progress(st.offset, st.bytes);
                Ok(())
            });
            let st = client
                .resume_upload_confirmed(&self.me, &upload_id, file, None, cancel, Some(confirmed))
                .await?;
            if !st.complete {
                return Err(Error::Unreachable("upload stopped before the end".into()));
            }
            Ok(crate::hub_v2::upload_meta(&st, &a.name))
        })
        .await
    }

    fn fail(&self, peer: &str, id: &str, why: &str) -> Result<()> {
        // the reason carries file names and hub addresses: it stays with the message
        tracing::warn!("send failed: message {} to {} (reason kept with the message)", crate::diag::tag("msg", id), crate::diag::tag("peer", peer));
        self.store.fail_send(id, why)?;
        self.host.event(Event::Chat { peer: peer.into() });
        Ok(())
    }

    // --------------------------------------------------------- deleting

    /// "Delete for me": our copy goes from this device and, on v2 hubs, from
    /// every hub (so from all our devices); the other side keeps theirs.
    /// Every hub gets it, not just those known to hold a copy: that list
    /// misses copies (a send whose answer was lost, data from before it was
    /// kept), and an id a hub doesn't have costs nothing. A hub that is down
    /// gets it when it is back (B2). A send still under way stops, or its
    /// copy is deleted when it lands.
    pub async fn delete_message(&self, id: &str) -> Result<()> {
        let m = self.store.message(id)?;
        let hubs: Vec<String> = self.hubs.lock().unwrap().keys().cloned().collect();
        let lids = self.store.forget_message(id, &hubs, &now())?;
        self.cancel_transfers(&lids);
        self.host.file_work_changed();
        self.clean_staging().await;
        if let Some(m) = m {
            self.host.event(Event::Chat { peer: m.peer });
        }
        self.send_deletes_now(&hubs).await;
        Ok(())
    }

    /// "Delete chat": on every hub. A connected hub deletes the conversation
    /// at once; one that is down (or fails) gets each message's delete when
    /// it is back, never the conversation's, which would take messages that
    /// came after the user deleted it (B2).
    pub async fn delete_chat(&self, peer: &str) -> Result<()> {
        let hubs: Vec<(String, HubClient, bool, bool)> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .map(|(u, h)| {
                let connected = h.status.state == HubState::Connected;
                let capable = h.status.features.iter().any(|f| f == "delete");
                (u.clone(), h.client.clone(), connected, capable)
            })
            .collect();
        let later: Vec<String> = hubs
            .iter()
            .filter(|(_, _, connected, _)| !connected)
            .map(|(u, ..)| u.clone())
            .collect();
        let t = now();
        let (ids, lids) = self.store.forget_chat(peer, &later, &t)?;
        self.cancel_transfers(&lids);
        self.host.file_work_changed();
        self.clean_staging().await;
        self.host.event(Event::Chat { peer: peer.into() });
        for (url, client, connected, capable) in hubs {
            // this chat's part of the pair's mail there: the thread, or on a
            // hub with threads the main conversation only; a connected hub
            // that does not hold the chat owes nothing. A hub that is away
            // is asked when it is back (`send_chat_delete` looks again).
            let owed = !connected
                || match self.scope_on(&url, peer)? {
                    Some(scope) => capable && client.delete_conversation_in(&self.me, crate::chat::contact(peer), scope).await.is_err(),
                    None => false,
                };
            if connected && owed {
                self.store.queue_deletes(&url, &ids, &t)?;
            }
            // messages it holds that this device never had (lazy history):
            // its history up to now goes too, once it is back
            if owed {
                let at = unix_ms() as i64 + self.offset(&url);
                self.store.queue_chat_delete(&url, peer, at)?;
            }
        }
        Ok(())
    }

    fn cancel_transfers(&self, local_ids: &[String]) {
        let transfers = self.transfers.lock().unwrap();
        for lid in local_ids {
            if let Some(c) = transfers.get(lid) {
                c.cancel();
            }
        }
    }

    /// Send the deletes these hubs owe, those that are connected (best
    /// effort: what fails stays queued for the hub's own session).
    async fn send_deletes_now(&self, urls: &[String]) {
        for url in urls {
            let rt = self.hubs.lock().unwrap().get(url).and_then(|h| {
                (h.status.state == HubState::Connected).then(|| {
                    (
                        h.client.clone(),
                        h.status.features.clone(),
                        h.read_grant.clone(),
                    )
                })
            });
            if let Some((client, features, grant)) = rt {
                if let Err(e) = self
                    .send_queued_deletes(&client, url, &features, unix_ms(), grant.as_ref())
                    .await
                {
                    if e.is_hub_token() {
                        self.note_hub_token_failure(url, &e);
                    }
                }
            }
        }
    }

    /// Send the deletes this hub owes that are due by `due_ms`. Runs before
    /// every poll or sync, so a hub never hands back what we deleted; a hub
    /// without "delete" (v1) keeps no history, so it owes nothing. Network
    /// trouble or a 401 ends the session (it backs off and registers again);
    /// a hub that is busy or failing keeps that one for later and goes on
    /// with the rest; a hub that refuses one drops it.
    async fn send_queued_deletes(
        &self,
        client: &HubClient,
        url: &str,
        features: &[String],
        due_ms: u64,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<()> {
        let capable = features.iter().any(|f| f == "delete");
        let lazy = features.iter().any(|f| f == "lazy_history");
        for (peer, before) in self.store.chat_deletes(url)? {
            if capable && lazy {
                self.send_chat_delete(client, url, &peer, before, grant)
                    .await?;
            } else {
                // no history by time: the per-message deletes are all it gets
                self.store.chat_delete_done(url, &peer)?;
            }
        }
        let mut tried = std::collections::HashSet::new();
        loop {
            let batch: Vec<String> = self
                .store
                .due_deletes(url, due_ms)?
                .into_iter()
                .filter(|id| !tried.contains(id))
                .collect();
            if batch.is_empty() {
                return Ok(());
            }
            for id in batch {
                // route_copies is independent of the visible row. Neither a
                // new instance at the same URL nor missing health evidence
                // can inherit a routed delete.
                // An unsend another hub confirmed while this one was away is asked
                // for as such; a message read there comes back with its news.
                let unsend = self.store.owes_unsend(url, &id)?;
                let routed_delete = if unsend { None } else { self.store.delete_instance(url, &id)? };
                let active_grant = if let Some(expected) = routed_delete.as_deref() {
                    let confirmed = if let Some(g) = grant.filter(|g| {
                        self.route_enrollment_eligible()
                            && capable
                            && g.features.delete
                            && !expected.is_empty()
                            && g.hub_id == expected
                    }) {
                        if self.grant_still_valid(g)? {
                            match client.signed_in_health().await {
                                Ok(h) => {
                                    let token_ok = if g.secure {
                                        h.token.as_ref().and_then(|t| t.id.as_deref())
                                            == g.member_token_id.as_deref()
                                    } else {
                                        true
                                    };
                                    let (ok, obs) = self
                                        .store
                                        .confirm_delete_status(url, &id, expected, &h)?;
                                    if !obs.verified {
                                        self.clear_read_grants_for_uuid(
                                            url,
                                            obs.suspended_uuid
                                                .as_deref()
                                                .or(Some(expected)),
                                        );
                                    }
                                    if obs.trust_changed {
                                        self.host.event(Event::Hub { url: url.to_owned() });
                                    }
                                    let probe_ok = ok && h.secure == g.secure && token_ok;
                                    if !probe_ok {
                                        self.clear_read_grant(url, g.grant_seq);
                                    }
                                    probe_ok && self.grant_still_valid(g)?
                                }
                                Err(e) => {
                                    if e.is_hub_token() {
                                        self.note_hub_token_failure(url, &e);
                                        return Err(e);
                                    }
                                    false
                                }
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !confirmed {
                        self.store.delete_later(url, &id, unix_ms())?;
                        tried.insert(id);
                        continue;
                    }
                    grant
                } else {
                    None
                };
                let r = if unsend {
                    self.ask_unsend(client, &id).await.map(|_| ())
                } else if capable {
                    client.delete_message(&self.me, &id).await.map(|_| ())
                } else {
                    Ok(())
                };
                match r.as_ref().map_err(drain_outcome) {
                    Ok(()) | Err(Drain::Drop) => {
                        if let Some(g) = active_grant {
                            if self
                                .commit_authorized_read(g, |tx| {
                                    crate::store::Store::delete_done_tx(tx, url, &id)
                                })?
                                .is_none()
                            {
                                self.store.delete_later(url, &id, unix_ms())?;
                            }
                        } else {
                            self.store.delete_done(url, &id)?;
                        }
                    }
                    Err(Drain::Later) => self.store.delete_later(url, &id, unix_ms())?,
                    Err(Drain::Stop) => {
                        if let Err(ref e) = r {
                            if e.is_hub_token() {
                                self.note_hub_token_failure(url, e);
                            }
                        }
                        self.store.delete_later(url, &id, unix_ms())?;
                        return r;
                    }
                }
                tried.insert(id);
            }
        }
    }

    /// An owed "Delete chat" on a hub with lazy history: every message of
    /// the chat it received before the delete, page by page (a later
    /// message stays, as B2 requires). Where it has got to is kept, so a
    /// broken connection goes on from there.
    async fn send_chat_delete(
        &self,
        client: &HubClient,
        url: &str,
        peer: &str,
        mut before: String,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<()> {
        loop {
            let at = match before.parse::<i64>() {
                Ok(ms) => crate::hub_v2::Before::Time(ms),
                Err(_) => crate::hub_v2::Before::Cursor(before.clone()),
            };
            // the thread went meanwhile: nothing of it is left there to delete
            let Some(scope) = self.scope_on(url, peer)? else { return self.store.chat_delete_done(url, peer) };
            let page = match client.history_in(&self.me, crate::chat::contact(peer), scope, &at, 200).await {
                Ok(p) => p,
                Err(e) => match drain_outcome(&e) {
                    Drain::Drop => return self.store.chat_delete_done(url, peer),
                    Drain::Later => return Ok(()),
                    Drain::Stop => {
                        if e.is_hub_token() {
                            self.note_hub_token_failure(url, &e);
                        }
                        return Err(e);
                    }
                },
            };
            for m in &page.messages {
                let protected = crate::store::is_wire_protected(m)
                    || self.store.is_any_route_table_id(&m.env.id)?;
                if protected {
                    let authorized = grant
                        .filter(|g| g.features.delete)
                        .is_some_and(|g| self.grant_still_valid(g).unwrap_or(false));
                    if !authorized {
                        continue;
                    }
                }
                if let Err(e) = client.delete_message(&self.me, &m.env.id).await {
                    match drain_outcome(&e) {
                        Drain::Drop => {}
                        Drain::Later => return Ok(()),
                        Drain::Stop => {
                            if e.is_hub_token() {
                                self.note_hub_token_failure(url, &e);
                            }
                            return Err(e);
                        }
                    }
                }
            }
            match page.before {
                Some(next) => {
                    self.store.set_chat_delete(url, peer, &next)?;
                    before = next;
                }
                None => return self.store.chat_delete_done(url, peer),
            }
        }
    }

    /// The devices that sync as us, per v2 hub (deduplicated by device id).
    pub async fn devices(&self) -> Vec<crate::hub_v2::DeviceEntry> {
        let clients: Vec<HubClient> = self
            .hubs
            .lock()
            .unwrap()
            .values()
            .filter(|h| h.status.features.iter().any(|f| f == "devices"))
            .map(|h| h.client.clone())
            .collect();
        let mut out: Vec<crate::hub_v2::DeviceEntry> = Vec::new();
        for c in clients {
            if let Ok(list) = c.devices(&self.me).await {
                for d in list {
                    match out.iter_mut().find(|x| x.device_id == d.device_id) {
                        Some(x) => x.online |= d.online,
                        None => out.push(d),
                    }
                }
            }
        }
        out
    }

    // ---------------------------------------------------------- reading

    /// The chat is on screen (or marked read from a chat menu): mark it seen
    /// and send read receipts (if on).
    pub async fn mark_read(&self, peer: &str) -> Result<()> {
        // what is unread on a hub and not held here, before it is cleared:
        // the hubs are told of it too (engine_read_sync)
        let unloaded = self.store.unloaded_unread(peer)?;
        let public = self.read_receipts.load(std::sync::atomic::Ordering::Relaxed);
        let (ids, cleared_old) = self.store.mark_seen_for_routes(peer, &now(), public)?;
        if ids.is_empty() && !cleared_old {
            return Ok(());
        }
        self.host.event(Event::Chat { peer: peer.into() });
        let t = now();
        // with Read receipts off, a hub that keeps the private mark still
        // tells our other devices, and the sender nothing (engine_read_sync)
        let (clients, hub_grants): (
            HashMap<String, HubClient>,
            HashMap<String, Option<engine_enrollment::ReadGrant>>,
        ) = {
            let hubs = self.hubs.lock().unwrap();
            let clients = hubs
                .iter()
                .map(|(u, h)| (u.clone(), h.client.clone()))
                .collect();
            let grants = hubs
                .iter()
                .map(|(u, h)| (u.clone(), h.read_grant.clone()))
                .collect();
            (clients, grants)
        };
        let pinned = self.store.send_hub(peer)?;
        let mut by_hub: HashMap<String, Vec<(String, &str, String)>> = HashMap::new();
        let mut routed = false;
        for (id, hub) in ids {
            if self.store.routed(&id)? {
                routed = true;
                continue;
            }
            let target = match pinned.as_deref() {
                Some(pin) => {
                    let on_pin = hub.as_deref() == Some(pin)
                        || self.store.message_hubs(&id)?.iter().any(|u| u == pin);
                    if on_pin { Some(pin.to_owned()) } else { hub.filter(|h| self.takes_copies(h)) }
                }
                None => hub,
            };
            if let Some(h) = target {
                if let Some(state) = self.read_state_for(&h) {
                    by_hub.entry(h).or_default().push((id, state, t.clone()));
                }
            }
        }
        if routed {
            for (url, client) in &clients {
                if let Some(Some(g)) = hub_grants.get(url) {
                    // Flush only under a pre-await snapshotted ReadGrant.
                    // A hub_token_* failure still trips TokenRequired on that hub
                    // without blocking unrelated hubs' reads.
                    let _ = self
                        .flush_route_reads(client, url, g.features.private_read, g)
                        .await;
                }
            }
        }
        for (hub, items) in by_hub {
            if self.kept_off(peer, &hub) {
                continue;
            }
            if let Some(c) = clients.get(&hub) {
                let _ = c.receipts(&self.me, &items).await;
            }
        }
        let unloaded: Vec<_> = match pinned.as_deref() {
            Some(_) => unloaded.into_iter().filter(|u| !self.kept_off(peer, &u.hub)).collect(),
            None => unloaded,
        };
        self.read_unloaded(peer, &unloaded, &clients).await;
        Ok(())
    }

    /// `history_run` for one message.
    fn history_copy(
        &self,
        url: &str,
        me: &str,
        m: &crate::hub_v2::SyncedMessage,
        offset: i64,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<crate::store::UpsertOutcome> {
        let mut out = self.history_run(url, me, &[m], offset, grant)?;
        out.pop().map(|(_, o)| o).ok_or_else(|| Error::Store("a message was not stored".into()))
    }

    /// Saves the first of these messages in one step (`Store::upsert_history_run_tx`): at least one of them, or it fails.
    /// For each one saved: whether it was missing here, and what became of it. The caller goes on after them.
    /// History itself is quiet. If this evidence finishes a live copy,
    /// the winning transaction returns its original notification decision.
    fn history_run(
        &self,
        url: &str,
        me: &str,
        run: &[&crate::hub_v2::SyncedMessage],
        offset: i64,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<Vec<(bool, crate::store::UpsertOutcome)>> {
        let mut views: Vec<std::borrow::Cow<'_, crate::hub_v2::SyncedMessage>> = Vec::with_capacity(run.len().min(crate::store::STORED_AT_ONCE));
        for m in run.iter().take(crate::store::STORED_AT_ONCE) {
            let m = self.single_hub_view(url, m, grant)?;
            if views.first().is_some_and(|f| crate::store::is_wire_protected(f) != crate::store::is_wire_protected(&m)) {
                break;
            }
            views.push(m);
        }
        let rows: Vec<&crate::hub_v2::SyncedMessage> = views.iter().map(|m| &**m).collect();
        let protected = rows.first().is_some_and(|m| crate::store::is_wire_protected(m));
        let granted = match grant.filter(|_| protected) {
            Some(g) => self.commit_authorized_read(g, |tx| {
                crate::store::Store::upsert_history_run_tx(tx, url, me, &rows, offset, crate::store::RouteReadAuth::Authorized { uuid: &g.hub_id })
            })?,
            None => None,
        };
        let out = match granted {
            Some(out) => out,
            None => self.store.upsert_history_run(url, me, &rows, offset)?,
        };
        for (m, (_, outcome)) in rows.iter().zip(&out) {
            let Some((notify, quiet)) = outcome.deferred_live else { continue };
            self.status_wake.notify_waiters();
            if outcome.fresh_unread {
                self.note_setup_reply(&m.env.from, &m.env.id, &m.env.body);
                if notify {
                    self.notice_incoming(url, m, quiet);
                }
                self.host.event(Event::Chat {
                    peer: outcome.peer.clone(),
                });
            }
        }
        Ok(out)
    }

    /// The messages of a history page as this chat keeps them, all saved, each with whether it was missing here and what
    /// became of it; their reactions too, on a hub that has them.
    fn save_page<'a>(
        &self,
        url: &str,
        page: &'a [crate::hub_v2::SyncedMessage],
        scope: crate::hub_threads::Scope<'_>,
        grant: Option<&engine_enrollment::ReadGrant>,
        with_reactions: bool,
    ) -> Result<Vec<(std::borrow::Cow<'a, crate::hub_v2::SyncedMessage>, bool, crate::store::UpsertOutcome)>> {
        let (me, offset) = (self.me.address(), self.offset(url));
        let mut left: Vec<_> = page
            .iter()
            .filter(|m| !m.env.body.starts_with(crate::link::LINK_MESSAGE_PREFIX))
            .map(|m| engine_threads::placed(m, scope))
            .collect();
        let mut saved = Vec::with_capacity(left.len());
        while !left.is_empty() {
            let out = self.history_run(url, &me, &left.iter().map(|m| &**m).collect::<Vec<_>>(), offset, grant)?;
            if out.is_empty() {
                return Err(Error::Store("a message was not stored".into()));
            }
            let rest = left.split_off(out.len());
            saved.extend(left.into_iter().zip(out).map(|(m, (missing, outcome))| (m, missing, outcome)));
            left = rest;
        }
        if with_reactions {
            let now: Vec<_> = saved
                .iter()
                .filter(|(_, _, o)| o.accepted)
                .map(|(m, _, _)| crate::reactions::ReactionChange { message_id: m.env.id.clone(), reactions: m.reactions.clone() })
                .collect();
            self.store.apply_hub_reactions(url, &now, &me)?;
        }
        if saved.iter().any(|(_, _, o)| o.accepted) {
            self.body_changed.notify_one();
        }
        Ok(saved)
    }

    /// `history_copy` for a chat's newest message as a list names it. A full
    /// waiting list leaves it out; its chat can still be listed.
    fn listed_copy(
        &self,
        url: &str,
        me: &str,
        m: &crate::hub_v2::SyncedMessage,
        offset: i64,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<crate::store::UpsertOutcome> {
        match self.history_copy(url, me, m, offset, grant) {
            Err(Error::Store(e)) if e.contains(crate::store::WAITING_FULL) => Ok(crate::store::UpsertOutcome {
                deferred_live: None,
                accepted: false,
                withheld: true,
                fresh_unread: false,
                hub_added_to_existing: false,
                peer: m.chat_key(me),
            }),
            other => other,
        }
    }

    /// Every copy that waits and is due, in the order it came.
    fn retry_inline_copies(
        &self,
        url: &str,
        grant: &engine_enrollment::ReadGrant,
    ) -> Result<bool> {
        if !self.route_enrollment_eligible() || !self.grant_still_valid(grant)? {
            return Ok(false);
        }
        let now = unix_ms();
        loop {
            let Some(rows) = self.commit_authorized_read(grant, |tx| {
                crate::store::Store::due_copies_tx(
                    tx,
                    url,
                    now,
                    false,
                    crate::store::RouteReadAuth::Authorized {
                        uuid: &grant.hub_id,
                    },
                )
            })?
            else {
                return Ok(false);
            };
            let last = rows.len() < crate::store::DUE_AT_ONCE;
            for pending in rows {
                // past `now`, so this look doesn't meet it twice
                if self
                    .commit_authorized_read(grant, |tx| {
                        crate::store::Store::postpone_copy_tx(tx, &pending.token, unix_ms().max(now) + 1)
                    })?
                    .is_none()
                {
                    return Ok(false);
                }
                if !self.finish_pending_copy(url, grant, &pending)? {
                    if !self.grant_still_valid(grant)? {
                        return Ok(false);
                    }
                }
            }
            if last {
                return Ok(true);
            }
        }
    }

    fn finish_pending_copy(
        &self,
        url: &str,
        grant: &engine_enrollment::ReadGrant,
        p: &crate::store::PendingCopy,
    ) -> Result<bool> {
        if !self.route_enrollment_eligible() {
            return Ok(false);
        }
        let me = self.me.address();
        let Some(outcome) = self.commit_authorized_read(grant, |tx| {
            crate::store::Store::retry_copy_tx(
                tx,
                url,
                &me,
                p,
                crate::store::RouteReadAuth::Authorized {
                    uuid: &grant.hub_id,
                },
            )
        })?
        else {
            return Ok(false);
        };
        Ok(self.show_released(url, p, outcome))
    }

    /// Copies held back while `url`'s key was being checked, after that key
    /// turned out to have changed unsigned: ordinary mail from this one hub.
    async fn release_single_hub(&self, client: &HubClient, url: &str) -> Result<()> {
        if !self.route_enrollment_eligible() || !self.store.route_single_hub(url)? {
            return Ok(());
        }
        let me = self.me.address();
        let mut delivered: Vec<(String, &str, String, Option<bool>)> = Vec::new();
        for (p, outcome) in self.store.release_single_hub(url, &me)? {
            if self.show_released(url, &p, outcome) && p.message.env.from != me && p.message.delivered_at.is_none() {
                if let Some(at) = p.at {
                    delivered.push((p.message.env.id, "delivered", at, Some(p.public_reads)));
                }
            }
        }
        if !delivered.is_empty() {
            client.receipts_with_flags(&self.me, &delivered).await?;
        }
        Ok(())
    }

    /// `m` as this hub's mail is read now: without its multi-hub fields while
    /// the hub's key is refused, unchanged otherwise.
    fn single_hub_view<'a>(
        &self,
        url: &str,
        m: &'a crate::hub_v2::SyncedMessage,
        grant: Option<&engine_enrollment::ReadGrant>,
    ) -> Result<std::borrow::Cow<'a, crate::hub_v2::SyncedMessage>> {
        use std::borrow::Cow;
        if grant.is_some()
            || !self.route_enrollment_eligible()
            || !crate::store::is_wire_protected(m)
            || !self.store.route_single_hub(url)?
        {
            return Ok(Cow::Borrowed(m));
        }
        Ok(Cow::Owned(crate::store::as_single_hub(m.clone())))
    }

    fn show_released(&self, url: &str, p: &crate::store::PendingCopy, outcome: crate::store::UpsertOutcome) -> bool {
        if !outcome.accepted {
            return false;
        }
        if outcome.fresh_unread && p.live {
            self.note_setup_reply(&p.message.env.from, &p.message.env.id, &p.message.env.body);
        }
        if outcome.fresh_unread && p.live && p.notify {
            self.notice_incoming(url, &p.message, p.quiet);
        }
        self.host.event(Event::ChatFilled {
            peer: outcome.peer.clone(),
        });
        self.host.event(Event::Chat { peer: outcome.peer });
        true
    }

    async fn flush_route_reads(
        &self,
        client: &HubClient,
        url: &str,
        private: bool,
        grant: &engine_enrollment::ReadGrant,
    ) -> Result<bool> {
        if !self.route_enrollment_eligible() || !self.grant_still_valid(grant)? {
            return Ok(false);
        }
        let Some(items) = self.commit_authorized_read(grant, |tx| {
            crate::store::Store::owed_route_reads_tx(
                tx,
                url,
                private,
                crate::store::RouteReadAuth::Authorized {
                    uuid: &grant.hub_id,
                },
            )
        })?
        else {
            return Ok(false);
        };
        if items.is_empty() {
            return Ok(true);
        }
        match client.receipts(&self.me, &items).await {
            Ok(_) => Ok(self
                .commit_authorized_read(grant, |tx| {
                    crate::store::Store::finish_route_reads_tx(tx, url, &grant.hub_id, &items)
                })?
                .is_some()),
            Err(e) if e.is_hub_token() => {
                self.note_hub_token_failure(url, &e);
                Err(e)
            }
            Err(_) => Ok(true),
        }
    }

    /// Fetch an incoming attachment to `dest` for showing it in the chat (an
    /// image preview), leaving its download state alone: Download still saves
    /// it where downloads go. A hub that no longer has it marks it expired.
    pub async fn fetch_preview(
        &self,
        message_id: &str,
        local_id: &str,
        dest: &std::path::Path,
    ) -> Result<()> {
        let m = self
            .store
            .message(message_id)?
            .ok_or_else(|| Error::Invalid("no such message".into()))?;
        let (hub, hub_id) = self.file_at(message_id, local_id)?;
        let (client, stop) = self
            .hubs
            .lock()
            .unwrap()
            .get(&hub)
            .map(|h| (h.client.clone(), h.stop.clone()))
            .ok_or_else(|| Error::Invalid(format!("hub {hub} was removed")))?;
        let mut suspended = self.suspended.subscribe();
        if *suspended.borrow_and_update()
            || self.stopped.load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(Error::Cancelled);
        }
        // Pictures remain responsive while large files are sent or saved.
        // Bound preview traffic separately; suspension/shutdown cancels both
        // a queued preview and an in-flight HTTP request.
        let slot = tokio::select! {
            biased;
            _ = suspended.changed() => return Err(Error::Cancelled),
            result = stop.run(async { self.preview_slots.acquire().await.map_err(|_| Error::Cancelled) }) => result?,
        };
        if let Some(dir) = dest.parent() {
            crate::rt::fs::create_dir_all(dir).await?;
        }
        // a partial file never passes for a whole one (and two fetches of
        // the same file don't share one)
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let part = dest.with_extension(format!("part{n}"));
        let result = tokio::select! {
            biased;
            _ = suspended.changed() => Err(Error::Cancelled),
            result = client.download_file(&self.me, &hub_id, &part, None, stop) => result,
        };
        // The slot also covers closing and publishing the file.
        let _slot = slot;
        match result {
            Ok(_) => {
                crate::rt::fs::rename(&part, dest).await?;
                Ok(())
            }
            Err(e) => {
                let _ = crate::rt::fs::remove_file(&part).await;
                drop(_slot);
                if matches!(e.status(), Some(404 | 410)) && self.file_gone(message_id, local_id, &hub)? {
                    // another hub has it (each that doesn't is asked once)
                    return Box::pin(self.fetch_preview(message_id, local_id, dest)).await;
                }
                if let Error::Hub { status: 410, .. } = &e {
                    self.store
                        .set_attachment(local_id, "expired", None, None, Some(&e.to_string()))?;
                    self.host.event(Event::Chat { peer: m.peer });
                }
                Err(e)
            }
        }
    }
}

/// What a failed delete of a queued item means for it.
#[derive(Debug, PartialEq)]
enum Drain {
    /// Keep it, try again later, go on with the rest (busy, failing).
    Later,
    /// Keep it and end the session (network trouble, or the hub forgot us).
    Stop,
    /// The hub refuses it for good: drop it.
    Drop,
}

fn drain_outcome(e: &Error) -> Drain {
    if e.is_hub_token() {
        return Drain::Stop;
    }
    match e.status() {
        Some(401) => Drain::Stop,
        Some(408) | Some(429) => Drain::Later,
        Some(s) if s >= 500 => Drain::Later,
        Some(_) => Drain::Drop,
        None => match e {
            Error::Unreachable(_) | Error::NotAHub(_) | Error::Io(_) => Drain::Stop,
            Error::Refused(_) => Drain::Drop,
            _ => Drain::Later,
        },
    }
}

/// Status of an automatic thread move onto a newly pinned hub.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ThreadMoveStatus {
    pub hub: String,
    /// `"moving"` (target hub connected, creating/retrying), `"waiting"` (target hub offline/disabled),
    /// or `"refused"` (terminal hub refusal or missing `threads` / contact).
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A chat's route as the hub picker shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SendRoute {
    /// The hub the user pinned this contact (main chat and all threads) to; None = Automatic.
    pub pinned: Option<String>,
    /// The hub Automatic would use now (None: none can, it waits).
    pub automatic: Option<String>,
    /// The hub the next message goes through (None: it waits).
    pub next: Option<String>,
    /// Our hubs that can carry this chat's messages, by address.
    pub hubs: Vec<RouteHub>,
    /// For a thread, all of our hubs whose directory lists the thread's contact (empty for main chats).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contact_hubs: Vec<RouteHub>,
    /// For a thread pinned to a hub that does not yet hold it: state of the automatic move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_move: Option<ThreadMoveStatus>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RouteHub {
    pub url: String,
    /// The peer is online there.
    pub online: bool,
    /// Online there, but busy (Mail hub 2.3.0).
    pub busy: bool,
    /// Online there, but on Do not disturb (Mail hub 2.3.0; busy too).
    pub dnd: bool,
}

struct Route {
    pinned: Option<String>,
    automatic: Option<(String, HubClient, u64)>,
    next: Option<(String, HubClient, u64)>,
    reaching: Vec<(String, bool)>,
    /// A hub told us about this person's devices (asked only for one with a priority hub).
    known: bool,
}

/// Which connected hub a message to a peer goes through (B1: a stable
/// choice, so a chat doesn't hop between hubs): among connected hubs whose
/// roster lists the peer, one where the peer is online; among those, the
/// hub the chat `last` went through, else the first by address. If no
/// roster lists the peer anywhere, the first connected hub by address
/// (which answers 422 for an unknown address).
fn pick_hub(
    connected: &[(String, HubClient, u64)],
    reaching: &[(String, bool)],
    last: Option<&str>,
) -> Option<(String, HubClient, u64)> {
    let get = |url: &str| connected.iter().find(|(u, _, _)| u == url);
    if reaching.is_empty() {
        return connected.iter().min_by(|a, b| a.0.cmp(&b.0)).cloned();
    }
    let usable: Vec<&(String, bool)> = reaching.iter().filter(|(u, _)| get(u).is_some()).collect();
    let online = usable.iter().any(|(_, on)| *on);
    let mut best: Vec<&str> = usable
        .iter()
        .filter(|(_, on)| *on == online)
        .map(|(u, _)| u.as_str())
        .collect();
    best.sort();
    let url = best
        .iter()
        .find(|u| Some(**u) == last)
        .or(best.first())?;
    get(url).cloned()
}

/// `name`, or `name (2)`, `name (3)`... so a download never overwrites.
/// The name is reduced to its last path component first.
/// An attachment's source, opened for the upload. The apps ask their host (a
/// path, or on Android a content:// URI).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn open_source_file(host: &dyn Host, source: &str) -> std::io::Result<crate::rt::fs::File> {
    host.open_source(source).map(crate::rt::fs::File::from_std)
}
/// In a browser a source is one of Hubchat Web's own files (the copy made when
/// the file was picked): there is no `std::fs::File` to ask a host for.
#[cfg(target_arch = "wasm32")]
pub(crate) async fn open_source_file(_host: &dyn Host, source: &str) -> std::io::Result<crate::rt::fs::File> {
    crate::rt::fs::File::open(source).await
}

/// How many bytes a source holds now; None when it can't be read.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn source_len(host: &dyn Host, source: &str) -> Option<u64> {
    host.open_source(source).ok()?.metadata().ok().map(|m| m.len())
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn source_len(_host: &dyn Host, source: &str) -> Option<u64> {
    crate::rt::fs::metadata_now(source).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// Whether a source can still be read (the apps: the host can open it).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn source_available(host: &dyn Host, source: &str) -> bool {
    host.open_source(source).is_ok()
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn source_available(_host: &dyn Host, source: &str) -> bool {
    crate::rt::fs::metadata_now(source).is_ok_and(|m| m.is_file())
}

fn unique_path(dir: &std::path::Path, name: &str) -> PathBuf {
    let base = std::path::Path::new(name)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty() && s != "." && s != "..")
        .unwrap_or_else(|| "file".into());
    let first = dir.join(&base);
    if !crate::rt::fs::exists_now(&first) {
        return first;
    }
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (base.clone(), String::new()),
    };
    (2..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !crate::rt::fs::exists_now(p))
        .expect("unbounded")
}

#[cfg(test)]
#[path = "engine_first_send_tests.rs"]
mod first_send_tests;

#[cfg(test)]
#[path = "engine_multi_reply_tests.rs"]
mod multi_reply_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn hubs(urls: &[&str]) -> Vec<(String, HubClient, u64)> {
        urls.iter()
            .map(|u| {
                let a = HubAddress::parse(u).unwrap();
                (a.to_string(), HubClient::new(a), 0)
            })
            .collect()
    }

    fn pick(connected: &[&str], reaching: &[(&str, bool)], last: Option<&str>) -> Option<String> {
        let connected = hubs(connected);
        let url = |u: &str| HubAddress::parse(u).unwrap().to_string();
        let reaching: Vec<(String, bool)> =
            reaching.iter().map(|(u, on)| (url(u), *on)).collect();
        let last = last.map(url);
        pick_hub(&connected, &reaching, last.as_deref()).map(|(u, _, _)| u)
    }

    /// Review finding 4: what a queued delete's failure means.
    #[test]
    fn a_hubs_clock_is_known_from_the_bounds_of_each_answer() {
        // our clock right, the hub 5000 ms ahead; asked at 100_000
        let hub = |ours: u64| (ours + 5_000) as i64;
        // the first answer: its middle
        assert_eq!(clock_offset(None, hub(100_020), 100_000, 100_040), 5_000);
        // held open for 1.9 s by the hub: says nothing new, where the middle would be 950 ms off
        assert_eq!(clock_offset(Some(5_000), hub(101_900), 100_000, 101_900), 5_000);
        assert_eq!(clock_offset(Some(5_000), hub(100_000), 100_000, 101_900), 5_000);
        // a bad first estimate comes right with the next quick answer, within its round trip
        let near = clock_offset(Some(5_950), hub(100_010), 100_000, 100_020);
        assert!((near - 5_000).abs() <= 11, "{near}");
        // our clock put back by an hour
        let far = clock_offset(Some(5_000), hub(100_010) + 3_600_000, 100_000, 100_020);
        assert!((far - 3_605_000).abs() <= 11, "{far}");
        // our clock put back while the answer was on its way: no bounds, nothing learned
        assert_eq!(clock_offset(Some(5_000), 7, 100_000, 99_000), 5_000);
    }

    #[test]
    fn a_failed_delete_is_kept_dropped_or_ends_the_session() {
        let hub = |status| Error::Hub { status, detail: String::new() };
        for s in [408, 429, 500, 502, 503] {
            assert_eq!(drain_outcome(&hub(s)), Drain::Later, "{s}");
        }
        for s in [400, 403, 404, 410, 422] {
            assert_eq!(drain_outcome(&hub(s)), Drain::Drop, "{s}");
        }
        assert_eq!(drain_outcome(&hub(401)), Drain::Stop);
        assert_eq!(drain_outcome(&Error::Unreachable("down".into())), Drain::Stop);
    }

    /// B1: the hub a message goes through doesn't depend on the order the
    /// engine happens to hold its hubs in (a HashMap's).
    #[test]
    fn sending_picks_a_stable_hub() {
        let (a, b, c) = ("127.0.0.1:7001", "127.0.0.1:7002", "127.0.0.1:7003");
        let url = |u: &str| Some(HubAddress::parse(u).unwrap().to_string());
        for order in [[a, b, c], [c, b, a], [b, a, c], [b, c, a]] {
            // online beats offline, whatever the order
            assert_eq!(pick(&order, &[(b, true), (a, false)], None), url(b));
            // among online hubs, the one this chat last went through
            assert_eq!(pick(&order, &[(a, true), (b, true)], Some(b)), url(b));
            // ...but not when it is offline there and another is online
            assert_eq!(pick(&order, &[(a, true), (b, false)], Some(b)), url(a));
            // all offline: still the one last used
            assert_eq!(pick(&order, &[(a, false), (c, false)], Some(c)), url(c));
            // nothing to go on: the first by address
            assert_eq!(pick(&order, &[(b, true), (c, true)], None), url(b));
            // listed nowhere: the first connected hub by address (it answers 422)
            assert_eq!(pick(&order, &[], None), url(a));
        }
        // a hub that isn't connected is never picked
        assert_eq!(pick(&[a], &[(b, true), (a, false)], Some(b)), url(a));
        assert_eq!(pick(&[c], &[(b, true), (a, false)], None), None);
    }

    #[test]
    fn unique_path_never_escapes_or_overwrites() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(
            unique_path(d.path(), "../../evil.txt"),
            d.path().join("evil.txt")
        );
        std::fs::write(d.path().join("a.txt"), b"x").unwrap();
        assert_eq!(unique_path(d.path(), "a.txt"), d.path().join("a (2).txt"));
        assert_eq!(unique_path(d.path(), ".."), d.path().join("file"));
    }
}

#[cfg(test)]
mod quote_tests {
    use super::strip_quote;

    #[test]
    fn strips_only_a_leading_quote_line() {
        assert_eq!(
            strip_quote("> earlier question\nmy answer\nmore"),
            "my answer\nmore"
        );
        assert_eq!(strip_quote("no quote here"), "no quote here");
        assert_eq!(strip_quote("> only a quote"), "> only a quote");
    }
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod transfer_tests;

#[path = "engine_download.rs"]
mod engine_download;

#[path = "engine_media.rs"]
mod engine_media;

#[path = "engine_forward.rs"]
mod engine_forward;

#[cfg(test)]
#[path = "engine_forward_tests.rs"]
mod forward_tests;

#[path = "transfer_slots.rs"]
mod transfer_slots;
#[path = "engine_scheduler.rs"]
mod engine_scheduler;

#[path = "download_gc.rs"]
mod download_gc;

#[path = "engine_bodies.rs"]
mod engine_bodies;

#[path = "engine_legacy.rs"]
mod engine_legacy;

#[path = "engine_lifecycle.rs"]
mod engine_lifecycle;

#[path = "engine_notification_reply.rs"]
mod engine_notification_reply;

#[path = "engine_hub_enabled.rs"]
mod engine_hub_enabled;

#[cfg(test)]
#[path = "engine_hub_enabled_tests.rs"]
mod hub_enabled_tests;

#[cfg(test)]
#[path = "engine_hub_disabled_start_test.rs"]
mod hub_disabled_start_test;
#[path = "engine_pictures.rs"]
mod engine_pictures;

#[path = "engine_typing.rs"]
mod engine_typing;

#[path = "engine_blocks.rs"]
mod engine_blocks;

#[path = "engine_threads.rs"]
mod engine_threads;
#[path = "engine_feeds.rs"]
pub mod engine_feeds;
#[path = "engine_feeds_drain.rs"]
mod engine_feeds_drain;
#[path = "engine_feeds_write.rs"]
mod engine_feeds_write;
#[path = "engine_feeds_view.rs"]
mod engine_feeds_view;

#[path = "engine_reactions.rs"]
mod engine_reactions;

#[path = "engine_read_sync.rs"]
mod engine_read_sync;
#[path = "engine_membership.rs"]
mod engine_membership;
#[path = "engine_legs.rs"]
mod engine_legs;
#[path = "engine_own_devices.rs"]
mod engine_own_devices;
#[path = "engine_cancel_send.rs"]
mod engine_cancel_send;
pub use engine_cancel_send::{
    already_read_refusal_is_silent, parse_rfc3339_ms, CancelMessageResult, UnsentDraft,
    CLOCK_SKEW_TOLERANCE_MS, SILENT_ALREADY_READ_MS,
};
pub use engine_threads::Created;

#[path = "engine_status.rs"]
mod engine_status;
#[path = "engine_profile.rs"]
mod engine_profile;
#[cfg(test)]
#[path = "engine_profile_tests.rs"]
mod profile_tests;
/// A hub `leave_hubs` couldn't tell: its address, and the name to show for it (its address when it
/// has none).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Unreached {
    pub url: String,
    pub name: String,
}

pub use engine_status::{chosen_status, STATUSES};

#[path = "engine_translation.rs"]
mod engine_translation;

#[path = "engine_webpush.rs"]
mod engine_webpush;
pub use engine_webpush::{WebPush, WebPushHub};
pub use engine_translation::chosen_language;

#[cfg(test)]
#[path = "engine_translation_tests.rs"]
mod translation_tests;

#[cfg(test)]
#[path = "engine_status_tests.rs"]
mod status_tests;

#[cfg(test)]
#[path = "engine_webpush_tests.rs"]
mod webpush_tests;

#[cfg(test)]
#[path = "engine_thread_gone_tests.rs"]
mod thread_gone_tests;

#[cfg(test)]
#[path = "engine_leave_tests.rs"]
mod leave_tests;

#[cfg(test)]
#[path = "engine_mark_read_tests.rs"]
mod mark_read_tests;

#[cfg(test)]
#[path = "engine_cancel_send_tests.rs"]
mod cancel_send_tests;

#[cfg(test)]
#[path = "engine_reactions_tests.rs"]
mod reactions_tests;

#[cfg(test)]
#[path = "engine_thread_pin_tests.rs"]
mod thread_pin_tests;

#[cfg(test)]
#[path = "engine_thread_move_tests.rs"]
mod thread_move_tests;

//! The app's single core per process: store, identity, engine, and the bridge
//! from engine events to the UI and to notifications. On Android the
//! ConnectionService creates it (it outlives the activity); on desktop the
//! Tauri setup does. Commands reach it through `get()`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use hubchat_core::engine::{Engine, Event, Host, Unreached};
use hubchat_core::hub::Profile;
use hubchat_core::store::Store;
use hubchat_core::Identity;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::keylog::{self, Fact};
use crate::notice_avatar::NoticeAvatar;
use crate::secrets::Loaded;

/// A `.mailhub-invite` file opened through OS double-click / Open With / Android Share,
/// held in memory until the UI takes it once. `Debug` redacts `text`.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PendingInviteFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl std::fmt::Debug for PendingInviteFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingInviteFile")
            .field("text", &self.text.as_ref().map(|_| "<redacted>"))
            .field("error", &self.error)
            .field("name", &self.name)
            .finish()
    }
}

/// What only the platform can do.
pub trait Platform: Send + Sync + 'static {
    /// Schedule a fresh native launcher projection, including while the UI is hidden.
    fn shortcuts_changed(&self) {}
    /// Show a message notification (title = sender, body = preview).
    /// `sound`: play the notification sound (Settings › Notifications).
    fn notify(&self, title: &str, body: &str, peer: &str, sound: bool);
    /// Incoming notifications retain the identity of the producing engine.
    /// `of`: which conversation the notification is of (a thread's `Thread.of`; empty for a plain chat), for a
    /// platform whose notifications can be answered. `avatar`: the chat's avatar (none: it could not be read).
    #[allow(clippy::too_many_arguments)]
    fn notify_incoming(&self, owner: &str, title: &str, body: &str, peer: &str, of: &str, sound: bool, avatar: Option<&NoticeAvatar>) {
        let _ = (owner, of, avatar);
        self.notify(title, body, peer, sound);
    }
    /// A local transfer failure uses its own replacement key, separate from
    /// incoming-message notifications which disappear when a chat is read.
    fn notify_transfer(&self, notice:&hubchat_core::store::TransferFailure, title:&str, body:&str, sound:bool) -> std::io::Result<()> {
        self.notify(title,body,&notice.peer,sound); Ok(())
    }

    /// Update the ongoing "connected" line (Android) / tray tooltip (desktop).
    fn status(&self, text: &str);
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File>;
    /// Best-effort cleanup of a private temporary attachment source (Android
    /// camera capture) once send staging owns its copy.
    fn release_staged_source(&self, _source: &str) {}
    /// Keep Android informed of camera captures referenced by unsent drafts and in-flight sends.
    fn set_draft_captures(&self, _sources: &[String], _sending: &[String]) {}
    /// The file name to show for a picked source (Android: the provider's
    /// display name; elsewhere the last path component).
    fn source_name(&self, source: &str) -> Option<String> {
        std::path::Path::new(source)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    }
    fn download_dir(&self) -> PathBuf;
    /// After a download: move it where the user finds downloads (Android:
    /// the shared Downloads collection). Returns the new location, if moved.
    fn publish_download(&self, _path: &std::path::Path, _name: &str) -> Option<String> {
        None
    }
    /// Idempotent export of a durable transfer. The key survives process death;
    /// implementations retain a journal and never delete the private source.
    fn publish_transfer(&self, _key: &str, _path: &std::path::Path, _name: &str)
        -> std::io::Result<Option<String>> { Ok(None) }
    fn transfer_published(&self, _key: &str) -> std::io::Result<()> { Ok(()) }
    fn transfer_abandoned(&self, _key:&str, _source:&str)->std::io::Result<()> { Ok(()) }
    /// A hubchat:// link the system opened the app with (taken once).
    fn take_pending_link(&self) -> Option<String> {
        None
    }
    /// A `.mailhub-invite` file the system opened the app with (taken once).
    fn take_pending_invite_file(&self) -> Option<PendingInviteFile> {
        None
    }
    /// A chat a tapped notification asked to open (taken once).
    fn take_pending_chat(&self) -> Option<String> {
        None
    }
    /// Whether an app is installed (Android, Scan setup code's Tailscale
    /// check). None where it can't be told.
    fn app_installed(&self, _package: &str) -> Option<bool> {
        None
    }
    /// Open another app or a settings page for Scan setup code
    /// ("get_tailscale", "open_tailscale", "wifi_settings"), or (Settings ›
    /// Notifications) "connection_notification". False when nothing opened.
    fn open_app(&self, _what: &str) -> bool {
        false
    }
    /// Whether this device's traffic goes through a VPN now (Android: the
    /// hub notice says when Tailscale is off). None where it can't be told.
    fn vpn_active(&self) -> Option<bool> {
        None
    }
    /// Android: whether the user has given access to the microphone. None where it can't be told.
    fn microphone_allowed(&self) -> Option<bool> {
        None
    }
    /// Android 17 (API 37+): runtime state of `ACCESS_LOCAL_NETWORK`.
    /// Elsewhere (desktop and Android <= 16), `NotNeeded`.
    fn local_network_permission(&self) -> hubchat_core::local_net::LocalNetworkPermission {
        hubchat_core::local_net::LocalNetworkPermission::NotNeeded
    }
    /// Android (design D6): stay connected with the ongoing notification
    /// (true, the default) or check about every 15 minutes (false). None
    /// where there is no such choice.
    fn stay_connected(&self) -> Option<bool> {
        None
    }
    fn set_stay_connected(&self, _on: bool) -> Result<(), String> {
        Err("only Android has this setting".into())
    }
    fn push_state(&self) -> Option<PushState> { None }
    /// Cheap lifecycle read; no distributor enumeration.
    fn push_active(&self) -> bool { false }
    fn set_push(&self, _on: bool, _distributor: &str) -> Result<(), String> {
        Err("only Android has this setting".into())
    }
    /// None on desktop; Android reports actual foreground-service coverage.
    fn file_background_covered(&self) -> Option<bool> { None }
    fn app_visible(&self) -> Option<bool> { None }
    fn set_file_work(&self, _wanted:bool) {}
    fn file_background_hint(&self) -> Option<String> { None }
    /// Reconcile registrations after hubs or identity change.
    fn refresh_push(&self) {}
    /// Take back a chat's message notification: everything in it was read
    /// (here, or on another device; user 23:50Z). Where shown notifications
    /// can't be withdrawn, nothing.
    fn clear_notification(&self, _peer: &str) {}
    /// The device's own name (user 00:16Z: linking asks for none): the
    /// computer's name here, the phone's on Android.
    fn device_name(&self) -> String {
        computer_name()
    }
    /// The phone's maker as Android reports it ("samsung", "Google"), for
    /// help only some phones need; empty elsewhere.
    fn device_maker(&self) -> String {
        String::new()
    }
}

/// Windows: the computer's name as its owner wrote it (Settings › System ›
/// About; the host name keeps its case, COMPUTERNAME is upper case).
/// Linux: the host name. macOS: the computer name (System Settings › General
/// › About).
fn computer_name() -> String {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let host: Option<String> = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters")
            .and_then(|k| k.get_value("Hostname"))
            .ok();
        if let Some(h) = host.filter(|h| !h.trim().is_empty()) {
            return h.trim().to_owned();
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(h) = std::fs::read_to_string("/etc/hostname") {
        if !h.trim().is_empty() {
            return h.trim().to_owned();
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
    {
        let h = String::from_utf8_lossy(&out.stdout);
        if out.status.success() && !h.trim().is_empty() {
            return h.trim().to_owned();
        }
    }
    #[cfg(target_os = "linux")]
    const FALLBACK: &str = "Linux device";
    #[cfg(target_os = "macos")]
    const FALLBACK: &str = "Mac";
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    const FALLBACK: &str = "Windows PC";
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| FALLBACK.into())
}

/// WHO MAY CHANGE OR READ THE SIGNED-IN IDENTITY (tray reads and actions, identity adoption, sign-out).
/// One thread at a time, and the thread inside may enter again: a tray section's window show runs
/// `tray_recent::sync` inline on the main thread (Tauri's `run_on_main_thread` does so there), and sync opens
/// its own section. With the engine's plain mutex as the guard that nested section waited on its own thread
/// forever (the tray chat-list freeze, measured 2026-11-26). Nested sections can't see a half-done identity
/// change: adoption and sign-out take the gate only around swapping the engine and call nothing inside it.
#[derive(Default)]
struct IdentityGate {
    held: Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

struct IdentityPass<'a>(&'a IdentityGate);

impl IdentityGate {
    fn enter(&self) -> IdentityPass<'_> {
        let me = std::thread::current().id();
        let mut held = self.held.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            match held.0 {
                None => { *held = (Some(me), 1); break; }
                Some(owner) if owner == me => { held.1 += 1; break; }
                Some(_) => held = self.free.wait(held).unwrap_or_else(|p| p.into_inner()),
            }
        }
        IdentityPass(self)
    }
}

impl Drop for IdentityPass<'_> {
    fn drop(&mut self) {
        let mut held = self.0.held.lock().unwrap_or_else(|p| p.into_inner());
        held.1 -= 1;
        if held.1 == 0 {
            held.0 = None;
            self.0.free.notify_all();
        }
    }
}

pub struct Core {
    pub dir: PathBuf,
    pub store: Arc<Store>,
    /// Held only to read or swap the engine, never across other work: see IdentityGate.
    engine: Mutex<Option<Arc<Engine>>>,
    identity_gate: IdentityGate,
    background_checks: Mutex<usize>,
    file_admissions: std::sync::atomic::AtomicUsize,
    file_lifetime: Mutex<()>,
    pub rt: tokio::runtime::Handle,
    host: Arc<ShellHost>,
    /// Set while this device had an identity but its key can't be found.
    key_lost: Mutex<Option<KeyLost>>,
    /// Set when the per-hub token store failed to open/decode at startup.
    tokens_unreadable: Mutex<Option<String>>,
    identity_load: hubchat_core::notification_reply::IdentityLoader,
    /// Set while Sign out of this device runs (its hub phase takes up to LEAVE_BUDGET): no identity is
    /// taken, loaded or started over meanwhile, and the sign-out isn't finished twice.
    signing_out_now: std::sync::atomic::AtomicBool,
}

/// This device had an identity, but its key is gone (user 2026-10-10: Windows
/// lost every saved sign-in after a crash, and Hubchat started over as if new,
/// without a word). The UI offers linking, recovery words or starting over.
#[derive(Clone, Serialize)]
pub struct KeyLost {
    /// Whose data this is, when known (Hubchat notes it from 1.0.3 on).
    address: Option<String>,
    /// The key store didn't answer: it may still have the key (try again).
    unreadable: bool,
    /// Linux only: the key store in this session holds a different identity
    /// than this device's local chats. Always None off Linux.
    #[serde(skip_serializing_if = "Option::is_none")]
    found: Option<String>,
    /// Sign out of this device stopped partway (the key or the chats are still
    /// here): the screen offers to finish it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    signing_out: bool,
}

/// Sign out of this device has begun: set before the hubs are told and gone
/// with the wipe, so a sign-out that stops partway is finished, never resumed
/// as the identity (whose device the hubs may already have dropped).
pub(crate) const SIGNING_OUT: &str = "signout.pending";

/// What adopting, loading or starting over answers while Sign out of this device runs.
pub(crate) const STILL_SIGNING_OUT: &str = "Hubchat is still signing out of this device. Try again in a moment.";

/// Clears `Core::signing_out_now` when the sign-out that set it ends, however it ends.
pub(crate) struct SigningOut<'a>(&'a std::sync::atomic::AtomicBool);
impl Drop for SigningOut<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The hubs a sign-out couldn't tell, as kept in the SIGNING_OUT mark: a list once they were asked;
/// "yes" (or anything else) while nobody knows which were told, so a retry asks them all.
fn mark_of(missed: &[Unreached]) -> String {
    if missed.iter().any(|u| u.url.is_empty()) { "yes".into() } else { serde_json::to_string(missed).unwrap_or_else(|_| "yes".into()) }
}

/// Stands for "Hubchat couldn't tell which hubs were told" in a sign-out's answer (src/lib/signOut.ts
/// unreachedText: an empty name).
fn unknown_hubs() -> Vec<Unreached> {
    vec![Unreached { url: String::new(), name: String::new() }]
}

/// How long Sign out of this device waits for the hubs, all together.
pub(crate) const LEAVE_BUDGET: std::time::Duration = std::time::Duration::from_secs(20);

/// Whether adopting `new` must first remove this device's local data: never
/// when there is none; when it belongs to another known identity; and, when
/// its owner is unknown (kept before Hubchat noted it), only for a brand-new
/// identity, which can't be the old one.
fn must_wipe(owner: Option<&str>, has_data: bool, new: &str, brand_new: bool) -> bool {
    has_data && owner.map_or(brand_new, |o| o != new)
}

struct ShellHost {
    staging: PathBuf,
    app: OnceLock<AppHandle>,
    platform: Arc<dyn Platform>,
    /// The UI is on screen and focused.
    foreground: AtomicBool,
    /// The chat the UI shows, if any.
    open_chat: Mutex<Option<String>>,
    store: Arc<Store>,
    /// Settings › Notifications (design): notify at all and show the
    /// message text (on until turned off), play a sound (desktop; off until
    /// turned on, as the design's prototype has it).
    notify_on: AtomicBool,
    notify_text: AtomicBool,
    notify_sound: AtomicBool,
    notify_reactions: AtomicBool,
}

/// What Settings › Notifications holds.
#[derive(serde::Serialize, Clone, Copy)]
pub struct NotifySettings {
    pub enabled: bool,
    pub preview: bool,
    pub sound: bool,
    pub reactions: bool,
}

// Failure notices remain useful with the chat open. Unlike incoming mail,
// neither foreground state nor message-preview settings suppress them.
fn failure_notice(
    settings: NotifySettings,
    name: &str,
    notice: &hubchat_core::store::TransferFailure,
) -> Option<(String, &'static str, bool)> {
    if !settings.enabled { return None; }
    // Never include the raw error, paths, request URLs or message contents.
    let (suffix, body) = if notice.download {
        ("download failed", "A file couldn't be downloaded. Open this chat to retry.")
    } else {
        ("file not sent", "A file couldn't be sent. Open this chat to retry or remove the file.")
    };
    Some((format!("{name}: {suffix}"), body, settings.sound && notice.attempts == 0))
}

/// What a feed is called in a notification: its display name, or `#slug`
/// (masked for a filtered setter already, K15).
pub(crate) fn feed_label(store: &Store, key: &str) -> String {
    let me = store.meta("identity.address").ok().flatten().unwrap_or_default();
    let slug = hubchat_core::store::feed_of(key).map(|(_, s)| s.to_owned()).unwrap_or_default();
    store.feeds(&me).ok().and_then(|fs| fs.into_iter().find(|f| f.key == key)).and_then(|f| f.name).unwrap_or_else(|| format!("#{slug}"))
}

/// A feed's unread posts on this device (B1's count: subscribed only, never our own).
fn feed_unread(store: &Store, key: &str) -> Option<u64> {
    let me = store.meta("identity.address").ok().flatten().unwrap_or_default();
    let (hub_id, slug) = hubchat_core::store::feed_of(key)?;
    // 5b: what would alert (the unread references under the choice) closes the notification
    store.feed_alerting_unread(hub_id, slug, &me).ok()
}

/// A feed's notification (design 5.3): "<feed> · <sender>" and the text, or
/// "New post" when "Show message text" is off, as a chat's says "New
/// message"; a burst is one summary: the feed, "12 new posts", no sender
/// (K33: the wording the user approved for Web Push, P3).
fn feed_notice(feed: &str, sender: &str, count: u64, preview: &str, show_text: bool) -> (String, String) {
    if count > 1 {
        return (feed.to_owned(), format!("{count} new posts"));
    }
    let body = if show_text && !preview.trim().is_empty() { preview.to_owned() } else { "New post".into() };
    (format!("{feed} · {sender}"), body)
}

/// A feed post's failed file (K30): the chat's notice, naming the feed.
fn feed_failure_notice(
    settings: NotifySettings,
    feed: &str,
    notice: &hubchat_core::store::TransferFailure,
) -> Option<(String, &'static str, bool)> {
    if !settings.enabled {
        return None;
    }
    // Never include the raw error, paths, request URLs or post contents.
    let (suffix, body) = if notice.download {
        ("download failed", "A file couldn't be downloaded. Open this feed to retry.")
    } else {
        ("file not sent", "A file couldn't be sent. Open this feed to retry.")
    };
    Some((format!("{feed}: {suffix}"), body, settings.sound && notice.attempts == 0))
}

/// What notifications may do now: Settings › Notifications, unless our
/// status is Do not disturb (user 2026-10-31 08:52Z): then nothing shows and
/// nothing sounds, on any of our devices, for a message or a failed file.
/// Mail, unread counts and badges go on; the settings themselves stay.
fn notify_now(settings: NotifySettings, dnd: bool) -> NotifySettings {
    if dnd { NotifySettings { enabled: false, sound: false, reactions: false, ..settings } } else { settings }
}

/// Public Android settings only. Push capabilities never cross the webview bridge.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PushState {
    pub enabled: bool,
    pub active: bool,
    pub distributor: String,
    pub distributors: Vec<String>,
    pub status: String,
}

#[cfg(target_os = "android")]
pub struct BackgroundCheck(&'static Core);
#[cfg(target_os = "android")]
impl Drop for BackgroundCheck {
    fn drop(&mut self) {
        *self.0.background_checks.lock().unwrap() -= 1;
        self.0.reconcile_background();
    }
}

impl ShellHost {
    /// Settings › Notifications as they apply now: off on Do not disturb
    /// (our status, as the core keeps it).
    fn notify_settings_now(&self) -> NotifySettings {
        let settings = NotifySettings {
            enabled: self.notify_on.load(Ordering::Relaxed),
            preview: self.notify_text.load(Ordering::Relaxed),
            sound: self.notify_sound.load(Ordering::Relaxed),
            reactions: self.notify_reactions.load(Ordering::Relaxed),
        };
        notify_now(settings, hubchat_core::engine::chosen_status(&self.store) == "dnd")
    }

    /// The avatar for a notification of `peer`, from what is stored here. A picture that isn't here yet is fetched
    /// for the next notification: this one never waits for it.
    fn notice_avatar(&self, peer: &str, from: Option<&str>) -> Option<NoticeAvatar> {
        let me = self.store.meta("identity.address").ok().flatten()?;
        let (avatar, missing) = crate::notice_avatar::of_notice(&self.store, &me, peer, from)
            .map_err(|e| tracing::warn!("a notification without its picture: {e}")).ok()?;
        if !missing.is_empty() {
            if let Some((c, engine)) = get().ok().and_then(|c| Some((c, c.engine().ok()?))) {
                c.rt.spawn(async move {
                    for peer in missing {
                        let _ = match hubchat_core::chat::split(&peer) {
                            (contact, Some(thread)) if hubchat_core::store::feed_of(&peer).is_none() => engine.thread_picture(contact, thread).await.map(|_| ()),
                            _ => engine.recent_picture_fetch(&peer).await,
                        };
                    }
                });
            }
        }
        Some(avatar)
    }
}

impl Host for ShellHost {
    fn transfer_failed(&self, notice: &hubchat_core::store::TransferFailure) -> std::io::Result<()> {
        let settings = self.notify_settings_now();
        // a feed's post (Mail hub 2.11.0 feeds, K30): the feed's name, and it opens the feed
        if hubchat_core::store::feed_of(&notice.peer).is_some() {
            if let Some((title, body, sound)) = feed_failure_notice(settings, &feed_label(&self.store, &notice.peer), notice) {
                self.platform.notify_transfer(notice, &title, body, sound)?;
            }
            return Ok(());
        }
        // the chat may be a thread: its contact's name, then the thread's ("Acme · release-notes")
        let (contact, thread) = hubchat_core::chat::split(&notice.peer);
        let name = self.store.display_name(contact).ok().flatten().unwrap_or_else(|| contact.to_owned());
        let name = hubchat_core::chat::titled(&name, thread);
        if let Some((title, body, sound)) = failure_notice(settings, &name, notice) {
            self.platform.notify_transfer(notice, &title, body, sound)?;
        }
        Ok(())
    }
    fn file_work_changed(&self) {
        if let Ok(c)=get() { c.rt.spawn(async move { c.refresh_file_lifetime(); }); }
    }
    fn event(&self, ev: Event) {
        if let Event::Incoming { peer, quiet, .. } = &ev {
            let showing = self.foreground.load(Ordering::Relaxed)
                && self.open_chat.lock().unwrap().as_deref() == Some(peer.as_str());
            // `quiet`: another of our devices was in use when it came; on Do
            // not disturb nothing shows or sounds
            let now = self.notify_settings_now();
            if !showing && !quiet && now.enabled {
                if let Some(n) = hubchat_core::notification_reply::incoming_notice(&ev, &self.store, now.preview) {
                    // a notification that cannot be answered (a thread's, without its conversation proven) goes
                    // out as a plain one: with no owner the platform attaches no reply action
                    let owner = if n.can_reply() { n.owner.as_str() } else { "" };
                    self.platform.notify_incoming(owner, &n.title, &n.body, &n.peer, &n.of, now.sound, self.notice_avatar(&n.peer, None).as_ref());
                }
            }
        }
        // a new post in a subscribed feed (Mail hub 2.11.0 feeds, design 5.3; the core decides which posts
        // may notify): as a chat's message, with the same settings, Do not disturb and on-screen rule; no
        // reply action; a burst is one summary
        if let Event::FeedIncoming { key, from, count, preview, quiet, .. } = &ev {
            let showing = self.foreground.load(Ordering::Relaxed)
                && self.open_chat.lock().unwrap().as_deref() == Some(key.as_str());
            let now = self.notify_settings_now();
            if !showing && !quiet && now.enabled {
                let sender = self.store.display_name(from).ok().flatten().unwrap_or_else(|| from.clone());
                let (title, body) = feed_notice(&feed_label(&self.store, key), &sender, *count, preview, now.preview);
                let by = (*count == 1).then_some(from.as_str());
                self.platform.notify_incoming("", &title, &body, key, "", now.sound, self.notice_avatar(key, by).as_ref());
            }
        }
        // a feed read on any device: its notification goes, as a chat's does
        if let Event::Feed { key, .. } = &ev {
            if feed_unread(&self.store, key) == Some(0) {
                self.platform.clear_notification(key);
            }
        }
        if let Event::Reaction { peer, quiet, .. } = &ev {
            let showing = self.foreground.load(Ordering::Relaxed)
                && self.open_chat.lock().unwrap().as_deref() == Some(peer.as_str());
            let now = self.notify_settings_now();
            if !showing && !quiet && now.enabled && now.reactions {
                if let Some(n) = hubchat_core::notification_reply::reaction_notice(&ev, &self.store, now.preview) {
                    // Empty owner -> never attaches inline reply (can_reply() is always false).
                    self.platform.notify_incoming("", &n.title, &n.body, &n.peer, &n.of, now.sound, self.notice_avatar(&n.peer, None).as_ref());
                }
            }
        }
        // read on any device: its notification goes (user 23:50Z)
        if let Event::Chat { peer } = &ev {
            if self.store.unread(peer).is_ok_and(|n| n == 0) {
                self.platform.clear_notification(peer);
            }
        }
        // an unread incoming message was cancelled/removed: clear if none remain,
        // or silently replace with the remaining newest unread (no "Message cancelled" text)
        if let Event::UnreadRemoved { owner, peer } = &ev {
            let unread = self.store.unread(peer).unwrap_or(0);
            if unread == 0 {
                self.platform.clear_notification(peer);
            } else {
                let showing = self.foreground.load(Ordering::Relaxed)
                    && self.open_chat.lock().unwrap().as_deref() == Some(peer.as_str());
                let now = self.notify_settings_now();
                if !showing && now.enabled {
                    match self.store.newest_unread_incoming(peer).ok().flatten() {
                        Some(m) => {
                            let of = self.store.notice_target(&m.id, peer).map(|(_, w)| w).unwrap_or_default();
                            let body = m
                                .translation
                                .as_ref()
                                .filter(|t| t.status == "translated")
                                .and_then(|t| t.body.as_deref())
                                .unwrap_or(&m.body);
                            let preview = if !body.trim().is_empty() {
                                hubchat_core::text::plain_preview(body, 140)
                            } else if let Some(first) = m.attachments.first() {
                                if let Some(voice) = hubchat_core::media::voice_note_alone(m.attachments.iter().map(|a| a.name.as_str())) {
                                    voice.to_string()
                                } else if m.attachments.len() == 1 {
                                    format!("Sent a file: {}", first.name)
                                } else {
                                    format!("Sent {} files", m.attachments.len())
                                }
                            } else {
                                "New message".to_string()
                            };
                            let synthetic = Event::Incoming {
                                owner: owner.clone(),
                                peer: peer.clone(),
                                id: m.id,
                                of,
                                preview,
                                quiet: false,
                            };
                            if let Some(n) = hubchat_core::notification_reply::incoming_notice(&synthetic, &self.store, now.preview) {
                                let reply_owner = if n.can_reply() { n.owner.as_str() } else { "" };
                                // sound=false: quiet replacement with remaining newest unread
                                self.platform.notify_incoming(reply_owner, &n.title, &n.body, &n.peer, &n.of, false, self.notice_avatar(&n.peer, None).as_ref());
                            }
                        }
                        None => self.platform.clear_notification(peer),
                    }
                }
            }
        }
        if matches!(&ev, Event::Incoming { .. } | Event::Chat { .. } | Event::ChatFilled { .. } | Event::UnreadRemoved { .. } | Event::Directory | Event::Feeds) {
            self.platform.shortcuts_changed();
        }
        // A contact picture whose bytes were unavailable can be fetched after
        // its hub connects, even when names/order/metadata have not changed.
          #[cfg(any(windows, target_os = "android"))]
          if matches!(&ev, Event::Hub { .. }) { self.platform.shortcuts_changed(); }
        if let Some(app) = self.app.get() {
            let _ = app.emit("hc", &ev);
            #[cfg(windows)]
            crate::tray_recent::event(app, &ev);
        }
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        self.platform.open_source(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.platform.download_dir()
    }
    fn publish_download(&self, key: &str, path: &std::path::Path, name: &str)
        -> std::io::Result<Option<String>> {
        self.platform.publish_transfer(key, path, name)
    }
    fn download_export_committed(&self, key: &str) -> std::io::Result<()> {
        self.platform.transfer_published(key)
    }
    fn download_export_abandoned(&self,key:&str,source:&str)->std::io::Result<()> {
        self.platform.transfer_abandoned(key,source)
    }
    fn staging_dir(&self) -> PathBuf { self.staging.clone() }
    fn release_staged_source(&self, source: &str) {
        self.platform.release_staged_source(source);
    }
}

static CORE: OnceLock<Core> = OnceLock::new();

pub fn get() -> Result<&'static Core, String> {
    CORE.get()
        .ok_or_else(|| "Hubchat is still starting".to_string())
}

/// Create the core once per process (later calls return the existing one).
pub fn init(dir: PathBuf, platform: Arc<dyn Platform>) -> Result<&'static Core, String> {
    if let Some(c) = CORE.get() {
        c.finish_startup()?;
        return Ok(c);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let store = Arc::new(Store::open(&dir.join("hubchat.sqlite3")).map_err(|e| e.to_string())?);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("hubchat-core".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("runtime");
            let _ = tx.send(rt.handle().clone());
            rt.block_on(std::future::pending::<()>());
        })
        .map_err(|e| e.to_string())?;
    let rt = rx.recv().map_err(|e| e.to_string())?;
    let on = |k: &str| store.meta(k).ok().flatten().as_deref() != Some("off");
    let host = Arc::new(ShellHost {
        staging: dir.join("outbox"),
        app: OnceLock::new(),
        platform,
        foreground: AtomicBool::new(false),
        open_chat: Mutex::new(None),
        store: store.clone(),
        notify_on: AtomicBool::new(on("settings.notify")),
        notify_text: AtomicBool::new(on("settings.notify_preview")),
        notify_sound: AtomicBool::new(store.meta("settings.notify_sound").ok().flatten().as_deref() == Some("on")),
        notify_reactions: AtomicBool::new(store.notify_reactions()),
    });
    let core = Core {
        dir,
        store,
        engine: Mutex::new(None),
        identity_gate: IdentityGate::default(),
        background_checks: Mutex::new(0),
        file_admissions: std::sync::atomic::AtomicUsize::new(0),
        file_lifetime: Mutex::new(()),
        rt,
        host,
        key_lost: Mutex::new(None),
        tokens_unreadable: Mutex::new(None),
        identity_load: Default::default(),
        signing_out_now: Default::default(),
    };
    let core = match CORE.set(core) {
        Ok(()) => CORE.get().unwrap(),
        Err(_) => CORE.get().unwrap(), // winner may still need its key loaded
    };
    core.finish_startup()?;
    Ok(core)
}

impl Core {
    fn finish_startup(&self) -> Result<(), String> {
        self.identity_load.attach(|| {
            if self.has_identity() { Ok(true) } else { self.load_key_inner() }
        })
    }

    pub fn platform(&self) -> &dyn Platform {
        &*self.host.platform
    }

    /// Called by the Tauri setup so events reach the UI. Events the core sent
    /// before this were dropped, and the page may already have read its state
    /// (a WebView created during setup pumps the UI thread, so the page can
    /// load before setup ends): tell it to read everything again.
    pub fn attach_ui(&self, app: AppHandle) {
        self.host.platform.shortcuts_changed();
        #[cfg(windows)]
        crate::tray_recent::changed(&app);
        if self.host.app.set(app).is_ok() {
            if let Some(app) = self.host.app.get() {
                let _ = app.emit("hc", serde_json::json!({"type": "attached"}));
            }
        }
    }

    /// Short tray reads/actions cannot cross identity adoption or sign-out.
    /// Never put an await/network call inside this closure.
    #[cfg(windows)]
    pub fn tray_with_identity<T>(&self, expected: Option<&str>, f: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
        let _pass = self.identity_gate.enter();
        let owner = self.engine().map_err(|_| "No identity".to_string())?.me().address();
        if expected.is_some_and(|e| e != owner) || self.store.meta("identity.address").map_err(|e|e.to_string())?.as_deref() != Some(owner.as_str()) {
            return Err("Identity changed".into());
        }
        f(&owner)
    }

    /// Resolve and publish one projection while identity adoption is excluded.
    /// Publishers do only local OS work and must never call back into the core.
    #[cfg(any(windows, target_os = "android"))]
    pub fn with_shortcut_data<T>(&self, open_only: bool, limit: Option<u32>, publish: impl FnOnce(&str, Vec<hubchat_core::store::ShortcutContact>) -> Result<T, String>) -> Result<T, String> {
        let _pass = self.identity_gate.enter();
        let owner = self.engine().map(|e|e.me().address()).unwrap_or_default();
        let rows = if owner.is_empty() {
            vec![]
        } else {
            if self.store.meta("identity.address").map_err(|e|e.to_string())?.as_deref() != Some(owner.as_str()) {
                return Err("Identity changed".into());
            }
            // the chats and the list's feeds, by time (K20)
            self.store.shortcut_rows(open_only, limit, &owner).map_err(|e|e.to_string())?
        };
        publish(&owner, rows)
    }

    pub fn notify_settings(&self) -> NotifySettings {
        NotifySettings {
            enabled: self.host.notify_on.load(Ordering::Relaxed),
            preview: self.host.notify_text.load(Ordering::Relaxed),
            sound: self.host.notify_sound.load(Ordering::Relaxed),
            reactions: self.host.notify_reactions.load(Ordering::Relaxed),
        }
    }

    pub fn set_notify_settings(&self, n: NotifySettings) -> Result<(), String> {
        let v = |on: bool| if on { "on" } else { "off" };
        for (k, on) in [
            ("settings.notify", n.enabled),
            ("settings.notify_preview", n.preview),
            ("settings.notify_sound", n.sound),
            (hubchat_core::store::NOTIFY_REACTIONS_KEY, n.reactions),
        ] {
            self.store.set_meta(k, v(on)).map_err(|e| e.to_string())?;
        }
        let prev_enabled = self.host.notify_on.swap(n.enabled, Ordering::Relaxed);
        self.host.notify_text.store(n.preview, Ordering::Relaxed);
        self.host.notify_sound.store(n.sound, Ordering::Relaxed);
        let prev_reactions = self.host.notify_reactions.swap(n.reactions, Ordering::Relaxed);
        if (prev_enabled && prev_reactions) != (n.enabled && n.reactions) {
            // Re-sync Android UnifiedPush registration when effective reaction push changes.
            self.host.platform.refresh_push();
        }
        Ok(())
    }

    /// What the UI shows. True when it just came to the foreground.
    pub fn set_ui_state(&self, foreground: bool, chat: Option<String>) -> bool {
        let was = self.host.foreground.swap(foreground, Ordering::Relaxed);
        if let Ok(e) = self.engine() {
            let _guard = self.rt.enter();
            e.set_active_thread(if foreground { chat.as_deref() } else { None });
        }
        *self.host.open_chat.lock().unwrap() = chat;
        self.reconcile_background();
        foreground && !was
    }

    /// Serialize lifecycle decisions with overlapping wake checks. The last
    /// check restores suspension, unless the UI became visible meanwhile.
    pub fn reconcile_background(&self) {
        let checks = self.background_checks.lock().unwrap();
        let visible = self.platform().app_visible().unwrap_or_else(||self.host.foreground.load(Ordering::Relaxed));
        let coverage = self.platform().file_background_covered();
        let (suspended,files_paused)=background_policy(visible,coverage,self.platform().push_active(),*checks);
        if let Ok(e) = self.engine() {
            e.set_files_paused(files_paused);
            e.set_suspended(suspended);
        }
    }

    #[cfg(target_os = "android")]
    pub fn background_check(&'static self) -> BackgroundCheck {
        *self.background_checks.lock().unwrap() += 1;
        self.reconcile_background();
        BackgroundCheck(self)
    }

    /// Native Android lifecycle also drives this: JavaScript can be frozen
    /// before its visibility event runs when an activity goes into background.
    #[cfg(target_os = "android")]
    pub fn set_app_visible(&self, visible: bool) {
        self.host.foreground.store(visible, Ordering::Relaxed);
        self.refresh_file_lifetime();
        if !visible {
            // JavaScript may freeze before reporting inactive. Tell the hub
            // natively so its active lease does not defer the next push.
            if let Ok(e) = self.engine() {
                let _guard = self.rt.enter();
                e.set_active(false);
            }
        }
        self.reconcile_background();
    }

    pub fn file_admission(&'static self, needed:bool) -> FileAdmission {
        if needed {
            self.file_admissions.fetch_add(1,Ordering::SeqCst);
            self.refresh_file_lifetime();
        }
        FileAdmission(needed.then_some(self))
    }
    pub fn refresh_file_lifetime(&self) {
        if self.platform().file_background_covered().is_none() { return; }
        let _serial=self.file_lifetime.lock().unwrap();
        let wanted=self.file_admissions.load(Ordering::SeqCst)>0 || self.store.pending_file_work().unwrap_or(true);
        // Platform implementations queue this on their main thread; no callback
        // may re-enter Core before this call returns.
        self.platform().set_file_work(wanted);
    }
    #[cfg(target_os="android")]
    pub fn file_service_changed(&self) {
        self.reconcile_background();
        if let Some(app)=self.host.app.get() {
            let _=app.emit("hc",serde_json::json!({"type":"file_lifecycle"}));
        }
    }

    pub fn engine(&self) -> Result<Arc<Engine>, String> {
        self.engine
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no identity yet".to_string())
    }

    /// What other devices see this one called: the name set in Settings ›
    /// Devices, else the device's own.
    pub fn device_name(&self) -> String {
        self.store
            .meta("device.name")
            .ok()
            .flatten()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| self.host.platform.device_name())
    }

    /// Settings › Devices › Rename: kept, and sent with the next sync (a
    /// v2 hub shows it on the device list). Empty goes back to the device's own.
    pub fn set_device_name(&self, name: &str) -> Result<String, String> {
        let name = name.trim();
        if name.chars().count() > 64 {
            return Err("a device name has at most 64 characters".into());
        }
        self.store
            .set_meta("device.name", name)
            .map_err(|e| e.to_string())?;
        let now = self.device_name();
        if let Ok(e) = self.engine() {
            let (id, _) = e.device();
            e.set_device(&id, &now);
        }
        Ok(now)
    }

    pub fn has_identity(&self) -> bool {
        self.engine.lock().unwrap().is_some()
    }

    fn profile_from_store(&self, me: &Identity) -> Profile {
        let m = |k: &str| self.store.meta(k).ok().flatten().unwrap_or_default();
        Profile {
            kind: "person".into(),
            org_name: m("profile.name"),
            username: me.id().to_owned(),
            blurb: m("profile.about"),
        }
    }

    /// Read the key and start (start-up, and Try again on the lost-key
    /// screen); without one, note whether this device had an identity.
    pub fn load_key(&self) -> Result<(), String> {
        self.identity_load.run(|| self.has_identity(), || self.load_key_inner())
    }

    fn load_key_inner(&self) -> Result<bool, String> {
        // a running sign-out finishes itself; one that stopped partway is finished first; the
        // identity never starts again
        if self.signing_out_now.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(false);
        }
        if self.sign_out_pending() {
            let _ = self.finish_sign_out(crate::secrets::forget_identity);
            return Ok(false);
        }
        let unreadable = match crate::secrets::load_identity(&self.dir) {
            Loaded::Found(me) => {
                #[cfg(target_os = "linux")]
                if self.store_mismatch(&me)? {
                    return Ok(false);
                }
                return self.start_with(me).map(|_| true);
            }
            Loaded::Restored(me) => {
                #[cfg(target_os = "linux")]
                if self.store_mismatch(&me)? {
                    return Ok(false);
                }
                // the UI says so once (dismissed: key_restored_seen)
                self.store.set_meta("key.restored", "yes").map_err(|e| e.to_string())?;
                return self.start_with(me).map(|_| true);
            }
            Loaded::Missing => false,
            Loaded::Unreadable => true,
        };
        *self.key_lost.lock().unwrap() = self.had_identity().then(|| KeyLost {
            address: self.store.meta("identity.address").ok().flatten(),
            unreadable,
            found: None,
            signing_out: false,
        });
        self.host.platform.status("Set up Hubchat to connect");
        // Keep the lost-key UI available while a later cold attach retries the key.
        Ok(false)
    }

    fn start_with(&self, me: Identity) -> Result<(), String> {
        self.note_owner(&me);
        *self.key_lost.lock().unwrap() = None;
        self.start_engine(me)
    }

    pub fn key_lost(&self) -> Option<KeyLost> {
        self.key_lost.lock().unwrap().clone()
    }

    pub fn tokens_unreadable(&self) -> Option<String> {
        self.tokens_unreadable.lock().unwrap().clone()
    }

    /// Persist (`Some`) or remove (`None`) a per-hub access token, update the
    /// live engine immediately, and refresh Android UnifiedPush (P1).
    pub fn set_hub_token(&self, url: &str, token: Option<String>) -> Result<(), String> {
        let norm = hubchat_core::HubAddress::parse(url)
            .map_err(|e| e.to_string())?
            .to_string();
        crate::secrets::set_hub_token(&self.dir, &norm, token.as_deref())?;
        *self.tokens_unreadable.lock().unwrap() = None;
        if let Ok(e) = self.engine() {
            let _g = self.rt.enter();
            e.set_hub_token(&norm, token).map_err(|e| e.to_string())?;
        }
        self.platform().refresh_push();
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn store_mismatch(&self, me: &Identity) -> Result<bool, String> {
        let owner = self
            .store
            .meta("identity.address")
            .map_err(|e| e.to_string())?
            .filter(|a| !a.is_empty());
        if let Some(a) = owner {
            if a != me.address() {
                *self.key_lost.lock().unwrap() = Some(KeyLost {
                    address: Some(a),
                    unreadable: false,
                    found: Some(me.address()),
                    signing_out: false,
                });
                self.host.platform.status("Set up Hubchat to connect");
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[cfg(target_os = "linux")]
    fn mismatch_guard_error(&self, me: &Identity, brand_new: bool) -> Option<String> {
        let lost = self.key_lost.lock().unwrap().clone();
        let Some(KeyLost {
            address,
            found: Some(found),
            ..
        }) = lost
        else {
            return None;
        };
        let owner = address.as_deref();
        if brand_new || owner != Some(me.address().as_str()) {
            let who = owner.unwrap_or("the previous identity");
            return Some(format!(
                "This device's chats belong to {who}. Use {who}'s recovery words, link or key file, or choose Use {found} here."
            ));
        }
        None
    }

    #[cfg(target_os = "linux")]
    pub fn use_found_identity(&self, expected: &str) -> Result<(), String> {
        let mut stale = false;
        let res = self.identity_load.run(
            || false,
            || {
                if self.has_identity() {
                    return Err("this device already has an identity".into());
                }
                let saved_lost = self.key_lost.lock().unwrap().clone();
                if saved_lost.as_ref().and_then(|k| k.found.as_deref()) != Some(expected) {
                    stale = true;
                    return Ok(false);
                }
                match crate::secrets::load_identity(&self.dir) {
                    Loaded::Found(me) | Loaded::Restored(me) if me.address() == expected => {
                        // Bypass mismatch_guard_error ONLY for this verified `expected`
                        // identity, serialized inside `identity_load.run`.
                        *self.key_lost.lock().unwrap() = None;
                        if let Err(e) = self.adopt_identity_inner(me, false, &[]) {
                            if self.had_identity() {
                                *self.key_lost.lock().unwrap() = saved_lost;
                            }
                            return Err(e);
                        }
                        Ok(true)
                    }
                    _ => {
                        stale = true;
                        Ok(false)
                    }
                }
            },
        );
        if stale {
            let _ = self.load_key();
            return Err("The key store changed. Try again.".into());
        }
        res?;
        self.platform().refresh_push();
        Ok(())
    }

    /// The local data belongs to an identity: it ran here (device.id is made
    /// at its first start) or Hubchat noted whose it is.
    fn had_identity(&self) -> bool {
        let has = |k: &str| self.store.meta(k).ok().flatten().is_some_and(|v| !v.is_empty());
        has("device.id") || has("identity.address")
    }

    /// Note whose the local data is (lost-key screen; nothing inherits it).
    fn note_owner(&self, me: &Identity) {
        let a = me.address();
        if self.store.meta("identity.address").ok().flatten().as_deref() != Some(a.as_str()) {
            let _ = self.store.set_meta("identity.address", &a);
        }
    }

    /// Push cleanup must never prevent leaving or discarding an identity.
    fn forget_push(&self) {
        #[cfg(target_os = "android")]
        if self.platform().set_push(false, "").is_err() {
            keylog::note(&self.dir, "push cleanup failed while discarding the identity; continuing", &[Fact::PushCleanupFailed]);
        }
    }

    /// This device's data of an identity: the store's, and the notifications' pictures beside it.
    fn wipe_local(&self) -> hubchat_core::Result<()> {
        #[cfg(any(windows, target_os = "linux"))]
        crate::notice_avatar::drawn::forget(&self.dir);
        #[cfg(desktop)]
        crate::orgtree_invites::forget(&self.dir);
        self.store.wipe()
    }

    /// The lost-key screen's Start over: this device's local data and any
    /// trace of the old key go; the address keeps working on other devices.
    pub fn start_over(&self) -> Result<(), String> {
        if self.has_identity() {
            return Err("this device already has an identity".into());
        }
        if self.signing_out_now.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(STILL_SIGNING_OUT.into());
        }
        // The missing identity key prevents a signed hub unregister. Stop the
        // distributor locally; endpoint rejection or device revocation cleans
        // the hub registration when this device can no longer authenticate.
        self.forget_push();
        crate::secrets::forget_identity(&self.dir)?;
        let _ = crate::secrets::forget_hub_tokens(&self.dir);
        *self.tokens_unreadable.lock().unwrap() = None;
        self.wipe_local().map_err(|e| e.to_string())?;
        *self.key_lost.lock().unwrap() = None;
        keylog::note(&self.dir, "started over: the local data of the lost identity was removed", &[Fact::StartedOver]);
        Ok(())
    }

    /// Save a new or restored identity and start talking to the hubs.
    /// Leave the current identity on this device (switching to another):
    /// off the device lists of v2 hubs, connections stopped, key and local
    /// data forgotten. The address itself stays registered for its other
    /// devices.
    pub async fn leave_identity(&self) -> Result<(), String> {
        self.leave().await
    }

    /// Settings › Devices › Sign out of this device: as leaving for another
    /// identity (the hubs forget this device and its push first, while the
    /// key can still sign), then the welcome screen. Marked first, so a
    /// sign-out that stops partway is finished by a retry or the next start.
    /// The answer: the hubs that weren't told.
    pub async fn sign_out(&self) -> Result<Vec<String>, String> {
        let saved_key = |dir: &std::path::Path| match crate::secrets::load_identity(dir) {
            Loaded::Found(me) | Loaded::Restored(me) => Some(me),
            _ => None,
        };
        self.sign_out_with(crate::secrets::forget_identity, saved_key).await
    }

    /// `sign_out`, with the key forgotten by `forget` and, for a retry, read by `saved_key` (tests:
    /// never the real key store).
    pub(crate) async fn sign_out_with(
        &self,
        forget: impl FnOnce(&std::path::Path) -> Result<(), String>,
        saved_key: impl FnOnce(&std::path::Path) -> Option<Identity>,
    ) -> Result<Vec<String>, String> {
        // running, marked and taken in one step under the gate: a second sign-out finds it running,
        // and nothing takes, loads or starts over an identity until it ends (SigningOut)
        let (_running, taken) = {
            let _pass = self.identity_gate.enter();
            if self.signing_out_now.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Err(STILL_SIGNING_OUT.into());
            }
            let running = SigningOut(&self.signing_out_now);
            let mut slot = self.engine.lock().unwrap();
            if slot.is_some() {
                self.store.set_meta(SIGNING_OUT, "yes").map_err(|e| e.to_string())?;
            }
            (running, slot.take())
        };
        let missed = match taken {
            Some(e) => self.leave_engine(e, None).await,
            // a retry of one that stopped partway: the hubs it couldn't tell are asked again while the
            // key is still here; without it they are only named
            None if self.sign_out_pending() => {
                let mark = self.store.meta(SIGNING_OUT).ok().flatten().unwrap_or_default();
                let kept: Option<Vec<Unreached>> = serde_json::from_str(&mark).ok();
                let owner = self.store.meta("identity.address").ok().flatten();
                let device = self.store.meta("device.id").ok().flatten();
                match (saved_key(&self.dir).filter(|me| owner.as_deref() == Some(me.address().as_str())), device) {
                    (Some(me), Some(device)) => {
                        let profile = self.profile_from_store(&me);
                        let e = Engine::new(self.store.clone(), me, profile, self.host.clone());
                        if let crate::secrets::TokensLoaded::Found(tokens) = crate::secrets::load_hub_tokens(&self.dir) {
                            e.load_hub_tokens(tokens);
                        }
                        e.set_device(&device, &self.device_name());
                        let only = kept.map(|k| k.into_iter().map(|u| u.url).collect::<Vec<_>>());
                        self.tell_hubs(e, only).await
                    }
                    _ => kept.unwrap_or_else(unknown_hubs),
                }
            }
            None => return Err("no identity yet".into()),
        };
        let _ = self.store.set_meta(SIGNING_OUT, &mark_of(&missed));
        self.finish_sign_out(forget)?;
        Ok(missed.into_iter().map(|u| u.name).collect())
    }

    /// Before an identity is taken on this device: never while a sign-out runs, and a sign-out that
    /// stopped partway is finished first (its key and local data go). Otherwise its mark would stay,
    /// and the next start would finish it, removing the identity just taken. The answer is a claim on
    /// the same flag a sign-out holds, taken under the gate: the adopt keeps it for its whole save and
    /// start, so a Try again (or a second adopt) refuses until it ends, and the other way round.
    pub(crate) fn settle_sign_out(&self, forget: impl FnOnce(&std::path::Path) -> Result<(), String>) -> Result<SigningOut<'_>, String> {
        let claim = {
            let _pass = self.identity_gate.enter();
            if self.signing_out_now.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Err(STILL_SIGNING_OUT.into());
            }
            SigningOut(&self.signing_out_now)
        };
        if self.sign_out_pending() {
            self.finish_sign_out(forget)?;
        }
        Ok(claim)
    }

    pub(crate) fn sign_out_pending(&self) -> bool {
        self.store.meta(SIGNING_OUT).ok().flatten().is_some()
    }

    /// The end of a sign-out: key forgotten (`forget`), local data wiped (the
    /// mark with it). If either fails, the identity stays stopped and the
    /// screen offers to finish (a retry runs this again; so does the next start).
    pub(crate) fn finish_sign_out(&self, forget: impl FnOnce(&std::path::Path) -> Result<(), String>) -> Result<(), String> {
        let address = self.store.meta("identity.address").ok().flatten();
        self.clear_message_notifications();
        match forget(&self.dir).and_then(|_| {
            let _ = crate::secrets::forget_hub_tokens(&self.dir);
            *self.tokens_unreadable.lock().unwrap() = None;
            self.wipe_local().map_err(|e| e.to_string())
        }) {
            Ok(()) => {
                *self.key_lost.lock().unwrap() = None;
                keylog::note(&self.dir, "signed out of this device: key and local data forgotten", &[Fact::LeftIdentity]);
                self.host.platform.status("Signed out");
                Ok(())
            }
            Err(err) => {
                *self.key_lost.lock().unwrap() = Some(KeyLost { address, unreadable: false, found: None, signing_out: true });
                self.host.platform.status("Signing out didn't finish");
                Err(format!("Hubchat couldn't finish signing out: {err}"))
            }
        }
    }

    /// Message notifications of the chats about to go (Android's shade, Windows' toasts).
    fn clear_message_notifications(&self) {
        for c in self.store.chats().unwrap_or_default() {
            self.host.platform.clear_notification(&c.peer);
        }
        // feeds' notifications are keyed by the feed (K33)
        let me = self.store.meta("identity.address").ok().flatten().unwrap_or_default();
        for f in self.store.feeds(&me).unwrap_or_default() {
            self.host.platform.clear_notification(&f.key);
        }
    }

    async fn leave(&self) -> Result<(), String> {
        let taken = { let _pass = self.identity_gate.enter(); self.engine.lock().unwrap().take() };
        let Some(e) = taken else {
            return Ok(());
        };
        self.leave_engine(e, None).await;
        crate::secrets::forget_identity(&self.dir)?;
        let _ = crate::secrets::forget_hub_tokens(&self.dir);
        *self.tokens_unreadable.lock().unwrap() = None;
        self.wipe_local().map_err(|e| e.to_string())?;
        *self.key_lost.lock().unwrap() = None;
        keylog::note(&self.dir, "left this identity: key and local data forgotten", &[Fact::LeftIdentity]);
        self.host.platform.status("Switching identity");
        Ok(())
    }

    /// The hubs forget this device (push included) while the key can still
    /// sign, then the engine stops. The answer: the hubs that weren't told.
    async fn leave_engine(&self, e: Arc<Engine>, only: Option<Vec<String>>) -> Vec<Unreached> {
        self.forget_push();
        self.host.platform.shortcuts_changed();
        #[cfg(windows)]
        if let Some(app) = self.host.app.get() { crate::tray_recent::reset(app); }
        self.tell_hubs(e, only).await
    }

    /// `Engine::leave_hubs` within LEAVE_BUDGET, then the engine stops. Saved hubs that can't be read,
    /// or a task that fails, answer unknown_hubs: never "all told".
    async fn tell_hubs(&self, e: Arc<Engine>, only: Option<Vec<String>>) -> Vec<Unreached> {
        let e2 = e.clone();
        let told = self.rt.spawn(async move { e2.leave_hubs(only.as_deref(), LEAVE_BUDGET).await }).await;
        e.shutdown();
        match told {
            Ok(Ok(missed)) => missed,
            _ => unknown_hubs(),
        }
    }

    /// Take an identity on this device (new, recovery words, a link, a key
    /// QR or file) with the `meta` it brings (profile and the like). Local
    /// data that belongs to another identity goes first (user 2026-10-10:
    /// a new identity must never inherit the old one's chats and hubs).
    pub fn adopt_identity(&self, me: Identity, brand_new: bool, meta: &[(&str, &str)]) -> Result<(), String> {
        self.identity_load.run(|| false, || self.adopt_identity_inner(me, brand_new, meta).map(|_| true))?;
        self.platform().refresh_push();
        Ok(())
    }

    fn adopt_identity_inner(&self, me: Identity, brand_new: bool, meta: &[(&str, &str)]) -> Result<(), String> {
        if self.has_identity() {
            return Err("this device already has an identity".into());
        }
        #[cfg(target_os = "linux")]
        if let Some(err) = self.mismatch_guard_error(&me, brand_new) {
            return Err(err);
        }
        // a running sign-out refuses; one that stopped partway is finished before this key is saved;
        // the claim lasts until this adopt has saved and started (or failed)
        let _claim = self.settle_sign_out(crate::secrets::forget_identity)?;
        let owner = self.store.meta("identity.address").ok().flatten();
        if must_wipe(owner.as_deref(), self.had_identity(), &me.address(), brand_new) {
            self.forget_push();
            let _ = crate::secrets::forget_hub_tokens(&self.dir);
            *self.tokens_unreadable.lock().unwrap() = None;
            self.wipe_local().map_err(|e| e.to_string())?;
            keylog::note(&self.dir, "another identity's local data was removed before taking this one", &[Fact::OtherLocalDataRemoved]);
        }
        for (k, v) in meta {
            self.store.set_meta(k, v).map_err(|e| e.to_string())?;
        }
        crate::secrets::save_identity(&self.dir, &me)?;
        keylog::note(&self.dir, if brand_new { "key saved: a new identity" } else { "key saved: an identity brought to this device" }, &[if brand_new { Fact::KeySavedNew } else { Fact::KeySavedBrought }]);
        self.start_with(me)?;
        Ok(())
    }

    fn start_engine(&self, me: Identity) -> Result<(), String> {
        let profile = self.profile_from_store(&me);
        let engine = Engine::new(self.store.clone(), me, profile, self.host.clone());
        match crate::secrets::load_hub_tokens(&self.dir) {
            crate::secrets::TokensLoaded::Found(tokens) => {
                *self.tokens_unreadable.lock().unwrap() = None;
                engine.load_hub_tokens(tokens);
            }
            crate::secrets::TokensLoaded::Missing => {
                *self.tokens_unreadable.lock().unwrap() = None;
            }
            crate::secrets::TokensLoaded::Unreadable(why) => {
                *self.tokens_unreadable.lock().unwrap() = Some(why);
            }
        }
        // v2 hubs list each installation as a device: a stable id, a readable name.
        let device_id = match self.store.meta("device.id").ok().flatten() {
            Some(id) => id,
            None => {
                let id = format!(
                    "hc-{}",
                    &hubchat_core::engine::now().replace(|c: char| !c.is_ascii_digit(), "")[..14]
                );
                let id = format!("{id}-{:04x}", rand_u16());
                self.store
                    .set_meta("device.id", &id)
                    .map_err(|e| e.to_string())?;
                id
            }
        };
        engine.set_device(&device_id, &self.device_name());
        let read = self.store.meta("settings.read_receipts").ok().flatten();
        engine.set_read_receipts(read.as_deref() != Some("off"));
        let visible=self.platform().app_visible().unwrap_or_else(||self.host.foreground.load(Ordering::Relaxed));
        let (suspended,files_paused)=background_policy(visible,self.platform().file_background_covered(),self.platform().push_active(),0);
        engine.set_files_paused(files_paused);
        engine.set_suspended(suspended);
        {
            // start() spawns its tasks onto the core runtime.
            let _guard = self.rt.enter();
            engine.start().map_err(|e| e.to_string())?;
        }
        self.host
            .platform
            .status(&format!("Connected as {}", engine.me().address()));
        {
            let _pass = self.identity_gate.enter();
            *self.engine.lock().unwrap() = Some(engine);
        }
        self.host.platform.shortcuts_changed();
        #[cfg(windows)]
        if let Some(app) = self.host.app.get() { crate::tray_recent::changed(app); }
        self.refresh_file_lifetime();
        Ok(())
    }
}

fn rand_u16() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.finish() as u16
}



#[cfg(test)]
mod key_tests {
    use super::must_wipe;

    #[test]
    fn a_new_identity_never_inherits_another_identitys_local_data() {
        // nothing here yet: nothing to remove
        assert!(!must_wipe(None, false, "alex.111111", true));
        assert!(!must_wipe(None, false, "alex.111111", false));
        // the same identity coming back (relinked, recovery words): kept
        assert!(!must_wipe(Some("alex.111111"), true, "alex.111111", false));
        // another identity: removed, however it arrives
        assert!(must_wipe(Some("alex.111111"), true, "pat.222222", false));
        assert!(must_wipe(Some("alex.111111"), true, "pat.222222", true));
        // data whose owner wasn't noted (before 1.0.3): a brand-new identity
        // can't be its owner; one brought here may be, so it is kept
        assert!(must_wipe(None, true, "pat.222222", true));
        assert!(!must_wipe(None, true, "alex.111111", false));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_r5_core_tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use hubchat_core::store::{NewOutgoing, Store};
    use hubchat_core::Identity;

    use super::{Core, Platform, ShellHost};
    use crate::secrets::linux::{with_test_backend, MockKeyring, SecretServiceState};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct StubPlatform(PathBuf);
    impl Platform for StubPlatform {
        fn notify(&self, _: &str, _: &str, _: &str, _: bool) {}
        fn status(&self, _: &str) {}
        fn open_source(&self, s: &str) -> std::io::Result<std::fs::File> {
            std::fs::File::open(s)
        }
        fn download_dir(&self) -> PathBuf {
            self.0.join("downloads")
        }
    }

    fn make_core(label: &str) -> (Core, tokio::runtime::Runtime, PathBuf) {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hubchat-r5-core-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::open(&dir.join("hubchat.sqlite3")).unwrap());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let host = Arc::new(ShellHost {
            staging: dir.join("outbox"),
            app: OnceLock::new(),
            platform: Arc::new(StubPlatform(dir.clone())),
            foreground: AtomicBool::new(false),
            open_chat: Mutex::new(None),
            store: store.clone(),
            notify_on: AtomicBool::new(false),
            notify_text: AtomicBool::new(false),
            notify_sound: AtomicBool::new(false),
            notify_reactions: AtomicBool::new(false),
        });
        let core = Core {
            dir: dir.clone(),
            store,
            engine: Mutex::new(None),
            identity_gate: Default::default(),
            background_checks: Mutex::new(0),
            file_admissions: std::sync::atomic::AtomicUsize::new(0),
            file_lifetime: Mutex::new(()),
            rt: rt.handle().clone(),
            host,
            key_lost: Mutex::new(None),
            tokens_unreadable: Mutex::new(None),
            identity_load: Default::default(),
            signing_out_now: Default::default(),
        };
        (core, rt, dir)
    }

    fn seed_owner_data(store: &Store, owner: Option<&str>) {
        store.set_meta("device.id", "hc-test-dev").unwrap();
        if let Some(a) = owner {
            store.set_meta("identity.address", a).unwrap();
        }
        store.add_hub("http://127.0.0.1:9", "2026-11-22T00:00:00Z").unwrap();
        store.set_draft("peer.111111", "unsent draft").unwrap();
        store
            .queue_outgoing(
                &NewOutgoing {
                    id: "msg-1".into(),
                    peer: "peer.111111".into(),
                    body: "hello".into(),
                    kind: None,
                    reply_to: None,
                    attachments: vec![],
                },
                "2026-11-22T00:00:00Z",
            )
            .unwrap();
    }

    fn cleanup(core: Core, rt: tokio::runtime::Runtime, dir: PathBuf) {
        if let Ok(e) = core.engine() {
            e.shutdown();
        }
        drop(core);
        drop(rt);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r5_owner_a_found_b_sets_key_lost_found_without_starting_engine() {
        let (core, rt, dir) = make_core("mismatch");
        let a = Identity::generate("alice").unwrap();
        let b = Identity::generate("bob").unwrap();
        seed_owner_data(&core.store, Some(&a.address()));
        let kr = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr, || {
            crate::secrets::save_identity(&dir, &b).unwrap();
            core.load_key().unwrap();
        });
        assert!(!core.has_identity(), "must not start engine on owner mismatch");
        let lost = core.key_lost().expect("key_lost must be set");
        assert_eq!(lost.address.as_deref(), Some(a.address().as_str()));
        assert!(!lost.unreadable);
        assert_eq!(lost.found.as_deref(), Some(b.address().as_str()));
        assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1);
        cleanup(core, rt, dir);
    }

    #[test]
    fn r5_use_found_identity_rejects_stale_expected_without_wiping_a() {
        let (core, rt, dir) = make_core("stale");
        let a = Identity::generate("alice").unwrap();
        let b = Identity::generate("bob").unwrap();
        let c = Identity::generate("carol").unwrap();
        seed_owner_data(&core.store, Some(&a.address()));
        let kr = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr, || {
            crate::secrets::save_identity(&dir, &b).unwrap();
            core.load_key().unwrap();
            assert_eq!(core.key_lost().unwrap().found.as_deref(), Some(b.address().as_str()));
            // Key store changes to C before user confirms B.
            crate::secrets::save_identity(&dir, &c).unwrap();
            let err = core.use_found_identity(&b.address()).unwrap_err();
            assert_eq!(err, "The key store changed. Try again.");
        });
        assert!(!core.has_identity(), "must not start on stale expected");
        assert_eq!(core.store.meta("identity.address").unwrap().as_deref(), Some(a.address().as_str()));
        assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1, "A's messages preserved");
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"), "A's drafts preserved");
        assert_eq!(core.store.hubs().unwrap().len(), 1, "A's hubs preserved");
        assert_eq!(core.key_lost().unwrap().found.as_deref(), Some(c.address().as_str()), "key state reloaded to C");
        cleanup(core, rt, dir);
    }

    #[test]
    fn r5_use_found_identity_wipes_a_sets_owner_b_and_starts_engine() {
        let (core, rt, dir) = make_core("accept-found");
        let a = Identity::generate("alice").unwrap();
        let b = Identity::generate("bob").unwrap();
        seed_owner_data(&core.store, Some(&a.address()));
        let kr = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr, || {
            crate::secrets::save_identity(&dir, &b).unwrap();
            core.load_key().unwrap();
            core.use_found_identity(&b.address()).expect("use_found_identity should succeed");
        });
        assert!(core.has_identity(), "engine started");
        assert_eq!(core.engine().unwrap().me().address(), b.address());
        assert_eq!(core.store.meta("identity.address").unwrap().as_deref(), Some(b.address().as_str()));
        assert!(core.key_lost().is_none(), "key_lost cleared");
        assert!(core.store.chat("peer.111111", None, None, 10).unwrap().is_empty(), "A's chats wiped");
        assert!(core.store.draft("peer.111111").unwrap().is_none(), "A's drafts wiped");
        assert!(core.store.hubs().unwrap().is_empty(), "A's hubs wiped");
        cleanup(core, rt, dir);
    }

    #[test]
    fn r5_owner_none_or_matching_owner_starts_as_1_3_11() {
        // Legacy ownerless profile starts normally with found key.
        {
            let (core, rt, dir) = make_core("owner-none");
            let b = Identity::generate("bob").unwrap();
            seed_owner_data(&core.store, None);
            let kr = MockKeyring::new();
            with_test_backend(SecretServiceState::Absent, kr.clone(), || {
                crate::secrets::save_identity(&dir, &b).unwrap();
                core.load_key().unwrap();
            });
            assert_eq!(kr.calls(), 0, "file backend must be used when Secret Service is absent");
            assert!(dir.join("identity-store").join("identity.key").exists());
            assert!(core.has_identity());
            assert!(core.key_lost().is_none());
            assert_eq!(core.engine().unwrap().me().address(), b.address());
            assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1);
            cleanup(core, rt, dir);
        }

        // Matching owner starts normally and keeps chats.
        {
            let (core, rt, dir) = make_core("owner-match");
            let a = Identity::generate("alice").unwrap();
            seed_owner_data(&core.store, Some(&a.address()));
            let kr = MockKeyring::new();
            with_test_backend(SecretServiceState::Absent, kr.clone(), || {
                crate::secrets::save_identity(&dir, &a).unwrap();
                core.load_key().unwrap();
            });
            assert_eq!(kr.calls(), 0, "file backend must be used when Secret Service is absent");
            assert!(dir.join("identity-store").join("identity.key").exists());
            assert!(core.has_identity());
            assert!(core.key_lost().is_none());
            assert_eq!(core.engine().unwrap().me().address(), a.address());
            assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1);
            cleanup(core, rt, dir);
        }
    }

    #[test]
    fn r5_guard_refuses_create_in_mismatch_state_without_wiping() {
        let (core, rt, dir) = make_core("guard-create");
        let a = Identity::generate("alice").unwrap();
        let b = Identity::generate("bob").unwrap();
        let fresh = Identity::generate("charlie").unwrap();
        seed_owner_data(&core.store, Some(&a.address()));
        let expected_err = format!(
            "This device's chats belong to {}. Use {}'s recovery words, link or key file, or choose Use {} here.",
            a.address(),
            a.address(),
            b.address()
        );
        let kr = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr, || {
            crate::secrets::save_identity(&dir, &b).unwrap();
            core.load_key().unwrap();
            let err = core
                .adopt_identity(fresh, true, &[("profile.name", "New User")])
                .unwrap_err();
            assert_eq!(err, expected_err);
            let crate::secrets::Loaded::Found(still) = crate::secrets::load_identity(&dir) else {
                panic!("key store must still hold B");
            };
            assert_eq!(still.address(), b.address());
        });
        assert!(!core.has_identity(), "engine must not start");
        let lost = core.key_lost().expect("mismatch state must stay set");
        assert_eq!(lost.address.as_deref(), Some(a.address().as_str()));
        assert_eq!(lost.found.as_deref(), Some(b.address().as_str()));
        assert_eq!(core.store.meta("identity.address").unwrap().as_deref(), Some(a.address().as_str()));
        assert_eq!(core.store.meta("profile.name").unwrap(), None, "no meta write before guard");
        assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1, "A's chats preserved");
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"), "A's drafts preserved");
        assert_eq!(core.store.hubs().unwrap().len(), 1, "A's hubs preserved");
        cleanup(core, rt, dir);
    }

    #[test]
    fn r5_guard_refuses_non_owner_c_restore_in_mismatch_state_without_wiping_or_overwriting_b() {
        let (core, rt, dir) = make_core("guard-c");
        let a = Identity::generate("alice").unwrap();
        let b = Identity::generate("bob").unwrap();
        let c = Identity::generate("carol").unwrap();
        seed_owner_data(&core.store, Some(&a.address()));
        let expected_err = format!(
            "This device's chats belong to {}. Use {}'s recovery words, link or key file, or choose Use {} here.",
            a.address(),
            a.address(),
            b.address()
        );
        let kr = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr, || {
            crate::secrets::save_identity(&dir, &b).unwrap();
            core.load_key().unwrap();
            // Recovery words / key file / QR / link for C must be refused.
            let err_c = core
                .adopt_identity(c, false, &[("recovery.saved", "yes")])
                .unwrap_err();
            assert_eq!(err_c, expected_err);
            // Direct adopt_identity for B must also be refused (use_found_identity is the only path to B).
            let err_b = core
                .adopt_identity(b.clone(), false, &[("recovery.saved", "yes")])
                .unwrap_err();
            assert_eq!(err_b, expected_err);
            let crate::secrets::Loaded::Found(still) = crate::secrets::load_identity(&dir) else {
                panic!("key store must still hold B");
            };
            assert_eq!(still.address(), b.address());
        });
        assert!(!core.has_identity(), "engine must not start");
        let lost = core.key_lost().expect("mismatch state must stay set");
        assert_eq!(lost.address.as_deref(), Some(a.address().as_str()));
        assert_eq!(lost.found.as_deref(), Some(b.address().as_str()));
        assert_eq!(core.store.meta("identity.address").unwrap().as_deref(), Some(a.address().as_str()));
        assert_eq!(core.store.meta("recovery.saved").unwrap(), None, "no meta write before guard");
        assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1, "A's chats preserved");
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"), "A's drafts preserved");
        assert_eq!(core.store.hubs().unwrap().len(), 1, "A's hubs preserved");
        cleanup(core, rt, dir);
    }

    #[test]
    fn r5_guard_accepts_owner_a_restore_keeps_chats_and_replaces_b_with_a() {
        let (core, rt, dir) = make_core("guard-a");
        let a = Identity::generate("alice").unwrap();
        let b = Identity::generate("bob").unwrap();
        let c = Identity::generate("carol").unwrap();
        seed_owner_data(&core.store, Some(&a.address()));
        let kr = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr, || {
            crate::secrets::save_identity(&dir, &b).unwrap();
            core.load_key().unwrap();
            // A refused C attempt first must leave mismatch state healthy for A recovery.
            assert!(core.adopt_identity(c, false, &[]).is_err());
            core.adopt_identity(a.clone(), false, &[("recovery.saved", "yes")])
                .expect("restoring A in mismatch state must succeed");
            let crate::secrets::Loaded::Found(now) = crate::secrets::load_identity(&dir) else {
                panic!("key store must now hold A");
            };
            assert_eq!(now.address(), a.address());
        });
        assert!(core.has_identity(), "engine started as A");
        assert_eq!(core.engine().unwrap().me().address(), a.address());
        assert!(core.key_lost().is_none(), "key_lost cleared");
        assert_eq!(core.store.meta("identity.address").unwrap().as_deref(), Some(a.address().as_str()));
        assert_eq!(core.store.meta("recovery.saved").unwrap().as_deref(), Some("yes"));
        assert_eq!(core.store.chat("peer.111111", None, None, 10).unwrap().len(), 1, "A's chats kept");
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"), "A's drafts kept");
        assert_eq!(core.store.hubs().unwrap().len(), 1, "A's hubs kept");
        cleanup(core, rt, dir);

        // Outside mismatch state (key missing, found == None), adopting C still works as in 1.3.11.
        let (core2, rt2, dir2) = make_core("no-mismatch-c");
        let a2 = Identity::generate("alice").unwrap();
        let c2 = Identity::generate("carol").unwrap();
        seed_owner_data(&core2.store, Some(&a2.address()));
        let kr2 = MockKeyring::new();
        with_test_backend(SecretServiceState::Absent, kr2, || {
            core2.load_key().unwrap();
            assert!(core2.key_lost().unwrap().found.is_none());
            core2.adopt_identity(c2.clone(), false, &[]).expect("non-mismatch adopt C must succeed");
        });
        assert!(core2.has_identity());
        assert_eq!(core2.engine().unwrap().me().address(), c2.address());
        assert!(core2.store.chat("peer.111111", None, None, 10).unwrap().is_empty(), "non-mismatch must_wipe still wipes A");
        cleanup(core2, rt2, dir2);
    }
}

#[cfg(test)]
mod transfer_notice_tests {
    use super::{failure_notice, NotifySettings};
    use hubchat_core::store::TransferFailure;

    #[test]
    fn a_feeds_notice_names_the_feed_and_the_sender_and_a_burst_is_one_summary() {
        use super::feed_notice;
        assert_eq!(feed_notice("Shop app", "Pat", 1, "Ready to ship", true), ("Shop app · Pat".into(), "Ready to ship".into()));
        assert_eq!(feed_notice("#shop-app", "Pat", 1, "Ready to ship", false), ("#shop-app · Pat".into(), "New post".into()));
        assert_eq!(feed_notice("#shop-app", "Pat", 12, "x", true), ("#shop-app".into(), "12 new posts".into()), "K33");
    }

    #[test]
    fn a_feed_posts_failed_file_notice_names_the_feed_and_keeps_the_error_private() {
        use super::{feed_failure_notice, notify_now};
        let settings = NotifySettings { enabled: true, preview: true, sound: true, reactions: false };
        let n = TransferFailure {
            message_id: "c1".into(), peer: "#h/build".into(), episode: 0, attempts: 0,
            error: "secret local path".into(), download: false,
        };
        let (title, body, sound) = feed_failure_notice(settings, "Build updates", &n).unwrap();
        assert_eq!(title, "Build updates: file not sent");
        assert!(body.contains("feed") && !body.contains("secret") && sound);
        assert!(feed_failure_notice(notify_now(settings, true), "Build updates", &n).is_none(), "Do not disturb: nothing");
    }

    #[test]
    fn failure_notices_respect_settings_direction_and_privacy() {
        let settings = NotifySettings { enabled: true, preview: false, sound: true, reactions: false };
        let mut n = TransferFailure {
            message_id: "m".into(), peer: "peer".into(), episode: 0, attempts: 0,
            error: "secret local path and signed request URL".into(), download: false,
        };
        let upload = failure_notice(settings, "Pat", &n).unwrap();
        assert_eq!(upload.0, "Pat: file not sent");
        assert!(upload.1.contains("retry or remove"));
        assert!(!upload.1.contains("secret"));
        assert!(upload.2);
        let key = n.key();
        n.attempts = 1;
        assert!(!failure_notice(settings, "Pat", &n).unwrap().2);
        assert_eq!(n.key(), key);
        n.download = true;
        let download = failure_notice(settings, "Pat", &n).unwrap();
        assert_eq!(download.0, "Pat: download failed");
        assert!(download.1.contains("retry"));
        assert!(!download.1.contains("remove"));
        assert!(failure_notice(NotifySettings { enabled: false, ..settings }, "Pat", &n).is_none());
        assert!(!failure_notice(NotifySettings { sound: false, ..settings }, "Pat", &n).unwrap().2);
    }
}

#[cfg(test)]
mod do_not_disturb_tests {
    use super::{failure_notice, notify_now, NotifySettings};
    use hubchat_core::store::TransferFailure;

    /// On Do not disturb (user 2026-10-31 08:52Z): no notification and no
    /// sound, of a message or a failed file; the settings themselves stay.
    #[test]
    fn do_not_disturb_shows_no_notification_and_plays_no_sound() {
        let settings = NotifySettings { enabled: true, preview: true, sound: true, reactions: true };
        let now = notify_now(settings, true);
        assert_eq!((now.enabled, now.sound, now.preview, now.reactions), (false, false, true, false), "nothing shown or heard");
        let off = notify_now(settings, false);
        assert_eq!((off.enabled, off.sound, off.preview, off.reactions), (true, true, true, true), "otherwise the settings as they are");
        let n = TransferFailure {
            message_id: "m".into(), peer: "peer".into(), episode: 0, attempts: 0, error: String::new(), download: false,
        };
        assert!(failure_notice(notify_now(settings, true), "Pat", &n).is_none(), "a failed file: no notice either");
        assert!(failure_notice(notify_now(settings, false), "Pat", &n).is_some());
    }
}

/// Covers local preparation before a durable queued row exists.
pub struct FileAdmission(Option<&'static Core>);
impl Drop for FileAdmission {
    fn drop(&mut self) {
        if let Some(c)=self.0 {
            c.file_admissions.fetch_sub(1,Ordering::SeqCst);
            c.refresh_file_lifetime();
        }
    }
}
fn background_policy(visible:bool, coverage:Option<bool>, push:bool, checks:usize)->(bool,bool) {
    match coverage {
        Some(covered)=>(push&&!visible&&!covered&&checks==0,!visible&&!covered),
        None=>(push&&!visible&&checks==0,false),
    }
}
#[cfg(test)]
mod file_lifecycle_tests {
    use super::background_policy;
    #[test]
    fn background_checks_never_authorize_files_and_stay_connected_remains_covered() {
        for push in [false,true] {
            assert_eq!(background_policy(false,Some(true),push,0),(false,false));
            assert_eq!(background_policy(false,Some(false),push,0),(push,true));
            assert_eq!(background_policy(false,Some(false),push,1),(false,true));
            assert_eq!(background_policy(true,Some(false),push,0),(false,false));
        }
        assert_eq!(background_policy(false,None,false,0),(false,false));
    }
}

/// THE TRAY'S CHAT LIST FROZE HUBCHAT (measured 2026-11-26 from a hang dump of 1.4.0-alpha.3, docket
/// hubchat-freezes-about-half-the-time-when-a-conta): choosing a contact ran `tray_recent::open_chat`'s
/// identity section, whose window show queued `tray_recent::sync`; Tauri runs `run_on_main_thread` inline on
/// the main thread, so sync's own section waited on the lock its own thread held, forever.
#[cfg(all(test, windows))]
mod tray_identity_tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    use hubchat_core::engine::Engine;
    use hubchat_core::store::Store;
    use hubchat_core::Identity;

    use super::{Core, Platform, ShellHost};

    struct StubPlatform(PathBuf);
    impl Platform for StubPlatform {
        fn notify(&self, _: &str, _: &str, _: &str, _: bool) {}
        fn status(&self, _: &str) {}
        fn open_source(&self, s: &str) -> std::io::Result<std::fs::File> {
            std::fs::File::open(s)
        }
        fn download_dir(&self) -> PathBuf {
            self.0.join("downloads")
        }
    }

    /// A signed-in core whose engine is never started: no hub, no key store, no network. Leaked, so a test
    /// thread that hangs can be left behind while the test reports.
    fn signed_in(label: &str) -> &'static Core {
        let dir = std::env::temp_dir().join(format!("hubchat-tray-identity-{label}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::open(&dir.join("hubchat.sqlite3")).unwrap());
        let rt = Box::leak(Box::new(tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap()));
        let host = Arc::new(ShellHost {
            staging: dir.join("outbox"),
            app: OnceLock::new(),
            platform: Arc::new(StubPlatform(dir.clone())),
            foreground: AtomicBool::new(false),
            open_chat: Mutex::new(None),
            store: store.clone(),
            notify_on: AtomicBool::new(false),
            notify_text: AtomicBool::new(false),
            notify_sound: AtomicBool::new(false),
            notify_reactions: AtomicBool::new(false),
        });
        let core: &'static Core = Box::leak(Box::new(Core {
            dir,
            store,
            engine: Mutex::new(None),
            identity_gate: Default::default(),
            background_checks: Mutex::new(0),
            file_admissions: std::sync::atomic::AtomicUsize::new(0),
            file_lifetime: Mutex::new(()),
            rt: rt.handle().clone(),
            host,
            key_lost: Mutex::new(None),
            tokens_unreadable: Mutex::new(None),
            identity_load: Default::default(),
            signing_out_now: Default::default(),
        }));
        let me = Identity::generate("alice").unwrap();
        core.store.set_meta("identity.address", &me.address()).unwrap();
        let profile = core.profile_from_store(&me);
        *core.engine.lock().unwrap() = Some(Engine::new(core.store.clone(), me, profile, core.host.clone()));
        core
    }

    /// `f` on its own thread; None when it hasn't finished in 5 s (it hung)
    fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(f()); });
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    #[test]
    fn a_tray_section_entered_again_on_its_own_thread_finishes() {
        let core = signed_in("nested");
        let owner = core.engine().unwrap().me().address();
        let expected = owner.clone();
        // the chain the dump showed: open_chat's section -> show -> sync's section, plus sync's fallback read
        let done = within(move || core.tray_with_identity(Some(&owner), |outer| {
            let inner = core.tray_with_identity(None, |inner| Ok(inner.to_owned()))?;
            let engine = core.engine()?.me().address();
            Ok((outer.to_owned(), inner, engine))
        }));
        let (outer, inner, engine) = done.expect("a tray section inside another on the same thread hung").unwrap();
        assert_eq!((outer.as_str(), inner.as_str(), engine.as_str()), (expected.as_str(), expected.as_str(), expected.as_str()));
    }

    /// POSITIVE CONTROL: another thread still waits for a section to end (what keeps identity adoption and
    /// sign-out out of a tray read or action)
    #[test]
    fn another_thread_waits_for_a_tray_section_to_end() {
        let core = signed_in("exclusive");
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let first_done = Arc::new(AtomicBool::new(false));
        let flag = first_done.clone();
        let first = std::thread::spawn(move || core.tray_with_identity(None, |_| {
            entered_tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
            Ok(())
        }));
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("the first section started");
        let saw = within(move || core.tray_with_identity(None, |_| Ok(first_done.load(Ordering::SeqCst))))
            .expect("the second section ran once the first ended").unwrap();
        assert!(saw, "the second thread's section ran while the first was still inside its own");
        first.join().unwrap().unwrap();
    }
}

#[cfg(all(test, windows))]
mod sign_out_tests {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex, OnceLock};

    use hubchat_core::engine::{Engine, Unreached};
    use hubchat_core::store::Store;
    use hubchat_core::{HubAddress, Identity};

    use super::{Core, Platform, ShellHost, SIGNING_OUT, STILL_SIGNING_OUT};

    struct StubPlatform(PathBuf);
    impl Platform for StubPlatform {
        fn notify(&self, _: &str, _: &str, _: &str, _: bool) {}
        fn status(&self, _: &str) {}
        fn open_source(&self, s: &str) -> std::io::Result<std::fs::File> {
            std::fs::File::open(s)
        }
        fn download_dir(&self) -> PathBuf {
            self.0.join("downloads")
        }
    }

    /// A signed-in core whose engine is never started, with a draft: no key store (the test's `forget`
    /// stands in), no real hub.
    fn signed_in(label: &str) -> (Core, tokio::runtime::Runtime) {
        let dir = std::env::temp_dir().join(format!("hubchat-sign-out-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(Store::open(&dir.join("hubchat.sqlite3")).unwrap());
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let host = Arc::new(ShellHost {
            staging: dir.join("outbox"),
            app: OnceLock::new(),
            platform: Arc::new(StubPlatform(dir.clone())),
            foreground: AtomicBool::new(false),
            open_chat: Mutex::new(None),
            store: store.clone(),
            notify_on: AtomicBool::new(false),
            notify_text: AtomicBool::new(false),
            notify_sound: AtomicBool::new(false),
            notify_reactions: AtomicBool::new(false),
        });
        let core = Core {
            dir,
            store,
            engine: Mutex::new(None),
            identity_gate: Default::default(),
            background_checks: Mutex::new(0),
            file_admissions: std::sync::atomic::AtomicUsize::new(0),
            file_lifetime: Mutex::new(()),
            rt: rt.handle().clone(),
            host,
            key_lost: Mutex::new(None),
            tokens_unreadable: Mutex::new(None),
            identity_load: Default::default(),
            signing_out_now: Default::default(),
        };
        let me = Identity::generate("alice").unwrap();
        core.store.set_meta("identity.address", &me.address()).unwrap();
        core.store.set_meta("device.id", "hc-test-dev").unwrap();
        core.store.set_draft("peer.111111", "unsent draft").unwrap();
        let profile = core.profile_from_store(&me);
        *core.engine.lock().unwrap() = Some(Engine::new(core.store.clone(), me, profile, core.host.clone()));
        (core, rt)
    }

    /// A hub on loopback that answers 200 to everything and notes each request's method and path, and
    /// whether this device was already marked as signing out when it came.
    async fn fake_hub(store: Arc<Store>, order: Arc<Mutex<Vec<String>>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = HubAddress::parse(&format!("http://{}", l.local_addr().unwrap())).unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let (store, order) = (store.clone(), order.clone());
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut words = head.split(' ');
                    let method = words.next().unwrap_or("").to_string();
                    let path = words.next().unwrap_or("").split('?').next().unwrap_or("").to_string();
                    let marked = store.meta(SIGNING_OUT).ok().flatten().is_some();
                    let kind = if path.starts_with("/api/devices/") { "device".to_string() } else { path };
                    order.lock().unwrap().push(format!("{method} {kind} marked={marked}"));
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
                });
            }
        });
        url
    }

    #[test]
    fn the_hubs_are_told_while_marked_then_the_key_goes_then_the_data_and_the_welcome_screen_follows() {
        let order = Arc::new(Mutex::new(Vec::<String>::new()));
        let (core, rt) = signed_in("order");
        let hub = rt.block_on(fake_hub(core.store.clone(), order.clone()));
        core.store.add_hub(&hub, "t").unwrap();
        let log = order.clone();
        let missed = rt.block_on(core.sign_out_with(move |_| { log.lock().unwrap().push("forget key".into()); Ok(()) }, |_| None)).unwrap();
        assert!(missed.is_empty(), "{missed:?}");
        assert_eq!(*order.lock().unwrap(), ["DELETE /api/push marked=true", "DELETE device marked=true", "forget key"]);
        // nothing of the identity is left: the next start is the welcome screen, not the lost-key screen
        assert!(!core.has_identity() && !core.had_identity() && !core.sign_out_pending());
        assert!(core.key_lost().is_none());
        assert_eq!(core.store.draft("peer.111111").unwrap(), None);
        assert!(core.store.hubs().unwrap().is_empty());
        // nothing to sign out of a second time
        assert_eq!(rt.block_on(core.sign_out_with(|_| Ok(()), |_| None)).unwrap_err(), "no identity yet");
    }

    #[test]
    fn a_sign_out_that_stops_partway_stays_stopped_and_a_retry_finishes_it() {
        let (core, rt) = signed_in("partway");
        let err = rt.block_on(core.sign_out_with(|_| Err("the key store is locked".into()), |_| None)).unwrap_err();
        assert_eq!(err, "Hubchat couldn't finish signing out: the key store is locked");
        // stopped, marked, its data still here, and the screen offers to finish
        assert!(!core.has_identity() && core.sign_out_pending());
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"));
        let lost = serde_json::to_value(core.key_lost().unwrap()).unwrap();
        assert_eq!(lost["signing_out"], true, "{lost}");
        // a retry, with no engine, finishes it
        assert!(rt.block_on(core.sign_out_with(|_| Ok(()), |_| None)).unwrap().is_empty());
        assert!(!core.sign_out_pending() && !core.had_identity() && core.key_lost().is_none());
    }

    #[test]
    fn a_start_after_a_sign_out_that_stopped_partway_finishes_it_or_stays_stopped() {
        let (core, rt) = signed_in("restart");
        let _ = rt.block_on(core.sign_out_with(|_| Err("the key store is locked".into()), |_| None));
        assert!(core.sign_out_pending());
        // the next start (load_key's first step), with a key store that now answers
        core.finish_sign_out(|_| Ok(())).unwrap();
        assert!(!core.sign_out_pending() && !core.had_identity() && !core.has_identity() && core.key_lost().is_none());
        // and with one that still doesn't: stays stopped, and says so
        let (core, rt) = signed_in("restart-locked");
        let _ = rt.block_on(core.sign_out_with(|_| Err("locked".into()), |_| None));
        assert!(core.finish_sign_out(|_| Err("locked".into())).is_err());
        assert!(!core.has_identity() && core.sign_out_pending());
        assert_eq!(serde_json::to_value(core.key_lost().unwrap()).unwrap()["signing_out"], true);
    }

    /// A hub on loopback that notes each request (method, path kind), waits for a permit of `hold`, then
    /// answers `code` (read when the request comes).
    async fn held_hub(code: Arc<std::sync::atomic::AtomicU16>, hold: Arc<tokio::sync::Semaphore>, seen: Arc<Mutex<Vec<String>>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = HubAddress::parse(&format!("http://{}", l.local_addr().unwrap())).unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let (code, hold, seen) = (code.clone(), hold.clone(), seen.clone());
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut words = head.split(' ');
                    let method = words.next().unwrap_or("").to_string();
                    let path = words.next().unwrap_or("").split('?').next().unwrap_or("").to_string();
                    let kind = if path.starts_with("/api/devices/") { "device".to_string() } else { path };
                    seen.lock().unwrap().push(format!("{method} {kind}"));
                    drop(hold.acquire().await.unwrap());
                    let code = code.load(std::sync::atomic::Ordering::SeqCst);
                    let resp = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}");
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        url
    }

    fn open_hub() -> Arc<tokio::sync::Semaphore> {
        Arc::new(tokio::sync::Semaphore::new(1000))
    }

    fn me_of(core: &Core) -> Identity {
        core.engine.lock().unwrap().as_ref().unwrap().me().clone()
    }

    #[test]
    fn taking_an_identity_after_a_sign_out_that_stopped_partway_finishes_it_first() {
        // nothing stopped: nothing to finish, nothing removed
        let (core, _rt) = signed_in("settle-none");
        *core.engine.lock().unwrap() = None;
        core.settle_sign_out(|_| panic!("nothing to finish")).unwrap();
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"));
        // stopped at the key store, then the same address is linked back: the sign-out is finished
        // before its key is saved, so no mark is left for the next start to finish (it would remove
        // the identity just taken)
        let (core, rt) = signed_in("settle");
        let _ = rt.block_on(core.sign_out_with(|_| Err("the key store is locked".into()), |_| None));
        assert!(core.sign_out_pending());
        // the key store still refuses: the identity isn't taken, and it stays stopped
        assert_eq!(core.settle_sign_out(|_| Err("locked".into())).err().unwrap(), "Hubchat couldn't finish signing out: locked");
        assert!(core.sign_out_pending());
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"));
        core.settle_sign_out(|_| Ok(())).unwrap();
        assert!(!core.sign_out_pending() && !core.had_identity() && core.key_lost().is_none());
        assert_eq!(core.store.draft("peer.111111").unwrap(), None);
    }

    #[test]
    fn nothing_takes_loads_or_starts_over_an_identity_while_the_hubs_are_being_told() {
        let (core, rt) = signed_in("running");
        let (code, hold, seen) = (Arc::new(std::sync::atomic::AtomicU16::new(200)), Arc::new(tokio::sync::Semaphore::new(0)), Arc::new(Mutex::new(Vec::new())));
        let hub = rt.block_on(held_hub(code, hold.clone(), seen.clone()));
        core.store.add_hub(&hub, "t").unwrap();
        std::thread::scope(|scope| {
            let signing = scope.spawn(|| rt.block_on(core.sign_out_with(|_| Ok(()), |_| None)));
            let started = std::time::Instant::now();
            while seen.lock().unwrap().is_empty() {
                assert!(started.elapsed() < std::time::Duration::from_secs(10), "the hub was never asked");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            // the engine is taken, so this device has no identity now; still, nothing may take one,
            assert!(!core.has_identity());
            assert_eq!(core.settle_sign_out(|_| panic!("finished twice")).err().unwrap(), STILL_SIGNING_OUT);
            // a cold attach or Try again doesn't finish it a second time,
            assert_eq!(core.load_key_inner(), Ok(false));
            assert!(core.sign_out_pending());
            assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"));
            // Start over waits too, and so does a second sign-out
            assert_eq!(core.start_over().unwrap_err(), STILL_SIGNING_OUT);
            assert_eq!(rt.block_on(core.sign_out_with(|_| panic!("finished twice"), |_| None)).unwrap_err(), STILL_SIGNING_OUT);
            hold.add_permits(1000);
            assert!(signing.join().unwrap().unwrap().is_empty());
        });
        assert!(!core.sign_out_pending() && !core.had_identity() && core.key_lost().is_none());
        assert_eq!(core.store.draft("peer.111111").unwrap(), None);
        // it ended: taking an identity is allowed again
        core.settle_sign_out(|_| panic!("nothing to finish")).unwrap();
    }

    #[test]
    fn a_retry_asks_again_only_the_hubs_that_werent_told_while_the_key_is_here() {
        for key_kept in [true, false] {
            let (core, rt) = signed_in(if key_kept { "retry-key" } else { "retry-nokey" });
            let me = me_of(&core);
            let (home_seen, office_seen) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
            let office_code = Arc::new(std::sync::atomic::AtomicU16::new(500));
            let home = rt.block_on(held_hub(Arc::new(200.into()), open_hub(), home_seen.clone()));
            let office = rt.block_on(held_hub(office_code.clone(), open_hub(), office_seen.clone()));
            for (url, name) in [(&home, "home"), (&office, "office")] {
                core.store.add_hub(url, "t").unwrap();
                core.store.hub_ok(url, name, None, "t").unwrap();
            }
            // office refuses, then the key store refuses: stopped, and office is kept as not told
            let _ = rt.block_on(core.sign_out_with(|_| Err("the key store is locked".into()), |_| None)).unwrap_err();
            assert_eq!((home_seen.lock().unwrap().len(), office_seen.lock().unwrap().len()), (2, 2));
            let kept: Vec<Unreached> = serde_json::from_str(&core.store.meta(SIGNING_OUT).unwrap().unwrap()).unwrap();
            assert_eq!(kept, vec![Unreached { url: office.clone(), name: "office".into() }]);
            office_code.store(200, std::sync::atomic::Ordering::SeqCst);
            let missed = rt.block_on(core.sign_out_with(|_| Ok(()), move |_| key_kept.then_some(me))).unwrap();
            if key_kept {
                // office is asked again and answers; home, already told, isn't asked again
                assert!(missed.is_empty(), "{missed:?}");
                assert_eq!((home_seen.lock().unwrap().len(), office_seen.lock().unwrap().len()), (2, 4));
            } else {
                // without the key nobody can be asked: office is named again
                assert_eq!(missed, ["office"]);
                assert_eq!((home_seen.lock().unwrap().len(), office_seen.lock().unwrap().len()), (2, 2));
            }
            assert!(!core.sign_out_pending() && !core.had_identity());
        }
    }

    #[test]
    fn when_nobody_knows_which_hubs_were_told_it_never_reads_as_all_told() {
        // the saved hubs couldn't be read, or the hub task failed: the answer is an unnamed hub
        // (signOut.ts unreachedText), and the mark asks every hub again at a retry
        assert_eq!(super::mark_of(&super::unknown_hubs()), "yes");
        let (core, rt) = signed_in("unknown");
        let _ = rt.block_on(core.sign_out_with(|_| Err("locked".into()), |_| None));
        core.store.set_meta(SIGNING_OUT, "yes").unwrap();
        assert_eq!(rt.block_on(core.sign_out_with(|_| Ok(()), |_| None)).unwrap(), [""]);
    }

    #[test]
    fn an_adopt_and_a_try_again_never_interleave() {
        // after a partway stop, an adopt (a background link completing, say) holds its claim from the
        // settle through saving and starting; a Try again meanwhile refuses and changes nothing
        let (core, rt) = signed_in("adopt-vs-retry");
        *core.engine.lock().unwrap() = None;
        let claim = core.settle_sign_out(|_| panic!("nothing to finish")).unwrap();
        // the stopped sign-out's mark, as a Try again would find it while the adopt runs
        core.store.set_meta(SIGNING_OUT, "yes").unwrap();
        assert_eq!(rt.block_on(core.sign_out_with(|_| panic!("deleted the new key"), |_| None)).unwrap_err(), STILL_SIGNING_OUT);
        assert_eq!(core.settle_sign_out(|_| panic!("second adopt")).err().unwrap(), STILL_SIGNING_OUT);
        assert_eq!(core.store.meta(SIGNING_OUT).unwrap().as_deref(), Some("yes"));
        assert_eq!(core.store.draft("peer.111111").unwrap().as_deref(), Some("unsent draft"));
        drop(claim);
        // the adopt ended: a Try again runs again
        assert!(rt.block_on(core.sign_out_with(|_| Ok(()), |_| None)).is_ok());
        assert!(!core.sign_out_pending());
    }
}

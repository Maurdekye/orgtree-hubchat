//! Tauri commands: the UI's whole API. Every hub call runs on the core's
//! runtime; the UI listens to `hc` events and re-reads what changed.

use std::future::Future;
use std::time::Duration;

use hubchat_core::engine::{Engine, HubStatus};
use hubchat_core::hub::Health;
use hubchat_core::store::{ChatSummary, Contact, Message, NewOutgoing};
use hubchat_core::{recovery, HubAddress, Identity};
use serde::Serialize;

use crate::core::{self, Core};

type R<T> = Result<T, String>;

/// An error as the text the UI shows. Verbose logging records that a command
/// was refused and, for a core error, its kind (hubchat_core::diag::err_kind);
/// the text itself is never logged.
fn s<E: std::fmt::Display + 'static>(e: E) -> String {
    if hubchat_core::diag::verbose() {
        match (&e as &dyn std::any::Any).downcast_ref::<hubchat_core::Error>() {
            Some(err) => tracing::info!(target: "cmd", "refused: {}", hubchat_core::diag::err_kind(err)),
            None => tracing::info!(target: "cmd", "refused"),
        }
    }
    e.to_string()
}

/// Run a future on the core runtime (where the engine's tasks live).
pub(crate) async fn on_core<T, F>(f: F) -> R<T>
where
    T: Send + 'static,
    F: Future<Output = R<T>> + Send + 'static,
{
    // each piece of UI work is one `ui` request in the log
    let f = tracing::Instrument::instrument(f, hubchat_core::diag::request("ui"));
    core::get()?.rt.spawn(f).await.map_err(s)?
}

fn engine() -> R<std::sync::Arc<Engine>> {
    core::get()?.engine()
}

// ------------------------------------------------------------------ state

#[derive(Serialize)]
pub struct Me {
    id: String,
    address: String,
    name: String,
    about: String,
    picture: Option<hubchat_core::pictures::PictureMeta>,
}

#[derive(Serialize)]
pub struct State {
    me: Option<Me>,
    recovery_saved: bool,
    read_receipts: bool,
    /// Our status (hub feature `status`): auto, online, busy or dnd, the
    /// same on all our devices.
    status: String,
    /// The language we read in (Mail hub 2.4.0 translation), "" for none:
    /// the same on all our devices.
    language: String,
    notifications: core::NotifySettings,
    /// Android (design D6): stay connected (true) or check about every 15
    /// minutes (false); null on desktop.
    stay_connected: Option<bool>,
    push: Option<core::PushState>,
    file_background_hint: Option<String>,
    hubs: Vec<HubStatus>,
    platform: &'static str,
    os: &'static str,
    /// What other devices see this one called (linking uses it as is).
    device_name: String,
    /// The phone's maker on Android ("samsung": Settings › Notifications
    /// explains how to hide only the background notification); empty elsewhere.
    device_maker: String,
    /// This device had an identity but its key is gone (the lost-key screen).
    key_lost: Option<core::KeyLost>,
    /// The key was restored from Hubchat's backup; say so once.
    key_restored: bool,
    /// Linux only: where this session keeps the identity key ("keyring" or "file").
    #[serde(skip_serializing_if = "Option::is_none")]
    key_storage: Option<&'static str>,
    /// Set when the per-hub access token store could not be opened/decoded at startup.
    #[serde(skip_serializing_if = "Option::is_none")]
    tokens_unreadable: Option<String>,
}

fn meta(c: &Core, k: &str) -> String {
    c.store.meta(k).ok().flatten().unwrap_or_default()
}

#[tauri::command]
pub fn hc_state() -> R<State> {
    let c = core::get()?;
    let engine = c.engine().ok();
    Ok(State {
        me: engine.as_ref().map(|e| Me {
            id: e.me().id().into(),
            address: e.me().address(),
            name: meta(c, "profile.name"),
            about: meta(c, "profile.about"),
            picture: c.store.picture_meta(&e.me().address()).ok().flatten(),
        }),
        recovery_saved: meta(c, "recovery.saved") == "yes",
        read_receipts: meta(c, "settings.read_receipts") != "off",
        status: hubchat_core::engine::chosen_status(&c.store),
        language: hubchat_core::engine::chosen_language(&c.store),
        notifications: c.notify_settings(),
        stay_connected: c.platform().stay_connected(),
        push: c.platform().push_state(),
        file_background_hint: c.platform().file_background_hint(),
        device_name: c.device_name(),
        device_maker: c.platform().device_maker(),
        hubs: engine.map(|e| e.hub_statuses()).unwrap_or_default(),
        key_lost: c.key_lost(),
        key_restored: meta(c, "key.restored") == "yes",
        #[cfg(target_os = "linux")]
        key_storage: Some(crate::secrets::linux_key_storage()),
        #[cfg(not(target_os = "linux"))]
        key_storage: None,
        tokens_unreadable: c.tokens_unreadable(),
        platform: if cfg!(target_os = "android") {
            "android"
        } else {
            "desktop"
        },
        os: std::env::consts::OS,
    })
}

#[tauri::command]
pub fn hc_ui_state(foreground: bool, chat: Option<String>) -> R<()> {
    let c = core::get()?;
    let came_forward = c.set_ui_state(foreground, chat);
    // back on screen: look for messages this device lacks (docket
    // hubchat-reliably-fetch-dm-history-from-every-con)
    if came_forward {
        if let Ok(e) = c.engine() {
            e.fill_now();
        }
    }
    // Android checking every 15 minutes: the process may have been frozen
    // since it was last on screen, so connect afresh once it is back (D6)
    if came_forward && c.platform().stay_connected() == Some(false) {
        if let Ok(e) = c.engine() {
            e.kick();
        }
    }
    Ok(())
}

// --------------------------------------------------------------- identity

#[derive(Serialize)]
pub struct IdCheck {
    ok: bool,
    error: Option<String>,
    /// What the address will look like (the tag is a placeholder until the
    /// key exists).
    max_len: usize,
}

#[tauri::command]
pub fn hc_check_id(id: String) -> IdCheck {
    let r = hubchat_core::identity::validate_id(&id);
    IdCheck {
        ok: r.is_ok(),
        error: r.err().map(s),
        max_len: recovery::MAX_ID_LEN,
    }
}

#[tauri::command]
pub fn hc_create_identity(id: String, name: String) -> R<String> {
    let c = core::get()?;
    let me = Identity::generate(&id).map_err(s)?;
    let address = me.address();
    c.adopt_identity(me, true, &[("profile.name", name.trim())])?;
    Ok(address)
}

#[tauri::command]
pub fn hc_restore_words(words: String) -> R<String> {
    let c = core::get()?;
    let me = recovery::from_words(&words).map_err(s)?;
    let address = me.address();
    c.adopt_identity(me, false, &[("recovery.saved", "yes")])?;
    Ok(address)
}

/// The lost-key screen: try the key store again (it may not have answered).
#[tauri::command]
pub fn hc_retry_key() -> R<()> {
    core::get()?.load_key()
}

/// The lost-key screen: remove this device's local data and start afresh.
#[tauri::command]
pub fn hc_start_over() -> R<()> {
    core::get()?.start_over()
}

/// Settings › Devices › Sign out of this device: off the hubs' device lists
/// (push included), then key and local data forgotten; the welcome screen.
/// The answer: the hubs that couldn't be told, by name. Again after a
/// sign-out that stopped partway: it finishes.
#[tauri::command]
pub async fn hc_sign_out() -> R<Vec<String>> {
    core::get()?.sign_out().await
}

/// The lost-key screen (Linux): adopt the identity currently in this session's
/// key store after confirming the store still holds `expected`.
#[tauri::command]
pub fn hc_use_found_identity(expected: String) -> R<()> {
    #[cfg(target_os = "linux")]
    {
        core::get()?.use_found_identity(&expected)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = expected;
        Err("only available on Linux".into())
    }
}

/// The notice that the key was restored from Hubchat's backup was seen.
#[tauri::command]
pub fn hc_key_restored_seen() -> R<()> {
    core::get()?.store.set_meta("key.restored", "seen").map_err(s)
}

#[tauri::command]
pub fn hc_recovery_words() -> R<Vec<String>> {
    recovery::to_words(engine()?.me()).map_err(s)
}

#[tauri::command]
pub fn hc_recovery_saved() -> R<()> {
    core::get()?
        .store
        .set_meta("recovery.saved", "yes")
        .map_err(s)
}

#[tauri::command]
pub async fn hc_set_profile(name: String, about: String) -> R<()> {
    let c = core::get()?;
    c.store.set_meta("profile.name", name.trim()).map_err(s)?;
    c.store.set_meta("profile.about", about.trim()).map_err(s)?;
    let e = engine()?;
    on_core(async move { e.set_profile(name.trim(), about.trim()).await.map_err(s) }).await
}

#[tauri::command]
pub async fn hc_picture(peer:String) -> R<Option<hubchat_core::pictures::PictureRecord>> {
    let e=engine()?;
    on_core(async move { e.picture(&peer).await.map_err(s) }).await
}

static PICTURE_DECODE:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(1);

#[tauri::command]
pub async fn hc_picture_preview(data:String) -> R<hubchat_core::picture_image::Preview> {
    // Decode off the UI/core runtime. A small semaphore bounds simultaneous
    // untrusted image allocations on mobile as well as desktop.
    let permit=PICTURE_DECODE.acquire().await.map_err(s)?;
    let result=tauri::async_runtime::spawn_blocking(move || {
        // Cancellation does not stop blocking decoding. Keep its slot until exit.
        let _permit=permit;
        let bytes=hubchat_core::picture_image::decode_input(&data).map_err(s)?;
        hubchat_core::picture_image::preview(&bytes).map_err(s)
    }).await.map_err(s)?;
    result
}

#[tauri::command]
pub async fn hc_set_picture(owner:String,data:Option<String>,crop:Option<hubchat_core::picture_image::Crop>) -> R<hubchat_core::pictures::PictureRecord> {
    let e=engine()?;
    let permit=PICTURE_DECODE.acquire().await.map_err(s)?;
    let result=tauri::async_runtime::spawn_blocking(move || {
        let _permit=permit;
        let normalized=data.map(|data| {
            let bytes=hubchat_core::picture_image::decode_input(&data).map_err(s)?;
            hubchat_core::picture_image::normalize(&bytes,crop.unwrap_or_default()).map_err(s)
        }).transpose()?;
        e.edit_picture(&owner,normalized).map_err(s)
    }).await.map_err(s)?;
    result
}

/// Settings › Notifications: notify at all, show the message text, sound, reactions.
#[tauri::command]
pub fn hc_set_notifications(app: tauri::AppHandle, enabled: bool, preview: bool, sound: bool, reactions: Option<bool>) -> R<()> {
    core::get()?.set_notify_settings(core::NotifySettings {
        enabled,
        preview,
        sound,
        reactions: reactions.unwrap_or(false),
    })?;
    // the tray's Notifications submenu shows the same switches
    #[cfg(desktop)]
    crate::tray::notifications_changed(&app);
    #[cfg(not(desktop))]
    let _ = app;
    Ok(())
}

/// Add or remove an emoji reaction on one message (Mail hub 2.9.0 `reactions`).
#[tauri::command]
pub fn hc_react(id: String, emoji: String, op: String) -> R<()> {
    engine()?.react(&id, &emoji, &op).map_err(s)
}

/// Android (design D6): stay connected, or check about every 15 minutes.
#[tauri::command]
pub fn hc_set_stay_connected(on: bool) -> R<()> {
    let c = core::get()?;
    c.platform().set_stay_connected(on)?;
    if let (true, Ok(e)) = (on, c.engine()) {
        // the new ongoing notification starts at "Connecting…"
        c.platform()
            .status(&format!("Connected as {}", e.me().address()));
    }
    Ok(())
}

#[tauri::command]
pub fn hc_set_push(on: bool, distributor: String) -> R<()> {
    core::get()?.platform().set_push(on, &distributor)
}

/// Whether this device is in use (focused or on screen, touched in the last
/// few minutes): while it is, our other devices don't notify (user 23:50Z).
#[tauri::command]
pub fn hc_set_active(on: bool) -> R<()> {
    let c = core::get()?;
    if let Ok(e) = c.engine() {
        let _g = c.rt.enter();
        e.set_active(on);
    }
    Ok(())
}

/// The composer: our user edited the draft for `peer` (`on`), or stopped
/// writing to it (sent, cleared, chat left, app in the background). While
/// they write, the core sends typing heartbeats, never the draft.
#[tauri::command]
pub fn hc_composing(peer: String, on: bool) -> R<()> {
    let c = core::get()?;
    if let Ok(e) = c.engine() {
        let _g = c.rt.enter();
        e.composing(&peer, on);
    }
    Ok(())
}

/// Settings › Devices: rename this device; returns the name it now has.
#[tauri::command]
pub fn hc_set_device_name(name: String) -> R<String> {
    core::get()?.set_device_name(&name)
}

/// Block (`on`) or unblock a contact (Mail hub 2.6.0): owed to every hub,
/// shown at once, told to each connected hub that can keep it.
#[tauri::command]
pub fn hc_set_blocked(address: String, on: bool) -> R<()> {
    engine()?.set_blocked(&address, on).map_err(s)
}

/// Settings › Blocked contacts: whom we block, over every hub.
#[tauri::command]
pub fn hc_blocked() -> R<Vec<String>> {
    engine()?.blocked().map_err(s)
}

/// Settings: the hubs where our own address is in lockdown (Mail hub 2.6.0).
#[tauri::command]
pub fn hc_own_lockdown() -> R<Vec<String>> {
    engine()?.own_lockdown().map_err(s)
}

/// Your status, picked on your avatar: kept, and told to your hubs.
#[tauri::command]
pub fn hc_set_status(status: String) -> R<()> {
    engine()?.set_status(&status).map_err(s)
}

/// The language you read in (Settings › Profile), "" for none: kept, and
/// told to your hubs that translate.
#[tauri::command]
pub fn hc_set_language(language: String) -> R<()> {
    engine()?.set_language(language.trim()).map_err(s)
}

#[tauri::command]
pub fn hc_set_read_receipts(on: bool) -> R<()> {
    let c = core::get()?;
    c.store
        .set_meta("settings.read_receipts", if on { "on" } else { "off" })
        .map_err(s)?;
    if let Ok(e) = c.engine() {
        e.set_read_receipts(on);
    }
    Ok(())
}

// ------------------------------------------------------------------- hubs

#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Probe {
    Connected {
        url: String,
        name: String,
        max_attachment_bytes: u64,
        features: Vec<String>,
        version: Option<String>,
        /// How many addresses it holds (to tell one hub under two names).
        orgs: Option<u64>,
        /// Found by trying a bare host's known ports ("Found X on port N").
        discovered: bool,
        /// Mail hub 2.10.0 (`secure_hubs`): whether access tokens are required.
        secure: bool,
        /// Mail hub 2.10.0 (`secure_hubs`): stable hub UUID.
        #[serde(skip_serializing_if = "Option::is_none")]
        hub_id: Option<String>,
        /// Mail hub 2.10.0 (`secure_hubs`): validity echo when `X-Hub-Token` was sent.
        #[serde(skip_serializing_if = "Option::is_none")]
        token: Option<hubchat_core::hub::TokenProbe>,
    },
    Unreachable {
        url: String,
        error: String,
    },
    NotAHub {
        url: String,
        error: String,
    },
    Invalid {
        error: String,
    },
}

/// Check an address before adding it (onboarding and Settings › Hubs).
#[tauri::command]
pub async fn hc_probe_hub(input: String) -> R<Probe> {
    let cands = match HubAddress::candidates(&input) {
        Ok(c) => c,
        Err(e) => return Ok(Probe::Invalid { error: s(e) }),
    };
    if cands.len() == 1 {
        return on_core(async move { Ok(probe(&input, None, Duration::from_secs(30)).await) }).await;
    }
    // a bare host: the hub's known ports and https, all at once, the main
    // port preferred (user 23:46Z: no port to type)
    let urls: Vec<String> = cands.iter().map(|a| a.to_string()).collect();
    on_core(async move {
        let mut p = probe_first(urls, None, Duration::from_secs(10)).await;
        match &mut p {
            Probe::Connected { discovered, .. } => *discovered = true,
            Probe::Unreachable { error, .. } | Probe::NotAHub { error, .. } => {
                *error = format!("no mail hub answered on port 7370, 7378 or 7371, or over https; on 7370: {error}")
            }
            Probe::Invalid { .. } => {}
        }
        Ok(p)
    })
    .await
}

/// A link's hub under each address the link names, the likeliest first
/// (coordinator 20:28Z): the likeliest that answers as the hub the link
/// names wins; when none does, the first address's failure. All are tried
/// at once, 5 s each at most.
#[tauri::command]
pub async fn hc_probe_link_hubs(hubs: Vec<String>, name: Option<String>) -> R<Probe> {
    if hubs.is_empty() {
        return Ok(Probe::Invalid {
            error: "the link names no hub".into(),
        });
    }
    on_core(async move { Ok(probe_first(hubs, name, Duration::from_secs(5)).await) }).await
}

/// How long a likelier address may still answer once a less likely one has.
const GRACE: Duration = Duration::from_millis(750);

/// `hubs` tried at once, `limit` each: the likeliest that answers (as
/// `name`, when given), else the first's failure. Once one answers, the
/// likelier ones still pending get `GRACE` and no more, so an address that a
/// firewall silently drops cannot hold the result for the whole `limit`.
pub(crate) async fn probe_first(hubs: Vec<String>, name: Option<String>, limit: Duration) -> Probe {
    probe_first_inner(hubs, name, limit, discovery_context(None)).await
}

/// Received-link probes retain both their hub generation and listener attempt.
pub(crate) async fn probe_first_for(hubs: Vec<String>, name: Option<String>, limit: Duration,
    reception: hubchat_core::link::Reception) -> Probe {
    probe_first_inner(hubs, name, limit, discovery_context(Some(reception))).await
}

async fn probe_first_inner(hubs: Vec<String>, name: Option<String>, limit: Duration,
    requests: R<hubchat_core::link::Discovery>) -> Probe {
    let requests = match requests { Ok(requests) => requests, Err(error) => return Probe::Invalid { error } };
    {
        let mut set = tokio::task::JoinSet::new();
        for (i, h) in hubs.iter().cloned().enumerate() {
            let name = name.clone();
            let requests = requests.clone();
            set.spawn(async move { (i, probe_request(&h, name.as_deref(), limit, requests).await) });
        }
        let mut done: Vec<Option<Probe>> = hubs.iter().map(|_| None).collect();
        let connected = |p: &Option<Probe>| matches!(p, Some(Probe::Connected { .. }));
        let mut deadline = None;
        loop {
            let next = match deadline {
                Some(d) => match tokio::time::timeout_at(d, set.join_next()).await {
                    Ok(r) => r,
                    Err(_) => break,
                },
                None => set.join_next().await,
            };
            let Some(r) = next else { break };
            let Ok((i, p)) = r else { continue };
            done[i] = Some(p);
            // the first that answered, once every likelier one has failed
            let w = done.iter().take_while(|p| p.is_some()).position(connected);
            if let Some(w) = w {
                set.abort_all();
                return done[w].take().expect("answered");
            }
            if deadline.is_none() && done.iter().any(connected) {
                deadline = Some(tokio::time::Instant::now() + GRACE);
            }
        }
        set.abort_all();
        if let Some(w) = done.iter().position(connected) {
            return done[w].take().expect("answered");
        }
        done.into_iter()
            .next()
            .flatten()
            .unwrap_or(Probe::Invalid {
                error: "no address answered".into(),
            })
    }
}

/// /healthz at `input` within `limit`; `name`: the hub that must answer.
async fn probe(input: &str, name: Option<&str>, limit: Duration) -> Probe {
    probe_inner(input, name, limit, None).await
}

async fn probe_inner(input: &str, name: Option<&str>, limit: Duration,
    reception: Option<hubchat_core::link::Reception>) -> Probe {
    let requests = match discovery_context(reception) {
        Ok(requests) => requests,
        Err(error) => return Probe::Invalid { error },
    };
    probe_request(input, name, limit, requests).await
}

async fn local_network_blocked_for(url: &str) -> bool {
    let Ok(c) = core::get() else {
        return false;
    };
    let p = c.platform();
    // Android 17 Local Network Protection exempts TRANSPORT_VPN traffic:
    // only fast-fail when permission is blocked AND no VPN is active, so
    // custom WireGuard/corporate VPNs routing 10/8 or 192.168/16 still probe.
    if !p.local_network_permission().is_blocked() || p.vpn_active() == Some(true) {
        return false;
    }
    hubchat_core::local_net::is_local_network_target(url).await
}

async fn probe_request(input: &str, name: Option<&str>, limit: Duration,
    requests: hubchat_core::link::Discovery) -> Probe {
    let addr = match HubAddress::parse(input) {
        Ok(a) => a,
        Err(e) => return Probe::Invalid { error: s(e) },
    };
    let url = addr.to_string();
    if local_network_blocked_for(&url).await {
        return Probe::Unreachable {
            url,
            error: "local network access is off".into(),
        };
    }
    let r: Result<Result<Health, _>, _> = tokio::time::timeout(limit, requests.health(addr)).await;
    match r {
        Err(_) => Probe::Unreachable {
            url,
            error: format!("no answer within {} s", limit.as_secs()),
        },
        Ok(Ok(h)) if name.is_some_and(|n| n != h.name) => Probe::NotAHub {
            url,
            error: format!("another hub answers there ({})", h.name),
        },
        Ok(Ok(h)) => Probe::Connected {
            url,
            max_attachment_bytes: h.max_attachment_bytes(),
            name: h.name,
            features: h.features,
            version: h.version,
            orgs: h.orgs,
            discovered: false,
            secure: h.secure,
            hub_id: h.hub_id,
            token: h.token,
        },
        Ok(Err(hubchat_core::Error::NotAHub(e))) => Probe::NotAHub { url, error: e },
        Ok(Err(e)) => Probe::Unreachable { url, error: s(e) },
    }
}

pub(crate) fn discovery_context(origin: Option<hubchat_core::link::Reception>) -> R<hubchat_core::link::Discovery> {
    let c = core::get()?;
    let requests = hubchat_core::link::Discovery::new(move |address| {
        hubchat_core::link::start_client(&c.store, address, || c.engine().ok())
    });
    Ok(match origin { Some(origin) => requests.with_origin(origin), None => requests })
}

#[tauri::command]
pub fn hc_route_verification(url: String) -> R<hubchat_core::engine::Verification> {
    core::get()?.engine()?.route_verification(&url).map_err(s)
}

#[tauri::command]
pub fn hc_begin_comparison(url: String) -> R<String> {
    core::get()?.engine()?.begin_comparison(&url).map_err(s)
}

#[tauri::command]
pub async fn hc_comparison_choices(challenge: String) -> R<Vec<hubchat_core::store::Comparison>> {
    let engine = core::get()?.engine()?;
    on_core(async move { engine.comparison_choices(&challenge).await.map_err(s) }).await
}

#[tauri::command]
pub async fn hc_confirm_comparison(challenge: String, choice: hubchat_core::store::Comparison) -> R<()> {
    let engine = core::get()?.engine()?;
    on_core(async move { engine.confirm_comparison(&challenge, choice).await.map_err(s) }).await
}

#[tauri::command]
pub fn hc_cancel_comparison(challenge: String) -> R<()> {
    core::get()?.engine()?.cancel_comparison(&challenge);
    Ok(())
}

#[tauri::command]
pub fn hc_add_hub(input: String) -> R<String> {
    let c = core::get()?;
    let e = c.engine()?;
    let _g = c.rt.enter();
    let address = e.add_hub(&input).map(|a| a.to_string()).map_err(s)?;
    c.platform().refresh_push();
    Ok(address)
}

#[tauri::command]
pub fn hc_set_hub_enabled(url: String, enabled: bool) -> R<()> {
    let c = core::get()?;
    let e = c.engine()?;
    let _guard = c.rt.enter();
    e.set_hub_enabled(&url, enabled).map_err(s)?;
    c.platform().refresh_push();
    Ok(())
}

/// Probe a hub while attaching a caller-supplied `token` (without persisting it).
#[tauri::command]
pub async fn hc_probe_hub_with_token(input: String, token: Option<String>) -> R<Probe> {
    let token = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    let cands = match HubAddress::candidates(&input) {
        Ok(c) => c,
        Err(e) => return Ok(Probe::Invalid { error: s(e) }),
    };
    let urls: Vec<String> = cands.iter().map(|a| a.to_string()).collect();
    let discovered = cands.len() > 1;
    let limit = if discovered { Duration::from_secs(10) } else { Duration::from_secs(30) };
    on_core(async move {
        let requests = hubchat_core::link::Discovery::new(move |address| {
            let c = core::get().map_err(hubchat_core::Error::Invalid)?;
            hubchat_core::link::start_client_with_token(&c.store, address, token.clone(), || c.engine().ok())
        });
        let mut p = probe_first_inner(urls, None, limit, Ok(requests)).await;
        if discovered {
            if let Probe::Connected { discovered: d, .. } = &mut p {
                *d = true;
            }
        }
        Ok(p)
    })
    .await
}

#[tauri::command]
pub fn hc_set_hub_token(url: String, token: String) -> R<()> {
    let trimmed = token.trim().to_owned();
    if trimmed.is_empty() {
        return Err("Access token cannot be empty.".into());
    }
    core::get()?.set_hub_token(&url, Some(trimmed))
}

#[tauri::command]
pub fn hc_clear_hub_token(url: String) -> R<()> {
    core::get()?.set_hub_token(&url, None)
}

#[derive(Serialize)]
pub struct RedeemHubInviteResult {
    pub url: String,
    pub id: String,
    pub kind: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_hint: Option<String>,
    pub saved: bool,
}

#[tauri::command]
pub async fn hc_redeem_hub_invite(url: String, invite: String, save: Option<bool>) -> R<RedeemHubInviteResult> {
    let c = core::get()?;
    let addr = HubAddress::parse(&url).map_err(s)?;
    let norm = addr.to_string();
    let device_name = c.device_name();
    let save = save.unwrap_or(true);
    let redeemed = on_core(async move {
        hubchat_core::HubClient::new(addr)
            .redeem_invite(&invite, Some(&device_name))
            .await
            .map_err(s)
    })
    .await?;
    if save {
        c.set_hub_token(&norm, Some(redeemed.token))?;
    }
    Ok(RedeemHubInviteResult {
        url: norm,
        id: redeemed.id,
        kind: redeemed.kind,
        label: redeemed.label,
        token_hint: redeemed.token_hint,
        saved: save,
    })
}

#[tauri::command]
pub fn hc_parse_hub_invite(input: String) -> R<hubchat_core::setup::HubInviteLink> {
    hubchat_core::setup::HubInviteLink::parse(&input).map_err(s)
}

/// Read a picked `.mailhub-invite` file (desktop path or Android `content://` URI)
/// with a strict 16 KiB bound and validate its syntax before returning its UTF-8 text.
#[tauri::command]
pub fn hc_read_invite_file(source: String) -> R<String> {
    use std::io::Read;
    let c = core::get()?;
    let limit = hubchat_core::invite_file::MAX_INVITE_FILE_BYTES;
    let mut bytes = Vec::new();
    c.platform()
        .open_source(&source)
        .map_err(s)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(s)?;
    if bytes.len() > limit {
        return Err(format!("Invite file is too large (maximum {} KiB).", limit / 1024));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| "Invite file is not valid UTF-8 text.".to_string())?;
    hubchat_core::invite_file::InviteFile::parse(&text).map_err(s)?;
    Ok(text)
}

/// Probe a `.mailhub-invite` file's hub without redeeming or saving anything
/// (used in device linking before confirmation).
#[tauri::command]
pub async fn hc_probe_hub_invite_file(
    raw: String,
    hub: Option<String>,
) -> R<hubchat_core::invite_file::ProbeInviteFileResult> {
    on_core(async move {
        let (_file, probe) = hubchat_core::invite_file::probe_invite_file(&raw, hub.as_deref(), true)
            .await
            .map_err(s)?;
        Ok(probe)
    })
    .await
}

/// Redeem a `.mailhub-invite` file, persist the minted access token in the
/// platform secret store, and add or re-enable the hub in one step.
#[tauri::command]
pub async fn hc_accept_hub_invite_file(
    raw: String,
    hub: Option<String>,
) -> R<hubchat_core::invite_file::AcceptInviteFileResult> {
    let c = core::get()?;
    let e = c
        .engine()
        .map_err(|_| "Create or restore your Hubchat identity before joining a hub.".to_string())?;
    let (res, token) = on_core(async move {
        e.accept_hub_invite_file(&raw, hub.as_deref(), true)
            .await
            .map_err(s)
    })
    .await?;
    c.set_hub_token(&res.url, Some(token))?;
    c.platform().refresh_push();
    Ok(res)
}

#[tauri::command]
pub async fn hc_remove_hub(url: String, unregister: bool) -> R<()> {
    let e = engine()?;
    let url_for_clear = url.clone();
    on_core(async move { e.remove_hub(&url, unregister).await.map_err(s) }).await?;
    let c = core::get()?;
    let _ = c.set_hub_token(&url_for_clear, None);
    c.platform().refresh_push();
    Ok(())
}

#[tauri::command]
pub fn hc_retry_now() -> R<()> {
    engine()?.retry_now();
    Ok(())
}

// -------------------------------------------------------- directory/chats

#[tauri::command]
pub fn hc_directory() -> R<Vec<Contact>> {
    core::get()?.store.directory().map_err(s)
}

#[derive(Serialize)]
pub struct Resolved {
    /// The input as an address, when it is one exactly.
    exact: Option<Contact>,
    /// Directory entries whose id matches (bare id typed).
    matches: Vec<Contact>,
    is_me: bool,
    valid: bool,
    address: String,
}

/// New chat's To: field: `@net:slug`, `slug` or a bare id.
#[tauri::command]
pub fn hc_resolve(input: String) -> R<Resolved> {
    let c = core::get()?;
    let me = c.engine().map(|e| e.me().address()).unwrap_or_default();
    let raw = input.trim().trim_start_matches("@net:").to_lowercase();
    let valid = !raw.is_empty()
        && raw.chars().all(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-')
        });
    let dir = c.store.directory().map_err(s)?;
    let exact = dir.iter().find(|d| d.address == raw).cloned();
    let prefix = format!("{raw}.");
    let matches = if exact.is_none() && valid {
        dir.into_iter()
            .filter(|d| d.address.starts_with(&prefix))
            .collect()
    } else {
        Vec::new()
    };
    Ok(Resolved {
        is_me: raw == me,
        exact,
        matches,
        valid,
        address: raw,
    })
}

#[tauri::command]
pub fn hc_chats() -> R<Vec<ChatSummary>> {
    core::get()?.store.chats().map_err(s)
}

/// Every thread this device knows (Mail hub 2.7.0), merged over the hubs
/// that hold it. A thread's messages are the chat `<contact>/<thread>`.
#[tauri::command]
pub fn hc_threads() -> R<Vec<hubchat_core::store::Thread>> {
    core::get()?.store.threads().map_err(s)
}

/// Make the thread `thread` with `contact` on a hub of ours that has
/// threads. `existed`: the hub already had it, and nothing was made.
#[tauri::command]
pub async fn hc_create_thread(contact: String, thread: String) -> R<hubchat_core::engine::Created> {
    let e = engine()?;
    on_core(async move { e.create_thread(&contact, &thread).await.map_err(s) }).await
}

/// Close (`open` false) or reopen a thread, for both sides: shown at once,
/// told to every hub that holds it.
#[tauri::command]
pub fn hc_set_thread_open(contact: String, thread: String, open: bool, of: Option<String>) -> R<()> {
    engine()?.set_thread_open_of(&contact, &thread, open, of.as_deref()).map_err(s)
}

#[tauri::command]
pub async fn hc_thread_picture(contact: String, thread: String) -> R<Option<hubchat_core::pictures::PictureRecord>> {
    let e = engine()?;
    on_core(async move { e.thread_picture(&contact, &thread).await.map_err(s) }).await
}

#[tauri::command]
pub async fn hc_set_thread_picture(
    contact: String,
    thread: String,
    of: Option<String>,
    data: Option<String>,
    crop: Option<hubchat_core::picture_image::Crop>,
) -> R<hubchat_core::pictures::PictureRecord> {
    let e = engine()?;
    let normalized = if let Some(data) = data {
        let permit = PICTURE_DECODE.acquire().await.map_err(s)?;
        let decoded = tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            let bytes = hubchat_core::picture_image::decode_input(&data).map_err(s)?;
            hubchat_core::picture_image::normalize(&bytes, crop.unwrap_or_default()).map_err(s)
        })
        .await
        .map_err(s)??;
        Some(decoded)
    } else {
        None
    };
    on_core(async move { e.set_thread_picture(&contact, &thread, of.as_deref(), normalized).await.map_err(s) }).await
}

#[tauri::command]
pub fn hc_shortcut_theme(dark: bool) -> R<()> {
    #[cfg(target_os = "android")]
    { crate::android::shortcut_theme(dark) }
    #[cfg(not(target_os = "android"))]
    { let _ = dark; Ok(()) }
}

#[tauri::command]
pub fn hc_shortcut_avatar(app: tauri::AppHandle, owner: String, peer: String, name: String, kind: String, png: String, background: Option<bool>) -> R<()> {
    #[cfg(windows)]
    { crate::jumplist::admit_avatar(&app, &owner, &peer, &name, &kind, &png, background.unwrap_or(false)) }
    #[cfg(not(windows))]
    { let _ = (app, owner, peer, name, kind, png, background); Ok(()) }
}

/// The chats whose avatar is kept for this computer's notifications, and what each was drawn from.
#[tauri::command]
pub async fn hc_notice_avatars(owner: String) -> R<std::collections::BTreeMap<String, String>> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let c = core::get()?;
        tauri::async_runtime::spawn_blocking(move || crate::notice_avatar::drawn::kept(&c.dir, &owner)).await.map_err(s)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    { let _ = owner; Ok(Default::default()) }
}

/// A chat's avatar as the window draws it, for this computer's notifications.
#[tauri::command]
pub async fn hc_notice_avatar(owner: String, peer: String, png: String, from: String) -> R<()> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let c = core::get()?;
        if c.store.meta("identity.address").map_err(s)?.as_deref() != Some(owner.as_str()) { return Err("Identity changed".into()); }
        tauri::async_runtime::spawn_blocking(move || crate::notice_avatar::drawn::keep(&c.dir, &owner, &peer, &png, &from)).await.map_err(s)?.ok_or("Invalid notification picture".into())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    { let _ = (owner, peer, png, from); Ok(()) }
}

#[tauri::command]
pub fn hc_shortcut_task_icon(app: tauri::AppHandle, view: String, png: String) -> R<()> {
    #[cfg(windows)]
    { crate::jumplist::admit_task_icon(&app, &view, &png) }
    #[cfg(not(windows))]
    { let _ = (app, view, png); Ok(()) }
}

#[tauri::command]
pub fn hc_close_dm(peer: String) -> R<()> {
    engine()?.close_dm(&peer).map_err(s)
}

#[tauri::command]
pub fn hc_open_dm(peer: String) -> R<()> {
    engine()?.open_dm(&peer).map_err(s)
}

#[tauri::command]
/// A page of a chat (lazy history, user 23:46Z): the newest `limit` before
/// the message (`before_at`, `before_id`), or, with `from_*`, everything
/// from that message on (a re-read of what the chat shows).
pub fn hc_chat(
    peer: String,
    before_at: Option<String>,
    before_id: Option<String>,
    from_at: Option<String>,
    from_id: Option<String>,
    limit: Option<u32>,
) -> R<Vec<Message>> {
    let pair = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => Some((a.clone(), b.clone())),
        _ => None,
    };
    let (before, from) = (pair(&before_at, &before_id), pair(&from_at, &from_id));
    let (before, from) = (
        before.as_ref().map(|(a, b)| (a.as_str(), b.as_str())),
        from.as_ref().map(|(a, b)| (a.as_str(), b.as_str())),
    );
    let limit = limit.unwrap_or(50).min(5000);
    // the engine leaves out what older pages still have to fill in
    match core::get()?.engine() {
        Ok(e) => e.chat(&peer, before, from, limit),
        Err(_) => core::get()?.store.chat(&peer, before, from, limit),
    }
    .map_err(s)
}

/// Scrolling back past what this device holds: one older page of the chat
/// from every hub this device started from now on (lazy history).
#[tauri::command]
pub async fn hc_load_older(peer: String) -> R<hubchat_core::engine::OlderPage> {
    let e = engine()?;
    on_core(async move { e.load_older(&peer).await.map_err(s) }).await
}

/// Re-fetch: every connected hub's whole history of the chat with `peer`.
#[tauri::command]
pub async fn hc_refetch_chat(peer: String) -> R<hubchat_core::engine::Refetched> {
    let e = engine()?;
    on_core(async move { e.refetch_chat(&peer).await.map_err(s) }).await
}

#[tauri::command]
pub fn hc_message(id: String) -> R<Option<Message>> {
    core::get()?.store.message(&id).map_err(s)
}

/// What the composer sends: the message, and what a multi-reply answers and
/// the options it picks on question cards (docs/question-cards.md).
#[derive(serde::Deserialize)]
pub struct SendRequest {
    #[serde(flatten)]
    msg: NewOutgoing,
    #[serde(default)]
    replies: Vec<String>,
    #[serde(default)]
    answers: Vec<hubchat_core::questions::Answer>,
    #[serde(default)]
    question: Option<hubchat_core::questions::QuestionMeta>,
    /// the thread the message was written in (`Thread.of`), as the window held it at Send
    #[serde(default)]
    of: Option<String>,
}

#[tauri::command]
pub async fn hc_send(msg: SendRequest) -> R<()> {
    let SendRequest { msg, replies, answers, question, of } = msg;
    let c=core::get()?;
    let _admission=c.file_admission(!msg.attachments.is_empty() || msg.body.len() as u64>hubchat_core::engine::BODY_INLINE_MAX);
    let e=engine()?;
    let reply = hubchat_core::questions::ReplyMeta { replies, answers };
    // Own preparation even if the invoking view/command goes away.
    c.rt.spawn(async move { let _admission=_admission; e.send_from_with_question(msg, reply, question, of).await.map_err(s) }).await.map_err(s)?
}

#[tauri::command]
pub async fn hc_remove_attachment(message_id:String,local_id:String) -> R<()> {
    let _admission=core::get()?.file_admission(true);
    engine()?.remove_attachment(&message_id,&local_id).await.map_err(s)
}

/// What forwarding these messages would take (the picker asks before Send):
/// reads this device's files, so off the UI thread.
#[tauri::command]
pub async fn hc_forward_check(ids: Vec<String>) -> R<Vec<hubchat_core::forward::ForwardCheck>> {
    let e = engine()?;
    tokio::task::spawn_blocking(move || e.forward_check(&ids).map_err(s)).await.map_err(s)?
}

/// Forward the stored message `source` to `peer` as the new message `id`.
/// The core builds it from its own row: no text and no path comes from the UI.
#[tauri::command]
pub async fn hc_forward(id: String, peer: String, source: String, of: Option<String>) -> R<()> {
    let c=core::get()?;
    // its files are copied, and one that is only on a hub is downloaded first
    let _admission=c.file_admission(true);
    let e=engine()?;
    // Own preparation even if the invoking view/command goes away.
    c.rt.spawn(async move { let _admission=_admission; e.forward_of(&id, &peer, &source, of.as_deref()).await.map_err(s) }).await.map_err(s)?
}

#[tauri::command]
pub fn hc_retry(id: String) -> R<()> {
    let _admission=core::get()?.file_admission(true);
    engine()?.retry(&id).map_err(s)
}

#[tauri::command]
pub fn hc_cancel_transfer(local_id: String) -> R<()> {
    engine()?.cancel_transfer(&local_id).map_err(s)
}

#[tauri::command]
pub fn hc_transfers(after: Option<String>) -> R<hubchat_core::store::TransferPage> {
    core::get()?.store.transfer_page(after.as_deref().unwrap_or("")).map_err(s)
}

#[tauri::command]
pub async fn hc_transfer_history(after: Option<String>) -> R<hubchat_core::store::TransferHistoryPage> {
    let e=engine()?;
    tokio::task::spawn_blocking(move || e.transfer_history(after.as_deref().unwrap_or("")).map_err(s)).await.map_err(s)?
}

#[tauri::command]
pub async fn hc_download(message_id: String, local_id: String, fresh_copy: Option<bool>) -> R<()> {
    let e = engine()?;
    // Admission only. A scheduler-owned worker finishes even if this command
    // or its originating view disappears; no network await in the command.
    let admission=core::get()?.file_admission(true);
    tokio::task::spawn_blocking(move || {
        let _admission=admission;
        e.queue_download_copy(&message_id, &local_id, fresh_copy.unwrap_or(false)).map(|_| ()).map_err(s)
    })
        .await.map_err(s)?
}

/// A hubchat:// link the system opened us with (Android), taken once.
#[tauri::command]
pub fn hc_take_pending_link() -> R<Option<String>> {
    Ok(core::get()?.platform().take_pending_link())
}

/// A `.mailhub-invite` file the system opened us with (desktop or Android), taken once.
#[tauri::command]
pub fn hc_take_pending_invite_file() -> R<Option<crate::core::PendingInviteFile>> {
    Ok(core::get()?.platform().take_pending_invite_file())
}

/// The chat a tapped notification asked for (Android), taken once.
#[tauri::command]
pub fn hc_take_pending_chat() -> R<Option<String>> {
    Ok(core::get()?.platform().take_pending_chat())
}

/// The hub picker: the contact's priority hub, Automatic's choice, the next hub
/// and the hubs that list the peer.
#[tauri::command]
pub async fn hc_send_route(peer: String) -> R<hubchat_core::engine::SendRoute> {
    // off the main thread: it waits for the store
    let e = engine()?;
    on_core(async move { e.send_route(&peer).map_err(s) }).await
}

/// Pin a chat to one of our hubs; null = Automatic.
#[tauri::command]
pub fn hc_set_send_hub(peer: String, hub: Option<String>) -> R<()> {
    engine()?.set_send_hub(&peer, hub.as_deref()).map_err(s)
}

#[tauri::command]
pub async fn hc_mark_read(peer: String) -> R<()> {
    let e = engine()?;
    on_core(async move { e.mark_read(&peer).await.map_err(s) }).await
}

/// "Delete for me": our copy goes from this device and, on a mail hub v2.0,
/// from the hub and so from all our devices. The other side keeps theirs.
#[tauri::command]
pub async fn hc_delete_message(id: String) -> R<()> {
    let e = engine()?;
    let mid = id.clone();
    on_core(async move { e.delete_message(&mid).await.map_err(s) }).await?;
    crate::media::forget(&[id]);
    Ok(())
}

/// "Unsend": atomically retract an unread outgoing message from both sides and
/// return its composer state (`UnsentDraft`) so the message box is restored,
/// or a structured `already_read` refusal carrying `read_at`/`now`/`silent`.
#[tauri::command]
pub async fn hc_cancel_message(id: String) -> R<hubchat_core::engine::CancelMessageResult> {
    let e = engine()?;
    let mid = id.clone();
    let res = on_core(async move { e.cancel_message_rpc(&mid).await.map_err(s) }).await?;
    if matches!(res, hubchat_core::engine::CancelMessageResult::Unsent(_)) {
        crate::media::forget(&[id]);
    }
    Ok(res)
}

#[tauri::command]
pub async fn hc_delete_chat(peer: String) -> R<()> {
    let e = engine()?;
    on_core(async move { e.delete_chat(&peer).await.map_err(s) }).await?;
    crate::media::forget_gone();
    Ok(())
}

#[derive(Serialize)]
pub struct Devices {
    this_device: String,
    devices: Vec<hubchat_core::hub_v2::DeviceEntry>,
}

/// The devices using this identity (from v2 hubs; empty on older hubs).
#[tauri::command]
pub async fn hc_devices() -> R<Devices> {
    let e = engine()?;
    let this_device = e.device().0;
    let devices = on_core(async move { Ok(e.devices().await) }).await?;
    Ok(Devices {
        this_device,
        devices,
    })
}

#[tauri::command]
pub fn hc_draft(peer: String) -> R<Option<String>> {
    core::get()?.store.draft(&peer).map_err(s)
}

#[tauri::command]
pub fn hc_set_draft(peer: String, body: String, of: Option<String>) -> R<()> {
    // `of`: the thread the box is open on; a save for a thread that has gone is not kept (docs/threads.md)
    core::get()?.store.set_draft_of(&peer, &body, of.as_deref()).map_err(s)
}

/// A chat's unsent replies and picked options (they survive a restart).
#[tauri::command]
pub fn hc_draft_answers(peer: String) -> R<Option<hubchat_core::store::DraftAnswers>> {
    core::get()?.store.draft_answers(&peer).map_err(s)
}

#[tauri::command]
pub fn hc_set_draft_answers(peer: String, answers: hubchat_core::store::DraftAnswers, of: Option<String>) -> R<()> {
    core::get()?.store.set_draft_answers_of(&peer, &answers, of.as_deref()).map_err(s)
}

/// Question cards in a chat and the first answer to each, however far back
/// (what settles them, beside the loaded page).
#[tauri::command]
pub fn hc_card_answers(peer: String, ids: Vec<String>) -> R<Vec<Message>> {
    core::get()?.store.card_answers(&peer, &ids).map_err(s)
}

/// Every message in a chat that replies to message `id` (a multi-reply
/// among them), in chat order, by the stored link: Message info's Replies.
#[tauri::command]
pub fn hc_replies(peer: String, id: String) -> R<Vec<Message>> {
    core::get()?.store.replies_to(&peer, &id).map_err(s)
}

#[derive(Serialize)]
pub struct FileInfo {
    name: String,
    bytes: u64,
}

/// Name and size of a picked or dropped file (a path, or on Android a
/// content:// URI), so the composer can check the hub's limit before anything
/// uploads.
#[tauri::command]
pub fn hc_file_info(source: String) -> R<FileInfo> {
    // a folder dropped on the chat (Windows can't open one as a file anyway)
    if !source.starts_with("content://") && std::path::Path::new(&source).is_dir() {
        return Err("it's a folder. Hubchat sends files, not folders.".into());
    }
    let c = core::get()?;
    let f = c.platform().open_source(&source).map_err(s)?;
    let bytes = f.metadata().map_err(s)?.len();
    let name = c
        .platform()
        .source_name(&source)
        .unwrap_or_else(|| "file".into());
    Ok(FileInfo { name, bytes })
}

/// Take a photo with the system camera on Android and return its staged
/// FileProvider content:// URI (None on cancel). Desktop builds do not expose
/// the entry and refuse the command.
#[tauri::command]
pub async fn hc_take_photo() -> R<Option<String>> {
    #[cfg(target_os = "android")]
    {
        crate::android::take_photo().await
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("Taking a photo is only available on Android.".into())
    }
}

/// Sync camera capture URIs referenced by unsent drafts and in-flight sends so neither
/// post-staging release nor stale sweep deletes an active draft or preparing send's capture.
#[tauri::command]
pub fn hc_set_draft_captures(sources: Vec<String>, sending: Option<Vec<String>>) -> R<()> {
    core::get()?
        .platform()
        .set_draft_captures(&sources, sending.as_deref().unwrap_or(&[]));
    Ok(())
}

/// Open a downloaded attachment with the system's default app (or, with
/// `reveal`, show it in its folder on desktop).
#[tauri::command]
pub async fn hc_open_attachment<RT: tauri::Runtime>(
    app: tauri::AppHandle<RT>,
    message_id: String,
    local_id: String,
    reveal: bool,
) -> R<()> {
    let e=engine()?;
    let (path,name) = tokio::task::spawn_blocking(move || e.attachment_source(&message_id,&local_id).map_err(s)).await.map_err(s)??;
    #[cfg(target_os = "android")]
    {
        let _ = (app, reveal); // Android opens the file; it has no desktop reveal action.
        crate::android::open_download(&path, &name)
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_opener::OpenerExt;
        let _ = name;
        if path.starts_with("content://") {
            #[cfg(target_os = "linux")]
            return crate::linux_gamescope::open_external_url(&path);
            #[cfg(not(target_os = "linux"))]
            return app.opener().open_url(path, None::<&str>).map_err(s);
        }
        if reveal {
            app.opener().reveal_item_in_dir(&path).map_err(s)
        } else {
            #[cfg(target_os = "linux")]
            {
                let _ = app;
                crate::linux_gamescope::open_external_path(std::path::Path::new(&path))
            }
            #[cfg(not(target_os = "linux"))]
            app.opener().open_path(path, None::<&str>).map_err(s)
        }
    }
}

/// Open an http(s) URL in the system browser. On Linux, restores Hubchat's
/// pre-reexec launching environment so Gamescope WebKit overrides do not leak.
#[tauri::command]
pub fn hc_open_url<RT: tauri::Runtime>(app: tauri::AppHandle<RT>, url: String) -> R<()> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("only http(s) links can be opened".into());
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        crate::linux_gamescope::open_external_url(&url)
    }
    #[cfg(not(target_os = "linux"))]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener().open_url(url, None::<&str>).map_err(s)
    }
}

/// The recovery words as a text file (user 19:08Z). `dest` is the save
/// dialog's choice on desktop; without it (Android) the file goes to the
/// shared Downloads. Saving counts as "saved". Returns where it went.
#[tauri::command]
pub fn hc_save_recovery<RT: tauri::Runtime>(
    app: tauri::AppHandle<RT>,
    dest: Option<String>,
) -> R<String> {
    use std::io::Write;
    let c = core::get()?;
    let e = c.engine()?;
    let text = recovery::to_file(e.me(), &hubchat_core::engine::now()).map_err(s)?;
    let file_name = format!("hubchat-recovery-{}.txt", e.me().id());
    let place = match dest {
        Some(dest) => {
            use std::str::FromStr;
            use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};
            let fp = FilePath::from_str(&dest).map_err(s)?;
            let mut f = app
                .fs()
                .open(
                    fp,
                    OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(true)
                        .clone(),
                )
                .map_err(s)?;
            f.write_all(text.as_bytes()).map_err(s)?;
            dest
        }
        None => {
            let tmp = c.platform().download_dir().join(&file_name);
            std::fs::create_dir_all(tmp.parent().unwrap()).map_err(s)?;
            std::fs::write(&tmp, text.as_bytes()).map_err(s)?;
            match c.platform().publish_download(&tmp, &file_name) {
                Some(_) => format!("Downloads/{file_name}"),
                None => tmp.to_string_lossy().into_owned(),
            }
        }
    };
    c.store.set_meta("recovery.saved", "yes").map_err(s)?;
    Ok(place)
}

// ------------------------------------------------------- setup codes

/// A scanned or opened `hubchat://setup` link: the link, or why it isn't one.
#[derive(Serialize)]
pub struct ParsedSetup {
    link: Option<hubchat_core::setup::SetupLink>,
    error: Option<hubchat_core::setup::SetupError>,
}

#[tauri::command]
pub fn hc_parse_setup(input: String) -> ParsedSetup {
    match hubchat_core::setup::SetupLink::parse(&input) {
        Ok(l) => ParsedSetup { link: Some(l), error: None },
        Err(e) => ParsedSetup { link: None, error: Some(e) },
    }
}

#[derive(Serialize)]
pub struct SetupReach {
    reachable: bool,
    /// The name the hub gave, when it answered.
    name: Option<String>,
    error: Option<String>,
}

/// Can this device reach the setup link's hub? Any ok /healthz answer
/// within 5 s passes. Another name than the link's `hubname` is only
/// logged: Orgtree sends the PC's Tailscale name there when the hub's own
/// name is blank (hubchat-opus 11:38Z).
#[tauri::command]
pub async fn hc_setup_check(hub: String, hubname: String) -> R<SetupReach> {
    let addr = HubAddress::parse(&hub).map_err(s)?;
    on_core(async move {
        let url = addr.to_string();
        if local_network_blocked_for(&url).await {
            return Ok(SetupReach {
                reachable: false,
                name: None,
                error: Some("local network access is off".into()),
            });
        }
        let requests = discovery_context(None)?;
        let r = tokio::time::timeout(Duration::from_secs(5), requests.health(addr)).await;
        Ok(match r {
            Ok(Ok(h)) if h.ok => {
                if h.name != hubname {
                    tracing::info!(hub = %hubchat_core::diag::tag("hub", &hub), "setup: the hub answers under another name than the setup code says");
                }
                SetupReach { reachable: true, name: Some(h.name), error: None }
            }
            Ok(Ok(h)) => SetupReach { reachable: false, name: Some(h.name), error: Some("the hub says it isn't ok".into()) },
            Ok(Err(e)) => SetupReach { reachable: false, name: None, error: Some(s(e)) },
            Err(_) => SetupReach { reachable: false, name: None, error: Some("no answer within 5 s".into()) },
        })
    })
    .await
}

/// Whether an app is installed (Android); None where it can't be told.
#[tauri::command]
pub fn hc_app_installed(package: String) -> R<Option<bool>> {
    Ok(core::get()?.platform().app_installed(&package))
}

/// Open Tailscale's store page, the Tailscale app or the Wi-Fi settings.
#[tauri::command]
pub fn hc_open_app(what: String) -> R<bool> {
    Ok(core::get()?.platform().open_app(&what))
}

/// The orgs the Orgtree install on this PC hosts (local_orgtree.rs):
/// Contact info shows their "Orgtree org" badge as a link. Windows and
/// Linux; elsewhere, and without a registered Orgtree, none.
#[tauri::command]
pub fn hc_local_orgtree_orgs(app: tauri::AppHandle) -> R<serde_json::Value> {
    #[cfg(windows)]
    let orgs = {
        use tauri::Manager;
        app.path().data_dir().map(|roaming| crate::local_orgtree::local_orgs(&roaming)).unwrap_or_default()
    };
    #[cfg(target_os = "linux")]
    let orgs = {
        use tauri::Manager;
        app.path().config_dir().map(|config| crate::local_orgtree::linux::local_orgs(&config)).unwrap_or_default()
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let orgs: Vec<serde_json::Value> = {
        let _ = app;
        Vec::new()
    };
    serde_json::to_value(orgs).map_err(s)
}

/// Linux: open an org, or one target in it, through an orgtree:// link the
/// system opener hands to Orgtree's registered handler (local_orgtree.rs,
/// `linux`). The link is built natively from checked parts.
#[cfg(target_os = "linux")]
fn open_orgtree_link_linux(app: &tauri::AppHandle, org: &str, token: Option<&str>) -> R<()> {
    use tauri::Manager;
    let config = app.path().config_dir().map_err(|_| "Orgtree isn't on this device".to_string())?;
    let url = crate::local_orgtree::linux::link_here(&config, org, token)?;
    let opened = crate::linux_gamescope::open_external_url(&url)
        .map_err(|_| "Orgtree could not be opened".to_string());
    match &opened {
        Ok(()) => tracing::info!("opened an orgtree:// link"),
        Err(_) => tracing::warn!("an orgtree:// link could not be opened"),
    }
    opened
}

/// Start (or bring forward) the registered Orgtree on one of those orgs.
/// On Linux the org opens through an orgtree://org/<slug> link instead.
#[tauri::command]
pub fn hc_open_orgtree_org(app: tauri::AppHandle, slug: String) -> R<()> {
    #[cfg(windows)]
    {
        use tauri::Manager;
        let roaming = app.path().data_dir().map_err(|_| "Orgtree isn't on this PC".to_string())?;
        crate::local_orgtree::open(&roaming, &slug)
    }
    #[cfg(target_os = "linux")]
    {
        open_orgtree_link_linux(&app, &slug, None)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, slug);
        Err("Orgtree isn't on this device".into())
    }
}

/// Which invite files this computer's Orgtree opens (orgtree_invites.rs). Nothing on a phone.
#[tauri::command]
pub fn hc_orgtree_opens_invites() -> R<serde_json::Value> {
    #[cfg(desktop)]
    return serde_json::to_value(crate::orgtree_invites::here()).map_err(s);
    #[cfg(not(desktop))]
    Ok(serde_json::json!({ "installed": false, "hub": false, "orgtree": false }))
}

/// Hand an invite file to this computer's Orgtree, whose window explains it and asks. `raw` holds a secret: never logged.
#[tauri::command]
pub fn hc_open_invite_in_orgtree(name: String, raw: String) -> R<()> {
    #[cfg(desktop)]
    return crate::orgtree_invites::open(&core::get()?.dir, &name, &raw);
    #[cfg(not(desktop))]
    {
        let _ = (name, raw);
        Err("Orgtree isn't on this device".into())
    }
}

/// This PC's Orgtree opens orgtree:// links (4.5.9 or later, scheme
/// registered): Orgtree mention chips may open (Orgtree's
/// docs/rust-engine/orgtree-links.md). Never on a phone.
#[tauri::command]
pub fn hc_orgtree_links() -> R<bool> {
    #[cfg(windows)]
    {
        Ok(crate::local_orgtree::links_supported())
    }
    #[cfg(target_os = "linux")]
    {
        Ok(crate::local_orgtree::linux::links_supported())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(false)
    }
}

/// Open an Orgtree mention's target (`token`) or just its org (`token`
/// absent) in this PC's Orgtree through an orgtree:// link. Navigation only:
/// the link is built natively from checked parts, for an org this PC hosts.
#[tauri::command]
pub fn hc_open_orgtree_link(app: tauri::AppHandle, org: String, token: Option<String>) -> R<()> {
    #[cfg(windows)]
    {
        use tauri::Manager;
        use tauri_plugin_opener::OpenerExt;
        let roaming = app.path().data_dir().map_err(|_| "Orgtree isn't on this PC".to_string())?;
        let url = crate::local_orgtree::link_here(&roaming, &org, token.as_deref())?;
        let opened = app.opener().open_url(url, None::<&str>).map_err(|_| "Orgtree could not be opened".to_string());
        match &opened {
            Ok(()) => tracing::info!("opened an orgtree:// link"),
            Err(_) => tracing::warn!("an orgtree:// link could not be opened"),
        }
        opened
    }
    #[cfg(target_os = "linux")]
    {
        open_orgtree_link_linux(&app, &org, token.as_deref())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, org, token);
        Err("Orgtree isn't on this device".into())
    }
}

/// Whether this device's traffic goes through a VPN now (Android); None
/// where it can't be told.
#[tauri::command]
pub fn hc_vpn_active() -> R<Option<bool>> {
    Ok(core::get()?.platform().vpn_active())
}

/// Whether the user has given access to the microphone (Android); None where it can't be told. Not on the main thread:
/// Android's question comes there at the same moment.
#[tauri::command]
pub async fn hc_microphone_allowed() -> R<Option<bool>> {
    Ok(core::get()?.platform().microphone_allowed())
}

/// Android 17 (API 37+): runtime state of `ACCESS_LOCAL_NETWORK`.
/// Elsewhere (desktop, Android <= 16): `"not_needed"`.
#[tauri::command]
pub fn hc_local_network_permission() -> R<hubchat_core::local_net::LocalNetworkPermission> {
    Ok(core::get()?.platform().local_network_permission())
}

/// Android 17 (API 37+): request `ACCESS_LOCAL_NETWORK` in context (never at cold start).
/// Elsewhere: `"not_needed"`.
#[tauri::command]
pub async fn hc_request_local_network_permission() -> R<hubchat_core::local_net::LocalNetworkPermission> {
    #[cfg(target_os = "android")]
    {
        Ok(crate::android::request_local_network_permission().await)
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(hubchat_core::local_net::LocalNetworkPermission::NotNeeded)
    }
}

/// Whether `input` targets a LAN address (RFC 1918, link-local, ULA, `.local`,
/// or a hostname resolving to one), excluding Tailscale and loopback.
#[tauri::command]
pub async fn hc_is_local_network_target(input: String) -> R<bool> {
    Ok(hubchat_core::local_net::is_local_network_target(&input).await)
}

/// Join the setup link's hub and send the org our code (the identity
/// exists by now). Returns the chat to open. Persists a redeemed v2 invite
/// token ONLY after `setup_join_with_token` succeeds.
#[tauri::command]
pub async fn hc_setup_start(input: String, name: String) -> R<String> {
    let link = hubchat_core::setup::SetupLink::parse(&input).map_err(s)?;
    let hub_url = link.hub.clone();
    let e = engine()?;
    let (org, redeemed) = on_core(async move {
        e.setup_join_with_token(&link, name.trim(), Duration::from_secs(20))
            .await
            .map_err(s)
    })
    .await?;
    if let Some(tok) = redeemed {
        core::get()?.set_hub_token(&hub_url, Some(tok))?;
    }
    Ok(org)
}

/// Where the setup with `org` stands (its chat's note), if one was started.
#[tauri::command]
pub fn hc_setup_status(org: String) -> R<Option<hubchat_core::setup::SetupState>> {
    Ok(engine().ok().and_then(|e| e.setup_state(&org)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Probe-order fixtures have no app Core/saved configuration. Inject only
    // their synthetic-hub resolver into the actual production request path.
    async fn probe_first(hubs: Vec<String>, name: Option<String>, limit: Duration) -> Probe {
        let requests = hubchat_core::link::Discovery::new(|a| Ok(hubchat_core::HubClient::new(a)));
        super::probe_first_inner(hubs, name, limit, Ok(requests)).await
    }

    /// A fake hub on loopback: answers /healthz as hub `name`.
    async fn hub(name: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut c, _)) = l.accept().await else { return };
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = c.read(&mut buf).await;
                    let body = format!(r#"{{"ok":true,"name":"{name}"}}"#);
                    let reply = format!(
                        "HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: {}
Connection: close

{body}",
                        body.len()
                    );
                    let _ = c.write_all(reply.as_bytes()).await;
                });
            }
        });
        url
    }

    /// Accepts and never answers, like a port a firewall silently drops.
    async fn silent() -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((c, _)) = l.accept().await {
                held.push(c);
            }
        });
        url
    }

    /// Answers at once, but not as a hub: a failure that arrives immediately.
    async fn not_a_hub() -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = c.read(&mut buf).await;
                    let _ = c
                        .write_all(b"HTTP/1.1 404 Not Found
Content-Length: 0
Connection: close

")
                        .await;
                });
            }
        });
        url
    }

    /// Nothing listens here: refused (slowly on Windows, which retries).
    async fn closed() -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        url
    }

    fn url_of(p: &Probe) -> &str {
        match p {
            Probe::Connected { url, .. } | Probe::Unreachable { url, .. } | Probe::NotAHub { url, .. } => url,
            Probe::Invalid { .. } => "",
        }
    }

    #[tokio::test]
    async fn a_silent_likelier_address_does_not_hold_the_result() {
        let (quiet, real) = (silent().await, hub("Home").await);
        let t = Instant::now();
        let p = probe_first(vec![quiet, real.clone()], None, Duration::from_secs(10)).await;
        let took = t.elapsed();
        println!("silent first, real second: {took:?}");
        assert!(matches!(p, Probe::Connected { .. }));
        assert_eq!(url_of(&p), real);
        assert!(took >= GRACE && took < Duration::from_millis(1500), "took {took:?}");
    }

    #[tokio::test]
    async fn both_answering_the_likelier_one_wins() {
        let (a, b) = (hub("Home").await, hub("Home").await);
        let p = probe_first(vec![a.clone(), b], None, Duration::from_secs(10)).await;
        assert_eq!(url_of(&p), a);
    }

    #[tokio::test]
    async fn a_likelier_failure_is_not_waited_for() {
        let (dead, real) = (not_a_hub().await, hub("Home").await);
        let t = Instant::now();
        let p = probe_first(vec![dead, real.clone()], None, Duration::from_secs(10)).await;
        assert_eq!(url_of(&p), real);
        assert!(t.elapsed() < GRACE, "took {:?}", t.elapsed());
    }

    #[tokio::test]
    async fn all_failing_gives_the_first_failure() {
        let (a, b) = (closed().await, closed().await);
        let p = probe_first(vec![a.clone(), b], None, Duration::from_secs(10)).await;
        assert!(matches!(p, Probe::Unreachable { .. }));
        assert_eq!(url_of(&p), a);
    }

    #[tokio::test]
    async fn another_hubs_name_is_still_not_a_hub_match() {
        let other = hub("Elsewhere").await;
        let p = probe_first(vec![other], Some("Home".into()), Duration::from_secs(10)).await;
        assert!(matches!(p, Probe::NotAHub { .. }));
    }

    #[tokio::test]
    async fn the_named_hub_is_taken_past_a_different_one() {
        let (other, home) = (hub("Elsewhere").await, hub("Home").await);
        let p = probe_first(vec![other, home.clone()], Some("Home".into()), Duration::from_secs(10)).await;
        assert_eq!(url_of(&p), home);
    }
}

// ---------------------------------------------------------------- feeds
// Mail hub 2.11.0 feeds (team model feeds-data-model.md rev 3): every command goes through the core's
// `Engine::feed_call` with its own name and the window's arguments, so this file stays as it is while the core
// grows; one not built yet answers "Feeds: <call> isn't built yet." (hubchat_core engine_feeds).
async fn feed_call(cmd: &'static str, args: serde_json::Value) -> R<serde_json::Value> {
    let e = engine()?;
    on_core(async move { e.feed_call(cmd, &args).await.map_err(s) }).await
}

#[tauri::command]
pub async fn hc_feeds() -> R<serde_json::Value> {
    feed_call("hc_feeds", serde_json::json!({  })).await
}

#[tauri::command]
pub async fn hc_feed_row(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_row", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_find_feeds(q: String) -> R<serde_json::Value> {
    feed_call("hc_find_feeds", serde_json::json!({ "q": q })).await
}

#[tauri::command]
pub async fn hc_resolve_feed(hub: String, slug: String) -> R<serde_json::Value> {
    feed_call("hc_resolve_feed", serde_json::json!({ "hub": hub, "slug": slug })).await
}

#[tauri::command]
pub async fn hc_open_feed(hub: String, slug: String, create: Option<bool>, name: Option<String>) -> R<serde_json::Value> {
    feed_call("hc_open_feed", serde_json::json!({ "hub": hub, "slug": slug, "create": create, "name": name })).await
}

#[tauri::command]
pub async fn hc_feed_refs(refs: serde_json::Value) -> R<serde_json::Value> {
    feed_call("hc_feed_refs", serde_json::json!({ "refs": refs })).await
}

#[tauri::command]
pub async fn hc_feed_timeline(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_timeline", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_open(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_open", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_load_older(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_load_older", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_load_unread(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_load_unread", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_jump(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_jump", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_show_skipped(key: String, above: String) -> R<serde_json::Value> {
    feed_call("hc_feed_show_skipped", serde_json::json!({ "key": key, "above": above })).await
}

#[tauri::command]
pub async fn hc_feed_reveal(key: String, id: String) -> R<serde_json::Value> {
    feed_call("hc_feed_reveal", serde_json::json!({ "key": key, "id": id })).await
}

#[tauri::command]
pub async fn hc_feed_trim(key: String, keep: u32) -> R<serde_json::Value> {
    feed_call("hc_feed_trim", serde_json::json!({ "key": key, "keep": keep })).await
}

#[tauri::command]
pub async fn hc_feed_shown(key: String, ids: Vec<String>) -> R<serde_json::Value> {
    feed_call("hc_feed_shown", serde_json::json!({ "key": key, "ids": ids })).await
}

#[tauri::command]
pub async fn hc_feed_viewing(key: Option<String>) -> R<serde_json::Value> {
    feed_call("hc_feed_viewing", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_subscribe(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_subscribe", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_unsubscribe(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_unsubscribe", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_set_references_only(key: String, on: bool) -> R<serde_json::Value> {
    feed_call("hc_feed_set_references_only", serde_json::json!({ "key": key, "on": on })).await
}

#[tauri::command]
pub async fn hc_feed_remove_from_list(key: String) -> R<serde_json::Value> {
    feed_call("hc_feed_remove_from_list", serde_json::json!({ "key": key })).await
}

#[tauri::command]
pub async fn hc_feed_subscribers(key: String, after: Option<String>) -> R<serde_json::Value> {
    feed_call("hc_feed_subscribers", serde_json::json!({ "key": key, "after": after })).await
}

#[tauri::command]
pub async fn hc_feed_files(key: String, before: Option<String>) -> R<serde_json::Value> {
    feed_call("hc_feed_files", serde_json::json!({ "key": key, "before": before })).await
}

#[tauri::command]
pub async fn hc_feed_picture(key: String, picture_at: Option<String>) -> R<serde_json::Value> {
    feed_call("hc_feed_picture", serde_json::json!({ "key": key, "pictureAt": picture_at })).await
}

#[tauri::command]
pub async fn hc_feed_send(post: serde_json::Value) -> R<serde_json::Value> {
    feed_call("hc_feed_send", serde_json::json!({ "post": post })).await
}

#[tauri::command]
pub async fn hc_feed_retry(key: String, id: String) -> R<serde_json::Value> {
    feed_call("hc_feed_retry", serde_json::json!({ "key": key, "id": id })).await
}

#[tauri::command]
pub async fn hc_feed_discard_post(key: String, id: String) -> R<serde_json::Value> {
    feed_call("hc_feed_discard_post", serde_json::json!({ "key": key, "id": id })).await
}

#[tauri::command]
pub async fn hc_feed_remove_post(key: String, id: String) -> R<serde_json::Value> {
    feed_call("hc_feed_remove_post", serde_json::json!({ "key": key, "id": id })).await
}

#[tauri::command]
pub async fn hc_feed_react(key: String, id: String, emoji: String, op: String) -> R<serde_json::Value> {
    feed_call("hc_feed_react", serde_json::json!({ "key": key, "id": id, "emoji": emoji, "op": op })).await
}

#[tauri::command]
pub async fn hc_feed_set_name(key: String, name: Option<String>) -> R<serde_json::Value> {
    feed_call("hc_feed_set_name", serde_json::json!({ "key": key, "name": name })).await
}

#[tauri::command]
pub async fn hc_feed_set_picture(key: String, data: Option<String>, crop: serde_json::Value) -> R<serde_json::Value> {
    feed_call("hc_feed_set_picture", serde_json::json!({ "key": key, "data": data, "crop": crop })).await
}

#[tauri::command]
pub async fn hc_feed_body(key: String, id: String) -> R<serde_json::Value> {
    feed_call("hc_feed_body", serde_json::json!({ "key": key, "id": id })).await
}

#[tauri::command]
pub async fn hc_feed_download(key: String, id: String, file: String, fresh_copy: Option<bool>) -> R<serde_json::Value> {
    feed_call("hc_feed_download", serde_json::json!({ "key": key, "id": id, "file": file, "freshCopy": fresh_copy })).await
}

#[tauri::command]
pub async fn hc_feed_cancel_transfer(key: String, id: String, file: String) -> R<serde_json::Value> {
    feed_call("hc_feed_cancel_transfer", serde_json::json!({ "key": key, "id": id, "file": file })).await
}

/// `feedOpenFile`: open a feed file with the system's default app (or, with
/// `reveal`, show it in its folder on desktop), as `hc_open_attachment` does:
/// our own post's file where it was picked, else the saved download.
#[tauri::command]
pub async fn hc_feed_open_file<RT: tauri::Runtime>(app: tauri::AppHandle<RT>, key: String, id: String, file: String, reveal: bool) -> R<()> {
    let e = engine()?;
    let (path, name) = tokio::task::spawn_blocking(move || e.feed_file_source(&key, &id, &file).map_err(s)).await.map_err(s)??;
    #[cfg(target_os = "android")]
    {
        let _ = (app, reveal); // Android opens the file; it has no desktop reveal action.
        crate::android::open_download(&path, &name)
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_opener::OpenerExt;
        let _ = name;
        if path.starts_with("content://") {
            #[cfg(target_os = "linux")]
            return crate::linux_gamescope::open_external_url(&path);
            #[cfg(not(target_os = "linux"))]
            return app.opener().open_url(path, None::<&str>).map_err(s);
        }
        if reveal {
            app.opener().reveal_item_in_dir(&path).map_err(s)
        } else {
            #[cfg(target_os = "linux")]
            {
                let _ = app;
                crate::linux_gamescope::open_external_path(std::path::Path::new(&path))
            }
            #[cfg(not(target_os = "linux"))]
            app.opener().open_path(path, None::<&str>).map_err(s)
        }
    }
}

/// `feedFilePreview` (K24): a picture's bytes, as `hc_attachment_preview` answers them (media.rs).
#[tauri::command]
pub async fn hc_feed_file_preview(key: String, id: String, file: String) -> R<tauri::ipc::Response> {
    crate::media::feed_file_preview(key, id, file).await
}

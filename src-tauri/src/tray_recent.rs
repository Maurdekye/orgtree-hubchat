//! Recent chats and attention share the menu's one popup window. Native
//! event leases expire by monotonic time even when the main WebView is hidden.
use std::{collections::HashMap, sync::{Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use hubchat_core::engine::Event;
use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RecentRow {
    pub peer: String,
    pub name: String,
    pub kind: String,
    pub unread: u64,
    pub typing: bool,
    pub picture: Option<String>,
    pub picture_key: Option<String>,
}

#[derive(Default)]
struct View {
    owner: String,
    rows: Vec<RecentRow>,
    typing: HashMap<String, Instant>,
    clicks: Clicks,
    dot: Option<bool>,
    taskbar_dot: Option<bool>,
    available: bool,
}

#[derive(Default)]
struct Clicks { serial: u64, suppress: Option<Instant>, blurred: Option<Instant> }
impl Clicks {
    fn cancel(&mut self) { self.serial = self.serial.wrapping_add(1); }
    fn left(&mut self, now: Instant, open: bool) -> Option<(u64, bool)> {
        if self.suppress.is_some_and(|until| now < until) { return None; }
        self.cancel();
        let toggle = open || self.blurred.take().is_some_and(|at|now.duration_since(at)<Duration::from_millis(250));
        Some((self.serial, toggle))
    }
    fn double(&mut self, now: Instant, wait: Duration) { self.cancel(); self.suppress = Some(now + wait); }
}

#[derive(Default)]
pub struct Recent { view: Mutex<View>, pending: AtomicBool }

fn core() -> Result<&'static crate::core::Core, String> { crate::core::get() }

/// A feed of the list as a tray row (K20): the hexagon (`kind` "feed"), unread only when subscribed; `sync`
/// gives it its picture key when the row has a picture (`feedPicture`, through `hc_tray_recent_picture`).
fn feed_row(f: hubchat_core::store::RecentFeed) -> RecentRow {
    RecentRow { peer: f.key, name: f.name, kind: "feed".into(), unread: f.unread, typing: false, picture: None, picture_key: None }
}

/// The tray dot, the taskbar dot and the taskbar's (unread, questions) with subscribed feeds' unread (K20).
fn with_feeds(dot: bool, taskbar: bool, counts: (u64, u64), feed_unread: u64) -> (bool, bool, (u64, u64)) {
    (dot || feed_unread > 0, taskbar || feed_unread > 0, (counts.0 + feed_unread, counts.1))
}

/// How long a chat shows as typing after its last heartbeat, as in the window (src/lib/typing.ts TYPING_WINDOW_MS;
/// USER 2026-12-04 m42450a542540 "from 1 second to 3 seconds").
const TYPING_WINDOW: Duration = Duration::from_secs(3);
fn typing_live(at: Instant, now: Instant) -> bool { now.saturating_duration_since(at) < TYPING_WINDOW }

pub fn available(app: &AppHandle) -> bool {
    app.try_state::<Recent>().is_some_and(|r|r.view.lock().map(|v|v.available).unwrap_or(false))
}

pub fn read(app: &AppHandle) -> Result<(String, Vec<RecentRow>), String> {
    let r = app.state::<Recent>();
    let v = r.view.lock().map_err(|_| "Tray unavailable")?;
    let owner = v.owner.clone(); let mut rows = v.rows.clone();
    let now = Instant::now();
    for row in &mut rows { row.typing = v.typing.get(&row.peer).is_some_and(|at|typing_live(*at,now)); }
    drop(v);
    if owner.is_empty() { return Ok((owner, vec![])); }
    core()?.tray_with_identity(Some(&owner), |_| Ok((owner.clone(), rows)))
}

/// Only data changes query SQLite. Typing refreshes reuse the cached chat rows.
pub fn sync(app: &AppHandle) {
    let Some(r) = app.try_state::<Recent>() else { return; };
    let loaded = core().and_then(|c| c.tray_with_identity(None, |owner| {
        let (chats, dot) = c.store.tray_overview().map_err(|e|e.to_string())?;
        let feeds = c.store.recent_feeds(owner).map_err(|e|e.to_string())?;
        // 5b: the dot counts what would alert; each row keeps its number
        let feed_unread: u64 = feeds.iter().map(|f| f.alerting).sum();
        let directory = c.store.directory().map_err(|e|e.to_string())?;
        let chats = chats.into_iter().map(|chat| {
            let contact = directory.iter().find(|d|d.address == chat.peer);
            let kind = contact.map(|d| hubchat_core::kinds::base_kind(&d.kind)).unwrap_or("person").to_owned();
            let name = contact.map(|d| if !d.org_name.is_empty() { d.org_name.clone() } else { d.username.clone() })
                .filter(|s| !s.is_empty()).unwrap_or_else(||chat.peer.clone());
            let picture_key = c.store.picture_meta(&chat.peer).ok().flatten().filter(|m|m.sha256.is_some())
                .and_then(|m|serde_json::to_string(&m).ok());
            // Bytes travel once per peer/revision via the bounded picture
            // command, never in each typing/state snapshot.
            (chat.at, RecentRow { peer: chat.peer, name, kind, unread: chat.unread, typing: false, picture: None, picture_key })
        }).collect::<Vec<_>>();
        // the list's feeds among the chats by time (K20)
        let feeds = feeds.into_iter().map(|f| {
            let at = f.at.clone();
            let mut row = feed_row(f);
            // the feed's picture through feedPicture (hc_tray_recent_picture), once the row says it has one
            row.picture_key = c.store.recent_picture_meta(owner, &row.peer).ok().flatten().filter(|m|m.sha256.is_some())
                .and_then(|m|serde_json::to_string(&m).ok());
            (at, row)
        }).collect();
        let rows = hubchat_core::store::merge_recent(chats, feeds);
        let taskbar = c.store.taskbar_attention().map_err(|e|e.to_string())?;
        let counts = c.store.taskbar_counts().map_err(|e|e.to_string())?;
        let (dot, taskbar, counts) = with_feeds(dot, taskbar, counts, feed_unread);
        Ok((owner.to_owned(), rows, dot, taskbar, counts))
    }));
    let available = loaded.is_ok();
    let (owner, rows, dot, taskbar, counts) = match loaded {
        Ok((o,r,d,t,n)) => (o,r,Some(d),Some(t),Some(n)),
        Err(_) => match core().and_then(|c|c.engine()) {
            Ok(e) => (e.me().address(), vec![], None, None, None),
            Err(_) => (String::new(), vec![], Some(false), Some(false), Some((0, 0)))
        }
    };
    let publish = || {
        let mut v = r.view.lock().unwrap();
        let changed_owner = v.owner != owner;
        if changed_owner { v.typing.clear(); v.clicks.cancel(); }
        v.owner = owner.clone(); v.rows = rows; v.available = available;
        let final_dot = if changed_owner && dot.is_none() { Some(false) } else { dot };
        let change_dot = final_dot.is_some() && v.dot != final_dot;
        let final_taskbar = if changed_owner && taskbar.is_none() { Some(false) } else { taskbar };
        let change_taskbar = final_taskbar.is_some() && (changed_owner || v.taskbar_dot != final_taskbar);
        if final_dot.is_some() { v.dot = final_dot; }
        drop(v);
        if change_dot { set_dot(app, final_dot.unwrap_or(false)); }
        if change_taskbar && crate::taskbar::set_dot(app, final_taskbar.unwrap_or(false)) {
            r.view.lock().unwrap().taskbar_dot = final_taskbar;
        }
        // a failed read keeps the last hover text; a new owner without counts clears it
        if let Some((unread, questions)) = counts.or(if changed_owner { Some((0, 0)) } else { None }) {
            crate::taskbar::set_hint(app, &crate::taskbar::hint(unread, questions));
        }
        Ok(changed_owner)
    };
    let changed_owner = if owner.is_empty() { publish() } else { core().and_then(|c| c.tray_with_identity(Some(&owner), |_| publish())) };
    let Ok(changed_owner) = changed_owner else { changed(app); return; };
    if changed_owner { crate::tray_popup::close_recent(app); }
    if crate::tray_popup::is_recent(app) { crate::tray_popup::refresh(app); }
}

pub fn changed(app: &AppHandle) {
    let Some(r) = app.try_state::<Recent>() else { return; };
    if r.pending.swap(true, Ordering::AcqRel) { return; }
    let handle = app.clone();
    if app.run_on_main_thread(move || {
        if let Some(r) = handle.try_state::<Recent>() { r.pending.store(false, Ordering::Release); }
        sync(&handle);
    }).is_err() { r.pending.store(false, Ordering::Release); }
}

/// A tray-hidden window gets a fresh taskbar button when shown again.
pub fn window_shown(app: &AppHandle) {
    if let Some(r) = app.try_state::<Recent>() { r.view.lock().unwrap().taskbar_dot = None; }
    changed(app);
}

pub fn reset(app: &AppHandle) {
    if let Some(r) = app.try_state::<Recent>() {
        let mut v = r.view.lock().unwrap();
        v.owner.clear(); v.rows.clear(); v.typing.clear(); v.clicks.cancel(); v.dot = None; v.taskbar_dot = None; v.available = false;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        crate::tray_popup::close_recent(&handle); set_dot(&handle, false);
        // A late sign-out reset must not clear a newly adopted owner's dot.
        if handle.try_state::<Recent>().is_some_and(|r|r.view.lock().unwrap().owner.is_empty()) {
            crate::taskbar::set_dot(&handle, false);
        }
    });
}

pub fn event(app: &AppHandle, event: &Event) {
    let Some(r) = app.try_state::<Recent>() else { return; };
    match event {
        Event::Typing { peer } => {
            // the list is one row per contact: a draft in one of its threads shows on it
            let peer = &hubchat_core::chat::contact(peer).to_owned();
            let Ok(c) = core() else { return; };
            let Ok(engine) = c.engine() else { return; };
            let owner = engine.me().address(); let at = Instant::now();
            {
                let mut v = r.view.lock().unwrap();
                if v.owner != owner { return; }
                // Only chats in the open-chat list need native typing leases.
                if !v.rows.iter().any(|row|row.peer == *peer) { return; }
                v.typing.insert(peer.clone(), at);
            }
            refresh_view(app);
            let handle = app.clone(); let peer = peer.clone();
            c.rt.spawn(async move {
                tokio::time::sleep(TYPING_WINDOW).await;
                if let Some(r) = handle.try_state::<Recent>() {
                    let mut v = r.view.lock().unwrap();
                    if v.owner != owner || v.typing.get(&peer) != Some(&at) { return; }
                    v.typing.remove(&peer);
                }
                refresh_view(&handle);
            });
        }
        Event::Incoming { owner, peer, .. } => {
            let mut v = r.view.lock().unwrap();
            if v.owner == *owner { v.typing.remove(hubchat_core::chat::contact(peer)); }
            drop(v); changed(app);
        }
        Event::Chat { .. } | Event::ChatFilled { .. } | Event::UnreadRemoved { .. } | Event::Directory | Event::Hub { .. } | Event::Feeds => changed(app),
        _ => {}
    }
}

fn refresh_view(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if crate::tray_popup::is_recent(&handle) { crate::tray_popup::refresh(&handle); }
    });
}

pub fn blur(app: &AppHandle) {
    if !crate::tray_popup::is_recent(app) { return; }
    let over = app.tray_by_id("main").and_then(|t|t.rect().ok().flatten())
        .zip(app.cursor_position().ok()).is_some_and(|(rect,p)| {
            let pos = rect.position.to_physical::<f64>(1.);
            let size = rect.size.to_physical::<f64>(1.);
            p.x >= pos.x && p.x < pos.x+size.width && p.y >= pos.y && p.y < pos.y+size.height
        });
    if over { if let Some(r) = app.try_state::<Recent>() { r.view.lock().unwrap().clicks.blurred = Some(Instant::now()); } }
}

pub fn left_click(app: &AppHandle, position: PhysicalPosition<f64>) {
    let r = app.state::<Recent>(); let now = Instant::now();
    let mut v = r.view.lock().unwrap();
    let Some((click,toggle)) = v.clicks.left(now, crate::tray_popup::is_recent(app)) else { return; };
    drop(v);
    if toggle { crate::tray_popup::close(app); return; }
    // Like Orgtree, show on the first release instead of waiting out the OS
    // double-click interval. A later double click closes the list and shows
    // main; its second release is still suppressed by Clicks::double.
    sync(app);
    // Refreshing native UI can pump messages. A newer click/identity change
    // must still invalidate this intent before it opens a popup.
    if r.view.lock().unwrap().clicks.serial != click { return; }
    let _ = crate::tray_popup::open_recent(app, position);
}

pub fn double_click(app: &AppHandle) {
    let r = app.state::<Recent>(); let mut v = r.view.lock().unwrap();
    v.clicks.double(Instant::now(), Duration::from_millis(unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64));
    drop(v); crate::tray_popup::close(app); crate::desktop::show(app);
}

pub fn cancel_click(app: &AppHandle) {
    if let Some(r) = app.try_state::<Recent>() { r.view.lock().unwrap().clicks.cancel(); }
}

/// The chat is checked inside the identity section; the window opens after it, so window code (whose
/// show runs `sync` inline here on the main thread) never runs inside a section (the tray freeze, core.rs).
/// The pending link carries `owner`, so a switch after the check can't hand the chat to another identity.
pub fn open_chat(app: &AppHandle, owner: &str, peer: &str) -> Result<(), String> {
    core()?.tray_with_identity(Some(owner), |_| {
        if hubchat_core::store::feed_of(peer).is_some() {
            // a feed row opens the feed (K20), through the window's feed link route
            let feeds = core()?.store.recent_feeds(owner).map_err(|e|e.to_string())?;
            if !feeds.iter().any(|f|f.key == peer) { return Err("Chat list changed".into()); }
            return Ok(());
        }
        let (chats, _) = core()?.store.tray_overview().map_err(|e|e.to_string())?;
        if !chats.iter().any(|c|c.peer == peer) { return Err("Chat list changed".into()); }
        Ok(())
    })?;
    crate::desktop::open_chat_from_tray(app, owner, peer);
    Ok(())
}

#[tauri::command]
pub async fn hc_tray_recent_picture(window: WebviewWindow, app: AppHandle, generation: u32, peer: String, key: String) -> Result<Option<String>, String> {
    if window.label() != "tray-menu" { return Err("Not a tray popup".into()); }
    let owner = crate::tray_popup::recent_owner(&app, generation)?;
    let (_, rows) = read(&app)?;
    if !rows.iter().any(|r|r.peer == peer && r.picture_key.as_ref() == Some(&key)) { return Ok(None); }
    let c = core()?; let e = c.engine()?;
    if e.me().address() != owner { return Err("Identity changed".into()); }
    let fetching = peer.clone();
    let _ = c.rt.spawn(async move { e.recent_picture_fetch(&fetching).await.map_err(|e|e.to_string()) }).await.map_err(|e|e.to_string())??;
    if crate::tray_popup::recent_owner(&app, generation)? != owner { return Err("Popup changed".into()); }
    c.tray_with_identity(Some(&owner), |_| {
        let meta = c.store.recent_picture_meta(&owner, &peer).map_err(|e|e.to_string())?;
        if meta.as_ref().and_then(|m|serde_json::to_string(m).ok()).as_ref() != Some(&key) { return Err("Picture changed".into()); }
        Ok(c.store.recent_picture(&owner, &peer).map_err(|e|e.to_string())?.and_then(|p|p.data))
    })
}

/// Same geometry/colours as Orgtree's tray-dot.ts; Tauri uses straight RGBA.
pub fn attention_dot(bytes: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = bytes.to_vec(); let size = width.min(height) as f64;
    let radius = 2.5f64.max(size * 0.22); let gap = 0.5f64.max(size * 0.03);
    let (cx,cy,ring) = (width as f64-radius-gap, radius+gap, 1f64.max(size*0.06));
    for y in 0..height { for x in 0..width {
        let d = (x as f64+0.5-cx).hypot(y as f64+0.5-cy);
        let coverage = (radius+0.5-d).clamp(0.,1.); if coverage == 0. { continue; }
        let colour = if d > radius-ring { [242.,242.,242.] } else { [229.,72.,77.] };
        let at = ((y*width+x)*4) as usize;
        let alpha = out[at+3] as f64/255.; let next = coverage + alpha*(1.-coverage);
        for c in 0..3 { out[at+c] = ((colour[c]*coverage + out[at+c] as f64*alpha*(1.-coverage))/next).round() as u8; }
        out[at+3] = (255.*next).round() as u8;
    }} out
}

fn set_dot(app: &AppHandle, dot: bool) {
    if let (Some(tray),Some(base)) = (app.tray_by_id("main"), app.default_window_icon()) {
        let icon = if dot { tauri::image::Image::new_owned(attention_dot(base.rgba(),base.width(),base.height()),base.width(),base.height()) } else { base.clone() };
        let _ = tray.set_icon(Some(icon));
    }
}

#[cfg(test)]
mod tests {
    use super::{attention_dot, Clicks, Instant, Duration, typing_live, feed_row, with_feeds};
    /// K20: a feed's tray row is the hexagon with its name, unread when subscribed; its picture key comes in `sync`.
    #[test]
    fn a_feed_is_a_hexagon_row_and_subscribed_unread_lights_the_dots_and_counts() {
        let f = hubchat_core::store::RecentFeed { key: "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/build".into(), name: "#build".into(), unread: 3, alerting: 3, at: None };
        let row = feed_row(f);
        assert_eq!((row.peer.as_str(), row.name.as_str(), row.kind.as_str(), row.unread), ("#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/build", "#build", "feed", 3));
        assert!(row.picture.is_none() && row.picture_key.is_none());
        assert_eq!(with_feeds(false, false, (2, 1), 3), (true, true, (5, 1)));
        assert_eq!(with_feeds(false, false, (0, 0), 0), (false, false, (0, 0)), "an inspected feed lights nothing");
        assert_eq!(with_feeds(true, false, (1, 0), 0), (true, false, (1, 0)));
    }
    #[test]
    fn heartbeat_expires_at_three_seconds_without_a_stop_event() {
        // 3 s after the last heartbeat (USER 2026-12-04 m42450a542540)
        let at=Instant::now();assert!(typing_live(at,at+Duration::from_millis(2900)));
        assert!(!typing_live(at,at+Duration::from_millis(3100)));
        assert!(!typing_live(at,at+Duration::from_secs(10)));
        assert!(typing_live(at+Duration::from_secs(2),at+Duration::from_millis(4900)));
    }
    #[test]
    fn double_click_invalidates_pending_single_and_suppresses_the_second_release() {
        let mut c = Clicks::default(); let now = Instant::now();
        let (first,toggle) = c.left(now,false).unwrap(); assert!(!toggle);
        c.double(now+Duration::from_millis(80), Duration::from_millis(500));
        assert_ne!(first,c.serial);
        assert!(c.left(now+Duration::from_millis(120),false).is_none());
        assert!(c.left(now+Duration::from_millis(900),false).is_some());
    }
    #[test]
    fn toggle_consumes_only_an_immediate_tray_blur_and_cancels_a_pending_open() {
        let mut c = Clicks::default(); let now = Instant::now();
        let (pending,_) = c.left(now,false).unwrap(); c.cancel(); assert_ne!(pending,c.serial);
        c.blurred=Some(now);
        assert!(c.left(now+Duration::from_millis(100),false).unwrap().1);
        assert!(!c.left(now+Duration::from_millis(200),false).unwrap().1);
        c.blurred=Some(now);
        assert!(!c.left(now+Duration::from_secs(1),false).unwrap().1);
        assert!(c.left(now+Duration::from_secs(2),true).unwrap().1);
    }
    #[test]
    fn dot_is_rgba_red_with_a_light_rim_and_preserves_the_rest() {
        let base = vec![0u8;16*16*4]; let marked = attention_dot(&base,16,16);
        assert_eq!(&marked[0..4], &[0,0,0,0]);
        assert!(marked.chunks_exact(4).any(|p|p == [229,72,77,255]));
        assert!(marked.chunks_exact(4).any(|p|p == [242,242,242,255]));
        assert_eq!(base, vec![0;16*16*4]);
    }
}

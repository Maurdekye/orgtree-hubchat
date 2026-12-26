//! Windows taskbar menu. Links launch this executable, so single-instance
//! routing reaches the running app without touching protocol registration.
use hubchat_core::store::ShortcutContact;
use hubchat_core::pictures::PictureMeta;
use std::{collections::{HashMap, HashSet, VecDeque}, path::PathBuf, sync::{Condvar, Mutex, OnceLock, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use tauri::{AppHandle, Manager};
use windows::{core::{BSTR, HSTRING, Interface, Result}, Win32::{
    Foundation::PROPERTYKEY,
    System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, StructuredStorage::PROPVARIANT},
    UI::Shell::{Common::{IObjectArray, IObjectCollection}, PropertiesSystem::{IPropertyStore, PSCoerceToCanonicalValue},
        DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink},
}};

const TITLE: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2,
};

#[derive(Clone, PartialEq)]
struct PictureStamp { peer: String, meta: Option<PictureMeta>, available: bool, avatar: Option<PathBuf>, background: Option<PathBuf> }

#[derive(Default)]
struct Avatars(Mutex<HashMap<(String, String), (String, String, PathBuf, bool)>>);

#[derive(Default)]
struct TaskIcons(Mutex<HashMap<String, PathBuf>>);

pub fn admit_task_icon(app: &AppHandle, view: &str, png: &str) -> std::result::Result<(), String> {
    if !matches!(view, "settings" | "directory" | "newchat") { return Err("Invalid shortcut task".into()); }
    let c = crate::core::get()?;
    let path = crate::jumplist_icons::avatar(&c.dir, png).ok_or("Invalid shortcut icon")?;
    if app.try_state::<TaskIcons>().is_none() { app.manage(TaskIcons::default()); }
    let state = app.state::<TaskIcons>();
    let different = state.0.lock().unwrap().insert(view.to_owned(), path.clone()).as_ref() != Some(&path);
    if different { changed(app); }
    Ok(())
}

fn contact_kind(directory: &[hubchat_core::store::Contact], peer: &str) -> String {
    directory
        .iter()
        .find(|c| c.address == peer)
        .map(|c| hubchat_core::kinds::base_kind(&c.kind))
        .unwrap_or("person")
        .into()
}

/// A recent row's kind: "feed" for a feed key (the hexagon), else the contact's base kind.
fn row_kind(directory: &[hubchat_core::store::Contact], peer: &str) -> String {
    if hubchat_core::store::feed_of(peer).is_some() { "feed".into() } else { contact_kind(directory, peer) }
}

fn avatar_eligible(rows: &[ShortcutContact], peer: &str, name: &str, meta: Option<&PictureMeta>) -> bool {
    rows.iter().any(|r|r.peer == peer && r.name == name) && !meta.is_some_and(|m|m.sha256.is_some())
}

pub fn admit_avatar(app: &AppHandle, owner: &str, peer: &str, name: &str, kind: &str, png: &str, background: bool) -> std::result::Result<(), String> {
    let c = crate::core::get()?;
    let path = crate::jumplist_icons::avatar(&c.dir, png).ok_or("Invalid shortcut avatar")?;
    if app.try_state::<Avatars>().is_none() { app.manage(Avatars::default()); }
    let different = c.tray_with_identity(Some(owner), |_| {
        let rows = c.store.shortcut_rows(true, None, owner).map_err(|e|e.to_string())?;
        let meta = c.store.recent_picture_meta(owner, peer).map_err(|e|e.to_string())?;
        let directory = c.store.directory().map_err(|e|e.to_string())?;
        let eligible = if background { rows.iter().any(|r| r.peer == peer && r.name == name) && meta.as_ref().is_some_and(|m|m.sha256.is_some()) }
            else { avatar_eligible(&rows, peer, name, meta.as_ref()) };
        if !eligible || row_kind(&directory, peer) != kind {
            return Err("Contact changed".into());
        }
        let state = app.state::<Avatars>();
        let mut icons = state.0.lock().unwrap();
        icons.retain(|(o,p), _| o == owner && rows.iter().any(|r| &r.peer == p));
        let new = (name.to_owned(), kind.to_owned(), path, background);
        Ok(icons.insert((owner.to_owned(), peer.to_owned()), new.clone()).as_ref() != Some(&new))
    })?;
    if different { changed(app); }
    Ok(())
}

#[derive(Default)]
struct FetchQueue { pending: VecDeque<(String, String)>, known: HashSet<(String, String)> }

/// Everything the list is built from: an equal one is not published again.
#[derive(PartialEq)]
struct Shown { owner: String, rows: Vec<ShortcutContact>, pictures: Vec<PictureStamp>, asking: Asking, tasks: HashMap<String, PathBuf> }

#[derive(Default)]
struct Pictures {
    last: Mutex<Option<Shown>>,
    fetch: Mutex<FetchQueue>,
    fetching: AtomicBool,
}

pub fn chat_link(owner: &str, peer: &str) -> String {
    let mut url = url::Url::parse("hubchat://chat").expect("constant URL");
    url.query_pairs_mut().append_pair("to", peer).append_pair("owner", owner);
    url.into()
}

/// A recent row's link: a feed key's feed link with the owner (K53), any other row's chat link.
pub fn row_link(owner: &str, peer: &str) -> String {
    hubchat_core::store::owned_feed_link(peer, owner).unwrap_or_else(|| chat_link(owner, peer))
}

/// A chat link that also names the question card to show (`q`); Jump List "Needs attention" entries use it.
pub fn question_link(owner: &str, peer: &str, id: &str) -> String {
    let mut url = url::Url::parse(&chat_link(owner, peer)).expect("constant URL");
    url.query_pairs_mut().append_pair("q", id);
    url.into()
}

/// "<chat name> asks: <the question, one line, at most 60 characters>" (mirrors Orgtree's "<org>: <who> asks").
pub fn attention_title(name: &str, body: &str) -> String {
    let one: String = body.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = if one.chars().count() > 60 { format!("{}\u{2026}", one.chars().take(59).collect::<String>()) } else { one };
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let title = if cut.is_empty() { format!("{name} asks") } else { format!("{name} asks: {cut}") };
    title.chars().take(200).collect()
}

/// The "Needs attention" group: one entry per pending question.
unsafe fn attention_collection(exe: &str, entries: &[ContactLink]) -> Result<IObjectArray> {
    let c: IObjectCollection = unsafe { CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)? };
    for entry in entries {
        unsafe { c.AddObject(&link(exe, &entry.name, &entry.target, entry.icon.as_deref())?)?; }
    }
    c.cast()
}

fn link(exe: &str, title: &str, target: &str, icon: Option<&std::path::Path>) -> Result<IShellLinkW> {
    // Only our URL builder supplies target: quoting cannot become another argument.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetArguments(&HSTRING::from(format!("\"{target}\"")))?;
        let icon = icon.map(|path|path.to_string_lossy().into_owned()).unwrap_or_else(||exe.to_owned());
        link.SetIconLocation(&HSTRING::from(icon), 0)?;
        let props: IPropertyStore = link.cast()?;
        let mut title = PROPVARIANT::from(title.replace('\0', "").as_str());
        PSCoerceToCanonicalValue(&TITLE, &mut title)?;
        props.SetValue(&TITLE, &title)?;
        props.Commit()?;
        Ok(link)
    }
}

struct Apartment;
impl Drop for Apartment { fn drop(&mut self) { unsafe { CoUninitialize(); } } }

struct ContactLink { name: String, target: String, icon: Option<std::path::PathBuf> }

/// Both collections are testable without creating or publishing a destination list.
unsafe fn collections(exe: &str, contacts: &[ContactLink], icons: &HashMap<String, PathBuf>) -> Result<(IObjectArray, IObjectArray)> {
    let recent: IObjectCollection = unsafe { CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)? };
    let tasks: IObjectCollection = unsafe { CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)? };
    for contact in contacts {
        unsafe { recent.AddObject(&link(exe, &contact.name, &contact.target, contact.icon.as_deref())?)?; }
    }
    for (name, view) in [("Settings", "settings"), ("Directory", "directory"), ("New chat", "newchat")] {
        unsafe { tasks.AddObject(&link(exe, name, &format!("hubchat://view?name={view}"), icons.get(view).map(|p|p.as_path()))?)?; }
    }
    Ok((recent.cast()?, tasks.cast()?))
}

fn arguments(link: &IShellLinkW) -> Result<String> {
    let mut args = [0u16; 4096];
    unsafe { link.GetArguments(&mut args)?; }
    Ok(String::from_utf16_lossy(&args[..args.iter().position(|&c|c==0).unwrap_or(args.len())]))
}

/// (question id, chat address, title) of each pending question, newest first (Windows shows a limited number).
type Asking = Vec<(String, String, String)>;
const ASKING_MAX: usize = 10;

fn publish(app: &AppHandle, Shown { owner, rows, pictures, asking, tasks }: &Shown, c: &crate::core::Core) -> Result<()> {
    let Ok(exe) = std::env::current_exe() else { return Ok(()); };
    // Shell state belongs to this build's AppUserModelID, including .test builds.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.SetAppID(&HSTRING::from(app.config().identifier.as_str()))?;
        let mut slots = 0;
        let removed: IObjectArray = list.BeginList(&mut slots)?;
        let result = (|| {
            // Windows requires a custom category to honor destinations the user removed.
            let mut removed_args = HashSet::new();
            for i in 0..removed.GetCount()? {
                if let Ok(item) = removed.GetAt::<IShellLinkW>(i) {
                    if let Ok(args) = arguments(&item) { removed_args.insert(args); }
                }
            }
            let exe = exe.to_string_lossy();
            let mut contacts = Vec::new();
            for row in rows {
                // a feed row launches its feed link (K20, K53)
                let target = row_link(owner, &row.peer);
                if removed_args.contains(&format!("\"{target}\"")) { continue; }
                let stamp = pictures.iter().find(|p|p.peer == row.peer);
                let icon = stamp.and_then(|p|p.meta.as_ref()).and_then(|meta| {
                    let record = c.store.recent_picture(owner, &row.peer).ok().flatten();
                    stamp.and_then(|p|p.background.as_deref()).and_then(|background|
                        crate::jumplist_icons::profile_on(&c.dir, meta, record.as_ref(), background))
                }).or_else(||stamp.and_then(|p|p.avatar.clone()));
                contacts.push(ContactLink { name: row.name.clone(), target, icon });
            }
            let (recent, tasks) = collections(&exe, &contacts, tasks)?;
            // like Orgtree: pending questions, when there are any, take the category above Tasks
            let waiting: Vec<ContactLink> = asking.iter().map(|(id, peer, title)| ContactLink { name: title.clone(), target: question_link(owner, peer, id), icon: None })
                .filter(|e| !removed_args.contains(&format!("\"{}\"", e.target))).collect();
            let attention = attention_collection(&exe, &waiting)?;
            if attention.GetCount()? > 0 { list.AppendCategory(&HSTRING::from("Needs attention"), &attention)?; }
            else if recent.GetCount()? > 0 { list.AppendCategory(&HSTRING::from("Recent"), &recent)?; }
            list.AddUserTasks(&tasks)?;
            list.CommitList()
        })();
        if result.is_err() { let _ = list.AbortList(); }
        result
    }
}

/// The least time between two updates of the list.
const PACE: Duration = Duration::from_secs(5);
/// How long an update waits for what comes with the change that asked for it.
const GATHER: Duration = Duration::from_millis(300);

/// When the next update of the list may run. Building it is hundreds of calls into Windows' shell and a file it writes,
/// and nearly every message reorders the chats: at each one, in the window's own thread, it held the window up
/// (docs/desktop-shortcuts.md, "The taskbar list").
#[derive(Default)]
struct Due { asked: Option<Instant>, done: Option<(Instant, String)> }

impl Due {
    fn ask(&mut self, now: Instant) { self.asked.get_or_insert(now); }
    /// An update ended. `read`: false when another identity had come before it could read this one's list. What asked for
    /// the new identity's list may have been taken for this update, and after a sign-out little else asks: once more.
    fn ended(&mut self, now: Instant, owner: String, read: bool) {
        if read { self.done = Some((now, owner)); } else { self.ask(now); }
    }
    /// How long until the update asked for may run; None: nothing is asked for. With another identity (`owner`) than the
    /// list shows it never waits.
    fn wait(&self, now: Instant, owner: &str) -> Option<Duration> {
        let asked = self.asked?;
        let at = match &self.done {
            Some((_, shown)) if shown != owner => return Some(Duration::ZERO),
            Some((done, _)) => (asked + GATHER).max(*done + PACE),
            None => asked + GATHER,
        };
        Some(at.saturating_duration_since(now))
    }
}

static DUE: OnceLock<&'static (Mutex<Due>, Condvar)> = OnceLock::new();

/// Something the list may show has changed: it is brought up to date soon, in a thread of its own.
pub fn changed(app: &AppHandle) {
    let (due, woken) = DUE.get_or_init(|| {
        let shared: &'static (Mutex<Due>, Condvar) = Box::leak(Box::default());
        let app = app.clone();
        if std::thread::Builder::new().name("taskbar-list".into()).spawn(move || keep_current(&app, &shared.0, &shared.1)).is_err() {
            tracing::warn!("could not start the thread for taskbar shortcuts");
        }
        shared
    });
    due.lock().unwrap().ask(Instant::now());
    woken.notify_one();
}

fn owner_now() -> String {
    crate::core::get().and_then(|c| c.engine()).map(|e| e.me().address()).unwrap_or_default()
}

fn keep_current(app: &AppHandle, due: &Mutex<Due>, woken: &Condvar) {
    loop {
        // (asked for without the lock: a caller of `changed` may hold the core's own)
        let owner = owner_now();
        let mut d = due.lock().unwrap();
        match d.wait(Instant::now(), &owner) {
            None => drop(woken.wait(d).unwrap()),
            Some(left) if !left.is_zero() => drop(woken.wait_timeout(d, left).unwrap()),
            Some(_) => {
                d.asked = None;
                drop(d);
                let read = update(app, &owner);
                due.lock().unwrap().ended(Instant::now(), owner, read);
            }
        }
    }
}

/// Reads what the list shows and publishes it when it differs from what it shows now. The reads keep the identity still;
/// the publishing doesn't, because the window's thread asks for the identity too and would wait for Windows' shell. An
/// identity that changes meanwhile asks for the next update, which doesn't wait (`Due::wait`), and an entry left from
/// the old one carries its owner, so it opens nothing.
/// False when `owner` is no longer the identity.
fn update(app: &AppHandle, owner: &str) -> bool {
    let Ok(c) = crate::core::get() else { return true; };
    if app.try_state::<Pictures>().is_none() { app.manage(Pictures::default()); }
    let state = app.state::<Pictures>();
    let tasks = app.try_state::<TaskIcons>().map(|t| t.0.lock().unwrap().clone()).unwrap_or_default();
    let read = c.with_shortcut_data(true, None, |current, rows| {
        if current != owner { return Ok(None); }
        let directory = c.store.directory().map_err(|e|e.to_string())?;
        let pictures = rows.iter().map(|row| {
            let rendered = app.try_state::<Avatars>().and_then(|state| {
                let avatar = state.0.lock().unwrap().get(&(owner.to_owned(), row.peer.clone()))
                    .filter(|(name,kind,path,_)|name == &row.name && kind == &row_kind(&directory, &row.peer) && path.is_file())
                    .map(|(_,_,path,background)|(path.clone(), *background));
                avatar
            });
            Ok(PictureStamp {
                avatar: rendered.as_ref().filter(|(_,bg)| !bg).map(|(p,_)|p.clone()),
                background: rendered.filter(|(_,bg)| *bg).map(|(p,_)|p),
                meta: c.store.recent_picture_meta(owner, &row.peer).map_err(|e|e.to_string())?,
                available: c.store.recent_picture(owner, &row.peer).map_err(|e|e.to_string())?.is_some_and(|r|r.data.is_some()),
                peer: row.peer.clone(),
            })
        }).collect::<std::result::Result<Vec<_>, String>>()?;
        let asking = if owner.is_empty() { vec![] } else {
            c.store.pending_questions(ASKING_MAX).map_err(|e|e.to_string())?.into_iter().map(|q| {
                // the question may be in a thread: its contact's name, then the thread's
                let (contact, thread) = hubchat_core::chat::split(&q.peer);
                let name = directory.iter().find(|d|d.address == contact).map(|d| if !d.org_name.is_empty() { d.org_name.clone() } else if !d.username.is_empty() { d.username.clone() } else { d.address.clone() })
                    .unwrap_or_else(|| contact.to_owned());
                let name = hubchat_core::chat::titled(&name, thread);
                (q.id, q.peer, attention_title(&name, &q.body))
            }).collect()
        };
        Ok(Some(Shown { owner: owner.to_owned(), rows, pictures, asking, tasks }))
    });
    let shown = match read {
        Ok(Some(shown)) => shown,
        Ok(None) => return false,
        Err(_) => return true,
    };
    // Retrieval uses the engine's existing admitted picture path. Hub events retry unavailable bytes.
    let missing = shown.pictures.iter().filter(|p| !p.available && p.meta.as_ref().is_some_and(|meta|
        meta.sha256.is_some() && crate::jumplist_icons::cached(&c.dir, meta).is_none()))
        .map(|p|(owner.to_owned(), p.peer.clone())).collect::<Vec<_>>();
    if state.last.lock().unwrap().as_ref() != Some(&shown) {
        let from = Instant::now();
        match publish(app, &shown, c) {
            Ok(()) => {
                tracing::debug!(entries = shown.rows.len(), ms = from.elapsed().as_millis() as u64, "taskbar shortcuts updated");
                *state.last.lock().unwrap() = Some(shown);
            }
            Err(_) => tracing::warn!("could not update taskbar shortcuts"),
        }
    }
    fetch_missing(app, c, missing);
    true
}

fn fetch_missing(app: &AppHandle, c: &'static crate::core::Core, jobs: Vec<(String, String)>) {
    let state = app.state::<Pictures>();
    {
        let mut queue = state.fetch.lock().unwrap();
        for job in jobs { if queue.known.insert(job.clone()) { queue.pending.push_back(job); } }
        if queue.pending.is_empty() || state.fetching.swap(true, Ordering::AcqRel) { return; }
    }
    let app = app.clone();
    c.rt.spawn(async move {
        loop {
            let job = {
                let state = app.state::<Pictures>();
                let mut queue = state.fetch.lock().unwrap();
                match queue.pending.pop_front() {
                    Some(job) => job,
                    None => { state.fetching.store(false, Ordering::Release); return; }
                }
            };
            if let Ok(engine) = c.engine() {
                if engine.me().address() == job.0 { let _ = engine.recent_picture_fetch(&job.1).await; }
            }
            app.state::<Pictures>().fetch.lock().unwrap().known.remove(&job);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Nearly every message reorders the chats: the list follows in steps, and always ends up to date.
    #[test]
    fn changes_are_gathered_and_updates_keep_their_distance_except_for_another_identity() {
        let t = Instant::now(); let at = |ms: u64| t + Duration::from_millis(ms);
        let mut d = Due::default();
        assert_eq!(d.wait(t, "me"), None, "nothing asked for");
        d.ask(t); d.ask(at(200));
        assert_eq!(d.wait(at(200), "me"), Some(Duration::from_millis(100)), "counted from the first change");
        assert_eq!(d.wait(at(300), "me"), Some(Duration::ZERO));
        d = Due { asked: None, done: Some((at(300), "me".into())) };
        assert_eq!(d.wait(at(400), "me"), None);
        d.ask(at(1_000));
        assert_eq!(d.wait(at(1_000), "me"), Some(Duration::from_millis(4_300)), "5 s after the last one");
        assert_eq!(d.wait(at(1_000), "someone"), Some(Duration::ZERO), "another identity's list goes at once");
        assert_eq!(d.wait(at(5_300), "me"), Some(Duration::ZERO));
        d = Due { asked: None, done: Some((at(300), "me".into())) };
        d.ask(at(60_000));
        assert_eq!(d.wait(at(60_000), "me"), Some(GATHER), "after a quiet time, soon");
        d.asked = None;
        d.ended(at(60_300), "me".into(), false);
        assert_eq!(d.wait(at(60_300), "someone"), Some(Duration::ZERO), "the identity changed before the read: asked for again, for the new one");
        d.asked = None;
        d.ended(at(60_400), "someone".into(), true);
        assert_eq!(d.wait(at(60_400), "someone"), None);
    }
    /// K20, K53: a feed row launches the feed link with the owner, never a chat link; a chat row its chat link.
    #[test]
    fn a_feed_row_launches_the_feed_link_and_a_chat_row_its_chat_link() {
        let key = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/build";
        assert_eq!(row_link("me.123456", key), "hubchat://feed?hub=96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f&feed=build&owner=me.123456");
        assert_eq!(row_link("me.123456", "p.123456"), chat_link("me.123456", "p.123456"));
        assert_eq!(row_kind(&[], key), "feed");
        assert_eq!(row_kind(&[], "p.123456"), "person");
    }
    #[test]
    fn avatar_admission_rejects_renames_closed_contacts_and_current_profile_pictures() {
        let rows = [ShortcutContact { peer: "p.123456".into(), name: "New Name".into() }];
        assert!(avatar_eligible(&rows, "p.123456", "New Name", None));
        assert!(!avatar_eligible(&rows, "p.123456", "Old Name", None));
        assert!(!avatar_eligible(&[], "p.123456", "New Name", None));
        let record = crate::jumplist_icons::fixture(128, [0, 1, 2, 255]);
        assert!(!avatar_eligible(&rows, "p.123456", "New Name", Some(&record.meta)));
        let removed = hubchat_core::pictures::PictureRecord::removed(hubchat_core::pictures::next_revision(None).unwrap());
        assert!(avatar_eligible(&rows, "p.123456", "New Name", Some(&removed.meta)));
    }

    #[test]
    #[ignore = "requires synthetic WebView PNG from tools/proof-shortcut-avatars.mjs"]
    fn client_rendered_avatar_is_a_real_loadable_shell_icon() {
        use base64::Engine as _;
        let png = std::fs::read(std::env::var("HUBCHAT_AVATAR_PNG").expect("renderer fixture path")).unwrap();
        let data = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
        let dir = crate::jumplist_icons::test_dir();
        let icon = crate::jumplist_icons::avatar(&dir, &data).unwrap();
        let pixels = image::open(&icon).unwrap().to_rgba8();
        assert_eq!(pixels.dimensions(), (128, 128));
        assert_eq!(pixels.get_pixel(0, 0).0[3], 0, "circle has transparent corners");
        assert!(pixels.pixels().any(|p|p.0[3] != 0), "avatar has visible pixels");
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let _apartment = Apartment;
            let item = link(r"C:\scratch\hubchat.exe", "Example Person", &chat_link("me.123456", "p.123456"), Some(&icon)).unwrap();
            let mut path = [0u16;4096]; let mut index = -1;
            item.GetIconLocation(&mut path, &mut index).unwrap();
            assert_eq!(PathBuf::from(String::from_utf16_lossy(&path[..path.iter().position(|&c|c==0).unwrap()])), icon);
            assert_eq!(index, 0);
            use windows_sys::Win32::UI::WindowsAndMessaging::{LoadImageW, DestroyIcon, IMAGE_ICON, LR_LOADFROMFILE};
            let loaded = LoadImageW(std::ptr::null_mut(), path.as_ptr(), IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
            assert!(!loaded.is_null(), "Windows loads the client-rendered initials ICO");
            assert_ne!(DestroyIcon(loaded), 0);
            let fixture_dir = PathBuf::from(std::env::var("HUBCHAT_AVATAR_PNG").unwrap()).parent().unwrap().to_path_buf();
            let org_png = std::fs::read(fixture_dir.join("org-initials.png")).unwrap();
            let org_icon = crate::jumplist_icons::avatar(&dir, &format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(org_png))).unwrap();
            let org_background = image::open(fixture_dir.join("profile-bg-org.png")).unwrap().to_rgba8();
            let org_pixels = image::open(&org_icon).unwrap().to_rgba8();
            assert_eq!(org_pixels.get_pixel(64,15), org_background.get_pixel(64,15), "initials and picture share the same opaque matte");
            assert_eq!(org_pixels.get_pixel(64,15)[3], 255);
            assert_eq!(org_pixels.get_pixel(0,0)[3], 0);
            let org_item = link(r"C:\scratch\hubchat.exe", "Org initials", &chat_link("me.123456", "org.123456"), Some(&org_icon)).unwrap();
            org_item.GetIconLocation(&mut path, &mut index).unwrap();
            let loaded = LoadImageW(std::ptr::null_mut(), path.as_ptr(), IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
            assert!(!loaded.is_null(), "Windows loads the opaque-matte initials icon");
            assert_ne!(DestroyIcon(loaded), 0);
            let mut icons = HashMap::new();
            for view in ["settings", "directory", "newchat"] {
                let png = std::fs::read(fixture_dir.join(format!("{view}.png"))).unwrap();
                let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
                icons.insert(view.to_owned(), crate::jumplist_icons::avatar(&dir, &url).unwrap());
            }
            let (_, tasks) = collections(r"C:\scratch\hubchat.exe", &[], &icons).unwrap();
            for (i, view) in ["settings", "directory", "newchat"].iter().enumerate() {
                let item = tasks.GetAt::<IShellLinkW>(i as u32).unwrap();
                item.GetIconLocation(&mut path, &mut index).unwrap();
                let actual = PathBuf::from(String::from_utf16_lossy(&path[..path.iter().position(|&c|c==0).unwrap()]));
                assert_eq!(actual, icons[*view]);
                assert_eq!(arguments(&item).unwrap(), format!("\"hubchat://view?name={view}\""));
                let loaded = LoadImageW(std::ptr::null_mut(), path.as_ptr(), IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
                assert!(!loaded.is_null(), "Windows loads the client task glyph");
                assert_ne!(DestroyIcon(loaded), 0);
            }
            let png = std::fs::read(fixture_dir.join("profile-bg.png")).unwrap();
            let background = crate::jumplist_icons::avatar(&dir, &format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))).unwrap();
            let transparent = crate::jumplist_icons::fixture(128, [255, 0, 0, 0]);
            let composed = crate::jumplist_icons::profile_on(&dir, &transparent.meta, Some(&transparent), &background).unwrap();
            let pixels = image::open(&composed).unwrap().to_rgba8();
            assert_eq!(pixels.get_pixel(0,0).0[3], 0);
            assert_eq!(pixels.get_pixel(64,64), image::open(&background).unwrap().to_rgba8().get_pixel(64,64));
            let item = link(r"C:\scratch\hubchat.exe", "Transparent profile", &chat_link("me.123456", "p.123456"), Some(&composed)).unwrap();
            item.GetIconLocation(&mut path, &mut index).unwrap();
            let loaded = LoadImageW(std::ptr::null_mut(), path.as_ptr(), IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
            assert!(!loaded.is_null(), "Windows loads the real client-background profile composite");
            assert_ne!(DestroyIcon(loaded), 0);
        }
    }
    #[test]
    fn a_question_entry_carries_the_card_in_one_encoded_argument() {
        let link = question_link("me.123456", "peer.123456", "7f3c2a10-aaaa-bbbb-cccc-0123456789ab");
        assert!(!link.contains('"'));
        let url = url::Url::parse(&link).unwrap();
        let pairs = url.query_pairs().collect::<std::collections::HashMap<_,_>>();
        assert_eq!(pairs.get("to").unwrap(), "peer.123456");
        assert_eq!(pairs.get("owner").unwrap(), "me.123456");
        assert_eq!(pairs.get("q").unwrap(), "7f3c2a10-aaaa-bbbb-cccc-0123456789ab");
        assert_eq!(url.host_str(), Some("chat"));
        let odd = url::Url::parse(&question_link("me.123456", "p.123456", "a&b=\"c")).unwrap();
        assert_eq!(odd.query_pairs().find(|(k, _)| k == "q").unwrap().1, "a&b=\"c");
    }

    #[test]
    fn a_question_entry_reads_like_orgtrees_attention_entries() {
        assert_eq!(attention_title("Pat", "Ship rc3 to beta?"), "Pat asks: Ship rc3 to beta?");
        assert_eq!(attention_title("Pat", ""), "Pat asks");
        assert_eq!(attention_title("Pat", "two\nlines\there"), "Pat asks: two lines here", "control characters become spaces");
        let long = attention_title("Pat", &"x".repeat(200));
        assert_eq!(long, format!("Pat asks: {}\u{2026}", "x".repeat(59)), "the question is cut at 60 characters");
        assert!(attention_title(&"n".repeat(300), "q").chars().count() <= 200, "a whole title is at most 200 characters");
    }

    #[test]
    fn the_attention_group_has_one_entry_per_question_with_the_card_in_its_argument() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let _apartment = Apartment;
            let exe = r"C:\scratch\hubchat.exe";
            let entries = [
                ContactLink { name: attention_title("Pat", "One?"), target: question_link("me.123456", "pat.123456", "q1"), icon: None },
                ContactLink { name: attention_title("Kim", "Two?"), target: question_link("me.123456", "kim.123456", "q2"), icon: None },
            ];
            let group = attention_collection(exe, &entries).unwrap();
            assert_eq!(group.GetCount().unwrap(), 2);
            let first = group.GetAt::<IShellLinkW>(0).unwrap();
            assert_eq!(arguments(&first).unwrap(), format!("\"{}\"", entries[0].target));
            let props: IPropertyStore = first.cast().unwrap();
            let title = props.GetValue(&TITLE).unwrap();
            assert_eq!(BSTR::try_from(&title).unwrap().to_string(), "Pat asks: One?");
            assert_eq!(attention_collection(exe, &[]).unwrap().GetCount().unwrap(), 0);
        }
    }

    #[test]
    fn chat_activation_encodes_identity_and_contact_as_one_argument() {
        let link = chat_link("me.123456", "peer.123456&other=\"x");
        assert!(!link.contains('"'));
        let url = url::Url::parse(&link).unwrap();
        let pairs = url.query_pairs().collect::<std::collections::HashMap<_,_>>();
        assert_eq!(pairs.get("to").unwrap(), "peer.123456&other=\"x");
        assert_eq!(pairs.get("owner").unwrap(), "me.123456");
    }
    #[test]
    fn shell_link_keeps_title_path_and_activation_without_publishing() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let _apartment = Apartment;
            let item = link(r"C:\scratch\hubchat.exe", "A contact", "hubchat://chat?to=peer.123456&owner=me.123456", None).unwrap();
            let mut args = [0u16; 1024];
            item.GetArguments(&mut args).unwrap();
            let args = String::from_utf16_lossy(&args[..args.iter().position(|&c|c==0).unwrap()]);
            assert_eq!(args, "\"hubchat://chat?to=peer.123456&owner=me.123456\"");
            let props: IPropertyStore = item.cast().unwrap();
            let title = props.GetValue(&TITLE).unwrap();
            assert_eq!(BSTR::try_from(&title).unwrap().to_string(), "A contact");
        }
    }

    #[test]
    fn recent_and_fixed_collections_are_separate_and_icons_are_real_loadable_profile_files() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let _apartment = Apartment;
            let dir = crate::jumplist_icons::test_dir();
            let record = crate::jumplist_icons::fixture(64, [12, 34, 56, 255]);
            let icon = crate::jumplist_icons::resolve(&dir, &record.meta, Some(&record)).unwrap();
            let exe = r"C:\scratch\hubchat.exe";
            let contacts = [ContactLink { name: "A contact".into(), target: chat_link("me.123456", "peer.123456"), icon: Some(icon.clone()) }];
            let (recent, tasks) = collections(exe, &contacts, &HashMap::new()).unwrap();
            assert_eq!(recent.GetCount().unwrap(), 1);
            assert_eq!(tasks.GetCount().unwrap(), 3);
            let item = recent.GetAt::<IShellLinkW>(0).unwrap();
            let mut path = [0u16; 4096]; let mut index = -1;
            item.GetIconLocation(&mut path, &mut index).unwrap();
            let actual = String::from_utf16_lossy(&path[..path.iter().position(|&c|c==0).unwrap()]);
            assert_eq!(std::path::PathBuf::from(actual), icon);
            assert_eq!(index, 0);
            use windows_sys::Win32::UI::WindowsAndMessaging::{LoadImageW, DestroyIcon, IMAGE_ICON, LR_LOADFROMFILE};
            let loaded = LoadImageW(std::ptr::null_mut(), path.as_ptr(), IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
            assert!(!loaded.is_null(), "Windows can load the cached profile ICO");
            assert_ne!(DestroyIcon(loaded), 0);
            for (i, view) in ["settings", "directory", "newchat"].iter().enumerate() {
                let task = tasks.GetAt::<IShellLinkW>(i as u32).unwrap();
                assert_eq!(arguments(&task).unwrap(), format!("\"hubchat://view?name={view}\""));
                task.GetIconLocation(&mut path, &mut index).unwrap();
                let actual = String::from_utf16_lossy(&path[..path.iter().position(|&c|c==0).unwrap()]);
                assert_eq!(actual, exe, "fixed tasks retain the default icon");
            }
            let no_picture = link(exe, "No picture", &chat_link("me.123456", "none.123456"), None).unwrap();
            no_picture.GetIconLocation(&mut path, &mut index).unwrap();
            assert_eq!(String::from_utf16_lossy(&path[..path.iter().position(|&c|c==0).unwrap()]), exe);
        }
    }

    #[test]
    fn picture_metadata_and_byte_arrival_change_the_windows_projection_key() {
        let first = crate::jumplist_icons::fixture(8, [1, 2, 3, 255]);
        let mut stamp = PictureStamp { peer: "peer.123456".into(), meta: Some(first.meta.clone()), available: false, avatar: None, background: None };
        let before = stamp.clone();
        stamp.available = true;
        assert!(stamp != before, "late admitted bytes refresh the fallback icon");
        let before = stamp.clone();
        stamp.meta = Some(crate::jumplist_icons::fixture(8, [4, 5, 6, 255]).meta);
        assert!(stamp != before, "new profile picture refreshes an unchanged contact row");
        let before = stamp.clone();
        stamp.meta = Some(hubchat_core::pictures::PictureRecord::removed(hubchat_core::pictures::next_revision(None).unwrap()).meta);
        assert!(stamp != before, "removal refreshes the default icon");
    }
}

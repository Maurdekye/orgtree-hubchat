//! Android's bounded, identity-guarded contact/avatar projection. No WebView needed.
use hubchat_core::store::{Store, ShortcutContact};
use serde::Serialize;

#[cfg(target_os = "android")]
static LAST: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
pub fn theme_changed() {
    *LAST.lock().unwrap() = None;
    changed();
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ContactIcon {
    peer: String,
    name: String,
    kind: String,
    png: Option<String>,
    /// A feed row's launch link with the owner (K53); a chat row launches its chat link (LauncherShortcuts.kt).
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

/// `project` for one identity: feed rows get their feed link with the owner (K20, K53).
fn project_owned(store: &Store, owner: &str, rows: Vec<ShortcutContact>) -> Result<(Vec<ContactIcon>, Vec<String>), String> {
    let (mut icons, missing) = project_for(store, owner, rows)?;
    for icon in &mut icons {
        icon.link = hubchat_core::store::owned_feed_link(&icon.peer, owner);
    }
    Ok((icons, missing))
}

fn project(store: &Store, rows: Vec<ShortcutContact>) -> Result<(Vec<ContactIcon>, Vec<String>), String> {
    project_for(store, "", rows)
}

/// The rows' icons for `owner`: a feed's picture is the one kept for that identity (`feedPicture`).
fn project_for(store: &Store, owner: &str, rows: Vec<ShortcutContact>) -> Result<(Vec<ContactIcon>, Vec<String>), String> {
    let directory = store.directory().map_err(|e| e.to_string())?;
    let mut missing = vec![];
    let icons = rows.into_iter().take(4).map(|row| {
        // a feed row is the hexagon (K20; LauncherAvatar draws kind "feed")
        let feed = hubchat_core::store::feed_of(&row.peer).is_some();
        let kind = directory.iter().find(|c| c.address == row.peer).map(|c| c.kind.as_str()).unwrap_or("person");
        let meta = store.recent_picture_meta(owner, &row.peer).map_err(|e| e.to_string())?;
        let record = store.recent_picture(owner, &row.peer).map_err(|e| e.to_string())?;
        let png = record.filter(|r| Some(&r.meta) == meta.as_ref())
            .filter(|r| r.decoded().ok().flatten().is_some()).and_then(|r| r.data);
        if png.is_none() && meta.as_ref().is_some_and(|m| m.sha256.is_some()) { missing.push(row.peer.clone()); }
        let kind = if feed { "feed" } else { hubchat_core::kinds::base_kind(kind) };
        Ok(ContactIcon { peer: row.peer, name: row.name, kind: kind.into(), png, link: None })
    }).collect::<Result<Vec<_>, String>>()?;
    Ok((icons, missing))
}

#[cfg(target_os = "android")]
pub fn changed() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RUNNING: AtomicBool = AtomicBool::new(false);
    static DIRTY: AtomicBool = AtomicBool::new(false);
    DIRTY.store(true, Ordering::Release);
    if RUNNING.swap(true, Ordering::AcqRel) { return; }
    let Ok(c) = crate::core::get() else { RUNNING.store(false, Ordering::Release); return; };
    c.rt.spawn(async move {
        // At most four sequential picture fetches per projection; updates from
        // admitted bytes are coalesced, never awaited while identity is locked.
        let mut fetched = std::collections::HashSet::new();
        loop {
            DIRTY.store(false, Ordering::Release);
            let jobs = c.rt.spawn_blocking(|| {
                c.with_shortcut_data(false, Some(4), |owner, rows| {
                    let (icons, missing) = project_owned(&c.store, owner, rows)?;
                    let json = serde_json::to_string(&icons).map_err(|_| "Shortcut data unavailable")?;
                    let mut last = LAST.lock().unwrap();
                    if last.as_ref() != Some(&(owner.to_owned(), json.clone())) {
                        crate::android::update_shortcuts(owner, &json)?;
                        *last = Some((owner.to_owned(), json));
                    }
                    Ok(missing.into_iter().map(|peer| (owner.to_owned(), peer)).collect::<Vec<_>>())
                })
            }).await;
            if let Ok(Ok(jobs)) = jobs {
                for (owner, peer) in jobs {
                    if fetched.insert((owner.clone(), peer.clone())) {
                        if let Ok(engine) = c.engine() {
                            if engine.me().address() == owner { let _ = engine.recent_picture_fetch(&peer).await; }
                        }
                    }
                }
            }
            RUNNING.store(false, Ordering::Release);
            if !DIRTY.swap(false, Ordering::AcqRel) || RUNNING.swap(true, Ordering::AcqRel) { break; }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubchat_core::pictures::{from_png, next_revision, PictureRecord};
    fn picture(color: [u8; 4]) -> PictureRecord {
        let mut bytes = vec![];
        { let mut enc = png::Encoder::new(&mut bytes, 1, 1); enc.set_color(png::ColorType::Rgba);
          enc.set_depth(png::BitDepth::Eight); enc.write_header().unwrap().write_image_data(&color).unwrap(); }
        from_png(next_revision(None).unwrap(), bytes, 1).unwrap()
    }
    #[test]
    fn android_shortcut_icons_refresh_picture_removal_and_missing_bytes_without_reordering() {
        let store = Store::open_in_memory().unwrap();
        let owner = "me.123456";
        store.set_meta("identity.address", owner).unwrap();
        let rows = vec![ShortcutContact { peer: owner.into(), name: "Example Person".into() }];
        let (fallback, missing) = project(&store, rows.clone()).unwrap();
        assert!(fallback[0].png.is_none() && missing.is_empty());
        let first = picture([255, 0, 0, 255]);
        store.merge_picture(owner, owner, &first).unwrap();
        let (with_picture, _) = project(&store, rows.clone()).unwrap();
        assert_eq!(with_picture[0].png, first.data);
        assert_ne!(fallback, with_picture);
        let mut second = picture([0, 0, 255, 255]);
        second.meta.revision = next_revision(Some(&first.meta)).unwrap();
        store.merge_picture(owner, owner, &second).unwrap();
        let (changed, _) = project(&store, rows.clone()).unwrap();
        assert_ne!(with_picture, changed);
        let removed = PictureRecord::removed(next_revision(Some(&second.meta)).unwrap());
        store.merge_picture(owner, owner, &removed).unwrap();
        assert_eq!(project(&store, rows.clone()).unwrap().0, fallback);
        let mut newer = picture([0, 255, 0, 255]);
        newer.meta.revision = next_revision(Some(&removed.meta)).unwrap();
        store.observe_picture(owner, owner, &newer.meta).unwrap();
        let (pending, missing) = project(&store, rows).unwrap();
        assert_eq!(pending, fallback);
        assert_eq!(missing, vec![owner]);
    }
    /// K20, K53: a feed row is the hexagon (kind "feed") with no picture to fetch, and launches its feed link.
    #[test]
    fn a_feed_shortcut_is_a_hexagon_that_launches_its_feed_link() {
        let store = Store::open_in_memory().unwrap();
        let key = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/build";
        let rows = vec![ShortcutContact { peer: key.into(), name: "#build".into() }, ShortcutContact { peer: "p.123456".into(), name: "Pat".into() }];
        let (icons, missing) = project_owned(&store, "me.123456", rows).unwrap();
        assert_eq!((icons[0].kind.as_str(), icons[0].png.is_none()), ("feed", true));
        assert_eq!(icons[0].link.as_deref(), Some("hubchat://feed?hub=96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f&feed=build&owner=me.123456"));
        assert_eq!((icons[1].kind.as_str(), icons[1].link.as_deref()), ("person", None));
        assert!(missing.is_empty());
        let json = serde_json::to_value(&icons).unwrap();
        assert!(json[1].get("link").is_none(), "a chat row's JSON is as before");
    }

    #[test]
    fn android_shortcut_projection_is_bounded_and_name_changes_refresh_fallbacks() {
        let store = Store::open_in_memory().unwrap();
        let rows: Vec<_> = (0..8).map(|i| ShortcutContact { peer: format!("p{i}.123456"), name: format!("Name {i}") }).collect();
        let first = project(&store, rows.clone()).unwrap().0;
        assert_eq!(first.len(), 4);
        assert_eq!(first.iter().map(|r| &r.peer).collect::<Vec<_>>(), rows[..4].iter().map(|r| &r.peer).collect::<Vec<_>>());
        let mut renamed = rows; renamed[0].name = "New Name".into();
        assert_ne!(first, project(&store, renamed).unwrap().0);
        assert!(project(&store, vec![]).unwrap().0.is_empty());
    }
    #[test]
    fn android_shortcut_projection_classifies_system_kind() {
        let store = Store::open_in_memory().unwrap();
        let sys = "weather.555555";
        let hub = "http://hub.local";
        store.add_hub(hub, "2026-12-06T00:00:00Z").unwrap();
        store.upsert_roster(hub, &[hubchat_core::hub::RosterEntry {
            slug: sys.into(),
            org_name: "Weather Bot".into(),
            username: "weather".into(),
            kind: "system/Weather".into(),
            blurb: String::new(),
            online: true,
            busy: false,
            dnd: false,
            active: false,
            last_seen: None,
            active_at: None,
            picture: None,
            picture_owner: None,
            language: None,
            name_at: None,
            about_at: None,
            kind_at: None,
        }]).unwrap();
        let (icons, _) = project(&store, vec![ShortcutContact { peer: sys.into(), name: "Weather Bot".into() }]).unwrap();
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].kind, "system");
    }
}

//! The picture of a message notification and of Android's launcher rows: the one the chat list shows for that chat
//! (docs/notification-pictures.md). Read from the store when the notification is made, so it is there too when a push
//! or the periodic check wakes the closed app. Nothing here waits for a hub.
use hubchat_core::store::{Contact, Store};
use serde::Serialize;

/// What an avatar is drawn from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Avatar {
    pub peer: String,
    pub name: String,
    /// The contact's base kind; "feed" (the hexagon); "thread" (a thread's own picture, a rounded square).
    pub kind: String,
    /// Its picture (base64 PNG); none: initials.
    pub png: Option<String>,
}

/// A notification's avatar.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NoticeAvatar {
    /// Whose notification it is (our address).
    pub me: String,
    /// What the chat is called: the contact, "contact · thread", the feed.
    pub label: String,
    #[serde(flatten)]
    pub avatar: Avatar,
    /// A feed's post: who wrote it.
    pub sender: Option<Avatar>,
}

/// A contact's or a feed's avatar, and whether its picture is known but its bytes aren't here yet.
pub fn avatar(store: &Store, me: &str, directory: &[Contact], peer: &str, name: &str) -> Result<(Avatar, bool), String> {
    let feed = hubchat_core::store::feed_of(peer).is_some();
    let kind = directory.iter().find(|c| c.address == peer).map(|c| c.kind.as_str()).unwrap_or("person");
    let meta = store.recent_picture_meta(me, peer).map_err(|e| e.to_string())?;
    let record = store.recent_picture(me, peer).map_err(|e| e.to_string())?;
    let png = record.filter(|r| Some(&r.meta) == meta.as_ref())
        .filter(|r| r.decoded().ok().flatten().is_some()).and_then(|r| r.data);
    let missing = png.is_none() && meta.as_ref().is_some_and(|m| m.sha256.is_some());
    let kind = if feed { "feed" } else { hubchat_core::kinds::base_kind(kind) };
    Ok((Avatar { peer: peer.into(), name: name.into(), kind: kind.into(), png }, missing))
}

/// The avatar of a notification of the chat or feed `peer` (`from`: a post's author), and the chats whose pictures to
/// fetch for the next one. A thread shows its own picture if it has one, else its contact's.
pub fn of_notice(store: &Store, me: &str, peer: &str, from: Option<&str>) -> Result<(NoticeAvatar, Vec<String>), String> {
    let directory = store.directory().map_err(|e| e.to_string())?;
    let mut missing = vec![];
    let mut one = |peer: &str, name: &str| -> Result<Avatar, String> {
        let (a, fetch) = avatar(store, me, &directory, peer, name)?;
        if fetch { missing.push(peer.to_owned()); }
        Ok(a)
    };
    let called = |address: &str| store.display_name(address).ok().flatten().unwrap_or_else(|| address.to_owned());
    if hubchat_core::store::feed_of(peer).is_some() {
        let label = crate::core::feed_label(store, peer);
        let avatar = one(peer, &label)?;
        let sender = from.map(|f| one(f, &called(f))).transpose()?;
        return Ok((NoticeAvatar { me: me.into(), label, avatar, sender }, missing));
    }
    let (contact, thread) = hubchat_core::chat::split(peer);
    let name = called(contact);
    let label = hubchat_core::chat::titled(&name, thread);
    let mut avatar = one(contact, &name)?;
    if let Some(thread) = thread {
        let own = store.thread_picture(me, contact, thread).map_err(|e| e.to_string())?
            .filter(|r| r.decoded().ok().flatten().is_some()).and_then(|r| r.data);
        let known = store.thread_picture_meta_all(contact, thread).map_err(|e| e.to_string())?;
        if own.is_some() {
            avatar = Avatar { peer: peer.into(), name: name.clone(), kind: "thread".into(), png: own };
        } else if known.is_some_and(|m| m.sha256.is_some()) {
            missing.push(peer.to_owned());
        }
    }
    avatar.peer = peer.to_owned();
    Ok((NoticeAvatar { me: me.into(), label, avatar, sender: None }, missing))
}

/// The avatars the window drew ahead for this computer's notifications (src/lib/noticeAvatars.ts), one file per chat.
/// Android draws its own from what `of_notice` says.
#[cfg(any(windows, target_os = "linux"))]
pub mod drawn {
    use std::path::{Path, PathBuf};

    const DIR: &str = "notice-avatars";

    fn file(data: &Path, me: &str, peer: &str) -> PathBuf {
        data.join(DIR).join(format!("{}.png", hubchat_core::pictures::file_key(me, peer)))
    }

    /// Beside each drawing: whose it is and what it was drawn from, so that a start draws only what is new.
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Note {
        me: String,
        peer: String,
        from: String,
    }

    /// The chats of `me` that have a drawing, and what each was drawn from.
    pub fn kept(data: &Path, me: &str) -> std::collections::BTreeMap<String, String> {
        std::fs::read_dir(data.join(DIR)).into_iter().flatten().flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json") && p.with_extension("png").is_file())
            .filter_map(|p| serde_json::from_slice::<Note>(&std::fs::read(p).ok()?).ok())
            .filter(|n| n.me == me)
            .map(|n| (n.peer, n.from))
            .collect()
    }

    /// The PNG with nothing but its picture: WebKit on Linux adds its colour space and bit depth (`sRGB`, `sBIT`), and
    /// the picture check takes no such chunks.
    fn plain(png: &[u8]) -> Option<Vec<u8>> {
        let (mut out, mut rest) = (png.get(..8)?.to_vec(), &png[8..]);
        while !rest.is_empty() {
            let len = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
            let chunk = rest.get(..len.checked_add(12)?)?;
            if !matches!(&chunk[4..8], b"sRGB" | b"sBIT") {
                out.extend_from_slice(chunk);
            }
            rest = &rest[chunk.len()..];
        }
        Some(out)
    }

    /// Keep the drawing (a 128 px PNG as a data URL). `from`: what it was drawn from; empty for one to draw again.
    pub fn keep(data: &Path, me: &str, peer: &str, png_url: &str, from: &str) -> Option<()> {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD.decode(png_url.strip_prefix("data:image/png;base64,")?).ok()?;
        let bytes = plain(&bytes)?;
        hubchat_core::pictures::from_png(hubchat_core::pictures::next_revision(None).ok()?, bytes.clone(), 128).ok()?;
        let at = file(data, me, peer);
        std::fs::create_dir_all(at.parent()?).ok()?;
        let (part, note) = (at.with_extension("part"), at.with_extension("json"));
        // the note goes first and comes last: it never stands beside another drawing
        let _ = std::fs::remove_file(&note);
        std::fs::write(&part, bytes).ok()?;
        std::fs::rename(&part, &at).ok()?;
        if !from.is_empty() {
            std::fs::write(&note, serde_json::to_vec(&Note { me: me.into(), peer: peer.into(), from: from.into() }).ok()?).ok()?;
        }
        Some(())
    }

    /// The drawing for a notification: a thread has its contact's while its own isn't drawn, or when it has none.
    pub fn of(data: &Path, a: &super::NoticeAvatar) -> Option<PathBuf> {
        let (peer, kind) = (a.avatar.peer.as_str(), a.avatar.kind.as_str());
        let own = (kind == "thread" || kind == "feed").then_some(peer);
        let contact = (kind != "feed").then(|| hubchat_core::chat::split(peer).0);
        own.into_iter().chain(contact).map(|p| file(data, &a.me, p)).find(|p| p.is_file())
    }

    /// Signed out or started over.
    pub fn forget(data: &Path) {
        let _ = std::fs::remove_dir_all(data.join(DIR));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubchat_core::pictures::{from_png, next_revision, PictureRecord};

    const ME: &str = "me.123456";
    fn picture(color: [u8; 4]) -> PictureRecord {
        let mut bytes = vec![];
        { let mut enc = png::Encoder::new(&mut bytes, 1, 1); enc.set_color(png::ColorType::Rgba);
          enc.set_depth(png::BitDepth::Eight); enc.write_header().unwrap().write_image_data(&color).unwrap(); }
        from_png(next_revision(None).unwrap(), bytes, 1).unwrap()
    }
    fn store() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.set_meta("identity.address", ME).unwrap();
        s.add_hub("http://hub.invalid", "2026-12-29T00:00:00Z").unwrap();
        let who = |slug: &str, kind: &str, name: &str| serde_json::from_value(serde_json::json!({ "slug": slug, "kind": kind, "org_name": name })).unwrap();
        s.set_roster("http://hub.invalid", &[who("pat.4d5e6f", "person", "Pat Example"), who("acme.111111", "org", "Acme")]).unwrap();
        s
    }

    #[test]
    fn a_contacts_notice_has_its_picture_or_what_its_initials_need() {
        let s = store();
        let (n, missing) = of_notice(&s, ME, "acme.111111", None).unwrap();
        assert_eq!((n.label.as_str(), n.avatar.kind.as_str(), &n.avatar.png, n.me.as_str()), ("Acme", "org", &None, ME));
        assert!(missing.is_empty());
        let own = picture([255, 0, 0, 255]);
        s.merge_picture(ME, ME, &own).unwrap();
        assert_eq!(of_notice(&s, ME, ME, None).unwrap().0.avatar.png, own.data);
        // known, but its bytes aren't here: initials now, fetched for the next one
        let mut newer = picture([0, 255, 0, 255]);
        newer.meta.revision = next_revision(Some(&own.meta)).unwrap();
        s.observe_picture(ME, ME, &newer.meta).unwrap();
        let (n, missing) = of_notice(&s, ME, ME, None).unwrap();
        assert_eq!((n.avatar.png, missing), (None, vec![ME.to_owned()]));
        // someone no list names yet
        let (n, _) = of_notice(&s, ME, "new.abcdef", None).unwrap();
        assert_eq!((n.label.as_str(), n.avatar.kind.as_str()), ("new.abcdef", "person"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_drawing_is_kept_per_identity_and_chat_until_sign_out() {
        use base64::Engine as _;
        let dir = std::env::temp_dir().join(format!("hc-notice-{}", next_revision(None).unwrap()));
        let mut png = vec![];
        { let mut enc = png::Encoder::new(&mut png, 128, 128); enc.set_color(png::ColorType::Rgba); enc.set_depth(png::BitDepth::Eight);
          enc.write_header().unwrap().write_image_data(&[7; 128 * 128 * 4]).unwrap(); }
        let url = |b: &[u8]| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b));
        let notice = |me: &str, peer: &str, kind: &str| NoticeAvatar { me: me.into(), label: String::new(), sender: None,
            avatar: Avatar { peer: peer.into(), name: String::new(), kind: kind.into(), png: None } };
        assert_eq!(drawn::keep(&dir, ME, "acme.111111", &url(&png), "a"), Some(()));
        assert_eq!(drawn::keep(&dir, ME, "acme.111111", &url(b"not a picture"), "b"), None);
        assert_eq!(drawn::kept(&dir, ME).into_iter().collect::<Vec<_>>(), [("acme.111111".to_owned(), "a".to_owned())]);
        // WebKit on Linux says more about the colours than Chromium: the same drawing is kept
        let chunk = |kind: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes()[..], kind, data, &[0; 4]].concat();
        let webkit = [&png[..33], &chunk(b"sRGB", &[0]), &chunk(b"sBIT", &[8; 4]), &png[33..]].concat();
        assert_eq!(drawn::keep(&dir, ME, "acme.111111", &url(&webkit), "a"), Some(()));
        assert!(drawn::kept(&dir, "other.222222").is_empty());
        let kept = drawn::of(&dir, &notice(ME, "acme.111111", "org")).unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), png);
        assert_eq!(drawn::of(&dir, &notice(ME, "acme.111111/release", "org")), Some(kept.clone()), "a thread has its contact's");
        assert_eq!(drawn::of(&dir, &notice(ME, "acme.111111/release", "thread")), Some(kept.clone()), "also while its own isn't drawn");
        assert_eq!(drawn::keep(&dir, ME, "acme.111111/release", &url(&png), ""), Some(()));
        assert_ne!(drawn::of(&dir, &notice(ME, "acme.111111/release", "thread")).unwrap(), kept);
        assert_eq!(drawn::kept(&dir, ME).len(), 1, "one to draw again isn't counted");
        assert_eq!(drawn::of(&dir, &notice("other.222222", "acme.111111", "org")), None);
        drawn::forget(&dir);
        assert_eq!(drawn::of(&dir, &notice(ME, "acme.111111", "org")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_posts_notice_is_the_feeds_and_names_its_author() {
        let s = store();
        let key = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/build";
        let (n, _) = of_notice(&s, ME, key, Some("pat.4d5e6f")).unwrap();
        assert_eq!((n.label.as_str(), n.avatar.kind.as_str()), ("#build", "feed"));
        let by = n.sender.unwrap();
        assert_eq!((by.name.as_str(), by.kind.as_str()), ("Pat Example", "person"));
    }

    #[test]
    fn a_threads_notice_has_the_contacts_avatar_unless_the_thread_has_a_picture() {
        let s = store();
        let (n, _) = of_notice(&s, ME, "acme.111111/release", None).unwrap();
        assert_eq!((n.label.as_str(), n.avatar.name.as_str(), n.avatar.kind.as_str(), n.avatar.peer.as_str()), ("Acme · release", "Acme", "org", "acme.111111/release"));
    }
}

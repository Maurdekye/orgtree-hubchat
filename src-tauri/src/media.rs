//! Images in the chat: previews of image attachments in the bubble (user
//! 23:29Z, design att-img), and images (since 2026-10-29 any file) pasted into the composer (user 23:40Z).
//!
//! A preview comes from a copy in the app's own previews folder: what we
//! sent is copied there the first time it shows, and an incoming image this
//! device hasn't downloaded is fetched there once, so showing it never puts
//! a file in Downloads (Download still does). Deleting the message deletes
//! its copies.

use std::io::Read;
use std::path::PathBuf;
use std::sync::Once;

use crate::commands::on_core;
use crate::core;

/// Images bigger than this keep the file card (and its Download).
pub const MAX_PREVIEW_BYTES: u64 = 20 * 1024 * 1024;
const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
/// Pasted images nobody sent are swept after this long.
const PASTED_KEEP: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

type R<T> = Result<T, String>;

fn s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn is_image(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The most bytes of a file with this name that the chat reads to show it: a picture, or an invite file (three kinds) for its card.
/// None: such a file shows nothing of its content.
fn shown_max(name: &str) -> Option<u64> {
    if is_image(name) {
        Some(MAX_PREVIEW_BYTES)
    } else if hubchat_core::invite_file::InviteKind::of(name).is_some() {
        Some(hubchat_core::invite_file::MAX_INVITE_FILE_BYTES as u64)
    } else {
        None
    }
}

/// Our own ids, kept to safe path characters all the same.
fn safe(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn previews_dir(c: &core::Core) -> PathBuf {
    c.dir.join("previews")
}

fn preview_path(c: &core::Core, message_id: &str, local_id: &str) -> PathBuf {
    previews_dir(c).join(safe(message_id)).join(safe(local_id))
}

/// A picked or downloaded file of at most `max` bytes: a path, or on Android a content:// URI.
fn read_source(c: &core::Core, source: &str, max: u64) -> R<Vec<u8>> {
    let f = c.platform().open_source(source).map_err(s)?;
    let mut b = Vec::new();
    f.take(max + 1).read_to_end(&mut b).map_err(s)?;
    if b.len() as u64 > max {
        return Err("too big for a preview".into());
    }
    Ok(b)
}

/// Drop the copies of messages that are gone.
fn sweep_previews(c: &core::Core) {
    if let Ok(rd) = std::fs::read_dir(previews_dir(c)) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if matches!(c.store.message(&id), Ok(None)) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// Once per process: the copies of messages that went while we weren't
/// looking (deleted on another device, say), and pasted images older than a
/// week.
fn sweep(c: &core::Core) {
    sweep_previews(c);
    if let Ok(rd) = std::fs::read_dir(c.dir.join("pasted")) {
        for e in rd.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > PASTED_KEEP);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// The bytes of an image attachment for its preview in the chat, or of an invite file for its card
/// (src/components/InviteCard.tsx).
#[tauri::command]
pub async fn hc_attachment_preview(message_id: String, local_id: String) -> R<tauri::ipc::Response> {
    let c = core::get()?;
    static SWEEP: Once = Once::new();
    SWEEP.call_once(|| sweep(c));
    let m = c.store.message(&message_id).map_err(s)?.ok_or("no such message")?;
    let a = m
        .attachments
        .iter()
        .find(|a| a.local_id == local_id)
        .ok_or("no such attachment")?;
    let max = shown_max(&a.name).filter(|max| a.bytes <= *max).ok_or("no preview for this file")?;
    let copy = preview_path(c, &message_id, &local_id);
    if let Ok(b) = std::fs::read(&copy) {
        return Ok(tauri::ipc::Response::new(b));
    }
    // sent from this device: the staged copy or original, while still there
    if m.outgoing {
        let bytes = a
            .staged_path
            .as_ref()
            .and_then(|p| read_source(c, p, max).ok())
            .or_else(|| a.source.as_ref().and_then(|src| read_source(c, src, max).ok()));
        if let Some(b) = bytes {
            // kept, so the preview outlives the original (moved, deleted, or
            // an Android picker's permission that ends with the app)
            if let Some(dir) = copy.parent() {
                if std::fs::create_dir_all(dir).is_ok() {
                    let _ = std::fs::write(&copy, &b);
                }
            }
            return Ok(tauri::ipc::Response::new(b));
        }
    }
    // downloaded already: read it from where downloads went, unless the
    // user has moved or deleted it since
    if let Some(p) = &a.local_path {
        if let Ok(b) = read_source(c, p, max) {
            return Ok(tauri::ipc::Response::new(b));
        }
    }
    // otherwise from the hub, as for a received picture: this covers our own
    // messages sent from another device of this identity (user 2026-10-09
    // 11:34Z), and a sent original that has since gone
    let e = c.engine()?;
    let dest = copy.clone();
    on_core(async move { e.fetch_preview(&message_id, &local_id, &dest).await.map_err(s) }).await?;
    std::fs::read(&copy).map(tauri::ipc::Response::new).map_err(s)
}

/// The bytes of an image the composer holds (picked, dropped or pasted, not
/// sent yet), for its thumbnail (user 2026-10-09 07:06Z): the same images
/// and size limit as the chat's previews.
#[tauri::command]
pub async fn hc_file_preview(source: String, name: String) -> R<tauri::ipc::Response> {
    if !is_image(&name) {
        return Err("no preview for this file".into());
    }
    let c = core::get()?;
    let f = c.platform().open_source(&source).map_err(s)?;
    let mut b = Vec::new();
    f.take(MAX_PREVIEW_BYTES + 1).read_to_end(&mut b).map_err(s)?;
    if b.len() as u64 > MAX_PREVIEW_BYTES {
        return Err("too big for a preview".into());
    }
    Ok(tauri::ipc::Response::new(b))
}

/// After Delete chat: the copies of every message that is gone.
pub fn forget_gone() {
    if let Ok(c) = core::get() {
        sweep_previews(c);
    }
}

/// Delete the preview copies of these messages (after Delete for me).
pub fn forget(message_ids: &[String]) {
    let Ok(c) = core::get() else { return };
    for id in message_ids {
        let _ = std::fs::remove_dir_all(previews_dir(c).join(safe(id)));
    }
}

/// The longest name a pasted file is saved under.
const PASTED_NAME_MAX: usize = 150;

/// The name a pasted file is saved under, from the page's `x-name` header: the file's own name (any kind of file
/// since the composer takes pasted files, an image by its time-stamped name), reduced to its last path component,
/// with the characters Windows refuses replaced and a device name (CON, NUL, COM1...) made an ordinary one. A name
/// that is missing or empty after that is `pasted.png`.
fn pasted_file_name(given: Option<&str>) -> String {
    let last = given.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_matches(['.', ' ']);
    if clean.is_empty() {
        return "pasted.png".into();
    }
    let mut name: String = clean.chars().take(PASTED_NAME_MAX).collect();
    let device = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| device.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'));
    if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
        name.insert(0, '_');
    }
    name
}

/// A pasted file (raw bytes in the request body, its name in the
/// `x-name` header) saved as a file the composer can attach. Returns the path.
#[tauri::command]
pub fn hc_save_pasted(request: tauri::ipc::Request<'_>) -> R<String> {
    let data = pasted_bytes(request.body()).ok_or("expected the file's bytes")?;
    if data.is_empty() {
        return Err("the pasted file is empty".into());
    }
    let name = pasted_file_name(request.headers().get("x-name").and_then(|v| v.to_str().ok()));
    let dir = core::get()?.dir.join("pasted");
    std::fs::create_dir_all(&dir).map_err(s)?;
    // a name with no extension stays without one: `notes`, `notes-2`
    let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
    let path = (1..)
        .map(|i| if i == 1 { dir.join(&name) } else { dir.join(format!("{stem}-{i}{ext}")) })
        .find(|p| !p.exists())
        .expect("unbounded");
    std::fs::write(&path, data).map_err(s)?;
    Ok(path.to_string_lossy().into_owned())
}

/// A pasted image's bytes as they arrive: raw on desktop. On Android, whose
/// WebView can't read request bodies, Hubchat sends `{"b64": "..."}` (one
/// string, about 4/3 of the size; src/api.ts savePasted); Tauri's own JSON
/// array of numbers is still read for an older page, but costs many times the
/// file in memory (a multi-MB sketch, docket hubchat-take-in-itamar-s-sketch).
fn pasted_bytes(body: &tauri::ipc::InvokeBody) -> Option<std::borrow::Cow<'_, [u8]>> {
    use base64::Engine;
    match body {
        tauri::ipc::InvokeBody::Raw(data) => Some(data.as_slice().into()),
        tauri::ipc::InvokeBody::Json(serde_json::Value::Object(o)) => o
            .get("b64")
            .and_then(|v| v.as_str())
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .map(Into::into),
        tauri::ipc::InvokeBody::Json(serde_json::Value::Array(items)) => items
            .iter()
            .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
            .collect::<Option<Vec<u8>>>()
            .map(Into::into),
        _ => None,
    }
}

/// Where a feed file's preview copy is kept: apart from the chats' copies
/// (their sweep goes by message id), under the feed's key and the post's id,
/// both written in hex so the sweep can read them back.
fn feed_preview_path(c: &core::Core, key: &str, id: &str, file: &str) -> PathBuf {
    c.dir.join("feed-previews").join(hex::encode(key)).join(hex::encode(id)).join(safe(file))
}

/// Once per process: the copies of feed posts no longer kept here (removed by
/// their author, or of a feed that left the list), as for chats.
fn sweep_feed_previews(c: &core::Core) {
    let Ok(e) = c.engine() else { return };
    let Ok(feeds) = std::fs::read_dir(c.dir.join("feed-previews")) else { return };
    for f in feeds.flatten() {
        let key = hex::decode(f.file_name().to_string_lossy().as_bytes()).ok().and_then(|b| String::from_utf8(b).ok());
        let Some(key) = key else {
            let _ = std::fs::remove_dir_all(f.path());
            continue;
        };
        for p in std::fs::read_dir(f.path()).into_iter().flatten().flatten() {
            let id = hex::decode(p.file_name().to_string_lossy().as_bytes()).ok().and_then(|b| String::from_utf8(b).ok());
            if !id.is_some_and(|id| matches!(e.feed_post_kept(&key, &id), Ok(true))) {
                let _ = std::fs::remove_dir_all(p.path());
            }
        }
        let _ = std::fs::remove_dir(f.path());
    }
}

/// `feedFilePreview` (Mail hub 2.11.0 feeds, K24), the twin of
/// `hc_attachment_preview`: a previewable picture's bytes from its kept copy,
/// this device's file (our own post's, kept as a copy; a finished download),
/// or once from the hub into the copy, never into Downloads. Only a file of a
/// stored post of that feed; the window asks only while its post is on screen.
/// It marks nothing read.
pub async fn feed_file_preview(key: String, id: String, file: String) -> R<tauri::ipc::Response> {
    let c = core::get()?;
    static SWEEP: Once = Once::new();
    SWEEP.call_once(|| sweep_feed_previews(c));
    let e = c.engine()?;
    let info = e.feed_preview_info(&key, &id, &file).map_err(s)?;
    let max = shown_max(&info.name).filter(|max| info.bytes <= *max).ok_or("no preview for this file")?;
    let copy = feed_preview_path(c, &key, &id, &file);
    if let Ok(b) = std::fs::read(&copy) {
        return Ok(tauri::ipc::Response::new(b));
    }
    for source in &info.sources {
        if let Ok(b) = read_source(c, source, max) {
            if info.own {
                if let Some(dir) = copy.parent() {
                    if std::fs::create_dir_all(dir).is_ok() {
                        let _ = std::fs::write(&copy, &b);
                    }
                }
            }
            return Ok(tauri::ipc::Response::new(b));
        }
    }
    let dest = copy.clone();
    on_core(async move { e.feed_fetch_preview(&key, &id, &file, &dest, max).await.map_err(s) }).await?;
    std::fs::read(&copy).map(tauri::ipc::Response::new).map_err(s)
}

/// Inline video and audio (Hubchat 1.2.7): the hcmedia scheme a chat's player
/// reads an attachment through, `http://hcmedia.localhost/<message id>%2F<local
/// id>` (src/lib/media.ts builds it). Each request is one range, answered a
/// bounded piece at a time from this device's copy or the hub
/// (hubchat_core::media), never saved. Only the main window's page may ask.
pub fn media_protocol<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    if ctx.webview_label() != "main" {
        return responder.respond(refused(403));
    }
    // a feed file (Mail hub 2.11.0 feeds, api.ts feedMediaUrl) or a chat's attachment
    let feed = hubchat_core::media::feed_media_ids(request.uri().path());
    let chat = hubchat_core::media::media_ids(request.uri().path());
    if feed.is_none() && chat.is_none() {
        return responder.respond(refused(404));
    }
    let range = request
        .headers()
        .get(tauri::http::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    tauri::async_runtime::spawn(async move {
        let got = match core::get().and_then(|c| c.engine()) {
            Ok(e) => {
                on_core(async move {
                    Ok(match (feed, chat) {
                        (Some((key, id, file)), _) => e.feed_media_range(&key, &id, &file, range.as_deref(), None).await,
                        (None, Some((message_id, local_id))) => e.media_range(&message_id, &local_id, range.as_deref()).await,
                        (None, None) => unreachable!(),
                    })
                })
                .await
            }
            Err(e) => Err(e),
        };
        responder.respond(match got {
            Ok(Ok(answer)) => media_answer(answer),
            Ok(Err(e)) => refused(hubchat_core::media::refusal_status(&e)),
            // still starting, or no identity yet
            Err(_) => refused(503),
        });
    });
}

fn media_answer(answer: hubchat_core::media::MediaAnswer) -> tauri::http::Response<Vec<u8>> {
    use hubchat_core::media::MediaAnswer;
    let r = tauri::http::Response::builder().header("Cache-Control", "no-store");
    let r = match answer {
        MediaAnswer::Part { content_type, span, total, body } => r
            .status(206)
            .header("Content-Type", content_type)
            .header("Content-Range", format!("bytes {}-{}/{total}", span.start, span.end))
            .header("Content-Length", body.len())
            .header("Accept-Ranges", "bytes")
            .body(body),
        MediaAnswer::Unsatisfiable { total } => {
            let r = r.status(416).header("Accept-Ranges", "bytes");
            match total {
                Some(t) => r.header("Content-Range", format!("bytes */{t}")),
                None => r,
            }
            .body(Vec::new())
        }
    };
    r.unwrap_or_else(|_| refused(500))
}

fn refused(status: u16) -> tauri::http::Response<Vec<u8>> {
    let mut r = tauri::http::Response::new(Vec::new());
    *r.status_mut() = tauri::http::StatusCode::from_u16(status).unwrap_or(tauri::http::StatusCode::INTERNAL_SERVER_ERROR);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_by_extension() {
        assert!(is_image("Screenshot 2026-10-09.PNG"));
        assert!(is_image("a.jpeg") && is_image("b.jpg") && is_image("c.gif") && is_image("d.webp"));
        assert!(!is_image("notes.txt") && !is_image("png") && !is_image("archive.png.zip"));
    }

    #[test]
    fn a_picture_and_an_invite_show_their_content_and_nothing_else_does() {
        assert_eq!(shown_max("a.PNG"), Some(MAX_PREVIEW_BYTES));
        assert_eq!(shown_max("Office.MailHub-Invite"), Some(16 * 1024));
        assert_eq!(shown_max("pc1.org-invite"), Some(16 * 1024));
        assert_eq!(shown_max("PC1.Orgtree-Invite"), Some(16 * 1024));
        assert_eq!(shown_max("office.json"), None);
        assert_eq!(shown_max("office.mailhub-invite.exe"), None);
    }

    #[test]
    fn pasted_bytes_come_raw_or_as_a_json_array() {
        use tauri::ipc::InvokeBody;
        let raw = InvokeBody::Raw(vec![137, 80, 78, 71]);
        assert_eq!(pasted_bytes(&raw).as_deref(), Some(&[137u8, 80, 78, 71][..]));
        let json = InvokeBody::Json(serde_json::json!([137, 80, 78, 71]));
        assert_eq!(pasted_bytes(&json).as_deref(), Some(&[137u8, 80, 78, 71][..]));
        assert_eq!(pasted_bytes(&InvokeBody::Json(serde_json::json!([1, 256]))), None);
        assert_eq!(pasted_bytes(&InvokeBody::Json(serde_json::json!({"a": 1}))), None);
        // Android: one base64 string (src/api.ts savePasted), never a number per byte
        assert_eq!(pasted_bytes(&InvokeBody::Json(serde_json::json!({"b64": "iVBORw=="}))).as_deref(), Some(&[137u8, 80, 78, 71][..]));
        assert_eq!(pasted_bytes(&InvokeBody::Json(serde_json::json!({"b64": "not base64!"}))), None);
    }

    #[test]
    fn a_pasted_file_keeps_its_own_name() {
        assert_eq!(pasted_file_name(Some("report.pdf")), "report.pdf");
        assert_eq!(pasted_file_name(Some("Q3 plan (final).xlsx")), "Q3 plan (final).xlsx");
        assert_eq!(pasted_file_name(Some("noext")), "noext");
        assert_eq!(pasted_file_name(Some("pasted-20261029-101010.png")), "pasted-20261029-101010.png");
    }

    #[test]
    fn a_pasted_name_cannot_leave_the_folder_or_be_a_device() {
        assert_eq!(pasted_file_name(Some("..\\..\\evil.exe")), "evil.exe");
        assert_eq!(pasted_file_name(Some("../a/b.txt")), "b.txt");
        assert_eq!(pasted_file_name(Some("a:b*c?.txt")), "a_b_c_.txt");
        assert_eq!(pasted_file_name(Some("CON.txt")), "_CON.txt");
        assert_eq!(pasted_file_name(Some("nul")), "_nul");
        assert_eq!(pasted_file_name(Some("COM1")), "_COM1");
        assert_eq!(pasted_file_name(Some("COM10.txt")), "COM10.txt");
    }

    #[test]
    fn a_missing_or_empty_pasted_name_is_a_png() {
        assert_eq!(pasted_file_name(None), "pasted.png");
        assert_eq!(pasted_file_name(Some("")), "pasted.png");
        assert_eq!(pasted_file_name(Some(" . ")), "pasted.png");
        assert_eq!(pasted_file_name(Some("a/")), "pasted.png");
    }

    #[test]
    fn a_long_pasted_name_is_cut() {
        let long = format!("{}.pdf", "x".repeat(400));
        assert!(pasted_file_name(Some(&long)).chars().count() <= 150);
    }

    #[test]
    fn ids_stay_inside_the_folder() {
        assert_eq!(safe("../x"), "___x");
        assert_eq!(safe("m-1_a"), "m-1_a");
    }
}

//! Android in-process hcmedia JNI bridge (`MediaWebViewClient.kt` +
//! `MediaStream.kt`). Answers `http://hcmedia.localhost/<msg>%2F<local>`
//! directly inside the WebView without opening a local port or passing through
//! wry's single-chunk `ByteArrayInputStream` binding.
//!
//! Pure stream-handle lifecycle and metadata wire formatting compile on host
//! targets under `#[cfg(test)]`; the JNI entry points compile only on Android.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use hubchat_core::hub::CancelFlag;
use hubchat_core::media::MediaMeta;

/// Active Android `HcMediaInputStream` handles mapped to their per-stream
/// `CancelFlag`. `close()` cancels the flag without blocking so an in-flight
/// chunk read on Chromium's thread pool aborts promptly.
#[derive(Default)]
struct ActiveStreams {
    next: AtomicU64,
    flags: Mutex<HashMap<u64, CancelFlag>>,
}

impl ActiveStreams {
    fn register(&self) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.flags.lock().unwrap().insert(id, CancelFlag::default());
        id
    }

    fn flag(&self, id: u64) -> Option<CancelFlag> {
        self.flags.lock().unwrap().get(&id).cloned()
    }

    fn close(&self, id: u64) -> bool {
        if let Some(flag) = self.flags.lock().unwrap().remove(&id) {
            flag.cancel();
            true
        } else {
            false
        }
    }
}

#[cfg(target_os = "android")]
static STREAMS: std::sync::LazyLock<ActiveStreams> = std::sync::LazyLock::new(ActiveStreams::default);

/// Wire format returned by `mediaOpen`: `"200\n<content-type>\n<total>"` on
/// success, or `"<http-status>"` on refusal.
fn format_open_ok(meta: MediaMeta) -> String {
    format!("200\n{}\n{}", meta.content_type, meta.total)
}

fn format_open_err(status: u16) -> String {
    status.to_string()
}

#[cfg(target_os = "android")]
mod jni_bridge {
    use super::{format_open_err, format_open_ok, STREAMS};
    use hubchat_core::media::{feed_media_ids, media_ids, refusal_status, MediaAnswer};
    use jni::objects::{JClass, JObject, JString};
    use jni::sys::{jbyteArray, jlong, jstring};
    use jni::JNIEnv;

    fn media_open(mut env: JNIEnv, path: JString) -> jstring {
        let reply = (|| -> Result<String, u16> {
            let raw = env.get_string(&path).map(String::from).map_err(|_| 400u16)?;
            let c = crate::core::get().map_err(|_| 503u16)?;
            let e = c.engine().map_err(|_| 503u16)?;
            // a feed file (Mail hub 2.11.0 feeds) or a chat's attachment
            let meta = if let Some((key, id, file)) = feed_media_ids(&raw) {
                c.rt.block_on(e.feed_media_meta(&key, &id, &file))
            } else {
                let Some((message_id, local_id)) = media_ids(&raw) else {
                    return Err(404);
                };
                c.rt.block_on(e.media_meta(&message_id, &local_id))
            };
            match meta {
                Ok(meta) => Ok(format_open_ok(meta)),
                Err(err) => Err(refusal_status(&err)),
            }
        })()
        .unwrap_or_else(format_open_err);
        env.new_string(reply).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }

    fn media_register() -> jlong {
        STREAMS.register() as jlong
    }

    fn media_read(mut env: JNIEnv, handle: jlong, path: JString, start: jlong, end_inclusive: jlong) -> jbyteArray {
        let bytes = (|| -> Option<Vec<u8>> {
            if handle <= 0 || start < 0 || end_inclusive < start {
                return None;
            }
            let cancel = STREAMS.flag(handle as u64)?;
            if cancel.is_cancelled() {
                return None;
            }
            let raw = env.get_string(&path).map(String::from).ok()?;
            let c = crate::core::get().ok()?;
            let e = c.engine().ok()?;
            let range = format!("bytes={start}-{end_inclusive}");
            let got = if let Some((key, id, file)) = feed_media_ids(&raw) {
                c.rt.block_on(e.feed_media_range(&key, &id, &file, Some(&range), Some(&cancel)))
            } else {
                let (message_id, local_id) = media_ids(&raw)?;
                c.rt.block_on(e.media_range_with_cancel(&message_id, &local_id, Some(&range), Some(&cancel)))
            };
            match got {
                Ok(MediaAnswer::Part { body, .. }) if !cancel.is_cancelled() => Some(body),
                Ok(MediaAnswer::Unsatisfiable { .. }) => Some(Vec::new()),
                _ => None,
            }
        })();
        match bytes {
            Some(b) => env.byte_array_from_slice(&b).map(|a| a.into_raw()).unwrap_or(std::ptr::null_mut()),
            None => std::ptr::null_mut(),
        }
    }

    fn media_close(handle: jlong) {
        if handle > 0 {
            STREAMS.close(handle as u64);
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_mediaOpen(
        env: JNIEnv, _class: JClass, path: JString,
    ) -> jstring { media_open(env, path) }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_00024Companion_mediaOpen(
        env: JNIEnv, _this: JObject, path: JString,
    ) -> jstring { media_open(env, path) }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_mediaRegister(
        _env: JNIEnv, _class: JClass,
    ) -> jlong { media_register() }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_00024Companion_mediaRegister(
        _env: JNIEnv, _this: JObject,
    ) -> jlong { media_register() }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_mediaRead(
        env: JNIEnv, _class: JClass, handle: jlong, path: JString, start: jlong, end_inclusive: jlong,
    ) -> jbyteArray { media_read(env, handle, path, start, end_inclusive) }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_00024Companion_mediaRead(
        env: JNIEnv, _this: JObject, handle: jlong, path: JString, start: jlong, end_inclusive: jlong,
    ) -> jbyteArray { media_read(env, handle, path, start, end_inclusive) }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_mediaClose(
        _env: JNIEnv, _class: JClass, handle: jlong,
    ) { media_close(handle) }

    #[no_mangle]
    pub extern "system" fn Java_dev_orgtree_hubchat_MediaWebViewClient_00024Companion_mediaClose(
        _env: JNIEnv, _this: JObject, handle: jlong,
    ) { media_close(handle) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_streams_register_cancel_and_deduplicate_close() {
        let streams = ActiveStreams::default();
        let h1 = streams.register();
        let h2 = streams.register();
        assert!(h1 > 0 && h2 > h1);

        let f1 = streams.flag(h1).expect("h1 present");
        let f2 = streams.flag(h2).expect("h2 present");
        assert!(!f1.is_cancelled() && !f2.is_cancelled());

        assert!(streams.close(h1));
        assert!(f1.is_cancelled());
        assert!(!f2.is_cancelled());
        assert!(streams.flag(h1).is_none());
        assert!(!streams.close(h1), "second close is idempotent");
        assert!(streams.close(h2));
        assert!(f2.is_cancelled());
    }

    #[test]
    fn open_wire_format_encodes_metadata_and_refusals() {
        assert_eq!(format_open_ok(MediaMeta { content_type: "video/mp4", total: 3_145_728 }), "200\nvideo/mp4\n3145728");
        assert_eq!(format_open_err(410), "410");
        assert_eq!(format_open_err(503), "503");
    }
}

//! JNI bridge for ConnectionService.kt and SecretBox.kt. The service calls
//! `startCore` when it is created (also after a START_STICKY restart with no
//! activity); the core calls back into static Kotlin methods to post
//! notifications and to seal/open secrets with the Android Keystore.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};

struct Jni {
    vm: JavaVM,
    // Classes must be resolved on a Java thread: FindClass from the core's
    // own threads only sees the system class loader.
    service: GlobalRef,
    secret_box: GlobalRef,
}

static JNI: OnceLock<Jni> = OnceLock::new();
static PHOTO: crate::photo_capture::PhotoBroker = crate::photo_capture::PhotoBroker::new();
static LOCAL_NET: hubchat_core::local_net::LocalNetworkBroker =
    hubchat_core::local_net::LocalNetworkBroker::new();

/// Request Android 17's `ACCESS_LOCAL_NETWORK` permission in context (never at cold start).
/// Returns the resulting state (`not_needed | granted | can_ask | denied_permanently`).
pub async fn request_local_network_permission() -> hubchat_core::local_net::LocalNetworkPermission {
    use hubchat_core::local_net::LocalNetworkPermission;
    let Some(j) = JNI.get() else {
        return LocalNetworkPermission::NotNeeded;
    };
    let (id, guard, rx) = LOCAL_NET.begin();
    let id_str = id.to_string();
    match call(&j.service, "requestLocalNetworkPermission", &[&id_str], true) {
        Some(state) if !state.is_empty() => {
            drop(guard);
            return LocalNetworkPermission::parse_raw(&state);
        }
        Some(_) => {}
        None => {
            drop(guard);
            return call(&j.service, "localNetworkPermission", &[], true)
                .map(|s| LocalNetworkPermission::parse_raw(&s))
                .unwrap_or(LocalNetworkPermission::NotNeeded);
        }
    }
    let result = rx.await.unwrap_or(LocalNetworkPermission::CanAsk);
    drop(guard);
    result
}

/// Launch Android's system camera (rear camera by default) and await the
/// staged FileProvider content:// URI, None on cancel, or a short error string.
pub async fn take_photo() -> Result<Option<String>, String> {
    let j = JNI.get().ok_or("Android is still starting. Try again.")?;
    let (id, guard, rx) = PHOTO.begin();
    let id_str = id.to_string();
    match call(&j.service, "takePhoto", &[&id_str], true) {
        Some(error) if error.is_empty() => {}
        Some(error) => {
            drop(guard);
            return Err(error);
        }
        None => {
            drop(guard);
            return Err("Could not open the camera. Try again.".into());
        }
    }
    let result = match rx.await {
        Ok(outcome) => outcome,
        Err(_) => Ok(None),
    };
    drop(guard);
    result
}

pub(crate) fn update_shortcuts(owner: &str, json: &str) -> Result<(), String> {
    let j = JNI.get().ok_or("Android is starting")?;
    match call(&j.service, "updateShortcuts", &[owner, json], true) {
        Some(error) if error.is_empty() => Ok(()),
        _ => Err("Shortcut update failed".into()),
    }
}

pub fn shortcut_theme(dark: bool) -> Result<(), String> {
    let j = JNI.get().ok_or("Android is starting")?;
    match call(&j.service, "updateShortcutTheme", &[if dark { "dark" } else { "light" }], true).as_deref() {
        Some("changed") => { crate::android_shortcuts::theme_changed(); Ok(()) }
        Some("") => Ok(()),
        _ => Err("Shortcut theme unavailable".into()),
    }
}

/// A completed download needs a typed, read-granted Android file intent,
/// not the URL opener. Kotlin returns a short safe error for the card's toast.
pub fn open_download(source: &str, name: &str) -> Result<(), String> {
    let j = JNI.get().ok_or("Android is still starting. Try again.")?;
    match call(&j.service, "openDownload", &[source, name], true) {
        Some(error) if error.is_empty() => Ok(()),
        Some(error) => Err(error),
        None => Err("Could not open this file. Try again.".into()),
    }
}

/// Call `static String|void <method>(String...)` on one of our classes.
fn call(class: &GlobalRef, method: &str, args: &[&str], returns_string: bool) -> Option<String> {
    let jni = JNI.get()?;
    let mut env = jni.vm.attach_current_thread_as_daemon().ok()?;
    let strings: Vec<_> = args.iter().filter_map(|a| env.new_string(a).ok()).collect();
    if strings.len() != args.len() {
        return None;
    }
    let values: Vec<JValue> = strings.iter().map(|s| JValue::Object(s.as_ref())).collect();
    let ret = if returns_string {
        "Ljava/lang/String;"
    } else {
        "V"
    };
    let sig = format!("({}){ret}", "Ljava/lang/String;".repeat(args.len()));
    let class: &JClass = class.as_obj().into();
    match env.call_static_method(class, method, &sig, &values) {
        Ok(v) if returns_string => {
            let obj = v.l().ok()?;
            let s: String = env.get_string(&JString::from(obj)).ok()?.into();
            Some(s)
        }
        Ok(_) => Some(String::new()),
        Err(_) => {
            let _ = env.exception_clear();
            None
        }
    }
}

/// Android's certificate authorities, the system's and the ones installed on this device, for
/// the hub connections (`hubchat_core::tls` adds them to its built-in public list). `None` while
/// Android can't be asked or its store can't be read; the core asks again later.
fn device_roots() -> Option<Vec<Vec<u8>>> {
    use base64::Engine as _;
    let listed = call(&JNI.get()?.service, "trustedRoots", &[], true)?;
    Some(listed.lines().filter_map(|line| base64::engine::general_purpose::STANDARD.decode(line.trim()).ok()).collect())
}

/// In-app updates: may Hubchat install its own updates?
pub fn can_install_updates() -> bool {
    JNI.get().and_then(|j| call(&j.service, "canInstallUpdates", &[], true)).as_deref() == Some("1")
}

/// Open Settings › Install unknown apps for Hubchat.
pub fn open_install_settings() {
    if let Some(j) = JNI.get() {
        call(&j.service, "openInstallSettings", &[], false);
    }
}

/// Hand a verified APK to Android's installer.
pub fn install_update(path: &std::path::Path) -> Result<(), String> {
    let j = JNI.get().ok_or("Hubchat isn't ready yet")?;
    match call(&j.service, "installUpdate", &[&path.to_string_lossy()], true) {
        Some(e) if e.is_empty() => Ok(()),
        Some(e) => Err(e),
        None => Err("Android's installer didn't answer".into()),
    }
}

/// The installer's last word: "", "confirm", "done" or "failed: …".
pub fn install_state() -> String {
    JNI.get().and_then(|j| call(&j.service, "installState", &[], true)).unwrap_or_default()
}

/// A test build (package *.test), which may read a local update feed.
pub fn is_test_build() -> bool {
    JNI.get().and_then(|j| call(&j.service, "isTestBuild", &[], true)).as_deref() == Some("1")
}

/// Seal a secret with the Keystore-held key. None if the Keystore failed.
pub fn seal(plain: &str) -> Option<String> {
    call(&JNI.get()?.secret_box, "seal", &[plain], true).filter(|s| !s.is_empty())
}

pub fn open(sealed: &str) -> Option<String> {
    call(&JNI.get()?.secret_box, "open", &[sealed], true).filter(|s| !s.is_empty())
}

/// `static int openFd(String uri)` on ConnectionService: a content:// URI
/// (or path) opened read-only through the ContentResolver; -1 on failure.
fn open_fd(source: &str) -> Option<i32> {
    let jni = JNI.get()?;
    let mut env = jni.vm.attach_current_thread_as_daemon().ok()?;
    let arg = env.new_string(source).ok()?;
    let class: &JClass = jni.service.as_obj().into();
    match env.call_static_method(
        class,
        "openFd",
        "(Ljava/lang/String;)I",
        &[JValue::Object(arg.as_ref())],
    ) {
        Ok(v) => v.i().ok().filter(|fd| *fd >= 0),
        Err(_) => {
            let _ = env.exception_clear();
            None
        }
    }
}

struct AndroidPlatform {
    dir: PathBuf,
}

impl crate::core::Platform for AndroidPlatform {
    fn shortcuts_changed(&self) {
        crate::android_shortcuts::changed();
    }
    fn app_installed(&self, package: &str) -> Option<bool> {
        let j = JNI.get()?;
        match call(&j.service, "isInstalled", &[package], true)?.as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }
    fn open_app(&self, what: &str) -> bool {
        JNI.get()
            .and_then(|j| call(&j.service, "openApp", &[what], true))
            .is_some_and(|r| r == "1")
    }
    fn vpn_active(&self) -> Option<bool> {
        let j = JNI.get()?;
        match call(&j.service, "vpnActive", &[], true)?.as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }
    fn microphone_allowed(&self) -> Option<bool> {
        let j = JNI.get()?;
        match call(&j.service, "microphoneAllowed", &[], true)?.as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }
    fn local_network_permission(&self) -> hubchat_core::local_net::LocalNetworkPermission {
        JNI.get()
            .and_then(|j| call(&j.service, "localNetworkPermission", &[], true))
            .map(|s| hubchat_core::local_net::LocalNetworkPermission::parse_raw(&s))
            .unwrap_or(hubchat_core::local_net::LocalNetworkPermission::NotNeeded)
    }
    /// The sound follows Android's own settings for the Messages channel
    /// (the design has no sound switch on Android).
    fn notify(&self, title: &str, body: &str, peer: &str, sound: bool) {
        self.notify_incoming("", title, body, peer, "", sound, None);
    }
    fn notify_incoming(&self, owner: &str, title: &str, body: &str, peer: &str, of: &str, _sound: bool, avatar: Option<&crate::notice_avatar::NoticeAvatar>) {
        if let Some(j) = JNI.get() {
            let avatar = avatar.and_then(|a| serde_json::to_string(a).ok()).unwrap_or_default();
            call(&j.service, "notifyMessage", &[title, body, peer, owner, of, &avatar], false);
        }
    }
    fn notify_transfer(&self, notice:&hubchat_core::store::TransferFailure,title:&str,body:&str,_sound:bool)->std::io::Result<()> {
        let j=JNI.get().ok_or_else(||std::io::Error::other("Android is not ready"))?;
        match call(&j.service,"notifyTransferFailure",&[&notice.key(),title,body,&notice.peer,if notice.attempts>0 {"1"} else {"0"}],true).as_deref() {
            Some("")=>Ok(()),
            _=>Err(std::io::Error::other("Android could not show the transfer notice")),
        }
    }
    fn status(&self, text: &str) {
        if let Some(j) = JNI.get() {
            call(&j.service, "setStatus", &[text], false);
        }
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        if !source.starts_with("content://") {
            return std::fs::File::open(source);
        }
        let fd =
            open_fd(source).ok_or_else(|| std::io::Error::other("can't open the picked file"))?;
        // SAFETY: openFd hands us a detached descriptor we now own.
        Ok(unsafe {
            use std::os::fd::FromRawFd;
            std::fs::File::from_raw_fd(fd)
        })
    }
    fn release_staged_source(&self, source: &str) {
        if !source.starts_with("content://") || !source.contains(".camera/camera/") {
            return;
        }
        if let Some(j) = JNI.get() {
            call(&j.service, "releaseCameraCapture", &[source], false);
        }
    }
    fn set_draft_captures(&self, sources: &[String], sending: &[String]) {
        if let Some(j) = JNI.get() {
            let drafts = sources.join("\n");
            let in_flight = sending.join("\n");
            call(&j.service, "setDraftCameraCaptures", &[&drafts, &in_flight], false);
        }
    }
    fn source_name(&self, source: &str) -> Option<String> {
        if !source.starts_with("content://") {
            return std::path::Path::new(source)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
        }
        let j = JNI.get()?;
        call(&j.service, "displayName", &[source], true).filter(|n| !n.is_empty())
    }
    fn publish_download(&self, path: &std::path::Path, name: &str) -> Option<String> {
        let j = JNI.get()?;
        call(
            &j.service,
            "publishDownload",
            &[&path.to_string_lossy(), name],
            true,
        )
        .filter(|u| !u.is_empty())
    }
    fn publish_transfer(&self, key: &str, path: &std::path::Path, name: &str)
        -> std::io::Result<Option<String>> {
        let j = JNI.get().ok_or_else(|| std::io::Error::other("Android is not ready to save the file"))?;
        let reply = call(&j.service, "publishTransfer", &[key, &path.to_string_lossy(), name], true)
            .ok_or_else(|| std::io::Error::other("Android could not save the file; retry"))?;
        let value: serde_json::Value = serde_json::from_str(&reply).map_err(std::io::Error::other)?;
        if let Some(error) = value.get("error").and_then(|v| v.as_str()) {
            return Err(std::io::Error::other(error.to_owned()));
        }
        value.get("location").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| std::io::Error::other("Android returned no saved file location"))
    }
    fn transfer_published(&self, key: &str) -> std::io::Result<()> {
        let j = JNI.get().ok_or_else(|| std::io::Error::other("Android is not ready"))?;
        call(&j.service, "transferPublished", &[key], false)
            .map(|_| ()).ok_or_else(|| std::io::Error::other("Could not remove download receipt"))
    }
    fn transfer_abandoned(&self,key:&str,source:&str)->std::io::Result<()> {
        let j=JNI.get().ok_or_else(||std::io::Error::other("Android is not ready"))?;
        match call(&j.service,"transferAbandoned",&[key,source,&self.download_dir().to_string_lossy()],true) {
            Some(reply) if reply.is_empty()=>Ok(()),
            _=>Err(std::io::Error::other("Android could not clean up the download yet")),
        }
    }
    fn take_pending_link(&self) -> Option<String> {
        let j = JNI.get()?;
        call(&j.service, "takePendingLink", &[], true).filter(|p| !p.is_empty())
    }
    fn take_pending_invite_file(&self) -> Option<crate::core::PendingInviteFile> {
        let j = JNI.get()?;
        let raw = call(&j.service, "takePendingInviteFile", &[], true).filter(|p| !p.is_empty())?;
        serde_json::from_str(&raw).ok()
    }
    fn take_pending_chat(&self) -> Option<String> {
        let j = JNI.get()?;
        call(&j.service, "takePendingPeer", &[], true).filter(|p| !p.is_empty())
    }
    fn download_dir(&self) -> PathBuf {
        self.dir.join("downloads")
    }
    fn stay_connected(&self) -> Option<bool> {
        let j = JNI.get()?;
        call(&j.service, "isStayConnected", &[], true).map(|v| v != "0")
    }
    fn set_stay_connected(&self, on: bool) -> Result<(), String> {
        let j = JNI.get().ok_or("Hubchat is still starting")?;
        call(&j.service, "setStayConnected", &[if on { "1" } else { "0" }], false)
            .map(|_| ())
            .ok_or_else(|| "Android refused the change".to_string())
    }
    fn push_state(&self) -> Option<crate::core::PushState> {
        let j = JNI.get()?;
        serde_json::from_str(&call(&j.service, "pushState", &[], true)?).ok()
    }
    fn file_background_covered(&self) -> Option<bool> {
        Some(JNI.get().and_then(|j|call(&j.service,"fileBackgroundCovered",&[],true)).as_deref()==Some("1"))
    }
    fn app_visible(&self) -> Option<bool> {
        Some(JNI.get().and_then(|j|call(&j.service,"appVisible",&[],true)).as_deref()==Some("1"))
    }
    fn set_file_work(&self,wanted:bool) {
        if let Some(j)=JNI.get(){call(&j.service,"setFileWork",&[if wanted{"1"}else{"0"}],false);}
    }
    fn file_background_hint(&self)->Option<String> {
        JNI.get().and_then(|j|call(&j.service,"fileBackgroundHint",&[],true)).filter(|s|!s.is_empty())
    }
    fn push_active(&self) -> bool {
        JNI.get().and_then(|j| call(&j.service, "isPushActive", &[], true))
            .is_some_and(|value| value == "1")
    }
    fn set_push(&self, on: bool, distributor: &str) -> Result<(), String> {
        let j = JNI.get().ok_or("Hubchat is still starting")?;
        match call(&j.service, "setPush", &[if on { "1" } else { "0" }, distributor], true) {
            Some(e) if e.is_empty() => Ok(()),
            Some(e) => Err(e),
            None => Err("Android could not change push settings".into()),
        }
    }
    fn refresh_push(&self) {
        if let Some(j) = JNI.get() { call(&j.service, "refreshPush", &[], false); }
    }
    fn clear_notification(&self, peer: &str) {
        if let Some(j) = JNI.get() {
            let _ = call(&j.service, "clearMessage", &[peer], false);
        }
    }
    fn device_name(&self) -> String {
        JNI.get()
            .and_then(|j| call(&j.service, "deviceName", &[], true))
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Android phone".into())
    }
    fn device_maker(&self) -> String {
        JNI.get()
            .and_then(|j| call(&j.service, "maker", &[], true))
            .map(|m| m.trim().to_owned())
            .unwrap_or_default()
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_startCore(
    env: JNIEnv,
    _this: JObject,
    data_dir: JString,
) {
    start_core(env, data_dir);
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_startCore(
    env: JNIEnv,
    _class: JClass,
    data_dir: JString,
) {
    start_core(env, data_dir);
}

/// The periodic check (design D6), called by CheckWorker on its own thread:
/// blocks until the check is done or `timeout_secs` pass. True when every
/// hub answered and nothing waits to be sent.
fn check_now(timeout_secs: i32) -> bool {
    let Ok(c) = crate::core::get() else {
        return false;
    };
    let Ok(e) = c.engine() else {
        return true; // no identity yet: nothing to check
    };
    let t = std::time::Duration::from_secs(timeout_secs.clamp(5, 600) as u64);
    let _check = c.background_check();
    c.rt.block_on(async move { e.check_now(t).await })
}

/// WorkManager first admits locally, then a separate bounded check attempts delivery.
/// No notification text or identity keys are written to logs or error results.
fn notification_reply(mut env: JNIEnv, owner: JString, id: JString, peer: JString, body: JString, of: JString) -> jni::sys::jstring {
    let result = (|| -> Result<&'static str, ()> {
        let owner = env.get_string(&owner).map(String::from).map_err(|_| ())?;
        let id = env.get_string(&id).map(String::from).map_err(|_| ())?;
        let peer = env.get_string(&peer).map(String::from).map_err(|_| ())?;
        let body = env.get_string(&body).map(String::from).map_err(|_| ())?;
        // the conversation the answered notification was of. Passed on as it came, empty too: the core takes an
        // empty one for a plain chat only, and never guesses one for a thread
        let of = env.get_string(&of).map(String::from).map_err(|_| ())?;
        let c = crate::core::get().ok();
        let e = c.and_then(|c| c.engine().ok());
        let _admission = c.map(|c| c.file_admission(body.len() as u64 > hubchat_core::engine::BODY_INLINE_MAX));
        Ok(hubchat_core::notification_reply::admit(e.as_deref(), &owner, &id, &peer, &body, Some(of.as_str())))
    })().unwrap_or("retry");
    env.new_string(result).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_queueNotificationReply(
    env: JNIEnv, _class: JClass, owner: JString, id: JString, peer: JString, body: JString, of: JString,
) -> jni::sys::jstring { notification_reply(env, owner, id, peer, body, of) }

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_queueNotificationReply(
    env: JNIEnv, _this: JObject, owner: JString, id: JString, peer: JString, body: JString, of: JString,
) -> jni::sys::jstring { notification_reply(env, owner, id, peer, body, of) }

/// A reply may be sent while unrelated hubs/outbox work remains pending.
fn check_notification_reply(mut env: JNIEnv, owner: JString, id: JString, peer: JString, timeout_secs: i32) -> jni::sys::jstring {
    let result = (|| -> Result<&'static str, ()> {
        let owner = env.get_string(&owner).map(String::from).map_err(|_| ())?;
        let id = env.get_string(&id).map(String::from).map_err(|_| ())?;
        let peer = env.get_string(&peer).map(String::from).map_err(|_| ())?;
        let c = crate::core::get().map_err(|_| ())?;
        let engine = c.engine().map_err(|_| ())?;
        let _check = c.background_check();
        let timeout = std::time::Duration::from_secs(timeout_secs.clamp(5, 600) as u64);
        Ok(match c.rt.block_on(engine.check_notification_reply(&owner, &id, &peer, timeout)) {
            Ok(state) => state,
            Err(hubchat_core::Error::Invalid(_)) => "rejected",
            Err(_) => "retry",
        })
    })().unwrap_or("retry");
    env.new_string(result).map(|s|s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_checkNotificationReply(
    env: JNIEnv, _class: JClass, owner: JString, id: JString, peer: JString, timeout_secs: i32,
) -> jni::sys::jstring { check_notification_reply(env, owner, id, peer, timeout_secs) }

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_checkNotificationReply(
    env: JNIEnv, _this: JObject, owner: JString, id: JString, peer: JString, timeout_secs: i32,
) -> jni::sys::jstring { check_notification_reply(env, owner, id, peer, timeout_secs) }

#[derive(serde::Deserialize)]
struct PushCapability {
    endpoint: String,
    p256dh: String,
    auth: String,
}

/// Runs only on a WorkManager thread; all network work has an overall deadline.
fn push_work(action: &str, capability: &str) -> String {
    let Ok(c) = crate::core::get() else { return "Hubchat is still starting.".into() };
    let Ok(e) = c.engine() else {
        return if action == "remove" { String::new() } else { "Connect an identity before enabling push.".into() };
    };
    let _check = c.background_check();
    c.rt.block_on(async {
        let task = async {
            match action {
                "remove" => e.unregister_push().await.map_err(|e| e.to_string()),
                "sync" => {
                    let cap: PushCapability = serde_json::from_str(capability)
                        .map_err(|_| "Push registration is unavailable.".to_string())?;
                    if !e.check_now(std::time::Duration::from_secs(45)).await {
                        return Err("A hub is unreachable; push setup will retry.".into());
                    }
                    e.register_push(&cap.endpoint, &cap.p256dh, &cap.auth).await.map_err(|e| e.to_string())
                }
                "wake" => if e.check_now(std::time::Duration::from_secs(60)).await {
                    Ok(())
                } else { Err("A hub is unreachable; the message check will retry.".into()) },
                _ => Err("Unknown push operation.".into()),
            }
        };
        match tokio::time::timeout(std::time::Duration::from_secs(100), task).await {
            Ok(Ok(())) => String::new(),
            Ok(Err(e)) => e,
            Err(_) => "The hub did not answer in time; push setup will retry.".into(),
        }
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_pushWork(
    env: JNIEnv, _class: JClass, action: JString, capability: JString,
) -> jni::sys::jstring {
    push_work_jni(env, action, capability)
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_pushWork(
    env: JNIEnv, _this: JObject, action: JString, capability: JString,
) -> jni::sys::jstring {
    push_work_jni(env, action, capability)
}

fn push_work_jni(
    mut env: JNIEnv, action: JString, capability: JString,
) -> jni::sys::jstring {
    let action = env.get_string(&action).map(String::from).unwrap_or_default();
    let capability = env.get_string(&capability).map(String::from).unwrap_or_default();
    env.new_string(push_work(&action, &capability)).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_pushModeChanged(
    _env: JNIEnv, _class: JClass,
) {
    if let Ok(c) = crate::core::get() { c.reconcile_background(); }
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_pushModeChanged(
    _env: JNIEnv, _this: JObject,
) {
    if let Ok(c) = crate::core::get() { c.reconcile_background(); }
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_checkNow(
    _env: JNIEnv,
    _this: JObject,
    timeout_secs: jni::sys::jint,
) -> jni::sys::jboolean {
    check_now(timeout_secs) as jni::sys::jboolean
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_checkNow(
    _env: JNIEnv,
    _class: JClass,
    timeout_secs: jni::sys::jint,
) -> jni::sys::jboolean {
    check_now(timeout_secs) as jni::sys::jboolean
}

fn push_foreground(mut env: JNIEnv, on: JString) {
    let visible = env.get_string(&on).map(String::from).unwrap_or_default() == "1";
    if let Ok(c) = crate::core::get() { c.set_app_visible(visible); }
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_pushForeground(
    env: JNIEnv, _class: JClass, on: JString,
) { push_foreground(env, on); }

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_pushForeground(
    env: JNIEnv, _this: JObject, on: JString,
) { push_foreground(env, on); }

fn start_core(mut env: JNIEnv, data_dir: JString) {
    let Ok(dir) = env.get_string(&data_dir).map(String::from) else {
        return;
    };
    if JNI.get().is_none() {
        let (Ok(vm), Ok(service), Ok(secret_box)) = (
            env.get_java_vm(),
            env.find_class("dev/orgtree/hubchat/ConnectionService"),
            env.find_class("dev/orgtree/hubchat/SecretBox"),
        ) else {
            return;
        };
        let (Ok(service), Ok(secret_box)) =
            (env.new_global_ref(service), env.new_global_ref(secret_box))
        else {
            return;
        };
        let _ = JNI.set(Jni {
            vm,
            service,
            secret_box,
        });
        // before the core makes its first hub connection
        hubchat_core::tls::set_device_roots(device_roots);
    }
    let dir = PathBuf::from(dir);
    if let Ok(c) = crate::core::init(dir.clone(), Arc::new(AndroidPlatform { dir })) {
        c.platform().shortcuts_changed();
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_fileServiceChanged(_env:JNIEnv,_class:JClass) {
    if let Ok(c)=crate::core::get(){c.file_service_changed();}
}
#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_fileServiceChanged(_env:JNIEnv,_this:JObject) {
    if let Ok(c)=crate::core::get(){c.file_service_changed();}
}

fn photo_capture_result(mut env: JNIEnv, request_id: JString, status: JString, payload: JString) {
    let Ok(id_str) = env.get_string(&request_id).map(String::from) else { return };
    let Ok(id) = id_str.parse::<u64>() else { return };
    let status = env.get_string(&status).map(String::from).unwrap_or_default();
    let payload = env.get_string(&payload).map(String::from).unwrap_or_default();
    PHOTO.finish(id, &status, payload);
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_photoCaptureResult(
    env: JNIEnv, _class: JClass, request_id: JString, status: JString, payload: JString,
) { photo_capture_result(env, request_id, status, payload); }

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_photoCaptureResult(
    env: JNIEnv, _this: JObject, request_id: JString, status: JString, payload: JString,
) { photo_capture_result(env, request_id, status, payload); }

fn local_network_permission_result(mut env: JNIEnv, request_id: JString, state: JString) {
    let Ok(id_str) = env.get_string(&request_id).map(String::from) else { return };
    let Ok(id) = id_str.parse::<u64>() else { return };
    let state = env.get_string(&state).map(String::from).unwrap_or_default();
    LOCAL_NET.finish(id, &state);
}

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_localNetworkPermissionResult(
    env: JNIEnv, _class: JClass, request_id: JString, state: JString,
) { local_network_permission_result(env, request_id, state); }

#[no_mangle]
pub extern "system" fn Java_dev_orgtree_hubchat_ConnectionService_00024Companion_localNetworkPermissionResult(
    env: JNIEnv, _this: JObject, request_id: JString, state: JString,
) { local_network_permission_result(env, request_id, state); }

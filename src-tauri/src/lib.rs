#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod android_media;
#[cfg(any(target_os = "android", test))]
mod android_shortcuts;
#[cfg(any(target_os = "android", test))]
mod photo_capture;
mod appupdate;
#[cfg(windows)]
mod autostart;
mod clip;
mod commands;
mod core;
#[cfg(desktop)]
mod crash;
#[cfg(desktop)]
mod diagnostics;
mod keylog;
mod link;
#[cfg(any(target_os = "linux", test))]
pub mod linux_gamescope;
#[cfg(any(target_os = "linux", test))]
pub mod linux_gstreamer;
#[cfg(any(target_os = "linux", test))]
mod linux_scheme;
#[cfg(any(windows, target_os = "linux"))]
mod local_orgtree;
mod media;
mod notice_avatar;
#[cfg(desktop)]
mod orgtree_invites;
mod secrets;
mod trace;
#[cfg(desktop)]
mod window_watch;
#[cfg(desktop)]
mod window_beat;
#[cfg(desktop)]
mod tray;
#[cfg(windows)]
mod tray_popup;
#[cfg(windows)]
mod tray_recent;
#[cfg(windows)]
mod taskbar;
#[cfg(any(windows, test))]
mod taskbar_dot;
#[cfg(windows)]
mod windows_icon;
#[cfg(any(windows, test))]
mod fullscreen_restore;
#[cfg(windows)]
mod jumplist;
#[cfg(windows)]
mod jumplist_icons;

#[cfg(desktop)]
mod desktop {
    use std::path::PathBuf;

    use tauri::{AppHandle, Emitter, Manager};
    use tauri_plugin_notification::NotificationExt;

    pub struct DesktopPlatform {
        pub app: AppHandle,
        pub downloads: PathBuf,
    }

    impl DesktopPlatform {
        fn show(&self, title: &str, body: &str, peer: &str, sound: bool, picture: Option<PathBuf>) {
            // Windows: our own toast, so clicking it opens the chat
            #[cfg(windows)]
            let shown = toast::show(&self.app, title, body, peer, sound, picture.as_deref()).is_ok();
            #[cfg(not(windows))]
            let shown = false;
            if !shown {
                let mut n = self.app.notification().builder().title(title).body(body);
                if sound {
                    // Windows: the toast's own "IM" sound; without one it is silent
                    n = n.sound("IM");
                }
                if let Some(p) = picture.as_deref().and_then(|p| p.to_str()) {
                    // Linux: the notification's icon; macOS always shows the app's
                    n = n.icon(p);
                }
                let _ = n.show();
            }
            // Remember who notified last so clicking the tray opens that chat.
            let _ = self.app.emit("hc-notified", peer);
        }
    }

    impl crate::core::Platform for DesktopPlatform {
        fn shortcuts_changed(&self) {
            #[cfg(windows)]
            crate::jumplist::changed(&self.app);
        }
        fn notify(&self, title: &str, body: &str, peer: &str, sound: bool) {
            self.show(title, body, peer, sound, None);
        }
        fn notify_incoming(&self, _owner: &str, title: &str, body: &str, peer: &str, _of: &str, sound: bool, avatar: Option<&crate::notice_avatar::NoticeAvatar>) {
            #[cfg(any(windows, target_os = "linux"))]
            let picture = avatar.zip(crate::core::get().ok()).and_then(|(a, c)| crate::notice_avatar::drawn::of(&c.dir, a));
            #[cfg(not(any(windows, target_os = "linux")))]
            let picture = { let _ = avatar; None };
            self.show(title, body, peer, sound, picture);
        }
        fn notify_transfer(&self, notice:&hubchat_core::store::TransferFailure, title:&str, body:&str, sound:bool) -> std::io::Result<()> {
            #[cfg(windows)]
            { toast::show_transfer(&self.app,title,body,&notice.peer,&notice.key(),sound,notice.attempts>0).map_err(std::io::Error::other) }
            #[cfg(not(windows))]
            { self.notify(title,body,&notice.peer,sound); Ok(()) }
        }
        #[cfg(windows)]
        fn clear_notification(&self, peer: &str) {
            toast::clear(&self.app, peer);
        }
        fn status(&self, text: &str) {
            if let Some(tray) = self.app.tray_by_id("main") {
                let _ = tray.set_tooltip(Some(format!("Hubchat — {text}")));
            }
        }
        fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
            std::fs::File::open(source)
        }
        fn download_dir(&self) -> PathBuf {
            self.downloads.clone()
        }
        fn take_pending_link(&self) -> Option<String> {
            PENDING.lock().unwrap().take()
        }
        fn take_pending_invite_file(&self) -> Option<crate::core::PendingInviteFile> {
            PENDING_INVITE.lock().unwrap().take()
        }
    }

    /// Windows message toasts (user 2026-10-09 06:19Z: clicking one must open
    /// its chat). The notification plugin's toasts carry no click action;
    /// these carry the chat's hubchat:// link with protocol activation, so a
    /// click hands it to the registered Hubchat: the running one through the
    /// single-instance plugin, or a new start, which opens that chat. One
    /// toast per chat (its tag): a newer message replaces it, and reading the
    /// chat anywhere takes it back (user 23:50Z).
    #[cfg(windows)]
    pub mod toast {
        use tauri::AppHandle;
        use windows::core::{h, Result, HSTRING};
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

        /// Windows PowerShell's AppUserModelID: an app run from cargo's
        /// target folder isn't installed, so its toasts show under this one,
        /// as the notification plugin's do.
        const POWERSHELL_APP_ID: &str =
            r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

        /// The AppUserModelID toasts show under: the app's identifier, which
        /// the installer gives the Start menu shortcut.
        fn app_id(app: &AppHandle) -> HSTRING {
            let dir = std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(|d| d.to_string_lossy().to_ascii_lowercase()))
                .unwrap_or_default();
            if dir.ends_with(r"\target\debug") || dir.ends_with(r"\target\release") {
                HSTRING::from(POWERSHELL_APP_ID)
            } else {
                HSTRING::from(app.config().identifier.as_str())
            }
        }

        /// The chat's toast tag (Windows allows 64 characters): FNV-1a of the
        /// address, the same in every run.
        fn tag(peer: &str) -> HSTRING {
            let mut x: u64 = 0xcbf2_9ce4_8422_2325;
            for b in peer.bytes() {
                x ^= u64::from(b);
                x = x.wrapping_mul(0x0100_0000_01b3);
            }
            HSTRING::from(format!("{x:016x}"))
        }

        /// hubchat://chat?to=<address>, the profile QR's chat link
        /// (src/lib/chatlink.ts), which opens the chat with that address.
        /// A feed's key (`#<hub_id>/<slug>`) gets the feed's own link,
        /// hubchat://feed?hub=<hub_id>&feed=<slug> (K19, K33): in a chat link
        /// its `#` would start a fragment and leave `to` empty.
        pub fn chat_link(peer: &str) -> String {
            if let Some((hub_id, slug)) = hubchat_core::store::feed_of(peer) {
                let mut u = url::Url::parse("hubchat://feed").expect("a valid URL");
                u.query_pairs_mut().append_pair("hub", hub_id).append_pair("feed", slug);
                return u.into();
            }
            let mut u = url::Url::parse("hubchat://chat").expect("a valid URL");
            u.query_pairs_mut().append_pair("to", peer);
            u.into()
        }

        /// The toast: the sender, the message, `link` opened by a click, and the chat's `picture` in place of the app's
        /// logo (it brings its own shape, so it isn't cropped).
        pub fn xml(title: &str, body: &str, link: Option<&str>, sound: bool, picture: Option<&std::path::Path>) -> Result<XmlDocument> {
            let doc = XmlDocument::new()?;
            let toast = doc.CreateElement(h!("toast"))?;
            if let Some(link) = link {
                toast.SetAttribute(h!("activationType"), h!("protocol"))?;
                toast.SetAttribute(h!("launch"), &HSTRING::from(link))?;
            }
            let visual = doc.CreateElement(h!("visual"))?;
            let binding = doc.CreateElement(h!("binding"))?;
            binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;
            for line in [title, body] {
                let text = doc.CreateElement(h!("text"))?;
                text.SetInnerText(&HSTRING::from(line))?;
                binding.AppendChild(&text)?;
            }
            if let Some(src) = picture.and_then(|p| url::Url::from_file_path(p).ok()) {
                let image = doc.CreateElement(h!("image"))?;
                image.SetAttribute(h!("placement"), h!("appLogoOverride"))?;
                image.SetAttribute(h!("src"), &HSTRING::from(src.as_str()))?;
                binding.AppendChild(&image)?;
            }
            visual.AppendChild(&binding)?;
            toast.AppendChild(&visual)?;
            let audio = doc.CreateElement(h!("audio"))?;
            if sound {
                audio.SetAttribute(h!("src"), h!("ms-winsoundevent:Notification.IM"))?;
            } else {
                audio.SetAttribute(h!("silent"), h!("true"))?;
            }
            toast.AppendChild(&audio)?;
            doc.AppendChild(&toast)?;
            Ok(doc)
        }

        pub fn show(app: &AppHandle, title: &str, body: &str, peer: &str, sound: bool, picture: Option<&std::path::Path>) -> Result<()> {
            // a test build has no hubchat:// of its own: a click would reach
            // the installed Hubchat, so its toasts have no click action
            let link = (!app.config().identifier.ends_with(".test")).then(|| chat_link(peer));
            let n = ToastNotification::CreateToastNotification(&xml(title, body, link.as_deref(), sound, picture)?)?;
            n.SetTag(&tag(peer))?;
            n.SetGroup(h!("messages"))?;
            ToastNotificationManager::CreateToastNotifierWithId(&app_id(app))?.Show(&n)
        }

        /// Failure notices survive marking the chat read and replace themselves
        /// if the core restarts after Show but before saving its acknowledgement.
        pub fn show_transfer(app:&AppHandle,title:&str,body:&str,peer:&str,key:&str,sound:bool,replay:bool)->Result<()> {
            let link=(!app.config().identifier.ends_with(".test")).then(||chat_link(peer));
            let n=ToastNotification::CreateToastNotification(&xml(title,body,link.as_deref(),sound,None)?)?;
            n.SetTag(&tag(key))?;
            n.SetGroup(h!("transfers"))?;
            n.SetSuppressPopup(replay)?;
            ToastNotificationManager::CreateToastNotifierWithId(&app_id(app))?.Show(&n)
        }

        /// Takes back the chat's toast, if it is still shown or in the
        /// notification centre.
        pub fn clear(app: &AppHandle, peer: &str) {
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.RemoveGroupedTagWithId(&tag(peer), h!("messages"), &app_id(app));
            }
        }

        #[cfg(test)]
        mod tests {
            #[test]
            fn a_feed_toast_opens_the_feed_when_clicked() {
                // B3 m218e04bf84a2: the window's feed link, never chat?to=#...
                assert_eq!(super::chat_link("#h1/shop-app"), "hubchat://feed?hub=h1&feed=shop-app");
                let x = super::xml("#shop-app", "12 new posts", Some(&super::chat_link("#h1/shop-app")), false, None).unwrap().GetXml().unwrap().to_string();
                assert!(x.starts_with(r#"<toast activationType="protocol" launch="hubchat://feed?hub=h1&amp;feed=shop-app">"#), "{x}");
            }

            #[test]
            fn a_toast_opens_its_chat_when_clicked() {
                let link = super::chat_link("pat.99e835");
                assert_eq!(link, "hubchat://chat?to=pat.99e835");
                let x = super::xml("Pat Peer", "a <b> & \"c\"", Some(&link), false, None).unwrap().GetXml().unwrap().to_string();
                println!("{x}");
                assert!(x.starts_with(r#"<toast activationType="protocol" launch="hubchat://chat?to=pat.99e835">"#), "{x}");
                assert!(x.contains(r#"<binding template="ToastGeneric"><text>Pat Peer</text><text>a &lt;b&gt; &amp; "c"</text></binding>"#), "{x}");
                assert!(x.contains(r#"<audio silent="true"/>"#), "{x}");
                let quiet = super::xml("Pat Peer", "hi", None, true, None).unwrap().GetXml().unwrap().to_string();
                let pictured = super::xml("Pat Peer", "hi", None, true, Some(std::path::Path::new(r"C:\Users\A b\pat.png"))).unwrap().GetXml().unwrap().to_string();
                assert!(pictured.contains(r#"<text>hi</text><image placement="appLogoOverride" src="file:///C:/Users/A%20b/pat.png"/></binding>"#), "{pictured}");
                assert!(!quiet.contains("launch") && quiet.contains("ms-winsoundevent:Notification.IM"), "{quiet}");
                assert_eq!(super::tag("pat.99e835"), super::tag("pat.99e835"));
                assert_ne!(super::tag("pat.99e835"), super::tag("pat.99e836"));
                assert_eq!(super::tag("x").len(), 16);
            }
        }
    }

    /// A hubchat:// link Windows started us with, or handed the running
    /// Hubchat through a second launch, until the UI takes it.
    static PENDING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    /// A `.mailhub-invite` file opened via OS double-click / Open With, until
    /// the UI takes it once. Held in memory only; never written to logs.
    static PENDING_INVITE: std::sync::Mutex<Option<crate::core::PendingInviteFile>> =
        std::sync::Mutex::new(None);

    /// Extract a `.mailhub-invite` path from launch arguments (or a `file://` URL).
    pub fn invite_file_arg<I: IntoIterator<Item = String>>(args: I) -> Option<std::path::PathBuf> {
        for raw in args.into_iter().skip(1) {
            let trimmed = raw.trim().trim_matches('"');
            if trimmed.is_empty() || trimmed.len() >= 4096 || trimmed.starts_with('-') {
                continue;
            }
            if trimmed.to_ascii_lowercase().starts_with("file://") {
                if let Ok(u) = url::Url::parse(trimmed) {
                    if let Ok(p) = u.to_file_path() {
                        if p.to_string_lossy().to_ascii_lowercase().ends_with(".mailhub-invite") {
                            return Some(p);
                        }
                    }
                }
                continue;
            }
            if trimmed.to_ascii_lowercase().ends_with(".mailhub-invite") {
                return Some(std::path::PathBuf::from(trimmed));
            }
        }
        None
    }

    /// Read a `.mailhub-invite` file from disk within the strict 16 KiB bound.
    pub fn read_invite_file_pending(path: &std::path::Path) -> crate::core::PendingInviteFile {
        use std::io::Read;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty());
        let limit = hubchat_core::invite_file::MAX_INVITE_FILE_BYTES;
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                return crate::core::PendingInviteFile {
                    text: None,
                    error: Some(format!("Couldn't open invite file: {e}")),
                    name,
                };
            }
        };
        if !meta.is_file() {
            return crate::core::PendingInviteFile {
                text: None,
                error: Some("That path is not a regular file.".into()),
                name,
            };
        }
        if meta.len() > limit as u64 {
            return crate::core::PendingInviteFile {
                text: None,
                error: Some(format!("Invite file is too large (maximum {} KiB).", limit / 1024)),
                name,
            };
        }
        let mut f = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) => {
                return crate::core::PendingInviteFile {
                    text: None,
                    error: Some(format!("Couldn't read invite file: {e}")),
                    name,
                };
            }
        };
        let mut bytes = Vec::new();
        if let Err(e) = f.by_ref().take((limit + 1) as u64).read_to_end(&mut bytes) {
            return crate::core::PendingInviteFile {
                text: None,
                error: Some(format!("Couldn't read invite file: {e}")),
                name,
            };
        }
        if bytes.len() > limit {
            return crate::core::PendingInviteFile {
                text: None,
                error: Some(format!("Invite file is too large (maximum {} KiB).", limit / 1024)),
                name,
            };
        }
        match String::from_utf8(bytes) {
            Ok(text) => crate::core::PendingInviteFile {
                text: Some(text),
                error: None,
                name,
            },
            Err(_) => crate::core::PendingInviteFile {
                text: None,
                error: Some("Invite file is not valid UTF-8 text.".into()),
                name,
            },
        }
    }

    pub fn take_invite_file_arg<I: IntoIterator<Item = String>>(args: I) -> bool {
        let Some(path) = invite_file_arg(args) else {
            return false;
        };
        *PENDING_INVITE.lock().unwrap() = Some(read_invite_file_pending(&path));
        true
    }

    #[cfg(target_os = "macos")]
    pub fn take_opened_invite_urls(urls: &[url::Url]) -> bool {
        for u in urls {
            if u.scheme().eq_ignore_ascii_case("file") {
                if let Ok(path) = u.to_file_path() {
                    if path.to_string_lossy().to_ascii_lowercase().ends_with(".mailhub-invite") {
                        *PENDING_INVITE.lock().unwrap() = Some(read_invite_file_pending(&path));
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The hubchat:// link among a launch's arguments, if there is one.
    fn link_arg<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
        args.into_iter()
            .find(|a| a.len() < 4096 && a.to_ascii_lowercase().starts_with("hubchat://"))
    }

    /// What the Windows installer's Upgrade (src-tauri/windows/installer.nsi,
    /// installer-upgrade.ps1) starts the installed Hubchat with to ask the
    /// running one to quit before its files are replaced: a second launch that
    /// the single-instance plugin hands to the running Hubchat. Quitting is
    /// the tray's "Quit Hubchat", so everything shuts down as it always does.
    pub const QUIT_FOR_UPGRADE: &str = "--quit-for-upgrade";

    /// True when a launch's arguments are that quit request.
    pub fn quit_for_upgrade_requested<I: IntoIterator<Item = String>>(args: I) -> bool {
        args.into_iter().any(|a| a == QUIT_FOR_UPGRADE)
    }

    #[cfg(test)]
    mod quit_request_tests {
        fn args(a: &[&str]) -> Vec<String> {
            a.iter().map(|s| s.to_string()).collect()
        }

        #[test]
        fn only_the_exact_argument_is_a_quit_request() {
            assert!(super::quit_for_upgrade_requested(args(&["hubchat.exe", "--quit-for-upgrade"])));
            assert!(!super::quit_for_upgrade_requested(args(&["hubchat.exe"])));
            assert!(!super::quit_for_upgrade_requested(args(&["hubchat.exe", "--hidden"])));
            assert!(!super::quit_for_upgrade_requested(args(&["hubchat.exe", "--quit-for-upgrade-now"])));
            assert!(!super::quit_for_upgrade_requested(args(&["hubchat.exe", "hubchat://chat?to=--quit-for-upgrade"])));
        }

        #[test]
        fn a_quit_request_is_not_a_link() {
            assert!(!super::take_link_arg(args(&["hubchat.exe", "--quit-for-upgrade"])));
        }
    }

    /// Keep the hubchat:// link among a launch's arguments, if there is one.
    /// True when there was.
    pub fn take_link_arg<I: IntoIterator<Item = String>>(args: I) -> bool {
        let link = link_arg(args);
        let found = link.is_some();
        if let Some(l) = link {
            *PENDING.lock().unwrap() = Some(l);
        }
        found
    }

    /// The link this start opens from its own arguments: none on the first
    /// start of a version. The updater's restart hands the new version the
    /// old process's arguments, so a link that started the old process would
    /// open again (an old chat, or a setup or device code long expired) and
    /// win over the chat that was open. A link clicked now still opens once
    /// Hubchat runs.
    pub fn start_link_arg<I: IntoIterator<Item = String>>(
        args: I,
        first_of_version: bool,
    ) -> Option<String> {
        if first_of_version {
            None
        } else {
            link_arg(args)
        }
    }

    /// Windows: hubchat:// links (a profile QR's chat link, a device link)
    /// open this Hubchat (user 23:53Z). Per user, rewritten only when it
    /// points elsewhere; a test build leaves the real install's alone.
    #[cfg(windows)]
    pub fn register_scheme(app: &AppHandle) {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        if app.config().identifier.ends_with(".test") {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = exe.to_string_lossy().into_owned();
        let cmd = format!("\"{exe}\" \"%1\"");
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let Ok((key, _)) = hkcu.create_subkey(r"Software\Classes\hubchat") else {
            return;
        };
        let now: Option<String> = key
            .open_subkey(r"shell\open\command")
            .and_then(|k| k.get_value(""))
            .ok();
        if now.as_deref() == Some(cmd.as_str()) {
            return;
        }
        let _ = key.set_value("", &"URL:Hubchat link");
        let _ = key.set_value("URL Protocol", &"");
        if let Ok((icon, _)) = key.create_subkey("DefaultIcon") {
            let _ = icon.set_value("", &format!("\"{exe}\",0"));
        }
        if let Ok((c, _)) = key.create_subkey(r"shell\open\command") {
            let _ = c.set_value("", &cmd);
        }
    }

    /// "Start with Windows" starts hidden in the tray, but not the first start
    /// of a version: the updater's restart hands the installer the old
    /// process's arguments, `--hidden` among them, and an update the user just
    /// clicked must come back on screen.
    pub fn stays_hidden<I: IntoIterator<Item = String>>(args: I, first_of_version: bool) -> bool {
        !first_of_version && args.into_iter().any(|a| a == "--hidden")
    }

    /// The version that last ran with this data folder. Every start since
    /// 1.0.0 writes it, so a folder without it is a new install's.
    pub const LAST_RUN: &str = "last-run-version";

    /// True when `dir` holds no record of having run `version` before (a new
    /// install, an update, a downgrade); records it either way.
    pub fn first_start_of_version(dir: &std::path::Path, version: &str) -> bool {
        let file = dir.join(LAST_RUN);
        let first = std::fs::read_to_string(&file).map_or(true, |v| v.trim() != version);
        if first {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&file, version);
        }
        first
    }

    /// The main window and the page in it hide and show together. Tauri's
    /// window `hide()` leaves WebView2 telling the page it is visible, and a
    /// page that thinks it is on screen keeps reading its open chat: hidden
    /// in the tray after a sign-in start, Hubchat marked each new message
    /// read at once and so took the phone's notification away (2026-10-14).
    /// Hiding the webview too (WebView2's IsVisible) makes the page hidden:
    /// it reads nothing, isn't in use, and the desktop notifies again.
    pub fn hide(app: &AppHandle) {
        if let Some(w) = app.get_webview_window("main") {
            #[cfg(windows)]
            crate::fullscreen_restore::on_before_hide(app, &w);
            let _ = w.hide();
            let _ = w.as_ref().hide();
        }
    }

    pub fn show(app: &AppHandle) {
        if let Some(w) = app.get_webview_window("main") {
            #[cfg(windows)]
            crate::fullscreen_restore::on_before_show(app);
            let _ = w.unminimize();
            // the page first: a window shown around a hidden page is blank
            let _ = w.as_ref().show();
            let _ = w.show();
            #[cfg(windows)]
            crate::fullscreen_restore::apply_deferred_after_show(app, &w);
            let _ = w.set_focus();
            #[cfg(windows)]
            crate::tray_recent::window_shown(app);
        }
    }

    /// The tray's chat link names the identity the tray checked (the Jump List's owner-scoped link), so a
    /// sign-out or identity switch between that check and the UI taking the link drops it: chatLinkTarget
    /// (src/lib/chatlink.ts) refuses a link whose owner isn't the signed-in address.
    #[cfg(windows)]
    /// A tray row's link: a chat's, or a feed's with the owner (K20, K53).
    pub(crate) fn tray_chat_link(owner: &str, peer: &str) -> String { crate::jumplist::row_link(owner, peer) }

    #[cfg(windows)]
    pub fn open_chat_from_tray(app: &AppHandle, owner: &str, peer: &str) {
        *PENDING.lock().unwrap() = Some(tray_chat_link(owner, peer));
        let _ = app.emit("hc-link-pending", ());
        show(app);
    }
}

#[cfg(target_os = "linux")]
mod linux_voice;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // QR codes: the "offline QR" identity link and scanning someone's address.
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    // Windows updates itself from GitHub Releases (signed); Android does not.
    #[cfg(desktop)]
    let builder = builder
        // A second launch (Start menu, autostart) shows the running window
        // instead of starting another Hubchat. Registered first, per the plugin.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // The Windows installer's Upgrade asks the running Hubchat to quit
            // before replacing its files: the same quit as the tray's.
            if desktop::quit_for_upgrade_requested(args.iter().cloned()) {
                // Tauri already queues this request to its event loop. The
                // installer retains its timed window-close fallback if it stalls.
                app.exit(0);
                return;
            }
            // a hubchat:// link or .mailhub-invite file opened while we run: the UI takes it
            if desktop::take_link_arg(args.iter().cloned()) {
                use tauri::Emitter;
                let _ = app.emit("hc-link-pending", ());
            }
            if desktop::take_invite_file_arg(args) {
                use tauri::Emitter;
                let _ = app.emit("hc-invite-file-pending", ());
            }
            desktop::show(app)
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        // "Start with Windows" (Settings): starts hidden in the tray.
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .args(["--hidden"])
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .on_window_event(|w, ev| {
            // Auxiliary menus must never take the main window's Exit on close path.
            if w.label() != "main" { return; }
            #[cfg(windows)]
            if matches!(
                ev,
                tauri::WindowEvent::Moved(_)
                    | tauri::WindowEvent::Resized(_)
                    | tauri::WindowEvent::ScaleFactorChanged { .. }
            ) {
                fullscreen_restore::on_window_geometry_event(w);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                // Exit on close (the tray, Settings › General) quits as Quit
                // does; otherwise closing hides the window, so messages and
                // transfers keep going (design §7)
                use tauri::Manager;
                if tray::exit_on_close() {
                    w.app_handle().exit(0);
                } else {
                    desktop::hide(w.app_handle());
                }
            }
        });
    builder
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // inline video and audio: a player's ranges of an attachment (media.rs)
        .register_asynchronous_uri_scheme_protocol("hcmedia", media::media_protocol)
        .invoke_handler(trace::commands({
            // The guarded wrapper needs a concrete input type for the macro's closure.
            let handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![
            commands::hc_state,
            commands::hc_ui_state,
            commands::hc_check_id,
            commands::hc_create_identity,
            commands::hc_restore_words,
            commands::hc_retry_key,
            commands::hc_start_over,
            commands::hc_sign_out,
            commands::hc_use_found_identity,
            commands::hc_key_restored_seen,
            commands::hc_recovery_words,
            commands::hc_recovery_saved,
            commands::hc_set_profile,
            commands::hc_picture,
            commands::hc_picture_preview,
            commands::hc_set_picture,
            commands::hc_set_read_receipts,
            commands::hc_set_status,
            commands::hc_set_blocked,
            commands::hc_blocked,
            commands::hc_threads,
            commands::hc_create_thread,
            commands::hc_set_thread_open,
            commands::hc_thread_picture,
            commands::hc_set_thread_picture,
            commands::hc_feeds,
            commands::hc_feed_row,
            commands::hc_find_feeds,
            commands::hc_resolve_feed,
            commands::hc_open_feed,
            commands::hc_feed_refs,
            commands::hc_feed_timeline,
            commands::hc_feed_open,
            commands::hc_feed_load_older,
            commands::hc_feed_load_unread,
            commands::hc_feed_jump,
            commands::hc_feed_show_skipped,
            commands::hc_feed_reveal,
            commands::hc_feed_trim,
            commands::hc_feed_shown,
            commands::hc_feed_viewing,
            commands::hc_feed_subscribe,
            commands::hc_feed_unsubscribe,
            commands::hc_feed_set_references_only,
            commands::hc_feed_remove_from_list,
            commands::hc_feed_subscribers,
            commands::hc_feed_files,
            commands::hc_feed_picture,
            commands::hc_feed_send,
            commands::hc_feed_retry,
            commands::hc_feed_discard_post,
            commands::hc_feed_remove_post,
            commands::hc_feed_react,
            commands::hc_feed_set_name,
            commands::hc_feed_set_picture,
            commands::hc_feed_body,
            commands::hc_feed_download,
            commands::hc_feed_cancel_transfer,
            commands::hc_feed_open_file,
            commands::hc_feed_file_preview,
            commands::hc_own_lockdown,
            commands::hc_set_language,
            commands::hc_set_device_name,
            commands::hc_set_active,
            commands::hc_composing,
            commands::hc_set_notifications,
            commands::hc_set_stay_connected,
            commands::hc_set_push,
            commands::hc_probe_hub,
            commands::hc_probe_hub_with_token,
            commands::hc_probe_link_hubs,
            commands::hc_route_verification,
            commands::hc_begin_comparison,
            commands::hc_comparison_choices,
            commands::hc_confirm_comparison,
            commands::hc_cancel_comparison,
            commands::hc_add_hub,
            commands::hc_remove_hub,
            commands::hc_set_hub_enabled,
            commands::hc_set_hub_token,
            commands::hc_clear_hub_token,
            commands::hc_redeem_hub_invite,
            commands::hc_parse_hub_invite,
            commands::hc_read_invite_file,
            commands::hc_probe_hub_invite_file,
            commands::hc_accept_hub_invite_file,
            commands::hc_take_pending_invite_file,
            commands::hc_retry_now,
            commands::hc_directory,
            commands::hc_resolve,
            commands::hc_chats,
            commands::hc_shortcut_avatar,
            commands::hc_notice_avatar,
            commands::hc_notice_avatars,
            commands::hc_shortcut_theme,
            commands::hc_shortcut_task_icon,
            commands::hc_chat,
            commands::hc_load_older,
            commands::hc_refetch_chat,
            commands::hc_message,
            commands::hc_send,
            commands::hc_forward_check,
            commands::hc_forward,
            commands::hc_retry,
            commands::hc_remove_attachment,
            commands::hc_cancel_transfer,
            commands::hc_download,
            commands::hc_transfers,
            commands::hc_transfer_history,
            commands::hc_mark_read,
            commands::hc_send_route,
            commands::hc_set_send_hub,
            commands::hc_delete_message,
            commands::hc_cancel_message,
            commands::hc_delete_chat,
            commands::hc_react,
            commands::hc_devices,
            commands::hc_save_recovery,
            commands::hc_draft,
            commands::hc_set_draft,
            commands::hc_file_info,
            commands::hc_take_photo,
            commands::hc_set_draft_captures,
            commands::hc_take_pending_chat,
            commands::hc_open_attachment,
            commands::hc_open_url,
            media::hc_attachment_preview,
            media::hc_file_preview,
            clip::hc_clipboard_text,
            clip::hc_clipboard_image,
            media::hc_save_pasted,
            appupdate::hc_app_update_check,
            appupdate::hc_app_update_install,
            appupdate::hc_app_update_allow,
            appupdate::hc_app_update_state,
            #[cfg(desktop)]
            tray::hc_tray_updates,
            #[cfg(desktop)]
            tray::hc_set_autostart,
            #[cfg(desktop)]
            tray::hc_exit_on_close,
            #[cfg(desktop)]
            tray::hc_set_exit_on_close,
            #[cfg(desktop)]
            tray::hc_quit,
            #[cfg(windows)]
            tray_popup::hc_tray_popup_snapshot,
            #[cfg(windows)]
            tray_popup::hc_tray_popup_ready,
            #[cfg(windows)]
            tray_popup::hc_tray_popup_close,
            #[cfg(windows)]
            tray_popup::hc_tray_popup_action,
            #[cfg(windows)]
            tray_recent::hc_tray_recent_picture,
            link::hc_link_start,
            link::hc_link_cancel,
            link::hc_link_lookup,
            link::hc_link_offer,
            link::hc_link_confirm,
            link::hc_link_discard,
            link::hc_link_forget,
            link::hc_parse_link,
            commands::hc_take_pending_link,
            commands::hc_parse_setup,
            commands::hc_setup_check,
            commands::hc_app_installed,
            commands::hc_open_app,
            commands::hc_local_orgtree_orgs,
            commands::hc_open_orgtree_org,
            commands::hc_orgtree_opens_invites,
            commands::hc_open_invite_in_orgtree,
            commands::hc_orgtree_links,
            commands::hc_open_orgtree_link,
            commands::hc_vpn_active,
            commands::hc_microphone_allowed,
            commands::hc_local_network_permission,
            commands::hc_request_local_network_permission,
            commands::hc_is_local_network_target,
            commands::hc_setup_start,
            commands::hc_setup_status,
            commands::hc_draft_answers,
            commands::hc_set_draft_answers,
            commands::hc_card_answers,
            commands::hc_replies,
            link::hc_link_approve,
            link::hc_key_qr,
            link::hc_restore_qr,
            link::hc_key_file_export,
            link::hc_key_file_import,
            commands::hc_close_dm,
            commands::hc_open_dm,
            trace::hc_log_info,
            trace::hc_sketch_note,
            #[cfg(desktop)]
            appupdate::log_update_check_failed,
            #[cfg(desktop)]
            window_beat::ui_beat,
            trace::hc_set_verbose_logging,
            trace::hc_open_logs_folder,
            ];
            move |invoke: tauri::ipc::Invoke| {
                #[cfg(windows)]
                if !tray_popup::allowed_command(invoke.message.webview_ref().label(), invoke.message.command()) {
                    return false;
                }
                handler(invoke)
            }
        }))
        .setup(|app| {
            // On Android the ConnectionService creates the core (it outlives
            // the activity); here we only attach the UI to it.
            #[cfg(desktop)]
            {
                use tauri::Manager;
                // The installer's quit request found no running Hubchat (it had
                // already quit): this start is not to become one.
                if desktop::quit_for_upgrade_requested(std::env::args()) {
                    std::process::exit(0);
                }
                let dir = app.path().app_data_dir()?;
                // first, so a panic anywhere after this leaves a report
                crash::install(&dir, &app.package_info().version.to_string());
                trace::init(&dir, &diagnostics::logs(&dir));
                #[cfg(target_os = "linux")]
                linux_gamescope::log_reexec_status();
                #[cfg(target_os = "linux")]
                if let Some(window) = app.get_webview_window("main") {
                    if linux_voice::install(&window).is_err() {
                        tracing::warn!("voice note microphone prompt unavailable");
                    }
                }
                app.manage(window_beat::start());
                #[cfg(windows)]
                if let Some(window) = app.get_webview_window("main") {
                    // Preserve the native resource mask for Task Manager.
                    // (the system's error text stays out of the log: docs/logging.md)
                    if windows_icon::install(&window).is_err() {
                        tracing::warn!("could not set native window icons");
                    }
                    if fullscreen_restore::install(&window).is_err() {
                        tracing::warn!("could not install fullscreen window-restore handler");
                    }
                }
                let downloads = app
                    .path()
                    .download_dir()
                    .unwrap_or_else(|_| dir.join("downloads"));
                let platform = desktop::DesktopPlatform {
                    app: app.handle().clone(),
                    downloads,
                };
                // Attach at once: the tray popup's warm-up below creates a
                // WebView, which pumps the UI thread, so the page can load and
                // read the core's state before setup ends. A hub that connects
                // before the attach would otherwise stay "Connecting…" there.
                core::init(dir, std::sync::Arc::new(platform))?.attach_ui(app.handle().clone());
                // Start with Windows is on by default, decided once on this
                // device (autostart.rs): before the tray shows the switch, and
                // before first_start_of_version writes last-run-version
                #[cfg(windows)]
                autostart::settle(app.handle());
                tray::build(app.handle())?;
                #[cfg(windows)]
                desktop::register_scheme(app.handle());
                #[cfg(target_os = "linux")]
                linux_scheme::register(app.handle());
                let first = desktop::first_start_of_version(
                    &app.path().app_data_dir()?,
                    &app.package_info().version.to_string(),
                );
                let launch_args: Vec<String> = std::env::args().collect();
                desktop::take_link_arg(desktop::start_link_arg(launch_args.iter().cloned(), first));
                let hidden = desktop::stays_hidden(launch_args.iter().cloned(), first);
                if !(first && launch_args.iter().any(|a| a == "--hidden")) {
                    desktop::take_invite_file_arg(launch_args);
                }
                if hidden {
                    desktop::hide(app.handle());
                }
                if let Ok(c) = core::get() {
                    orgtree_invites::sweep(&c.dir);
                }
            }
            // Android: the service may still be creating the core.
            #[cfg(mobile)]
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        if let Ok(c) = core::get() {
                            c.attach_ui(handle);
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                if desktop::take_opened_invite_urls(urls) {
                    use tauri::Emitter;
                    let _ = app.emit("hc-invite-file-pending", ());
                    desktop::show(app);
                }
            }
            let _ = app;
            if let tauri::RunEvent::Exit = event {
                trace::shutdown();
            }
        });
}

#[cfg(all(test, desktop))]
mod start_tests {
    use super::desktop::{first_start_of_version, start_link_arg, stays_hidden};

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn start_with_windows_stays_hidden_after_the_first_start_of_a_version() {
        assert!(stays_hidden(args(&["hubchat.exe", "--hidden"]), false));
    }

    #[test]
    fn the_first_start_of_a_version_shows_the_window_even_with_hidden() {
        assert!(!stays_hidden(args(&["hubchat.exe", "--hidden"]), true));
    }

    #[test]
    fn a_normal_start_shows_the_window() {
        assert!(!stays_hidden(args(&["hubchat.exe"]), false));
        assert!(!stays_hidden(args(&["hubchat.exe"]), true));
    }

    #[test]
    fn a_start_opens_the_link_it_was_started_with() {
        let link = "hubchat://chat?to=pat-peer.050529";
        assert_eq!(start_link_arg(args(&["hubchat.exe", link]), false).as_deref(), Some(link));
        assert_eq!(start_link_arg(args(&["hubchat.exe", "--hidden"]), false), None);
        assert_eq!(start_link_arg(args(&["hubchat.exe"]), false), None);
    }

    #[test]
    fn the_first_start_of_a_version_leaves_the_old_process_link_alone() {
        // the updater's restart: the old process's arguments, its link included
        let old = args(&["hubchat.exe", "hubchat://setup?v=1&code=ABCD-EFGH"]);
        assert_eq!(start_link_arg(old, true), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_tray_chat_link_names_the_identity_the_tray_checked() {
        let link = url::Url::parse(&super::desktop::tray_chat_link("me.123456", "peer.123456")).unwrap();
        let pairs: std::collections::HashMap<_, _> = link.query_pairs().into_owned().collect();
        assert_eq!((link.scheme(), link.host_str()), ("hubchat", Some("chat")));
        assert_eq!(pairs.get("to").map(String::as_str), Some("peer.123456"));
        assert_eq!(pairs.get("owner").map(String::as_str), Some("me.123456"));
    }

    /// K20, K53: a feed row of the tray hands the window the feed link with the identity it checked.
    #[cfg(windows)]
    #[test]
    fn a_tray_feed_row_hands_the_window_the_feed_link() {
        let link = url::Url::parse(&super::desktop::tray_chat_link("me.123456", "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/build")).unwrap();
        let pairs: std::collections::HashMap<_, _> = link.query_pairs().into_owned().collect();
        assert_eq!((link.scheme(), link.host_str()), ("hubchat", Some("feed")));
        assert_eq!(pairs.get("hub").map(String::as_str), Some("96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f"));
        assert_eq!(pairs.get("feed").map(String::as_str), Some("build"));
        assert_eq!(pairs.get("owner").map(String::as_str), Some("me.123456"));
    }

    #[test]
    fn launcher_actions_keep_first_version_suppression_then_open_normally() {
        for link in ["hubchat://view?name=settings", "hubchat://chat?to=peer.123456&owner=me.123456"] {
            assert_eq!(start_link_arg(args(&["hubchat.exe", link]), true), None);
            assert_eq!(start_link_arg(args(&["hubchat.exe", link]), false).as_deref(), Some(link));
        }
    }

    #[test]
    fn a_version_is_first_once_then_known_until_it_changes() {
        let dir = std::env::temp_dir().join(format!("hubchat-first-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // nothing stored (a new install, or the update from a version before this fix)
        assert!(first_start_of_version(&dir, "1.0.0"));
        // the next start of the same version, e.g. Start with Windows
        assert!(!first_start_of_version(&dir, "1.0.0"));
        assert!(!first_start_of_version(&dir, "1.0.0"));
        // an update, then a downgrade
        assert!(first_start_of_version(&dir, "1.0.1"));
        assert!(!first_start_of_version(&dir, "1.0.1"));
        assert!(first_start_of_version(&dir, "1.0.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invite_file_arg_extracts_mailhub_invite_paths_only() {
        assert_eq!(
            super::desktop::invite_file_arg(args(&["hubchat.exe", "C:\\tmp\\team.mailhub-invite"])),
            Some(std::path::PathBuf::from("C:\\tmp\\team.mailhub-invite"))
        );
        assert_eq!(
            super::desktop::invite_file_arg(args(&["hubchat.exe", "--hidden"])),
            None
        );
        assert_eq!(
            super::desktop::invite_file_arg(args(&["hubchat.exe", "C:\\tmp\\notes.json"])),
            None
        );
    }
}

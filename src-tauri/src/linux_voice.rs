//! WebKitGTK denies getUserMedia unless the embedding application answers.
//! Keep the request on the GTK thread. Only the decision crosses threads.
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use webkit2gtk::{
    glib::{object::Cast, MainContext},
    PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt,
    WebViewExt,
};

pub fn install(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let main = window.clone();
    window.with_webview(move |platform| {
        let view = platform.inner();
        if let Some(settings) = view.settings() {
            settings.set_enable_media_stream(true);
        }
        view.connect_permission_request(move |view, request| {
            let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() else {
                return false;
            };
            if !media.is_for_audio_device() || media.is_for_video_device() {
                return false;
            }
            if !view
                .uri()
                .is_some_and(|uri| uri.starts_with("tauri://localhost/"))
            {
                request.deny();
                return true;
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            main.dialog()
                .message("Allow Hubchat to use your microphone for this voice note?")
                .buttons(MessageDialogButtons::YesNo)
                .show(move |yes| {
                    let _ = tx.send(yes);
                });
            let pending = request.clone();
            MainContext::default().spawn_local(async move {
                if rx.await.unwrap_or(false) {
                    pending.allow();
                } else {
                    pending.deny();
                }
            });
            true
        });
    })
}

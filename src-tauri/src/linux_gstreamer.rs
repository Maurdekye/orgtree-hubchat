//! GStreamer for the Linux AppImage (docket `hubchat-linux-appimage-inline-
//! video-audio-doesn-t`, user 2026-11-29 "A").
//!
//! The AppImage bundles GStreamer's core libraries (from the Ubuntu 22.04
//! build host, as WebKitGTK's dependencies) and, since 1.4.6, its plugins
//! (`bundle.linux.appimage.bundleMediaFramework`: base, good, gl and libav for
//! H.264/AAC). The bundled core must only ever load the bundled plugins: a
//! distro's own plugins are built for another GStreamer version (Fedora 45
//! ships 1.28) and live elsewhere (`/usr/lib64`), and before 1.4.6 the core
//! found none at all, so every inline video showed "This format is not
//! supported here".
//!
//! linuxdeploy's GStreamer AppRun hook already points the plugin paths and
//! the scanner into the AppImage. This module makes that hold even without
//! the hook (or after a user's own `GST_PLUGIN_PATH`, e.g. a suggested
//! workaround), and gives the bundled GStreamer its own registry cache: the
//! default one (`~/.cache/gstreamer-1.0/registry.<arch>.bin`) is shared with
//! the system's GStreamer, so each would keep rewriting the other's.
//!
//! External programs Hubchat opens (a video player via "Open", a browser)
//! get these variables removed again (`strip_external`): they use the
//! system's GStreamer, which must not be pointed at the bundled plugins.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::path::Path;
use std::process::Command;

/// Set by `apply` when the bundled plugins are in use, so `strip_external`
/// knows the variables below are ours.
pub const MARKER: &str = "HUBCHAT_GST_BUNDLED";

/// The variables `plan` sets (and `strip_external` removes for external
/// programs).
pub const MANAGED_VARS: [&str; 6] = [
    "GST_PLUGIN_SYSTEM_PATH_1_0",
    "GST_PLUGIN_PATH_1_0",
    "GST_PLUGIN_SCANNER_1_0",
    "GST_PTP_HELPER_1_0",
    "GST_REGISTRY_1_0",
    "GST_REGISTRY_REUSE_PLUGIN_SCANNER",
];

/// Where linuxdeploy's GStreamer plugin puts the plugins and the helpers,
/// relative to the AppImage's root (`APPDIR`).
const PLUGINS: &str = "usr/lib/gstreamer-1.0";
const HELPERS: &str = "usr/lib/gstreamer1.0/gstreamer-1.0";

/// What the process environment says, for `plan`.
pub struct Inputs<'a> {
    /// `APPIMAGE`: set by the AppImage runtime.
    pub appimage: Option<&'a str>,
    /// `APPDIR`: the AppImage's mounted or extracted root.
    pub appdir: Option<&'a str>,
    /// This executable's path.
    pub exe: Option<&'a Path>,
    pub xdg_cache_home: Option<&'a str>,
    pub home: Option<&'a str>,
    /// `std::env::consts::ARCH`.
    pub arch: &'a str,
}

/// The variables to set before GTK/WebKit start: empty unless this process
/// runs from its own AppImage and that AppImage has bundled plugins.
pub fn plan(inp: &Inputs, exists: impl Fn(&Path) -> bool) -> Vec<(&'static str, String)> {
    let Some(_) = inp.appimage.filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let Some(root) = inp.appdir.filter(|s| s.starts_with('/')).map(|s| s.trim_end_matches('/')).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    // APPDIR inherited from another AppImage that started a native install
    // of Hubchat: not ours
    if !inp.exe.is_some_and(|e| e.starts_with(root) && e != Path::new(root)) {
        return Vec::new();
    }
    // paths as text: they are Linux paths whatever the test host
    let plugins = format!("{root}/{PLUGINS}");
    if !exists(Path::new(&plugins)) {
        return Vec::new();
    }
    let mut set = vec![
        ("GST_PLUGIN_SYSTEM_PATH_1_0", plugins.clone()),
        ("GST_PLUGIN_PATH_1_0", plugins),
        ("GST_REGISTRY_REUSE_PLUGIN_SCANNER", "no".to_string()),
    ];
    for (var, name) in [("GST_PLUGIN_SCANNER_1_0", "gst-plugin-scanner"), ("GST_PTP_HELPER_1_0", "gst-ptp-helper")] {
        let p = format!("{root}/{HELPERS}/{name}");
        if exists(Path::new(&p)) {
            set.push((var, p));
        }
    }
    if let Some(reg) = registry(inp) {
        set.push(("GST_REGISTRY_1_0", reg));
    }
    set.push((MARKER, "1".to_string()));
    set
}

/// The bundled GStreamer's own registry cache:
/// `$XDG_CACHE_HOME/dev.orgtree.hubchat/gstreamer-1.0/registry-<arch>.bin`
/// (`~/.cache` when `XDG_CACHE_HOME` is unset or relative). None without a
/// home: GStreamer then keeps its default.
fn registry(inp: &Inputs) -> Option<String> {
    let cache = match inp.xdg_cache_home.filter(|s| s.starts_with('/')) {
        Some(c) => c.trim_end_matches('/').to_string(),
        None => format!("{}/.cache", inp.home.filter(|s| s.starts_with('/'))?.trim_end_matches('/')),
    };
    Some(format!("{cache}/dev.orgtree.hubchat/gstreamer-1.0/registry-{}.bin", inp.arch))
}

/// Apply `plan` to this process.
///
/// SAFETY: call at the very start of `main()`, before any thread exists and
/// before GTK/WebKit (and so GStreamer) start.
#[cfg(target_os = "linux")]
pub fn apply() {
    let get = |k: &str| std::env::var(k).ok();
    let (appimage, appdir, cache, home) = (get("APPIMAGE"), get("APPDIR"), get("XDG_CACHE_HOME"), get("HOME"));
    let exe = std::env::current_exe().ok();
    let inp = Inputs {
        appimage: appimage.as_deref(),
        appdir: appdir.as_deref(),
        exe: exe.as_deref(),
        xdg_cache_home: cache.as_deref(),
        home: home.as_deref(),
        arch: std::env::consts::ARCH,
    };
    for (k, v) in plan(&inp, |p| p.exists()) {
        if k == "GST_REGISTRY_1_0" {
            if let Some(dir) = Path::new(&v).parent() {
                let _ = std::fs::create_dir_all(dir);
            }
        }
        // SAFETY: the start of `main()`, before any other thread exists.
        unsafe { std::env::set_var(k, v) };
    }
}

/// The variables to remove from an external program's environment: ours,
/// when `apply` set them (`env` reads this process's environment).
pub fn external_removals(env: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    if env(MARKER).is_none() {
        return Vec::new();
    }
    let mut out: Vec<&'static str> = MANAGED_VARS.to_vec();
    out.push(MARKER);
    out
}

/// Remove ours from `cmd` (an external program Hubchat opens).
pub fn strip_external(cmd: &mut Command) {
    for k in external_removals(|k| std::env::var(k).ok()) {
        cmd.env_remove(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashSet};
    use std::path::PathBuf;

    const ROOT: &str = "/tmp/.mount_HubchaX1";

    fn inputs<'a>(exe: &'a Path) -> Inputs<'a> {
        Inputs {
            appimage: Some("/home/u/Apps/Hubchat_1.4.6_amd64.AppImage"),
            appdir: Some(ROOT),
            exe: Some(exe),
            xdg_cache_home: None,
            home: Some("/home/u"),
            arch: "x86_64",
        }
    }

    fn bundled(extra: &[&str]) -> impl Fn(&Path) -> bool {
        let mut have: HashSet<PathBuf> = [format!("{ROOT}/{PLUGINS}")].into_iter().map(PathBuf::from).collect();
        have.extend(extra.iter().map(|p| PathBuf::from(format!("{ROOT}/{p}"))));
        move |p: &Path| have.contains(p)
    }

    fn as_map(v: Vec<(&'static str, String)>) -> BTreeMap<&'static str, String> {
        v.into_iter().collect()
    }

    #[test]
    fn an_appimage_with_bundled_plugins_uses_only_them_and_its_own_registry() {
        let exe = PathBuf::from(format!("{ROOT}/usr/bin/hubchat"));
        let scanner = format!("{HELPERS}/gst-plugin-scanner");
        let m = as_map(plan(&inputs(&exe), bundled(&[&scanner])));
        let plugins = format!("{ROOT}/{PLUGINS}");
        assert_eq!(m.get("GST_PLUGIN_SYSTEM_PATH_1_0"), Some(&plugins));
        assert_eq!(m.get("GST_PLUGIN_PATH_1_0"), Some(&plugins), "a user's own plugin path would mix in other versions");
        assert_eq!(m.get("GST_PLUGIN_SCANNER_1_0"), Some(&format!("{ROOT}/{scanner}")));
        assert_eq!(m.get("GST_PTP_HELPER_1_0"), None, "absent helpers aren't named");
        assert_eq!(m.get("GST_REGISTRY_REUSE_PLUGIN_SCANNER").map(String::as_str), Some("no"));
        assert_eq!(
            m.get("GST_REGISTRY_1_0").map(String::as_str),
            Some("/home/u/.cache/dev.orgtree.hubchat/gstreamer-1.0/registry-x86_64.bin"),
            "not the system GStreamer's ~/.cache/gstreamer-1.0/registry.x86_64.bin"
        );
        assert_eq!(m.get(MARKER).map(String::as_str), Some("1"));
    }

    #[test]
    fn the_registry_follows_an_absolute_xdg_cache_home_only() {
        let exe = PathBuf::from(format!("{ROOT}/usr/bin/hubchat"));
        let mut inp = inputs(&exe);
        inp.xdg_cache_home = Some("/var/cache/u");
        inp.arch = "aarch64";
        let m = as_map(plan(&inp, bundled(&[])));
        assert_eq!(m["GST_REGISTRY_1_0"], "/var/cache/u/dev.orgtree.hubchat/gstreamer-1.0/registry-aarch64.bin");
        inp.xdg_cache_home = Some("relative/cache");
        let m = as_map(plan(&inp, bundled(&[])));
        assert_eq!(m["GST_REGISTRY_1_0"], "/home/u/.cache/dev.orgtree.hubchat/gstreamer-1.0/registry-aarch64.bin");
        inp.home = None;
        inp.xdg_cache_home = None;
        let m = as_map(plan(&inp, bundled(&[])));
        assert!(!m.contains_key("GST_REGISTRY_1_0"), "no home: GStreamer's default");
        assert!(m.contains_key("GST_PLUGIN_SYSTEM_PATH_1_0"));
    }

    #[test]
    fn nothing_changes_outside_an_appimage_or_without_bundled_plugins() {
        let exe = PathBuf::from(format!("{ROOT}/usr/bin/hubchat"));
        // a .deb or a dev build: no APPIMAGE
        let mut inp = inputs(&exe);
        inp.appimage = None;
        assert!(plan(&inp, bundled(&[])).is_empty());
        // an AppImage built before 1.4.6: no plugins folder
        assert!(plan(&inputs(&exe), |_| false).is_empty());
        // APPDIR inherited from another AppImage that launched an installed Hubchat
        let installed = PathBuf::from("/usr/bin/hubchat");
        assert!(plan(&inputs(&installed), bundled(&[])).is_empty());
        // a relative APPDIR is never trusted
        let mut inp = inputs(&exe);
        inp.appdir = Some("tmp/.mount_x");
        assert!(plan(&inp, bundled(&[])).is_empty());
    }

    #[test]
    fn external_programs_lose_ours_only_when_we_set_them() {
        assert!(external_removals(|_| None).is_empty(), "a user's own GST_* reach external programs untouched");
        let r = external_removals(|k| (k == MARKER).then(|| "1".to_string()));
        for k in MANAGED_VARS {
            assert!(r.contains(&k), "{k}");
        }
        assert!(r.contains(&MARKER));
    }
}

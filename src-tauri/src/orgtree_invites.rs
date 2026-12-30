//! "Open in Orgtree" for invite files (docs/orgtree-invites.md): `.mailhub-invite`, and Orgtree's own `.org-invite` and
//! `.orgtree-invite`. Orgtree is started with a private copy of the file, as a double click on it would; its window
//! explains the invite and asks. No link carries the code, nothing here reads or logs it, and Hubchat never uses it.
#![cfg_attr(target_os = "android", allow(dead_code))]

use std::path::{Path, PathBuf};
use std::time::Duration;

use hubchat_core::invite_file::{InviteFile, InviteKind, MAX_INVITE_FILE_BYTES};
use serde::Serialize;

use crate::local_orgtree::App;

/// What this device's Orgtree opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Opens {
    pub installed: bool,
    /// None was found, but there may be one: on Linux an AppImage that was never opened leaves nothing to find.
    pub unseen: bool,
    /// `.mailhub-invite`: Orgtree 4.13.0 or later
    pub hub: bool,
    /// `.org-invite` and `.orgtree-invite`: Orgtree 4.20.0 or later
    pub orgtree: bool,
}

/// Whether this Orgtree takes the file. One that doesn't tell its version (an entry the user wrote on Linux) is let try.
fn takes(app: &App, kind: InviteKind) -> bool {
    let (first, mime) = match kind {
        InviteKind::Hub => ((4, 13, 0), "application/vnd.orgtree.mailhub-invite+json"),
        InviteKind::Org => ((4, 20, 0), "application/vnd.orgtree.org-invite+json"),
        InviteKind::Full => ((4, 20, 0), "application/vnd.orgtree.orgtree-invite+json"),
    };
    match (&app.version, &app.types) {
        (Some(v), _) => crate::local_orgtree::at_least(v, first),
        (None, Some(types)) => types.iter().any(|t| t == mime),
        (None, None) => true,
    }
}

/// What the Orgtrees found here open together.
pub fn opens(apps: &[App]) -> Opens {
    let any = |kind| apps.iter().any(|a| takes(a, kind));
    Opens { installed: !apps.is_empty(), unseen: apps.is_empty() && cfg!(target_os = "linux"), hub: any(InviteKind::Hub), orgtree: any(InviteKind::Org) }
}

const DIR: &str = "orgtree-invites";
/// How long Orgtree has to read its copy: it does so while it starts.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// The copy's file name: the invite's own, without what a path, a command line or Windows gives a meaning.
fn copy_name(name: &str, kind: InviteKind) -> String {
    let name = name.trim();
    let stem: String = name[..name.len() - kind.ext().len()].chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '.') { c } else { '-' }).take(60).collect();
    let stem = stem.trim_matches(['-', '.']);
    let device = stem.split('.').next().unwrap_or("").to_ascii_lowercase();
    let reserved = matches!(device.as_str(), "" | "con" | "prn" | "aux" | "nul") || (device.len() == 4 && (device.starts_with("com") || device.starts_with("lpt")));
    format!("{}{stem}{}", if reserved { "invite-" } else { "" }, kind.ext())
}

/// Only an invite is handed over: named as one, small enough, and its content says the same.
fn check(name: &str, raw: &str) -> Result<InviteKind, String> {
    let bad = || "That isn't an invite Orgtree can open".to_string();
    let kind = InviteKind::of(name).ok_or_else(bad)?;
    if raw.len() > MAX_INVITE_FILE_BYTES {
        return Err(bad());
    }
    let ok = match kind {
        InviteKind::Hub => InviteFile::parse(raw).is_ok(),
        InviteKind::Org | InviteKind::Full => serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}')).is_ok_and(|v| v["format"] == "orgtree-invite"),
    };
    ok.then_some(kind).ok_or_else(bad)
}

/// Write the private copy, in a folder of its own under the app's data.
fn copy(dir: &Path, name: &str, kind: InviteKind, raw: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let folder = dir.join(DIR).join(format!("{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(copy_name(name, kind));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(raw.as_bytes())?;
    Ok(path)
}

/// Remove the copies that are older than `age`.
fn sweep_older(dir: &Path, age: Duration) {
    for entry in std::fs::read_dir(dir.join(DIR)).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a >= age);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// At the app's start: copies an earlier run didn't get to remove.
pub fn sweep(dir: &Path) {
    sweep_older(dir, KEEP);
}

/// This device's data goes: so do the copies.
pub fn forget(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join(DIR));
}

pub fn here() -> Opens {
    opens(&crate::local_orgtree::apps())
}

/// Hand the invite to this device's Orgtree.
pub fn open(dir: &Path, name: &str, raw: &str) -> Result<(), String> {
    let kind = check(name, raw)?;
    let apps = crate::local_orgtree::apps();
    if apps.is_empty() {
        let linux = cfg!(target_os = "linux");
        return Err(if linux { "Couldn't find Orgtree. If you have it, open it once" } else { "Orgtree isn't installed on this computer" }.into());
    }
    let app = apps.iter().find(|a| takes(a, kind)).ok_or("Update Orgtree to open this invite")?;
    sweep(dir);
    let file = copy(dir, name, kind, raw).map_err(|_| "Couldn't hand the invite to Orgtree".to_string())?;
    let started = app.open_file(&file);
    let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
    match &started {
        Ok(()) => {
            tracing::info!("handed an invite file to Orgtree");
            let _ = std::thread::Builder::new().name("hc-invite-copy".into()).spawn(move || {
                std::thread::sleep(KEEP);
                let _ = std::fs::remove_dir_all(folder);
            });
        }
        Err(_) => {
            tracing::warn!("Orgtree could not be started with an invite file");
            let _ = std::fs::remove_dir_all(folder);
        }
    }
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORG: &str = r#"{"format":"orgtree-invite","version":1,"access":"org","code":"oti1_secret"}"#;

    #[test]
    fn what_orgtree_opens_goes_by_its_version() {
        let o = |installed: bool, hub, orgtree| Opens { installed, unseen: !installed && cfg!(target_os = "linux"), hub, orgtree };
        let opens = |version: Option<Option<&str>>| opens(&version.map(|v| App { version: v.map(str::to_string), ..App::default() }).into_iter().collect::<Vec<_>>());
        assert_eq!(opens(None), o(false, false, false));
        assert_eq!(opens(Some(Some("4.12.9"))), o(true, false, false));
        assert_eq!(opens(Some(Some("4.19.0"))), o(true, true, false));
        assert_eq!(opens(Some(Some("4.20.0-alpha.1"))), o(true, true, true));
        assert_eq!(opens(Some(None)), o(true, true, true), "an entry without a version");
        assert_eq!(opens(Some(Some("soon"))), o(true, false, false));
    }

    #[test]
    fn only_an_invite_is_handed_over() {
        assert_eq!(check("pc1.org-invite", ORG), Ok(InviteKind::Org));
        assert_eq!(check("PC1.Orgtree-Invite", ORG), Ok(InviteKind::Full));
        assert_eq!(check("team.mailhub-invite", r#"{"format":"orgtree-mailhub-invite","version":1,"invite":"mhi1_abcdef"}"#), Ok(InviteKind::Hub));
        for (name, raw) in [("pc1.exe", ORG), ("team.mailhub-invite", ORG), ("pc1.org-invite", "{}"), ("pc1.org-invite", "MZ")] {
            assert!(check(name, raw).is_err(), "{name}");
        }
        assert!(check("pc1.org-invite", &format!("{ORG}{}", " ".repeat(MAX_INVITE_FILE_BYTES))).is_err());
    }

    #[test]
    fn the_copys_name_means_nothing_to_a_path_or_a_command_line() {
        let n = |s| copy_name(s, InviteKind::of(s).unwrap());
        assert_eq!(n("pc1-8f0c12.org-invite"), "pc1-8f0c12.org-invite");
        assert_eq!(n("Büro 2.ORGTREE-INVITE "), "Büro-2.orgtree-invite");
        assert_eq!(n("../../x&y.org-invite"), "x-y.org-invite");
        assert_eq!(n("--flag.org-invite"), "flag.org-invite");
        assert_eq!(n(".org-invite"), "invite-.org-invite");
        assert_eq!(n("CON.org-invite"), "invite-CON.org-invite");
        assert_eq!(n("a\u{202e}b.org-invite"), "a-b.org-invite");
    }

    #[test]
    fn copies_are_removed_when_they_are_old_and_when_the_data_goes() {
        let dir = std::env::temp_dir().join(format!("hubchat-orgtree-invites-{}", rand::random::<u64>()));
        let a = copy(&dir, "pc1.org-invite", InviteKind::Org, ORG).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), ORG);
        sweep(&dir);
        assert!(a.exists(), "Orgtree may still be starting");
        sweep_older(&dir, Duration::ZERO);
        assert!(!a.exists());
        let b = copy(&dir, "pc1.org-invite", InviteKind::Org, ORG).unwrap();
        forget(&dir);
        assert!(!b.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}

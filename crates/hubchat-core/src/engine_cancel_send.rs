//! Unsend an unread outgoing message (Hubchat 1.7.0, Mail hub 2.9.0, feature
//! `cancel_send`; docket cancel-sending-a-message-until-it-is-read-mail-h).
//!
//! User rulings 2026-12-06 (m1bfb0bfa0d89, m31895bdefcf9, mc0c5277eda32, m3bfa9e7ca7ad):
//! - Sender may unsend an outgoing message while it is still unread; nothing is
//!   left behind on either side (no placeholder).
//! - On success, Hubchat returns an `UnsentDraft` so the composer in that
//!   conversation or thread is restored exactly as it was before sending: text,
//!   attachments (from preserved local copies, naming any missing ones), reply
//!   target(s), and question answers/picks, overwriting any existing draft.
//! - Local queued messages unsend immediately without queuing `pending_deletes`.
//! - An in-flight send (`sending`) is either requeued before `/api/send` or
//!   waited out and unsent on the hub atomically.
//! - Hub 409 refusals ("Already read, so it can't be unsent" / "Already
//!   delivered, so it can't be unsent"), offline hubs, and hubs without
//!   `cancel_send` keep the local message intact and return a clean user-facing
//!   `Error::Refused(...)`, unless another hub that has the message confirms.
//! - One hub's confirmation is enough (user 2026-12-23 m45c0c25e3600). A hub that
//!   can't be reached is asked later (`send_queued_deletes`). If any hub says it
//!   was read, it is read and stays (m8adb7aaa0ad0).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::{unix_ms, Engine, Event, HubState};
use crate::hub_v2::HubCancelOutcome;
use crate::store::{Message, NewAttachment};
use crate::{Error, Result};

/// Already-read unsend refusals older than 60 seconds are silent (USER 2026-12-07
/// 19:27:57Z `m422e7808991a`; docket `unsend-no-refusal-notification-when-the-message-w`).
pub const SILENT_ALREADY_READ_MS: i64 = 60_000;
/// Small tolerance added only when comparing a remote/receipt `read_at` against
/// the local client clock (when the hub did not return its own `now`).
pub const CLOCK_SKEW_TOLERANCE_MS: i64 = 5_000;

/// Parse an RFC 3339 timestamp (`Z` or `±HH:MM`) to Unix milliseconds.
pub fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 25 {
        let sign_idx = bytes.len() - 6;
        if matches!(bytes[sign_idx], b'+' | b'-') && bytes[sign_idx + 3] == b':' {
            let sign: i64 = if bytes[sign_idx] == b'+' { 1 } else { -1 };
            let hh: i64 = trimmed[sign_idx + 1..sign_idx + 3].parse().ok()?;
            let mm: i64 = trimmed[sign_idx + 4..].parse().ok()?;
            if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
                return None;
            }
            let utc_like = format!("{}Z", &trimmed[..sign_idx]);
            let st = humantime::parse_rfc3339_weak(&utc_like).ok()?;
            let base_ms = i64::try_from(st.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis()).ok()?;
            let offset_ms = sign * (hh * 3600 + mm * 60) * 1000;
            return base_ms.checked_sub(offset_ms);
        }
    }
    let st = humantime::parse_rfc3339_weak(trimmed).ok()?;
    let dur = st.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(dur.as_millis()).ok()
}

fn system_now_ms() -> i64 {
    crate::rt::system_now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Whether an `already_read` unsend refusal should be silent (no toast/notice):
/// - Unknown/unparseable `read_at` -> `false` (show notice).
/// - With hub `now` -> `hub_now_ms - read_at_ms > 60_000`.
/// - Without hub `now` (local client clock) -> `client_now_ms - read_at_ms > 60_000 + 5_000`.
pub fn already_read_refusal_is_silent(
    read_at: Option<&str>,
    hub_now_ms: Option<i64>,
    client_now_ms: i64,
) -> bool {
    let Some(read_ms) = read_at.and_then(parse_rfc3339_ms) else {
        return false;
    };
    if let Some(server_now) = hub_now_ms {
        return server_now.saturating_sub(read_ms) > SILENT_ALREADY_READ_MS;
    }
    client_now_ms.saturating_sub(read_ms) > SILENT_ALREADY_READ_MS + CLOCK_SKEW_TOLERANCE_MS
}

/// Wire result of `hc_cancel_message` shared by Tauri (desktop/Android) and Hubchat Web.
/// On success, serializes identically to `UnsentDraft`. On an `already_read` refusal,
/// carries structured refusal metadata across the string-only IPC error boundary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum CancelMessageResult {
    Unsent(UnsentDraft),
    AlreadyRead {
        refused: bool,
        reason: String,
        detail: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        read_at: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        now: Option<i64>,
        silent: bool,
    },
}

/// What `Engine::cancel_message` hands back to the UI so the composer is
/// restored to the exact state the message was sent from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UnsentDraft {
    pub peer: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<crate::questions::QuestionMeta>,
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<crate::questions::Answer>,
    /// Local attachment copies ready to attach in the composer.
    #[serde(default)]
    pub attachments: Vec<NewAttachment>,
    /// Attachment names whose local copy was no longer available to restore.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_attachments: Vec<String>,
}

struct CancelGuard<'a>(&'a Mutex<HashSet<String>>, String);

impl Drop for CancelGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

/// Move (or copy as fallback) a private staged copy into a fresh UUID folder
/// under `staging_dir` so deleting the message row (`stage_deleted` trigger)
/// does not remove the copy while the composer holds it, and `sweep_orphans`
/// still cleans it up after the 24-hour grace window if the user never re-sends.
async fn preserve_staged_copy(
    staging_root: &Path,
    restore_dir: &mut Option<PathBuf>,
    staged: &str,
    index: usize,
) -> Option<(String, u64)> {
    let meta = crate::rt::fs::metadata(staged).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    let bytes = meta.len();
    let dir = match restore_dir {
        Some(d) => d.clone(),
        None => {
            crate::rt::fs::create_dir_all(staging_root).await.ok()?;
            let d = staging_root.join(uuid::Uuid::new_v4().simple().to_string());
            crate::rt::fs::create_dir(&d).await.ok()?;
            *restore_dir = Some(d.clone());
            d
        }
    };
    let dest = dir.join(format!("{index}.bin"));
    if crate::rt::fs::rename(staged, &dest).await.is_err() {
        crate::rt::fs::copy(staged, &dest).await.ok()?;
    }
    Some((dest.to_string_lossy().into_owned(), bytes))
}

impl Engine {
    /// Whether `cancel_message` is currently racing an active send worker for `id`.
    pub(super) fn is_cancelling(&self, id: &str) -> bool {
        self.cancelling.lock().unwrap().contains(id)
    }

    /// Build the `UnsentDraft` for `m`, preserving its staged attachment copies
    /// (or falling back to readable `source` / `local_path`) BEFORE `m` is
    /// deleted from SQLite.
    async fn build_unsent_draft(&self, m: &Message) -> UnsentDraft {
        let staging_root = self.host.staging_dir();
        let mut restore_dir: Option<PathBuf> = None;
        let mut attachments = Vec::new();
        let mut missing_attachments = Vec::new();
        for (i, a) in m.attachments.iter().enumerate() {
            if let Some(staged) = a.staged_path.as_deref() {
                if let Some((source, bytes)) =
                    preserve_staged_copy(&staging_root, &mut restore_dir, staged, i).await
                {
                    attachments.push(NewAttachment {
                        name: a.name.clone(),
                        bytes,
                        source,
                    });
                    continue;
                }
            }
            if let Some(src) = a.source.as_deref() {
                if let Some(bytes) = super::source_len(self.host.as_ref(), src) {
                    attachments.push(NewAttachment {
                        name: a.name.clone(),
                        bytes,
                        source: src.to_owned(),
                    });
                    continue;
                }
            }
            if let Some(local) = a.local_path.as_deref() {
                if let Some(bytes) = super::source_len(self.host.as_ref(), local) {
                    attachments.push(NewAttachment {
                        name: a.name.clone(),
                        bytes,
                        source: local.to_owned(),
                    });
                    continue;
                }
            }
            missing_attachments.push(a.name.clone());
        }
        UnsentDraft {
            peer: m.peer.clone(),
            body: m.body.clone(),
            kind: m.kind.clone(),
            question: m.qa.question.clone(),
            reply_to: m.reply_to.clone(),
            replies: m.qa.replies.clone(),
            answers: m.qa.answers.clone(),
            attachments,
            missing_attachments,
        }
    }

    /// Unsend outgoing message `id` and return its composer state (`UnsentDraft`).
    ///
    /// - `queued` (not yet sending): removed locally with no hub call and no
    ///   `pending_deletes` entry.
    /// - `sending` (send worker active): aborts any upload and waits for the
    ///   send worker to finish; if the worker requeued before `/api/send`,
    ///   removes locally; if `/api/send` landed on a hub, proceeds to
    ///   `POST /api/messages/{id}/cancel`.
    /// - `sent` / `fetched` / `delivered`: asks every hub holding the message
    ///   that is connected and advertises `cancel_send`
    ///   (`POST /api/messages/{id}/cancel`); removes locally ONLY when one says
    ///   200 and none says it was read. The hubs away now are asked later.
    pub async fn cancel_message(&self, id: &str) -> Result<UnsentDraft> {
        let _guard = {
            self.cancelling.lock().unwrap().insert(id.to_owned());
            CancelGuard(&self.cancelling, id.to_owned())
        };
        enum Step {
            Local(Message),
            Wait(std::sync::Arc<tokio::sync::Notify>, Duration),
            Hub(Message),
        }
        let mut waited = false;
        let m = loop {
            let step = {
                let writers = self.send_writers.lock().unwrap();
                let Some(m) = self.store.message(id)? else {
                    return Err(Error::Refused("Message not found".into()));
                };
                if !m.outgoing {
                    return Err(Error::Refused("Only your own messages can be unsent".into()));
                }
                if m.state == "read" || m.read_at.is_some() {
                    let read_at = m.read_at.clone().filter(|s| !s.is_empty());
                    let silent = already_read_refusal_is_silent(read_at.as_deref(), None, system_now_ms());
                    return Err(Error::CancelAlreadyRead {
                        detail: "Already read, so it can't be unsent".into(),
                        read_at,
                        hub_now_ms: None,
                        silent,
                    });
                }
                if m.state == "failed" {
                    return Err(Error::Refused("Message was not sent".into()));
                }
                let in_flight = writers.contains(id);
                let sent = !matches!(m.state.as_str(), "queued" | "sending");
                if in_flight && sent && waited {
                    // sent, and another hub is still silent: say so below, don't wait for it
                    Step::Hub(m)
                } else if m.state == "queued" && !in_flight {
                    // `_guard` keeps `id` in `cancelling`, so `send_one_on_inner` skips it
                    // while we preserve staged files and remove the row.
                    Step::Local(m)
                } else if in_flight || m.state == "sending" {
                    let lids: Vec<String> = m.attachments.iter().map(|a| a.local_id.clone()).collect();
                    self.cancel_transfers(&lids);
                    if in_flight {
                        waited = true;
                        Step::Wait(self.send_done.clone(), Duration::from_secs(if sent { 1 } else { 65 }))
                    } else {
                        // Stale `sending` row with no active worker (e.g. crash recovery): remove locally.
                        Step::Local(m)
                    }
                } else {
                    // `sent` | `fetched` | `delivered` — proceed to hub cancel outside the lock.
                    Step::Hub(m)
                }
            };
            match step {
                Step::Local(m) => {
                    let draft = self.build_unsent_draft(&m).await;
                    let lids = self.store.unsent(id, "", &[], &[])?.unwrap_or_default();
                    self.cancel_transfers(&lids);
                    self.host.file_work_changed();
                    self.clean_staging().await;
                    self.host.event(Event::ChatFilled { peer: m.peer.clone() });
                    self.host.event(Event::Chat { peer: m.peer });
                    return Ok(draft);
                }
                Step::Wait(notify, most) => {
                    let fut = notify.notified();
                    tokio::pin!(fut);
                    fut.as_mut().enable();
                    // Re-check after arming so we never miss a Drop notification.
                    if self.send_writers.lock().unwrap().contains(id) {
                        let _ = crate::rt::time::timeout(most, fut).await;
                    }
                }
                Step::Hub(m) => break m,
            }
        };

        // hubs it hasn't gone to yet never get it; one that didn't answer may have it
        let unsure = self.store.withdraw_legs(id)?;
        let mut urls = self.store.message_hubs(id)?;
        urls.extend(unsure.iter().filter(|u| !urls.contains(u)).cloned().collect::<Vec<_>>());
        if urls.is_empty() {
            urls.extend(m.hub.clone());
        }
        if urls.is_empty() {
            return Err(Error::Refused("This message isn't linked to a hub".into()));
        }

        // Who can be asked now, who later, and what to say when nobody confirms.
        let cant = |label: &str| Error::Refused(format!("Can't reach {label} to unsend — try again when connected"));
        let (mut by, mut later, mut refusal, mut failed) = (Vec::new(), Vec::new(), None::<crate::hub_v2::CancelRefusal>, None);
        let is_read = |r: &crate::hub_v2::CancelRefusal| {
            r.reason.as_deref() == Some("already_read")
                || (r.reason.is_none() && r.detail.to_ascii_lowercase().starts_with("already read"))
        };
        // one that stays silent doesn't hold up the others for long
        let most = Duration::from_secs(if urls.len() > 1 { 10 } else { 60 });
        for url in urls {
            // one it was still being sent to may get it after it has answered
            let at = if unsure.contains(&url) { unix_ms() + 60_000 } else { 0 };
            let (label, client) = {
                let hubs = self.hubs.lock().unwrap();
                let h = hubs.get(&url);
                let label = h.map(|h| h.status.name.trim()).filter(|n| !n.is_empty()).unwrap_or(&url).to_owned();
                match h.filter(|h| h.status.state == HubState::Connected) {
                    None => {
                        failed.get_or_insert(cant(&label));
                        later.push((url, at));
                        continue;
                    }
                    Some(h) if !h.status.features.iter().any(|f| f == crate::hub_v2::CANCEL_SEND) => {
                        failed.get_or_insert(Error::Refused(format!("Hub {label} doesn't support unsending messages yet")));
                        continue;
                    }
                    Some(h) => (label, h.client.clone()),
                }
            };
            match crate::rt::time::timeout(most, self.ask_unsend(&client, id)).await {
                Ok(Ok(HubCancelOutcome::Cancelled)) => by.push(url),
                Ok(Ok(HubCancelOutcome::Refused(r))) => {
                    if refusal.as_ref().is_none_or(|old| is_read(&r) && !is_read(old)) {
                        refusal = Some(r);
                    }
                }
                Err(_) | Ok(Err(Error::Unreachable(_))) => {
                    failed = Some(cant(&label));
                    later.push((url, at));
                }
                Ok(Err(e)) => {
                    // `Drop`: it doesn't know the message
                    if at > 0 || !matches!(super::drain_outcome(&e), super::Drain::Drop) {
                        later.push((url, at));
                    }
                    failed = Some(e);
                }
            }
        }
        if let Some(r) = refusal.filter(|r| by.is_empty() || is_read(r)) {
            // The hub closed the unsend window permanently (e.g. already read or
            // delivered to a no-read-receipts client / org poll); release any staged copy.
            let _ = self.store.queue_staging_gc_for_message(id);
            self.clean_staging().await;
            if !is_read(&r) {
                return Err(Error::Refused(r.detail));
            }
            let read_at = r
                .read_at
                .or_else(|| self.store.message(id).ok().flatten().and_then(|cur| cur.read_at))
                .or_else(|| m.read_at.clone())
                .filter(|s| !s.is_empty());
            // news from a hub that took it back must not remove it here, though its answer may have been lost
            self.store.set_state(id, "read", None)?;
            self.host.event(Event::Chat { peer: m.peer });
            let silent = already_read_refusal_is_silent(read_at.as_deref(), r.hub_now_ms, system_now_ms());
            return Err(Error::CancelAlreadyRead { detail: r.detail, read_at, hub_now_ms: r.hub_now_ms, silent });
        }
        if by.is_empty() {
            self.wake_legs();
            return Err(failed.unwrap_or_else(|| Error::Refused("Message can't be unsent".into())));
        }

        let draft = self.build_unsent_draft(&m).await;
        let Some(lids) = self.store.unsent(id, &self.me.address(), &by, &later)? else {
            let read_at = self.store.message(id)?.and_then(|m| m.read_at);
            return Err(Error::CancelAlreadyRead { detail: "Already read, so it can't be unsent".into(), read_at, hub_now_ms: None, silent: false });
        };
        self.cancel_transfers(&lids);
        self.host.file_work_changed();
        self.clean_staging().await;
        self.host.event(Event::ChatFilled { peer: m.peer.clone() });
        self.host.event(Event::Chat { peer: m.peer });
        Ok(draft)
    }

    /// Boxed, so that the request is in the program once (Hubchat Web's size).
    pub(super) async fn ask_unsend(&self, client: &crate::HubClient, id: &str) -> Result<HubCancelOutcome> {
        Box::pin(client.cancel_message(&self.me, id)).await
    }

    /// IPC wrapper for Tauri and Hubchat Web (`hc_cancel_message`): returns
    /// `CancelMessageResult::AlreadyRead` as a structured `Ok` payload so the
    /// UI receives `read_at`, `now`, and `silent` cleanly without smuggled error strings.
    pub async fn cancel_message_rpc(&self, id: &str) -> Result<CancelMessageResult> {
        match self.cancel_message(id).await {
            Ok(draft) => Ok(CancelMessageResult::Unsent(draft)),
            Err(Error::CancelAlreadyRead { detail, read_at, hub_now_ms, silent }) => {
                Ok(CancelMessageResult::AlreadyRead {
                    refused: true,
                    reason: "already_read".into(),
                    detail,
                    read_at,
                    now: hub_now_ms,
                    silent,
                })
            }
            Err(e) => Err(e),
        }
    }
}

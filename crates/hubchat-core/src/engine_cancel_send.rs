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
//!   `Error::Refused(...)`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Engine, Event, HubState};
use crate::store::{Message, NewAttachment};
use crate::{Error, Result};

/// What `Engine::cancel_message` hands back to the UI so the composer is
/// restored to the exact state the message was sent from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UnsentDraft {
    pub peer: String,
    pub body: String,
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
    /// - `sent` / `fetched` / `delivered`: requires every hub holding the
    ///   message to be connected and advertise `cancel_send`, then calls
    ///   `POST /api/messages/{id}/cancel`; removes locally ONLY on hub 200.
    pub async fn cancel_message(&self, id: &str) -> Result<UnsentDraft> {
        let _guard = {
            self.cancelling.lock().unwrap().insert(id.to_owned());
            CancelGuard(&self.cancelling, id.to_owned())
        };
        enum Step {
            Local(Message),
            Wait(std::sync::Arc<tokio::sync::Notify>),
            Hub(Message),
        }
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
                    return Err(Error::Refused("Already read, so it can't be unsent".into()));
                }
                if m.state == "failed" {
                    return Err(Error::Refused("Message was not sent".into()));
                }
                let in_flight = writers.contains(id);
                if m.state == "queued" && !in_flight {
                    // `_guard` keeps `id` in `cancelling`, so `send_one_on_inner` skips it
                    // while we preserve staged files and remove the row.
                    Step::Local(m)
                } else if in_flight || m.state == "sending" {
                    let lids: Vec<String> = m.attachments.iter().map(|a| a.local_id.clone()).collect();
                    self.cancel_transfers(&lids);
                    if in_flight {
                        Step::Wait(self.send_done.clone())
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
                    let lids = self.store.cancel_local_message(id)?;
                    self.cancel_transfers(&lids);
                    self.host.file_work_changed();
                    self.clean_staging().await;
                    self.host.event(Event::ChatFilled { peer: m.peer.clone() });
                    self.host.event(Event::Chat { peer: m.peer });
                    return Ok(draft);
                }
                Step::Wait(notify) => {
                    let fut = notify.notified();
                    tokio::pin!(fut);
                    fut.as_mut().enable();
                    // Re-check after arming so we never miss a Drop notification.
                    if self.send_writers.lock().unwrap().contains(id) {
                        let _ = crate::rt::time::timeout(Duration::from_secs(65), fut).await;
                    }
                }
                Step::Hub(m) => break m,
            }
        };

        // Message is on one or more hubs: verify every holding hub is connected
        // and supports `cancel_send` before issuing any hub cancel.
        let mut urls = self.store.message_hubs(id)?;
        if urls.is_empty() {
            if let Some(u) = &m.hub {
                urls.push(u.clone());
            }
        }
        if urls.is_empty() {
            return Err(Error::Refused("This message isn't linked to a hub".into()));
        }

        let targets: Vec<(String, String, crate::HubClient)> = {
            let hubs = self.hubs.lock().unwrap();
            let mut list = Vec::with_capacity(urls.len());
            for url in &urls {
                let Some(h) = hubs.get(url) else {
                    return Err(Error::Refused(format!(
                        "Can't reach {url} to unsend — try again when connected"
                    )));
                };
                let label = if h.status.name.trim().is_empty() {
                    url.clone()
                } else {
                    h.status.name.clone()
                };
                if h.status.state != HubState::Connected {
                    return Err(Error::Refused(format!(
                        "Can't reach {label} to unsend — try again when connected"
                    )));
                }
                if !h.status.features.iter().any(|f| f == crate::hub_v2::CANCEL_SEND) {
                    return Err(Error::Refused(format!(
                        "Hub {label} doesn't support unsending messages yet"
                    )));
                }
                list.push((url.clone(), label, h.client.clone()));
            }
            list
        };

        for (_url, label, client) in targets {
            match client.cancel_message(&self.me, id).await {
                Ok(()) => {}
                Err(Error::Refused(why)) => {
                    // The hub closed the unsend window permanently (e.g. already read or
                    // delivered to a no-read-receipts client / org poll); release any staged copy.
                    let _ = self.store.queue_staging_gc_for_message(id);
                    self.clean_staging().await;
                    return Err(Error::Refused(why));
                }
                Err(Error::Unreachable(_)) => {
                    return Err(Error::Refused(format!(
                        "Can't reach {label} to unsend — try again when connected"
                    )));
                }
                Err(e) => return Err(e),
            }
        }

        let draft = self.build_unsent_draft(&m).await;
        let lids = self.store.cancel_local_message(id)?;
        self.cancel_transfers(&lids);
        self.host.file_work_changed();
        self.clean_staging().await;
        self.host.event(Event::ChatFilled { peer: m.peer.clone() });
        self.host.event(Event::Chat { peer: m.peer });
        Ok(draft)
    }
}

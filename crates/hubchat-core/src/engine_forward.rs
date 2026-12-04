//! Forwarding a stored message to another chat (forward.rs,
//! docs/question-cards.md). The core builds the new message from its own row:
//! the UI names a message and a chat, and passes no text and no path.
use super::*;
use crate::forward::{ForwardCheck, ForwardFile};
use crate::store::{Attachment, NewAttachment, ReadyFile};

const GONE: &str = "This message is no longer here.";
const NOTHING: &str = "Nothing of this message can be forwarded: it has no text and its files are no longer available.";

/// Why a stored message cannot be forwarded at all.
fn refusal(m: &Message, whole: bool) -> Option<&'static str> {
    if m.outgoing && !matches!(m.state.as_str(), "sent" | "fetched" | "delivered" | "read") {
        return Some("A message that was not sent cannot be forwarded.");
    }
    if !whole {
        return Some("Not all of this message is on this device, so it cannot be forwarded.");
    }
    None
}

/// This device's copy of a message's file, still the file that was sent (the
/// same size): the copy kept of one sent from here, then where it was picked
/// from, then a finished download. A received file has only its download.
fn local_copy(host: &dyn Host, m: &Message, a: &Attachment) -> Option<String> {
    let own = if m.outgoing { [a.staged_path.as_ref(), a.source.as_ref()] } else { [None, None] };
    own.into_iter()
        .flatten()
        .chain(a.local_path.as_ref())
        .find(|s| crate::engine::source_len(host, s) == Some(a.bytes))
        .cloned()
}

/// Whether a hub can still give the file.
fn on_hub(m: &Message, a: &Attachment) -> bool {
    a.hub_id.is_some()
        && a.hub.as_ref().or(m.hub.as_ref()).is_some()
        && a.state != "expired"
        && !a.download.as_ref().is_some_and(|d| d.state == "expired")
}

/// The feature a hub lists when it can copy a stored file itself (Mail hub
/// 2.6.1, `POST /api/attachments/copy`).
const COPY: &str = "attachment-copy";

/// A folder of this forward's own in the core's private storage, for a file
/// that has to pass through this device. Removed when the forward is queued
/// (the queue keeps its own copy) or failed; one left by a crash is a
/// staging orphan and goes with them.
struct Passing(Option<PathBuf>);
impl Drop for Passing {
    fn drop(&mut self) {
        let Some(dir) = self.0.take() else { return };
        #[cfg(not(target_arch = "wasm32"))]
        let _ = std::fs::remove_dir_all(dir);
        #[cfg(target_arch = "wasm32")]
        crate::rt::spawn(async move {
            let _ = crate::rt::fs::remove_dir_all(dir).await;
        });
    }
}

impl Engine {
    /// What forwarding each of these messages would take, in the order
    /// given: asked before the picker's Send, so a file that is downloaded
    /// first or left out is named there, and the size is known. Reads this
    /// device's files; the shells call it on their blocking pool.
    pub fn forward_check(&self, ids: &[String]) -> Result<Vec<ForwardCheck>> {
        ids.iter()
            .map(|id| {
                let Some(m) = self.store.message(id)? else {
                    return Ok(ForwardCheck { id: id.clone(), refused: Some(GONE.into()), bytes: 0, files: vec![] });
                };
                let files: Vec<ForwardFile> = m
                    .attachments
                    .iter()
                    .map(|a| {
                        let state = if local_copy(self.host.as_ref(), &m, a).is_some() {
                            "here"
                        } else if on_hub(&m, a) {
                            "hub"
                        } else {
                            "gone"
                        };
                        let hub = (state == "hub").then(|| a.hub.clone().or_else(|| m.hub.clone())).flatten().filter(|h| self.copying_hub(h).is_some());
                        ForwardFile { name: a.name.clone(), bytes: a.bytes, state, hub }
                    })
                    .collect();
                let text = crate::forward::text_of(&m.body, m.qa.question.as_ref());
                let going: Vec<&ForwardFile> = files.iter().filter(|f| f.state != "gone").collect();
                let refused = refusal(&m, self.store.body_whole(id)?)
                    .or((text.is_empty() && going.is_empty()).then_some(NOTHING))
                    .map(str::to_owned);
                let bytes = (crate::forward::HEAD.len() + text.len()) as u64 + going.iter().map(|f| f.bytes).sum::<u64>();
                Ok(ForwardCheck { id: id.clone(), refused, bytes, files })
            })
            .collect()
    }

    async fn local_copy_of(&self, m: &Message, a: &Attachment) -> Option<String> {
        let (host, m, a) = (self.host.clone(), m.clone(), a.clone());
        crate::rt::task::spawn_blocking(move || local_copy(host.as_ref(), &m, &a)).await.ok().flatten()
    }

    /// The client of `hub` when it is connected and can copy a stored file.
    fn copying_hub(&self, hub: &str) -> Option<HubClient> {
        self.hubs
            .lock()
            .unwrap()
            .get(hub)
            .filter(|h| h.status.state == HubState::Connected && h.status.features.iter().any(|f| f == COPY))
            .map(|h| h.client.clone())
    }

    /// The hub's client when a forward to `peer` can use a copy `hub` makes:
    /// the hub can copy, lists the peer, and the chat is not pinned to
    /// another hub (a pinned chat's messages go that way only).
    fn copies_for(&self, peer: &str, hub: &str) -> Result<Option<HubClient>> {
        if !self.reaching(peer)?.iter().any(|(u, _)| u == hub) || self.store.send_hub(peer)?.is_some_and(|p| p != hub) {
            return Ok(None);
        }
        Ok(self.copying_hub(hub))
    }

    /// A file that is only on `hub`, brought through this device: into
    /// `dir`, a folder of the forward's own in the core's private storage.
    /// It is not a download of the user's: the message keeps saying the file
    /// is on the hub, and nothing is put in Downloads.
    async fn pass_through(&self, hub: &str, hub_id: &str, a: &Attachment, dir: &std::path::Path, index: usize) -> Result<String> {
        let client = self.hubs.lock().unwrap().get(hub).map(|h| h.client.clone()).ok_or_else(|| Error::Invalid(format!("hub {hub} is not connected")))?;
        crate::rt::fs::create_dir_all(dir).await?;
        let dest = dir.join(format!("{index}.bin"));
        let got = self.file_request(client.download_file(&self.me, hub_id, &dest, None, CancelFlag::default())).await?;
        if got != a.bytes {
            return Err(Error::Invalid(format!("the hub gave {got} bytes of {}", a.bytes)));
        }
        Ok(dest.to_string_lossy().into_owned())
    }

    /// Forward the stored message `source` to `peer` as the new message
    /// `id`: its text as shown (never its translation; a question card as
    /// its text and options), its files, and the mark that says who wrote it
    /// and when. A file this device holds goes up again from its copy. One
    /// that is only on a hub never becomes a download of the user's (USER
    /// 2026-11-29 17:44Z): a hub that lists the peer and can copy
    /// (`attachment-copy`) makes the forward's file itself, and no byte
    /// comes here; otherwise (another hub, an older hub) the file passes
    /// through a hidden folder of the core's that is removed again. One that
    /// is nowhere any more is left out (`forward_check` names it beforehand).
    /// Nothing is queued unless all of it can go.
    pub async fn forward(&self, id: &str, peer: &str, source: &str) -> Result<()> {
        self.forward_of(id, peer, source, None).await
    }

    /// `forward` from the Forward window: `of` is the conversation (`Thread.of`) of the thread the user picked
    /// there. A thread that went since, with another under its name, takes nothing (review 2026-12-04: the
    /// window sent by the chat's key alone, so what was picked for one thread went into the next of its name).
    pub async fn forward_of(&self, id: &str, peer: &str, source: &str, of: Option<&str>) -> Result<()> {
        if crate::chat::contact(peer) == self.me.address() {
            return Err(Error::Invalid("that's you".into()));
        }
        // the thread it is forwarded INTO, as it is now: before any file is looked at, copied or downloaded
        // (review 2026-12-04; `Engine::admission`)
        let admitted = self.admission(peer)?;
        if let (Some(a), Some(of)) = (admitted.as_ref(), of) {
            if a.of != of {
                return Err(Error::Invalid(crate::chat::THREAD_CHANGED.into()));
            }
        }
        let m = self.store.message(source)?.ok_or_else(|| Error::Invalid(GONE.into()))?;
        if let Some(why) = refusal(&m, self.store.body_whole(source)?) {
            return Err(Error::Invalid(why.into()));
        }
        let mut attachments = Vec::new();
        // files the hub copied itself, each at its place among those that go
        let mut ready: Vec<ReadyFile> = Vec::new();
        let mut passing = Passing(None);
        for a in &m.attachments {
            let place = attachments.len() + ready.len();
            if let Some(source) = self.local_copy_of(&m, a).await {
                attachments.push(NewAttachment { name: a.name.clone(), bytes: a.bytes, source });
                continue;
            }
            if !on_hub(&m, a) {
                continue;
            }
            let (Some(hub), Some(hub_id)) = (a.hub.as_ref().or(m.hub.as_ref()), a.hub_id.as_ref()) else { continue };
            // one message goes through one hub: a second hub's file passes through this device
            if ready.iter().all(|r| &r.hub == hub) {
                if let Some(client) = self.copies_for(peer, hub)? {
                    // this hub lists the chat and can copy: the file does not come to this device, also
                    // when the copy fails. The forward fails then, and says so.
                    let made = client
                        .copy_attachment(&self.me, hub_id)
                        .await
                        .map_err(|e| Error::Invalid(format!("{} could not be copied on its hub to forward it: {e}", a.name)))?;
                    ready.push(ReadyFile { position: place, name: a.name.clone(), bytes: a.bytes, hub_id: made.id, hub: hub.clone() });
                    continue;
                }
            }
            let dir = passing.0.get_or_insert_with(|| self.host.staging_dir().join(uuid::Uuid::new_v4().simple().to_string())).clone();
            let source = self
                .pass_through(hub, hub_id, a, &dir, place)
                .await
                .map_err(|e| Error::Invalid(format!("{} could not be downloaded to forward it: {e}", a.name)))?;
            attachments.push(NewAttachment { name: a.name.clone(), bytes: a.bytes, source });
        }
        let body = crate::forward::text_of(&m.body, m.qa.question.as_ref());
        if body.is_empty() && attachments.is_empty() && ready.is_empty() {
            return Err(Error::Invalid(NOTHING.into()));
        }
        // who wrote it: the contact of the chat it is in (a thread's too)
        let author = if m.outgoing { self.me.address() } else { crate::chat::contact(&m.peer).to_owned() };
        let written = [m.sent_at.as_deref(), m.received_at.as_deref(), Some(m.created_at.as_str())];
        let mark = crate::forward::mark(m.qa.forward.as_ref(), &author, &written);
        let meta = crate::questions::Meta { forward: Some(mark), ..Default::default() }.stored();
        // a forward answers nothing and is no card: no reply_to, no kind
        let msg = NewOutgoing { id: id.into(), peer: peer.into(), body, kind: None, reply_to: None, attachments };
        // the queue has its own copy of what passed through before `passing` removes the folder
        self.admit_for(msg, meta, &ready, admitted).await
    }
}

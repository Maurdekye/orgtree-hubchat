//! Forwarding a stored message to another chat (forward.rs,
//! docs/question-cards.md). The core builds the new message from its own row:
//! the UI names a message and a chat, and passes no text and no path.
use super::*;
use crate::forward::{ForwardCheck, ForwardFile};
use crate::store::{Attachment, NewAttachment};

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
                    .map(|a| ForwardFile {
                        name: a.name.clone(),
                        bytes: a.bytes,
                        state: if local_copy(self.host.as_ref(), &m, a).is_some() {
                            "here"
                        } else if on_hub(&m, a) {
                            "hub"
                        } else {
                            "gone"
                        },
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

    /// Forward the stored message `source` to `peer` as the new message
    /// `id`: its text as shown (never its translation; a question card as
    /// its text and options), its files uploaded again from this device's
    /// copies, and the mark that says who wrote it and when. A file that is
    /// only on a hub is downloaded first, as if the user had asked for it;
    /// one that is nowhere any more is left out (`forward_check` names it
    /// beforehand). Nothing is queued unless all of it can go.
    pub async fn forward(&self, id: &str, peer: &str, source: &str) -> Result<()> {
        if peer == self.me.address() {
            return Err(Error::Invalid("that's you".into()));
        }
        let m = self.store.message(source)?.ok_or_else(|| Error::Invalid(GONE.into()))?;
        if let Some(why) = refusal(&m, self.store.body_whole(source)?) {
            return Err(Error::Invalid(why.into()));
        }
        let mut attachments = Vec::new();
        for a in &m.attachments {
            let mut copy = self.local_copy_of(&m, a).await;
            if copy.is_none() && on_hub(&m, a) {
                self.download(source, &a.local_id)
                    .await
                    .map_err(|e| Error::Invalid(format!("{} could not be downloaded to forward it: {e}", a.name)))?;
                // the download wrote where its copy is
                let again = self.store.message(source)?.ok_or_else(|| Error::Invalid(GONE.into()))?;
                if let Some(a) = again.attachments.iter().find(|x| x.local_id == a.local_id) {
                    copy = self.local_copy_of(&again, a).await;
                }
                if copy.is_none() {
                    return Err(Error::Invalid(format!("{} was downloaded but cannot be read on this device; nothing was forwarded.", a.name)));
                }
            }
            if let Some(source) = copy {
                attachments.push(NewAttachment { name: a.name.clone(), bytes: a.bytes, source });
            }
        }
        let body = crate::forward::text_of(&m.body, m.qa.question.as_ref());
        if body.is_empty() && attachments.is_empty() {
            return Err(Error::Invalid(NOTHING.into()));
        }
        let author = if m.outgoing { self.me.address() } else { m.peer.clone() };
        let written = [m.sent_at.as_deref(), m.received_at.as_deref(), Some(m.created_at.as_str())];
        let mark = crate::forward::mark(m.qa.forward.as_ref(), &author, &written);
        let meta = crate::questions::Meta { forward: Some(mark), ..Default::default() }.stored();
        // a forward answers nothing and is no card: no reply_to, no kind
        let msg = NewOutgoing { id: id.into(), peer: peer.into(), body, kind: None, reply_to: None, attachments };
        self.admit(msg, meta).await
    }
}

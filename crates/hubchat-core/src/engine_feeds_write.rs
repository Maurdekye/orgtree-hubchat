//! Feeds: the write path (B4; Mail hub 2.11.0, feature `feeds`; the team's
//! feeds-data-model.md rev 4 section 3, contract A1, A3, A5, A6 with
//! contract-clarifications.md, which wins). `Engine::feed_call` (B1's)
//! routes every command it doesn't answer here; a command not built yet
//! says `not_built`.
//!
//! **Send.** `feedSend` copies the post's files privately (as a chat does,
//! `crate::staging`), stores the post with its retry key and each upload's
//! key at once, and the window shows it as pending (`FeedPost.state`). The
//! chat's sender loop (engine_scheduler.rs) also launches the feed heads due
//! now (`launch_feed_sends`), one post per feed at a time, through the feed's
//! hub (`feed_route`), with a file lane when it has files. Each file goes up
//! for this feed only (design 4.5), then the long text as `body_part` (P1),
//! then the post. An answer that never came is resent with the same key and
//! the same arguments; a refusal fails the post with the hub's words; a 409
//! with reason `operation` is such a refusal, never a reason for a new key
//! (A1). Uploads the hub dropped unattached (7 days) go up again as new
//! uploads; the post keeps its key. `feedRetry` puts a failed post back with
//! its key. Hubchat ignores the unread count a send returns (design 5.3).

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::engine_feeds::not_built;
use super::{now, open_source_file, unix_ms, Engine, Event};
use crate::hub::{CancelFlag, HubClient};
use crate::hub_feeds::NEEDS_FEEDS;
use crate::hub_feeds_write::{
    FeedFail, FeedFault, FeedNameRequest, FeedPictureWrite, FeedReactRequest, FeedRemoveRequest, FeedSendRequest, FeedUploadBody, FeedUploadRequest,
};
use crate::pictures::{PictureMeta, PictureRecord};
use crate::store::{feed_key, feed_of, FeedNameStep, FeedOpOut, FeedOut, FeedRemoval, NewAttachment, NewOutgoing, StagedFeedFile, FEED_BODY_INLINE_MAX};
use crate::{Error, Result};

/// A post to send, as the window gives it (api.ts `NewFeedPost`).
#[derive(Debug, Clone, Deserialize)]
pub struct NewFeedPost {
    /// Our own id (api.newId()): a second press is the same post.
    pub id: String,
    pub key: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub attachments: Vec<NewAttachment>,
}

/// The name a long post's text goes up under (P1 `body_part`).
const BODY_PART_NAME: &str = "post.txt";

/// A 409 `operation`: the post's key was already used. After uploads were
/// redone the same key goes out with other file ids, and an earlier try may
/// have been applied, so the post may already be there.
pub(crate) const OPERATION_WORDS: &str = "The hub has already used this post's key. The post may already be in the feed; if it isn't, write it again.";

/// What a discard says when a try of the post went out and its answer never
/// came (or the key was used): the hub may hold it.
const MAY_BE_ON_HUB: &str = "It may already be on the hub; if it shows up, remove it for everyone.";

/// What a refused removal says (the post stays).
fn removal_words(f: &FeedFault) -> String {
    if f.detail.is_empty() {
        format!("The hub refused to remove this post ({}).", f.status)
    } else {
        f.detail.clone()
    }
}

/// How one try of a queued removal ended.
enum RemovalTry {
    /// Removed on the hub (or the hub has no such post any more): gone here too.
    Settled,
    /// No answer, or "later": the same key goes again; the post stays meanwhile.
    Later,
    /// Refused: the post stays, with the hub's words.
    Refused(String),
}

/// What a refused post says under it.
pub(crate) fn refusal_words(f: &FeedFault) -> String {
    if f.is_operation() {
        return OPERATION_WORDS.into();
    }
    match f.status {
        410 => "This feed was removed by the hub's operator.".into(),
        _ if !f.detail.is_empty() => f.detail.clone(),
        s => format!("The hub refused this post ({s})."),
    }
}

fn arg<'a>(args: &'a Value, k: &str) -> Result<&'a str> {
    args.get(k).and_then(Value::as_str).ok_or_else(|| Error::Invalid(format!("{k} is required")))
}

/// How a send attempt ended.
enum Settled {
    /// The post is settled (sent, failed or cancelled): nothing to redo now.
    Done,
    /// Try again later with the same keys.
    Later,
}

impl Engine {
    /// A write-path feed command (send, react, remove, name, picture, files).
    pub(crate) async fn feed_write_call(&self, cmd: &str, args: &Value) -> Result<Value> {
        match cmd {
            "hc_feed_send" => {
                let post: NewFeedPost =
                    serde_json::from_value(args.get("post").cloned().unwrap_or(Value::Null)).map_err(|e| Error::Invalid(format!("post: {e}")))?;
                self.feed_send(post).await?;
                Ok(Value::Null)
            }
            "hc_feed_retry" => {
                self.feed_retry(arg(args, "key")?, arg(args, "id")?)?;
                Ok(Value::Null)
            }
            "hc_feed_react" => {
                self.feed_react(arg(args, "key")?, arg(args, "id")?, arg(args, "emoji")?, arg(args, "op")?)?;
                Ok(Value::Null)
            }
            "hc_feed_remove_post" => {
                self.feed_remove_post(arg(args, "key")?, arg(args, "id")?).await?;
                Ok(Value::Null)
            }
            "hc_feed_discard_post" => Ok(match self.feed_discard_post(arg(args, "key")?, arg(args, "id")?)? {
                Some(words) => Value::String(words.into()),
                None => Value::Null,
            }),
            "hc_feed_set_name" => {
                self.feed_set_name(arg(args, "key")?, args.get("name").and_then(Value::as_str)).await?;
                Ok(Value::Null)
            }
            "hc_feed_set_picture" => {
                let data = args.get("data").and_then(Value::as_str).map(str::to_owned);
                let crop = match args.get("crop") {
                    None | Some(Value::Null) => None,
                    Some(c) => Some(serde_json::from_value(c.clone()).map_err(|e| Error::Invalid(format!("crop: {e}")))?),
                };
                Ok(serde_json::to_value(self.feed_set_picture(arg(args, "key")?, data, crop).await?).unwrap_or(Value::Null))
            }
            "hc_feed_picture" => {
                // the window's name is `pictureAt` (as `freshCopy`); `picture_at` is taken too
                let at = args.get("pictureAt").or_else(|| args.get("picture_at")).and_then(Value::as_str);
                Ok(serde_json::to_value(self.feed_picture_at(arg(args, "key")?, at).await?).unwrap_or(Value::Null))
            }
            "hc_feed_cancel_transfer" => {
                self.feed_cancel_transfer(arg(args, "key")?, arg(args, "id")?, arg(args, "file")?)?;
                Ok(Value::Null)
            }
            "hc_feed_body" => Ok(Value::String(self.feed_body(arg(args, "key")?, arg(args, "id")?).await?)),
            "hc_feed_download" => {
                let fresh = args.get("freshCopy").and_then(Value::as_bool).unwrap_or(false);
                self.feed_download(arg(args, "key")?, arg(args, "id")?, arg(args, "file")?, fresh)?;
                Ok(Value::Null)
            }
            _ => Err(not_built(cmd)),
        }
    }

    /// `feedSend`: the files are copied privately, the post is stored with its
    /// retry key and shows at once as pending; the sender loop sends it. A hub
    /// without feeds refuses it here and nothing is stored (A7: the draft
    /// stays in the window).
    pub async fn feed_send(&self, post: NewFeedPost) -> Result<()> {
        let (hub_id, slug) = feed_of(&post.key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        if post.body.contains('\0') {
            return Err(Error::Invalid("a post's text can't hold a NUL character".into()));
        }
        if post.body.trim().is_empty() && post.attachments.is_empty() {
            return Err(Error::Invalid("a post needs text or a file".into()));
        }
        if post.attachments.len() > 10 {
            return Err(Error::Invalid("a post carries at most 10 files".into()));
        }
        if !self.feed_hub_has_feeds(hub_id)? {
            return Err(Error::Refused(format!("This hub {NEEDS_FEEDS}.")));
        }
        if let Some(had) = self.store().feed_outbox_post(&post.id)? {
            // a second press: the same post, nothing copied again
            let _ = had;
            return Ok(());
        }
        // the private copies (a chat's staging): what goes up can't change after Send
        let prepared = crate::staging::prepare_task(
            self.host.clone(),
            NewOutgoing { id: post.id.clone(), peer: post.key.clone(), body: String::new(), kind: None, reply_to: None, attachments: post.attachments.clone() },
        )
        .await?;
        let files: Vec<StagedFeedFile> = post
            .attachments
            .iter()
            .zip(prepared.paths.iter().zip(prepared.digests.iter()))
            .map(|(a, (path, sha))| StagedFeedFile { name: a.name.clone(), bytes: a.bytes, source: a.source.clone(), staged_path: path.clone(), sha256: sha.clone() })
            .collect();
        let out = self.store().queue_feed_post_with(hub_id, slug, &post.id, &post.body, post.reply_to.as_deref(), &files, &now())?;
        let _ = prepared.commit();
        if !files.is_empty() || post.body.len() > FEED_BODY_INLINE_MAX {
            self.host.file_work_changed();
        }
        self.host.event(Event::Feed { key: post.key.clone(), full: false, stale: false });
        if out.create_if_missing {
            // K60: a post waiting in a feed that isn't created yet puts it in the list (Store::feeds); tell it at once
            self.host.event(Event::Feeds);
        }
        self.queue_changed.notify_one();
        Ok(())
    }

    /// `feedRetry`: a failed own post goes back in the queue with its own key.
    pub fn feed_retry(&self, key: &str, id: &str) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        if !self.store().feed_post_retry(hub_id, slug, id)? {
            return Err(Error::Invalid("only a failed post of yours can be retried".into()));
        }
        self.host.file_work_changed();
        self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        self.queue_changed.notify_one();
        Ok(())
    }

    /// `feedCancelTransfer`: an own file going up is cancelled and its post
    /// fails, as in a chat (Retry sends it again); a download stops and can be
    /// asked for again.
    pub fn feed_cancel_transfer(&self, key: &str, id: &str, file: &str) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let cancelled = if self.store().feed_cancel_upload(hub_id, slug, id, file)? {
            if let Some(c) = self.transfers.lock().unwrap().get(file) {
                c.cancel();
            }
            true
        } else {
            self.feed_cancel_download(file)?
        };
        if !cancelled {
            return Err(Error::Invalid("this transfer can no longer be cancelled".into()));
        }
        self.host.file_work_changed();
        self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        Ok(())
    }

    /// Whether a saved hub last reported this hub id with `feeds`.
    fn feed_hub_has_feeds(&self, hub_id: &str) -> Result<bool> {
        for h in self.store().hubs()? {
            let (id, feeds, _) = self.store().hub_feeds(&h.url)?;
            if feeds && id.as_deref() == Some(hub_id) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The sender loop's feed part: launch the feed posts due now whose hub is
    /// connected, while a worker lane (and for files, a file lane) is free.
    /// True when there may be more.
    pub(super) fn launch_feed_sends(
        self: &Arc<Self>,
        workers: &mut crate::rt::task::JoinSet<()>,
        active: &mut HashMap<crate::rt::task::Id, String>,
    ) -> bool {
        let Ok(rows) = self.store().feed_send_heads(unix_ms() as i64) else { return false };
        for o in &rows {
            if workers.len() >= 3 {
                return true;
            }
            let key = format!("feed-send:{}", o.id);
            if active.values().any(|v| v == &key) {
                continue;
            }
            let Ok(Some(route)) = self.feed_route(&o.hub_id) else { continue };
            let files = self.store().feed_post_files(&o.hub_id, &o.slug, &o.id).map(|f| !f.is_empty()).unwrap_or(false) || o.body.len() > FEED_BODY_INLINE_MAX;
            if files && self.file_work_paused() {
                continue;
            }
            let permit = if files {
                let Some(p) = self.file_slots.try_acquire(&route.0) else { continue };
                Some(p)
            } else {
                None
            };
            let e = self.clone();
            let id = o.id.clone();
            let task = workers.spawn(async move {
                let _permit = permit;
                let _ = e.send_feed_post(&id, route).await;
                if files {
                    e.host.file_work_changed();
                }
            });
            active.insert(task.id(), key);
        }
        rows.len() == 64
    }

    /// Send one queued post through `route`: its files, its long text, then
    /// the post; settle it by the answers.
    pub(crate) async fn send_feed_post(&self, id: &str, route: (String, HubClient, u64)) -> Result<()> {
        let Some(out) = self.store().feed_outbox_post(id)? else { return Ok(()) };
        if !self.store().feed_post_start(id)? {
            return Ok(());
        }
        let key = feed_key(&out.hub_id, &out.slug);
        self.host.event(Event::Feed { key: key.clone(), full: false, stale: false });
        let settled = self.send_feed_post_on(&out, &key, &route).await;
        match settled {
            Ok(Settled::Done) => {}
            Ok(Settled::Later) => self.store().feed_post_later(id, unix_ms() as i64)?,
            Err(e) => {
                // a local fault (the store, a file this device can't read): the
                // post fails with it and keeps its key
                self.store().feed_post_failed(id, &e.to_string())?;
            }
        }
        self.host.event(Event::Feed { key, full: false, stale: false });
        Ok(())
    }

    async fn send_feed_post_on(&self, out: &FeedOut, key: &str, (url, client, max): &(String, HubClient, u64)) -> Result<Settled> {
        use crate::diag;
        let id = out.id.as_str();
        let mut files = self.store().feed_post_files(&out.hub_id, &out.slug, id)?;
        let total = out.body.len() as u64 + files.iter().map(|f| f.bytes).sum::<u64>();
        if *max > 0 && total > *max {
            self.store().feed_post_failed(id, &format!("This post is larger than the hub's limit of {max} bytes for one message."))?;
            return Ok(Settled::Done);
        }
        // uploads the hub drops within the hour go up again now, as new uploads
        let soon = unix_ms() as i64 + 60 * 60 * 1000;
        let expiring = |at: &Option<String>| at.as_deref().and_then(ms_of).is_some_and(|t| t <= soon);
        if files.iter().any(|f| f.file_id.is_some() && expiring(&f.expires_at)) {
            self.store().feed_uploads_expired(&out.hub_id, &out.slug, id)?;
            files = self.store().feed_post_files(&out.hub_id, &out.slug, id)?;
        }
        // the files, in order
        let mut ids = Vec::with_capacity(files.len());
        for f in &files {
            if let (Some(fid), "uploaded") = (&f.file_id, f.state.as_str()) {
                ids.push(fid.clone());
                continue;
            }
            if f.state == "cancelled" {
                return Ok(Settled::Done);
            }
            let Some(path) = f.staged_path.as_deref().or(f.source.as_deref()) else {
                let why = "A file of this post is missing on this device.";
                self.store().feed_file_stopped(&f.local_id, "failed", Some(why))?;
                self.store().feed_post_failed(id, why)?;
                return Ok(Settled::Done);
            };
            let file = match open_source_file(self.host.as_ref(), path).await {
                Ok(file) => file,
                Err(e) => {
                    let why = format!("Can't read {}: {e}", f.name);
                    self.store().feed_file_stopped(&f.local_id, "failed", Some(&why))?;
                    self.store().feed_post_failed(id, &why)?;
                    return Ok(Settled::Done);
                }
            };
            if !self.store().feed_file_uploading(&f.local_id)? {
                return Ok(Settled::Done);
            }
            let cancel = CancelFlag::default();
            self.transfers.lock().unwrap().insert(f.local_id.clone(), cancel.clone());
            self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
            let host = self.host.clone();
            let (lid, mid, feed) = (f.local_id.clone(), id.to_owned(), key.to_owned());
            let progress: crate::hub::Progress = Arc::new(move |done, total| {
                host.event(Event::FeedTransfer { local_id: lid.clone(), message_id: mid.clone(), upload: true, done, total, feed: feed.clone() })
            });
            let req = FeedUploadRequest {
                hub_id: out.hub_id.clone(),
                feed_id: out.slug.clone(),
                op: f.upload_op.clone(),
                name: f.name.clone(),
                bytes: f.bytes,
                sha256: f.sha256.clone(),
                create_if_missing: out.create_if_missing,
            };
            let r = self
                .file_request(async { Ok(client.feed_upload(self.me(), &req, FeedUploadBody::File(file), Some(progress), cancel.clone()).await) })
                .await;
            self.transfers.lock().unwrap().remove(&f.local_id);
            match r {
                Ok(Ok(u)) => {
                    self.store().feed_file_uploaded(&f.local_id, &u.file.id, &u.expires_at)?;
                    ids.push(u.file.id);
                }
                Err(Error::FilePaused) => {
                    self.store().feed_file_stopped(&f.local_id, "pending", None)?;
                    return Ok(Settled::Later);
                }
                Err(e) => return Err(e),
                Ok(Err(_)) if cancel.is_cancelled() => return Ok(Settled::Done),
                Ok(Err(FeedFail::Later(e))) => {
                    diag::failure("feed upload interrupted", &e);
                    self.store().feed_file_stopped(&f.local_id, "pending", None)?;
                    return Ok(Settled::Later);
                }
                Ok(Err(FeedFail::Refused(x))) => {
                    let why = refusal_words(&x);
                    self.store().feed_file_stopped(&f.local_id, "failed", Some(&why))?;
                    self.store().feed_post_failed(id, &why)?;
                    return Ok(Settled::Done);
                }
            }
            self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        }
        // a long text goes up as a file of its own (P1)
        let body_part = match self.store().feed_body_part(id)? {
            None => None,
            Some(bp) if bp.file_id.is_some() => bp.file_id,
            Some(bp) => {
                let bytes = out.body.as_bytes().to_vec();
                let sha = hex::encode(Sha256::digest(&bytes));
                let req = FeedUploadRequest {
                    hub_id: out.hub_id.clone(),
                    feed_id: out.slug.clone(),
                    op: bp.op,
                    name: BODY_PART_NAME.into(),
                    bytes: bytes.len() as u64,
                    sha256: sha.clone(),
                    create_if_missing: out.create_if_missing,
                };
                match self.file_request(async { Ok(client.feed_upload(self.me(), &req, FeedUploadBody::Bytes(bytes), None, CancelFlag::default()).await) }).await {
                    Ok(Ok(u)) => {
                        self.store().feed_body_uploaded(id, &u.file.id, &sha)?;
                        Some(u.file.id)
                    }
                    Err(Error::FilePaused) | Ok(Err(FeedFail::Later(_))) => return Ok(Settled::Later),
                    Err(e) => return Err(e),
                    Ok(Err(FeedFail::Refused(x))) => {
                        self.store().feed_post_failed(id, &refusal_words(&x))?;
                        return Ok(Settled::Done);
                    }
                }
            }
        };
        let req = send_request(out, ids, body_part);
        let staged = !req.files.is_empty() || req.body_part.is_some();
        let answer = diag::traced_with(
            "engine.feed_send",
            || format!("post={}, hub={}", diag::tag("msg", id), diag::tag("hub", url)),
            async { Ok(client.feed_send(self.me(), &req).await) },
            |r| match r {
                Ok(_) => "sent".into(),
                Err(FeedFail::Later(_)) => "later".into(),
                Err(FeedFail::Refused(f)) => format!("refused {}", f.status),
            },
        )
        .await?;
        match answer {
            Ok(sent) => {
                let mark = self.store().feed_post_sent(out, &sent, &self.me().address())?;
                // also when the hub answers `created: false` (another device,
                // or an earlier try, created it): the feed goes in the list
                if out.create_if_missing {
                    self.feed_listed_after_create(&out.hub_id, &out.slug).await;
                }
                self.host.event(Event::Feeds);
                if mark {
                    // the window hears of the taken post now, not after the
                    // mark's round trip (a first post keeps Feeds, then Feed)
                    self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
                    self.mark_own_post(&out.hub_id, &out.slug).await;
                }
                Ok(Settled::Done)
            }
            Err(FeedFail::Later(_)) => Ok(Settled::Later),
            // the hub no longer holds an upload this post names (dropped
            // unattached, or not ours any more): they go up again as new
            // uploads; a feed that is gone refuses those uploads with 410
            Err(FeedFail::Refused(f)) if staged && (f.status == 410 || (f.status == 409 && f.reason.as_deref() == Some("upload"))) => {
                self.store().feed_uploads_expired(&out.hub_id, &out.slug, id)?;
                Ok(Settled::Later)
            }
            Err(FeedFail::Refused(f)) => {
                self.store().feed_post_failed(id, &refusal_words(&f))?;
                Ok(Settled::Done)
            }
        }
    }

    /// A first post created the feed (or found it created): it goes in the
    /// list as inspected on all our devices (K28, K52). First the core's
    /// `list_created_feed`, which stores the `list` request's key before
    /// anything can fail (the feed stays listed, and the request goes again
    /// on connect); then `open_feed` by hub id for the hub's name and state
    /// (`resolve` marks nothing; the hub's name wins, `pending_create`
    /// ends). The post is settled already, so a failure is only logged.
    /// Nothing is read: the view asks with `feedOpen` when someone looks.
    async fn feed_listed_after_create(&self, hub_id: &str, slug: &str) {
        self.list_created_feed(hub_id, slug).await;
        if let Err(e) = self.open_feed(hub_id, slug, false, None).await {
            crate::diag::failure("feed resolve after its first post", &e);
        }
    }

    /// K63: the hub took an own post in a feed this account only inspects;
    /// the receipt owed its mark with the visit (`feed_post_sent`). It goes
    /// now, after the feed's `list` (a first post): while that is still owed
    /// the mark waits too, and both go on the next connect, the list first
    /// (`feeds_on_connect`). A mark the hub didn't take stays owed. The post
    /// is settled already, so a failure is only logged.
    async fn mark_own_post(&self, hub_id: &str, slug: &str) {
        let listing = self.store().owed_lists(hub_id).map(|l| l.iter().any(|(s, _)| s == slug)).unwrap_or(true);
        if listing {
            return;
        }
        if let Err(e) = self.send_feed_marks(hub_id, slug).await {
            crate::diag::failure(&format!("marking an own post in {} (owed for the next connect)", crate::diag::tag("feed", &crate::store::feed_key(hub_id, slug))), &e);
        }
    }
}

impl Engine {
    /// `feedReact`: queue a reaction (shown as pending, `FeedPost.pending_reactions`);
    /// the sender loop sends it. A reaction never notifies anyone (design 4.6).
    pub fn feed_react(&self, key: &str, id: &str, emoji: &str, op: &str) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        if !matches!(op, "add" | "remove") {
            return Err(Error::Invalid("op must be add or remove".into()));
        }
        let emoji = crate::reactions::canonical_emoji(emoji).map_err(|e| Error::Invalid(e.into()))?;
        if !self.feed_hub_has_feeds(hub_id)? {
            return Err(Error::Refused(format!("This hub {NEEDS_FEEDS}.")));
        }
        if self.store().queue_feed_reaction(hub_id, slug, id, &emoji, op, &self.me().address())? {
            self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
            self.queue_changed.notify_one();
        }
        Ok(())
    }

    /// `feedDiscardPost(key, id)`: a queued or failed own post leaves this
    /// device, as a chat's failed message can be deleted (lead m7baa7ea4eda0,
    /// point 3). `id` is the outbox id the window holds. When a try went out
    /// and its answer never came (or the key was used), it answers a sentence
    /// for the window: the hub may hold the post (lead me1ec753324dd).
    pub fn feed_discard_post(&self, key: &str, id: &str) -> Result<Option<&'static str>> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let maybe_there = self.store().discard_feed_outbox_post(hub_id, slug, id, OPERATION_WORDS)?;
        self.host.file_work_changed();
        self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        self.host.event(Event::Feeds);
        Ok(maybe_there.then_some(MAY_BE_ON_HUB))
    }

    /// `feedRemovePost` ("Remove for everyone", own posts only): a post not on
    /// the hub yet leaves the queue. For one on the hub the removal is stored
    /// with its retry key first and tried at once: the post shows "Post
    /// removed" when the hub took it (or has no such post: 404, 410). A
    /// refusal keeps the post and answers the hub's words; no answer keeps the
    /// post while the same key goes again in the background (lead
    /// me1ec753324dd).
    pub async fn feed_remove_post(&self, key: &str, id: &str) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let mut refused = None;
        match self.store().queue_feed_removal(hub_id, slug, id, &self.me().address(), &now())? {
            FeedRemoval::Unqueued => self.host.file_work_changed(),
            FeedRemoval::Queued => {
                let op = self
                    .store()
                    .feed_ops_due(hub_id, "remove", i64::MAX)?
                    .into_iter()
                    .find(|o| o.slug == slug && o.args.get("post_id").and_then(Value::as_str) == Some(id));
                match (op, self.feed_route(hub_id)?) {
                    (Some(o), Some((_, client, _))) => {
                        if let RemovalTry::Refused(words) = self.try_feed_removal(&o, &client).await? {
                            refused = Some(words);
                        }
                    }
                    _ => self.queue_changed.notify_one(),
                }
            }
        }
        self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        self.host.event(Event::Feeds);
        match refused {
            Some(words) => Err(Error::Refused(words)),
            None => Ok(()),
        }
    }

    /// One try of a stored removal, with its key.
    async fn try_feed_removal(&self, o: &FeedOpOut, client: &HubClient) -> Result<RemovalTry> {
        let Some(post_id) = o.args.get("post_id").and_then(Value::as_str) else {
            self.store().feed_op_done(&o.op)?;
            return Ok(RemovalTry::Settled);
        };
        self.store().feed_op_attempt(&o.op)?;
        let req = FeedRemoveRequest { hub_id: o.hub_id.clone(), feed_id: o.slug.clone(), post_id: post_id.to_owned(), op: o.op.clone() };
        match client.feed_remove(self.me(), &req).await {
            // removed, or the hub has no such post any more: gone here too
            Ok(_) => {}
            Err(FeedFail::Refused(f)) if f.status == 404 || f.status == 410 => {}
            Err(FeedFail::Refused(f)) => {
                self.store().feed_op_done(&o.op)?;
                return Ok(RemovalTry::Refused(removal_words(&f)));
            }
            Err(FeedFail::Later(e)) => {
                self.store().feed_op_later(o, unix_ms() as i64, &e.to_string())?;
                return Ok(RemovalTry::Later);
            }
        }
        self.store().feed_op_done(&o.op)?;
        self.store().remove_feed_post(&o.hub_id, &o.slug, post_id)?;
        self.host.event(Event::Feed { key: feed_key(&o.hub_id, &o.slug), full: false, stale: false });
        self.host.event(Event::Feeds);
        Ok(RemovalTry::Settled)
    }

    /// `feedSetName`: set, or clear with None (K10), the display name. The
    /// window gets the hub's answer; a try whose answer never came keeps its
    /// key for the next try of the same name (A1). On a feed not on the hub
    /// yet it changes the create step's name (model rev 4).
    pub async fn feed_set_name(&self, key: &str, name: Option<&str>) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let name = name.map(str::trim).filter(|n| !n.is_empty() && *n != slug);
        if let Some(n) = name {
            if n.chars().count() > 48 || n.chars().any(char::is_control) {
                return Err(Error::Invalid("A feed's name is one line of up to 48 characters.".into()));
            }
        }
        let op = match self.store().feed_name_step(hub_id, slug, name, &now())? {
            FeedNameStep::Pending => {
                self.host.event(Event::Feeds);
                return Ok(());
            }
            FeedNameStep::Send(op) => op,
        };
        let (_, client, _) = self.feed_route(hub_id)?.ok_or_else(|| Error::Refused("This feed's hub isn't connected.".into()))?;
        let req = FeedNameRequest { hub_id: hub_id.into(), feed_id: slug.into(), name: name.map(str::to_owned), op: op.clone() };
        match client.feed_set_name(self.me(), &req).await {
            Ok(named) => {
                self.store().feed_named(hub_id, slug, &op, &named)?;
                self.host.event(Event::Feeds);
                self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
                Ok(())
            }
            Err(FeedFail::Later(e)) => Err(Error::Refused(format!("The hub didn't answer ({}). Try again.", e))),
            Err(FeedFail::Refused(f)) => {
                self.store().feed_op_done(&op)?;
                Err(Error::Refused(refusal_words(&f)))
            }
        }
    }

    /// `feedSetPicture`: set (a picked image, cropped and made a PNG of at most
    /// 512 by 512 as a thread's picture is) or clear (None) the picture (K29).
    /// Returns the picture as it now is.
    pub async fn feed_set_picture(&self, key: &str, data: Option<String>, crop: Option<crate::picture_image::Crop>) -> Result<PictureRecord> {
        use base64::Engine as _;
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let png = match data {
            None => None,
            Some(data) => Some(
                crate::rt::task::spawn_blocking(move || {
                    let bytes = crate::picture_image::decode_input(&data)?;
                    crate::picture_image::normalize(&bytes, crop.unwrap_or_default())
                })
                .await
                .map_err(|e| Error::Invalid(format!("The picture couldn't be read ({e}).")))??,
            ),
        };
        let sha = png.as_ref().map(|(b, _)| hex::encode(Sha256::digest(b)));
        let op = match self.store().feed_picture_step(hub_id, slug, sha.as_deref(), &now())? {
            FeedNameStep::Send(op) => op,
            FeedNameStep::Pending => return Err(Error::Invalid("Send the first post to create this feed, then change it.".into())),
        };
        let (_, client, _) = self.feed_route(hub_id)?.ok_or_else(|| Error::Refused("This feed's hub isn't connected.".into()))?;
        let b64 = png.as_ref().map(|(b, _)| base64::engine::general_purpose::STANDARD.encode(b));
        let req = FeedPictureWrite { hub_id: hub_id.into(), feed_id: slug.into(), data: b64.clone(), op: op.clone() };
        match client.feed_set_picture(self.me(), &req).await {
            Ok(ch) => {
                let revision = ch.revision.clone().unwrap_or_default();
                let record = match &png {
                    None => PictureRecord::removed(revision),
                    Some((b, side)) => PictureRecord {
                        meta: PictureMeta { picture_owner: None, revision, sha256: sha.clone(), width: *side, height: *side, bytes: b.len() as u32 },
                        data: b64,
                    },
                };
                self.store().feed_pictured(hub_id, slug, &op, &record.meta, ch.by.as_deref(), &ch.at)?;
                // kept here, so feedPicture serves it without asking the hub
                self.store().keep_feed_picture(&self.me().address(), hub_id, slug, &record, ch.by.as_deref(), &ch.at)?;
                self.host.event(Event::Feeds);
                self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
                Ok(record)
            }
            Err(FeedFail::Later(e)) => Err(Error::Refused(format!("The hub didn't answer ({}). Try again.", e))),
            Err(FeedFail::Refused(f)) => {
                self.store().feed_op_done(&op)?;
                Err(Error::Refused(refusal_words(&f)))
            }
        }
    }

    /// `feedPicture`: the picture's bytes, for any feed on a connected hub
    /// with feeds, listed or not (data model, "Picture hook"). Kept per
    /// identity and feed, as a thread's picture is, and served from there
    /// while the feed's row names a picture and says nothing newer: its
    /// picture's revision is not above the kept one, and the hub's last word
    /// on when the picture changed (`picture_at`, from the list, resolve or
    /// open) is not later.
    /// Otherwise the hub is asked (bounded as every picture is), the answer
    /// verified (size, digest, PNG) before it is kept, and the feed's row
    /// moved to it, so the window asks for the revision it now shows. A
    /// feed this device holds no row for is always asked. With no picture
    /// (never set, cleared, or masked for a filtered setter, K29): null.
    /// When the hub can't be asked, the kept picture is served.
    pub async fn feed_picture(&self, key: &str) -> Result<Option<PictureRecord>> {
        self.feed_picture_at(key, None).await
    }

    /// `feedPicture(key, picture_at)` (K68): `picture_at`, the found feed's or
    /// chip's word, lets a feed this device holds no row for be served from
    /// what is kept. Without it, as `feed_picture`.
    pub async fn feed_picture_at(&self, key: &str, picture_at: Option<&str>) -> Result<Option<PictureRecord>> {
        if let Some(at) = picture_at {
            let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
            if self.store().feed_picture_kept(&self.me().address(), hub_id, slug)?.row.is_none() {
                return self.unlisted_feed_picture(key, hub_id, slug, at).await;
            }
        }
        self.listed_feed_picture(key).await
    }

    /// K68: the picture of a feed this device holds no row for, asked with
    /// the found feed's or chip's `picture_at`. What is kept serves while its
    /// time isn't earlier; else the hub is asked once (one request per feed,
    /// two at once on the device) and the answer kept, a clear too, at the
    /// later of its time and `picture_at`. No row changes, no event fires.
    async fn unlisted_feed_picture(&self, key: &str, hub_id: &str, slug: &str, at: &str) -> Result<Option<PictureRecord>> {
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let owner = self.me().address();
        let shown = |r: PictureRecord| r.data.is_some().then_some(r);
        let fresh = |k: &crate::store::FeedPictureKept| k.kept.as_ref().filter(|(_, t)| t.as_str() >= at).map(|(r, _)| r.clone());
        if let Some(r) = fresh(&self.store().feed_picture_kept(&owner, hub_id, slug)?) {
            return Ok(shown(r));
        }
        let gate = self.unlisted_picture_gates.lock().unwrap().entry(key.to_owned()).or_default().clone();
        let answer: Result<Option<PictureRecord>> = async {
            let _one = gate.lock().await;
            // a call for the same feed that went first may have kept it
            let kept = self.store().feed_picture_kept(&owner, hub_id, slug)?;
            if let Some(r) = fresh(&kept) {
                return Ok(shown(r));
            }
            let fallback = kept.kept.map(|(r, _)| r);
            let Some((_, client, _)) = self.feed_route(hub_id)? else { return Ok(fallback.and_then(shown)) };
            let _slot = self.unlisted_picture_slots.acquire().await.map_err(|_| Error::Cancelled)?;
            match client.feed_picture(self.me(), hub_id, slug).await {
                Ok(p) => {
                    let record = match p.revision {
                        // never had one: kept as a clear, so it isn't asked again
                        None => PictureRecord {
                            meta: PictureMeta { picture_owner: None, revision: String::new(), sha256: None, width: 0, height: 0, bytes: 0 },
                            data: None,
                        },
                        Some(revision) => {
                            let bytes = u32::try_from(p.bytes).map_err(|_| Error::Invalid("Invalid feed picture".into()))?;
                            let record = PictureRecord {
                                meta: PictureMeta { picture_owner: None, revision, sha256: p.sha256, width: p.width, height: p.height, bytes },
                                data: p.data,
                            };
                            // size, digest and PNG checked before anything is kept
                            record.decoded()?;
                            record
                        }
                    };
                    let kept_at = p.at.filter(|t| t.as_str() > at).unwrap_or_else(|| at.to_owned());
                    self.store().keep_unlisted_feed_picture(&owner, hub_id, slug, &record, &kept_at)?;
                    Ok(shown(record))
                }
                Err(FeedFail::Later(e)) => match fallback {
                    Some(r) => Ok(shown(r)),
                    None => Err(e),
                },
                Err(FeedFail::Refused(f)) if f.status == 404 || f.status == 410 => {
                    self.store().drop_feed_picture(&owner, hub_id, slug)?;
                    Ok(None)
                }
                Err(FeedFail::Refused(f)) => Err(Error::Refused(refusal_words(&f))),
            }
        }
        .await;
        let mut gates = self.unlisted_picture_gates.lock().unwrap();
        if gates.get(key).is_some_and(|g| Arc::ptr_eq(g, &gate) && Arc::strong_count(g) == 2) {
            gates.remove(key);
        }
        answer
    }

    /// `feedPicture` as before K68: a feed of the list (or any feed asked
    /// without `picture_at`).
    async fn listed_feed_picture(&self, key: &str) -> Result<Option<PictureRecord>> {
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let owner = self.me().address();
        let shown = |r: PictureRecord| r.data.is_some().then_some(r);
        let kept = self.store().feed_picture_kept(&owner, hub_id, slug)?;
        if let (Some((meta, picture_at)), Some((record, at))) = (&kept.row, &kept.kept) {
            let later = picture_at.as_deref().is_some_and(|t| t > at.as_str());
            let newer = meta.as_ref().is_some_and(|m| m.revision > record.meta.revision);
            // a row that names no picture (made again after its hub was
            // removed or the feed left the list, while the picture stayed
            // kept) is asked, so the answer moves it with its `by`
            if !later && !newer && meta.is_some() {
                return Ok(shown(record.clone()));
            }
        }
        let fallback = kept.kept.map(|(r, _)| r);
        let Some((_, client, _)) = self.feed_route(hub_id)? else { return Ok(fallback.and_then(shown)) };
        match client.feed_picture(self.me(), hub_id, slug).await {
            Ok(p) => {
                let Some(revision) = p.revision else {
                    // never had one
                    self.store().drop_feed_picture(&owner, hub_id, slug)?;
                    return Ok(None);
                };
                let bytes = u32::try_from(p.bytes).map_err(|_| Error::Invalid("Invalid feed picture".into()))?;
                let record = PictureRecord {
                    meta: PictureMeta { picture_owner: None, revision, sha256: p.sha256, width: p.width, height: p.height, bytes },
                    data: p.data,
                };
                // size, digest and PNG checked before anything is kept
                record.decoded()?;
                let at = p.at.unwrap_or_default();
                if self.store().keep_feed_picture(&owner, hub_id, slug, &record, p.by.as_deref(), &at)? {
                    self.host.event(Event::Feeds);
                    self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
                }
                Ok(shown(record))
            }
            Err(FeedFail::Later(e)) => match fallback {
                Some(r) => Ok(shown(r)),
                None => Err(e),
            },
            Err(FeedFail::Refused(f)) if f.status == 404 || f.status == 410 => {
                self.store().drop_feed_picture(&owner, hub_id, slug)?;
                Ok(None)
            }
            Err(FeedFail::Refused(f)) => Err(Error::Refused(refusal_words(&f))),
        }
    }

    /// The pictures this device owes itself (E2E fault 2, lead m30c06907758b),
    /// started in the background. The hub's feed record and its delivery
    /// carry only `picture_at`; the window asks `feedPicture` only for a row
    /// that already names a revision and a digest, so the core fetches it.
    /// Started by three things only: a delivery page that moved a feed's
    /// picture (`drain_feed`), an open or resolve that heard a feed's head,
    /// and a connect, for the hub's feeds on this device. No event starts it,
    /// and a fetch that changes nothing fires none, so it can't loop.
    pub(crate) fn spawn_owed_feed_pictures(&self, hub_id: &str, slugs: Vec<String>) {
        let Some(me) = self.this.upgrade() else { return };
        if slugs.is_empty() || self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let hub_id = hub_id.to_owned();
        crate::rt::spawn(async move { me.fetch_owed_feed_pictures(&hub_id, &slugs).await });
    }

    /// One feed at a time, each through `feed_picture` (which asks, verifies,
    /// keeps, moves the row and fires the events), never twice at once for
    /// the same key, stopping with the engine. A row is owed when it has a
    /// `picture_at` and either no picture record or a kept one from earlier
    /// (state, not edges: a first fetch that failed, a store written before
    /// this, a second device all heal at the next trigger). A failure is
    /// logged and left for the next trigger.
    pub(crate) async fn fetch_owed_feed_pictures(&self, hub_id: &str, slugs: &[String]) {
        let owner = self.me().address();
        for slug in slugs {
            if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let key = crate::store::feed_key(hub_id, slug);
            // the key first, then the rule: a pass that finds it taken, or
            // finds the picture kept once the other pass ended, asks nothing
            if !self.feed_pictures_fetching.lock().unwrap().insert(key.clone()) {
                continue;
            }
            // The rule again after each own fetch: a change heard while the
            // request was unanswered leaves the row owed, and a pass that
            // found the key taken asked nothing. The rounds end when an ask
            // leaves the kept record's time where it was (no progress: a hub
            // that keeps answering an older `at`, or one that can't be asked
            // and the kept record was served), when a fetch fails, and after
            // OWED_PICTURE_ASKS asks at most.
            let r = async {
                for _ in 0..OWED_PICTURE_ASKS {
                    let before = self.store().feed_picture_kept(&owner, hub_id, slug)?;
                    if self.stopped.load(std::sync::atomic::Ordering::Relaxed) || !feed_picture_owed(&before) {
                        break;
                    }
                    self.feed_picture(&key).await?;
                    let after = self.store().feed_picture_kept(&owner, hub_id, slug)?;
                    if kept_at(&after) == kept_at(&before) {
                        break;
                    }
                }
                Ok::<(), Error>(())
            }
            .await;
            self.feed_pictures_fetching.lock().unwrap().remove(&key);
            if let Err(e) = r {
                crate::diag::failure(&format!("owed feed picture of {}", crate::diag::tag("feed", &key)), &e);
            }
        }
    }

    /// The sender loop's small feed writes: per connected feed hub with
    /// reactions or removals due, one lane drains them in order.
    pub(super) fn launch_feed_controls(
        self: &Arc<Self>,
        workers: &mut crate::rt::task::JoinSet<()>,
        active: &mut HashMap<crate::rt::task::Id, String>,
    ) {
        let Ok(hubs) = self.store().feed_control_hubs(unix_ms() as i64) else { return };
        for hub_id in hubs {
            if workers.len() >= 3 {
                return;
            }
            let key = format!("feed-ctl:{hub_id}");
            if active.values().any(|v| v == &key) {
                continue;
            }
            let Ok(Some(route)) = self.feed_route(&hub_id) else { continue };
            let e = self.clone();
            let task = workers.spawn(async move {
                let _ = e.drain_feed_controls(&hub_id, route).await;
            });
            active.insert(task.id(), key);
        }
    }

    /// Send a hub's due reactions, then its due removals. A request without an
    /// answer waits with the same key and ends this round for the hub.
    pub(crate) async fn drain_feed_controls(&self, hub_id: &str, (_, client, _): (String, HubClient, u64)) -> Result<()> {
        for r in self.store().feed_reactions_due(hub_id, unix_ms() as i64)? {
            self.store().feed_reaction_attempt(&r)?;
            let req = FeedReactRequest {
                hub_id: r.hub_id.clone(),
                feed_id: r.slug.clone(),
                post_id: r.post_id.clone(),
                action: r.op.clone(),
                emoji: r.emoji.clone(),
                op: r.op_key.clone(),
            };
            let key = feed_key(&r.hub_id, &r.slug);
            match client.feed_react(self.me(), &req).await {
                Ok(done) => self.store().feed_reaction_done(&r, done.reactions.as_deref())?,
                Err(FeedFail::Refused(_)) => self.store().feed_reaction_done(&r, None)?,
                Err(FeedFail::Later(e)) => {
                    self.store().feed_reaction_later(&r, unix_ms() as i64, &e.to_string())?;
                    self.host.event(Event::Feed { key, full: false, stale: false });
                    return Ok(());
                }
            }
            self.host.event(Event::Feed { key, full: false, stale: false });
        }
        for o in self.store().feed_ops_due(hub_id, "remove", unix_ms() as i64)? {
            match self.try_feed_removal(&o, &client).await? {
                RemovalTry::Settled => {}
                RemovalTry::Later => return Ok(()),
                // the post stays; the window had its answer already when the
                // first try was refused, so a later refusal is only logged
                RemovalTry::Refused(words) => crate::diag::failure("engine.feed_remove", &Error::Refused(words)),
            }
        }
        Ok(())
    }
}

/// A pass's asks for one feed's picture at most: the first and at most two
/// more while the row is still owed and each ask made progress (lead
/// mf231ce72f774, m82e1bd3468d6).
const OWED_PICTURE_ASKS: usize = 3;

/// When the kept picture of a feed was set, if one is kept.
fn kept_at(k: &crate::store::FeedPictureKept) -> Option<&str> {
    k.kept.as_ref().map(|(_, at)| at.as_str())
}

/// Whether this device owes itself a feed's picture: the hub said when it
/// changed (`picture_at`), and the row has no picture record or the kept one
/// is from earlier. The times are the same column through one formatter on
/// the hub (the record, delivery and the picture route), so they compare as text.
pub(crate) fn feed_picture_owed(k: &crate::store::FeedPictureKept) -> bool {
    let Some((meta, Some(at))) = &k.row else { return false };
    meta.is_none() || k.kept.as_ref().is_some_and(|(_, kept_at)| kept_at.as_str() < at.as_str())
}

fn ms_of(t: &str) -> Option<i64> {
    let st = humantime::parse_rfc3339_weak(t).ok()?;
    st.duration_since(std::time::SystemTime::UNIX_EPOCH).ok().map(|d| d.as_millis() as i64)
}

/// The request a queued post sends, every time: the same key and arguments
/// (the file ids and the body part are the uploads' own, kept with them).
pub(crate) fn send_request(out: &FeedOut, files: Vec<String>, body_part: Option<String>) -> FeedSendRequest {
    FeedSendRequest {
        hub_id: out.hub_id.clone(),
        feed_id: out.slug.clone(),
        op: out.op.clone(),
        body: if body_part.is_some() { String::new() } else { out.body.clone() },
        body_part,
        files,
        reply_to: out.reply_to.clone(),
        create_if_missing: out.create_if_missing,
        name: out.name.clone(),
    }
}

#[path = "engine_feeds_files.rs"]
mod files;

#[cfg(test)]
#[path = "engine_feeds_write_tests.rs"]
mod tests;

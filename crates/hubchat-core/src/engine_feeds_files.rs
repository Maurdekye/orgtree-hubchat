//! Feeds: files on the way in (B4; design 4.5, 5.3; contract A5, P1; K24,
//! K30). A feed's files are fetched only when their post is on screen
//! (previews, media) or when the user opens or downloads them, never in the
//! background, and fetching marks nothing read.
//!
//! - `feedBody`: a long post's whole text (P1), kept once fetched.
//! - `feedDownload`: the chat's durable download (a private partial resumed
//!   with `Range`, the digest checked before the final rename, then saved
//!   where downloads go or published by the platform), in its own table
//!   (`feed_download_jobs`): a feed file never shares an id with mail.
//! - `feed_file_source`, `feed_fetch_preview`: what the shells' open and
//!   preview commands ask, as for an attachment (`attachment_source`,
//!   `fetch_preview`); only a file of a stored post of that feed.
//! - K30: a failed upload or download raises the chat's "failed file" notice
//!   (`Host::transfer_failed`), naming the feed as its conversation.

use std::collections::HashMap;
use std::sync::Arc;

use super::{feed_of, unix_ms, Engine, Event};
use crate::hub::{CancelFlag, HubClient};
use crate::hub_feeds_write::{FeedDownloadRequest, FeedFail};
use crate::media::{media_type, span, MediaAnswer, MediaMeta, Ranged, MEDIA_CHUNK_BYTES, MEDIA_MAX_BYTES};
use crate::store::{feed_key, FeedDownloadJob, FeedPreviewInfo};
use crate::{Error, Result};

/// What a download whose bytes don't match their digest says (the chat's words).
const DAMAGED: &str = "The downloaded file was damaged. Download it again.";

impl Engine {
    /// `feedBody`: the whole text of a post (P1). A long post's is fetched once
    /// from the hub and kept; it marks nothing read.
    pub async fn feed_body(&self, key: &str, id: &str) -> Result<String> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        match self.store().feed_post_text(hub_id, slug, id)? {
            None => return Err(Error::Invalid("This post isn't here.".into())),
            Some(Ok(text)) => return Ok(text),
            Some(Err(())) => {}
        }
        let (_, client, _) = self.feed_route(hub_id)?.ok_or_else(|| Error::Refused("This feed's hub isn't connected.".into()))?;
        match client.feed_body(self.me(), hub_id, slug, id).await {
            Ok(text) => {
                self.store().feed_keep_full_body(hub_id, slug, id, &text)?;
                Ok(text)
            }
            Err(FeedFail::Later(e)) => Err(Error::Refused(format!("The rest of this post didn't arrive ({e}). Try again."))),
            Err(FeedFail::Refused(f)) if f.status == 404 || f.status == 410 => Err(Error::Refused("The rest of this post is no longer on the hub.".into())),
            Err(FeedFail::Refused(f)) => Err(Error::Refused(super::refusal_words(&f))),
        }
    }

    /// `feedDownload`: queue a download of a file of a stored post; the sender
    /// loop runs it with a file lane. `fresh`: another copy of one saved before.
    pub fn feed_download(&self, key: &str, id: &str, file: &str, fresh: bool) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let name = self
            .store()
            .feed_file_of(hub_id, slug, id, file, &self.me().address())?
            .ok_or_else(|| Error::Invalid("This file isn't on a post here.".into()))?
            .name;
        let dir = self.host.download_dir();
        let partial = dir.join(".hubchat-downloads").join(format!("{}.part", uuid::Uuid::new_v4().simple()));
        let dest = super::super::unique_path(&dir, &name);
        // a finished copy the user moved or deleted is fetched again
        let missing = self
            .store()
            .feed_download_job(file)?
            .is_some_and(|j| j.state == "done" && !super::super::source_available(self.host.as_ref(), &j.destination));
        let writers = self.transfers.lock().unwrap();
        if fresh && writers.contains_key(file) {
            return Err(Error::Invalid("This file already has a transfer in progress.".into()));
        }
        let queued = self.store().queue_feed_download(hub_id, slug, id, file, &partial.to_string_lossy(), &dest.to_string_lossy(), fresh || missing)?;
        drop(writers);
        if queued {
            self.host.file_work_changed();
            self.queue_changed.notify_one();
            self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        }
        Ok(())
    }

    /// Cancel a feed file's download (the upload side is `feed_cancel_upload`).
    pub(crate) fn feed_cancel_download(&self, file: &str) -> Result<bool> {
        let _writers = self.transfers.lock().unwrap();
        if !self.store().feed_cancel_download(file)? {
            return Ok(false);
        }
        if let Some(c) = _writers.get(file) {
            c.cancel();
        }
        Ok(true)
    }

    /// The sender loop's feed downloads, with a file lane each.
    pub(crate) fn launch_feed_downloads(
        self: &Arc<Self>,
        workers: &mut crate::rt::task::JoinSet<()>,
        active: &mut HashMap<crate::rt::task::Id, String>,
    ) -> bool {
        if self.file_work_paused() {
            return false;
        }
        let Ok(jobs) = self.store().feed_downloads_due(unix_ms() as i64) else { return false };
        for j in &jobs {
            if workers.len() >= 3 {
                return true;
            }
            let key = format!("feed-dl:{}", j.local_id);
            if active.values().any(|v| v == &key) || self.transfers.lock().unwrap().contains_key(&j.local_id) {
                continue;
            }
            let Ok(Some(route)) = self.feed_route(&j.hub_id) else { continue };
            let Some(permit) = self.file_slots.try_acquire(&route.0) else { continue };
            let e = self.clone();
            let job = j.clone();
            let task = workers.spawn(async move {
                let _permit = permit;
                let _ = e.run_feed_download(job, route).await;
                e.host.file_work_changed();
            });
            active.insert(task.id(), key);
        }
        jobs.len() == 16
    }

    /// One download: resume the partial, check the digest, publish, record.
    pub(crate) async fn run_feed_download(&self, mut job: FeedDownloadJob, (_, client, _): (String, HubClient, u64)) -> Result<()> {
        let Some(attempt) = self.store().feed_download_begin(&job.local_id)? else { return Ok(()) };
        // mail's rule: progress more than a day old starts over, and its
        // partial goes back to the disk through the sweeper
        let fresh = std::path::Path::new(&job.partial).with_file_name(format!("{}.part", uuid::Uuid::new_v4().simple()));
        if self.store().feed_download_restart_if_old(&job.local_id, attempt, &fresh.to_string_lossy(), unix_ms() as i64)? {
            job.partial = fresh.to_string_lossy().into_owned();
            job.confirmed = 0;
        }
        let key = feed_key(&job.hub_id, &job.slug);
        let cancel = CancelFlag::default();
        self.transfers.lock().unwrap().insert(job.local_id.clone(), cancel.clone());
        self.host.event(Event::Feed { key: key.clone(), full: false, stale: false });
        let partial = std::path::PathBuf::from(&job.partial);
        if let Some(dir) = partial.parent() {
            let _ = crate::rt::fs::create_dir_all(dir).await;
        }
        let host = self.host.clone();
        let (lid, pid, feed) = (job.local_id.clone(), job.post_id.clone(), key.clone());
        let progress: crate::hub::Progress = Arc::new(move |done, total| {
            host.event(Event::FeedTransfer { local_id: lid.clone(), message_id: pid.clone(), upload: false, done, total, feed: feed.clone() })
        });
        let store = self.store.clone();
        let (slid, sattempt) = (job.local_id.clone(), attempt);
        let save = move |n: u64| store.feed_download_saved(&slid, sattempt, n);
        let req = FeedDownloadRequest { hub_id: job.hub_id.clone(), feed_id: job.slug.clone(), post_id: job.post_id.clone(), file_id: job.file_id.clone() };
        let r = self
            .file_request(async { Ok(client.feed_download(self.me(), &req, &partial, job.bytes, job.confirmed, &save, Some(progress), cancel.clone()).await) })
            .await;
        self.transfers.lock().unwrap().remove(&job.local_id);
        let retry_later: Option<String> = match r {
            Err(Error::FilePaused) => Some("File paused; open Hubchat to resume.".to_string()),
            Err(e) => Some(e.to_string()),
            Ok(Err(_)) if cancel.is_cancelled() => None,
            Ok(Err(FeedFail::Later(e))) => Some(e.file_message()),
            Ok(Err(FeedFail::Refused(f))) => {
                let (state, why) = match f.status {
                    404 | 410 => ("expired", "This file is no longer on the hub.".to_string()),
                    _ => ("failed", super::refusal_words(&f)),
                };
                if self.store().feed_download_ended(&job.local_id, attempt, state, &why)? {
                    self.feed_failure_noted(&job.hub_id, &job.slug, &job.post_id, &why, true)?;
                }
                let _ = crate::rt::fs::remove_file(&partial).await;
                None
            }
            Ok(Ok(d)) => match file_sha256(&partial).await {
                Err(e) => Some(e.to_string()),
                Ok(digest) if digest != d.sha256 || job.sha256.as_deref().is_some_and(|s| s != digest) => {
                    // damaged bytes are never published or resumed, and not
                    // fetched again by themselves: the chat's words and rule
                    let _ = crate::rt::fs::remove_file(&partial).await;
                    if self.store().feed_download_ended(&job.local_id, attempt, "failed", DAMAGED)? {
                        self.feed_failure_noted(&job.hub_id, &job.slug, &job.post_id, DAMAGED, true)?;
                    }
                    None
                }
                Ok(_) if !self.store().feed_download_current(&job.local_id, attempt)? => {
                    // the post was withdrawn (or the job cancelled) meanwhile
                    let _ = crate::rt::fs::remove_file(&partial).await;
                    None
                }
                Ok(digest) => match self.publish_feed_file(&job, &partial, &digest).await {
                    Ok((path, export)) => {
                        self.store().feed_download_done(&job.local_id, attempt, &path, export.as_deref())?;
                        None
                    }
                    Err(e) => Some(e.to_string()),
                },
            },
        };
        if let Some(why) = retry_later {
            self.store().feed_download_later(&job.local_id, attempt, unix_ms() as i64, &why)?;
        }
        self.host.event(Event::Feed { key, full: false, stale: false });
        Ok(())
    }

    /// Hand a checked file over: the platform publishes it (Android: also its
    /// publish key, whose receipt is committed afterwards), or it is moved to
    /// a free name where downloads go.
    async fn publish_feed_file(&self, job: &FeedDownloadJob, partial: &std::path::Path, digest: &str) -> Result<(String, Option<String>)> {
        let host = self.host.clone();
        let key = format!("{}-{}{}", job.local_id, digest, job.copy_key);
        let (path, name, k) = (partial.to_path_buf(), job.name.clone(), key.clone());
        let published = crate::rt::task::spawn_blocking(move || host.publish_download(&k, &path, &name))
            .await
            .map_err(|e| Error::Invalid(format!("saving the file stopped ({e})")))??;
        if let Some(uri) = published {
            let _ = crate::rt::fs::remove_file(partial).await;
            return Ok((uri, Some(key)));
        }
        let dest = std::path::PathBuf::from(&job.destination);
        let dest = if crate::rt::fs::metadata(&dest).await.is_ok() { super::super::unique_path(&self.host.download_dir(), &job.name) } else { dest };
        crate::rt::fs::rename(partial, &dest).await?;
        Ok((dest.to_string_lossy().into_owned(), None))
    }

    /// The sender loop reaped a feed download's worker that panicked: the
    /// download fails (the chat's words) and owes its failed-file notice.
    pub(crate) fn feed_download_worker_failed(&self, local_id: &str) {
        self.transfers.lock().unwrap().remove(local_id);
        let job = self.store().feed_download_job(local_id).ok().flatten();
        if matches!(self.store().feed_download_worker_failed(local_id), Ok(true)) {
            if let Some(j) = job {
                let _ = self.feed_failure_noted(&j.hub_id, &j.slug, &j.post_id, "Transfer worker stopped unexpectedly; retry", true);
                self.host.event(Event::Feed { key: feed_key(&j.hub_id, &j.slug), full: false, stale: false });
            }
        }
    }

    /// Where a feed file is on this device, and its name, for the shells' open
    /// command (`attachment_source`'s twin): our own post's file where it was
    /// picked (or its private copy), else the saved download.
    pub fn feed_file_source(&self, key: &str, id: &str, file: &str) -> Result<(String, String)> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let f = self.store().feed_file_of(hub_id, slug, id, file, &self.me().address())?.ok_or_else(|| Error::Invalid("no such file".into()))?;
        let source = if f.own { f.source.as_ref().or(f.staged_path.as_ref()).or(f.local_path.as_ref()) } else { f.local_path.as_ref() };
        let source = source.ok_or_else(|| Error::Invalid("Local file is missing or no longer available.".into()))?;
        if !super::super::source_available(self.host.as_ref(), source) {
            return Err(Error::Invalid("Local file is missing or no longer available.".into()));
        }
        Ok((source.clone(), f.name))
    }

    /// What the shells' preview command needs of a feed file: its name, its
    /// size and this device's copies of it (our own post's original or private
    /// copy, a finished download), in the order to try. Only a file of a
    /// stored post of that feed.
    pub fn feed_preview_info(&self, key: &str, id: &str, file: &str) -> Result<FeedPreviewInfo> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let f = self.store().feed_file_of(hub_id, slug, id, file, &self.me().address())?.ok_or_else(|| Error::Invalid("no such file".into()))?;
        Ok(FeedPreviewInfo { name: f.name.clone(), bytes: f.bytes, own: f.own, sources: local_sources(&f) })
    }

    /// Whether a post of a feed is still kept here (live, or our own still in
    /// the outbox): the shells' preview sweep drops the copies of the others
    /// (a removed post, a feed that left the list).
    pub fn feed_post_kept(&self, key: &str, id: &str) -> Result<bool> {
        let Some((hub_id, slug)) = feed_of(key) else { return Ok(false) };
        self.store().feed_post_kept(hub_id, slug, id)
    }

    /// The bytes of a feed file for a preview, fetched into `dest` (the shell's
    /// previews folder, never Downloads), as `fetch_preview` does for an
    /// attachment. Only a file of a stored live post, at most `max` bytes; the
    /// window asks only while its post is on screen (K24). Marks nothing read.
    pub async fn feed_fetch_preview(&self, key: &str, id: &str, file: &str, dest: &std::path::Path, max: u64) -> Result<()> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let f = self.store().feed_file_of(hub_id, slug, id, file, &self.me().address())?.ok_or_else(|| Error::Invalid("no such file".into()))?;
        let file_id = f.file_id.ok_or_else(|| Error::Invalid("This file isn't on the hub yet.".into()))?;
        if f.bytes > max {
            return Err(Error::Invalid("too big for a preview".into()));
        }
        let (_, client, _) = self.feed_route(hub_id)?.ok_or_else(|| Error::Refused("This feed's hub isn't connected.".into()))?;
        if let Some(dir) = dest.parent() {
            crate::rt::fs::create_dir_all(dir).await?;
        }
        let part = dest.with_extension("part");
        let req = FeedDownloadRequest { hub_id: hub_id.into(), feed_id: slug.into(), post_id: id.into(), file_id };
        let r = client.feed_download(self.me(), &req, &part, f.bytes, 0, &|_| Ok(()), None, CancelFlag::default()).await;
        let d = match r {
            Ok(d) => d,
            Err(e) => {
                let _ = crate::rt::fs::remove_file(&part).await;
                return Err(match e {
                    FeedFail::Later(e) => e,
                    FeedFail::Refused(f) => Error::Refused(super::refusal_words(&f)),
                });
            }
        };
        if file_sha256(&part).await? != d.sha256 {
            let _ = crate::rt::fs::remove_file(&part).await;
            return Err(Error::Invalid("The picture arrived damaged.".into()));
        }
        crate::rt::fs::rename(&part, dest).await?;
        Ok(())
    }

    /// `media_meta`'s twin for a feed file (Android's in-process stream asks
    /// it first): its type and size, without asking the hub.
    pub async fn feed_media_meta(&self, key: &str, id: &str, file: &str) -> Result<MediaMeta> {
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let f = self.store().feed_file_of(hub_id, slug, id, file, &self.me().address())?.ok_or_else(|| Error::Invalid("no such file".into()))?;
        let content_type = media_type(&f.name).ok_or_else(|| Error::Invalid("not played inline".into()))?;
        if f.bytes > MEDIA_MAX_BYTES {
            return Err(Error::Invalid("too big to play inline".into()));
        }
        for source in local_sources(&f) {
            let host = self.host.clone();
            if let Ok(Some(meta)) = crate::rt::task::spawn_blocking(move || super::super::engine_media::read_local_meta(&*host, &source, content_type)).await {
                return Ok(meta);
            }
        }
        if f.state == "expired" {
            return Err(Error::Hub { status: 410, detail: "no longer on the hub".into() });
        }
        if f.file_id.is_none() || f.bytes == 0 {
            return Err(Error::Invalid("not on the hub".into()));
        }
        Ok(MediaMeta { content_type, total: f.bytes })
    }

    /// `media_range`'s twin: a player's `range` of a feed file that plays
    /// inline, a bounded piece at a time, from this device's copy (our own
    /// post's original, a finished download) or the hub. Only a file of a
    /// stored post of that feed (a made-up path fetches nothing); nothing is
    /// saved and nothing is marked read. The player asks only while its post
    /// is on screen (design 5.3).
    pub async fn feed_media_range(&self, key: &str, id: &str, file: &str, range: Option<&str>, cancel: Option<&CancelFlag>) -> Result<MediaAnswer> {
        if cancel.is_some_and(CancelFlag::is_cancelled) {
            return Err(Error::Cancelled);
        }
        let (hub_id, slug) = feed_of(key).ok_or_else(|| Error::Invalid("not a feed key".into()))?;
        let f = self.store().feed_file_of(hub_id, slug, id, file, &self.me().address())?.ok_or_else(|| Error::Invalid("no such file".into()))?;
        let content_type = media_type(&f.name).ok_or_else(|| Error::Invalid("not played inline".into()))?;
        if f.bytes > MEDIA_MAX_BYTES {
            return Err(Error::Invalid("too big to play inline".into()));
        }
        for source in local_sources(&f) {
            let host = self.host.clone();
            let range = range.map(str::to_owned);
            let read = crate::rt::task::spawn_blocking(move || super::super::engine_media::read_local(&*host, &source, range.as_deref(), content_type)).await;
            if cancel.is_some_and(CancelFlag::is_cancelled) {
                return Err(Error::Cancelled);
            }
            if let Ok(Some(answer)) = read {
                return Ok(answer);
            }
        }
        if f.state == "expired" {
            return Err(Error::Hub { status: 410, detail: "no longer on the hub".into() });
        }
        let file_id = f.file_id.clone().ok_or_else(|| Error::Invalid("not on the hub".into()))?;
        let (_, client, _) = self.feed_route(hub_id)?.ok_or_else(|| Error::Invalid("This feed's hub isn't connected.".into()))?;
        let Some(want) = span(range, f.bytes, MEDIA_CHUNK_BYTES) else {
            return Ok(MediaAnswer::Unsatisfiable { total: Some(f.bytes) });
        };
        if *self.suspended.borrow() || self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut url = url::Url::parse(&client.address().join(&format!(
            "/api/feeds/files/{}",
            url::form_urlencoded::byte_serialize(file_id.as_bytes()).collect::<String>()
        )))
        .map_err(|e| Error::Invalid(e.to_string()))?;
        url.query_pairs_mut().extend_pairs([("hub_id", hub_id), ("feed_id", slug), ("post_id", id)]);
        let work = client.get_range_at(self.me(), url.to_string(), want, f.bytes);
        let got = match cancel {
            Some(c) => c.run(work).await,
            None => work.await,
        };
        match got {
            Ok(Ranged::Bytes { span, total, body }) => Ok(MediaAnswer::Part { content_type, span, total, body }),
            Ok(Ranged::Unsatisfiable { total }) => Ok(MediaAnswer::Unsatisfiable { total }),
            Err(e) => {
                if let Error::Hub { status: 410, .. } = &e {
                    self.store().feed_file_expired(&f.local_id)?;
                    self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
                }
                Err(e)
            }
        }
    }

    /// K30: a feed post's file failed (going up or coming down): the chat's
    /// "failed file" notice is owed, once per episode.
    pub(crate) fn feed_failure_noted(&self, hub_id: &str, slug: &str, post_id: &str, why: &str, download: bool) -> Result<()> {
        self.store().feed_failure_note(hub_id, slug, post_id, why, download)
    }

    /// The sender loop's K30 part: deliver owed notices through the platform,
    /// as `deliver_transfer_failures` does for chats.
    pub(crate) async fn deliver_feed_transfer_failures(&self, now: u64) {
        let Ok(due) = self.store().feed_failures_due(now as i64) else { return };
        for (n, hub_id, slug) in due {
            let host = self.host.clone();
            let copy = n.clone();
            let delivered = matches!(crate::rt::task::spawn_blocking(move || host.transfer_failed(&copy)).await, Ok(Ok(())));
            let _ = self.store().feed_failure_settled(&hub_id, &slug, &n, delivered, now as i64);
        }
    }
}

/// This device's copies of a feed file, in the preview's order: our own
/// post's original (or its private copy), then a finished download.
fn local_sources(f: &crate::store::FeedFileOfPost) -> Vec<String> {
    let own = if f.own { f.source.iter().chain(f.staged_path.iter()).cloned().collect() } else { vec![] };
    own.into_iter().chain(f.local_path.clone()).collect()
}

/// The SHA-256 of a saved file, read in pieces off the async threads.
#[cfg(not(target_arch = "wasm32"))]
async fn file_sha256(path: &std::path::Path) -> Result<String> {
    let path = path.to_path_buf();
    crate::rt::task::spawn_blocking(move || -> Result<String> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let mut f = std::fs::File::open(&path)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok(hex::encode(h.finalize()))
    })
    .await
    .map_err(|e| Error::Invalid(format!("checking the file stopped ({e})")))?
}
/// In a browser the file is read whole (Hubchat Web's files are bounded).
#[cfg(target_arch = "wasm32")]
async fn file_sha256(path: &std::path::Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(hex::encode(Sha256::digest(crate::rt::fs::read(path).await?)))
}

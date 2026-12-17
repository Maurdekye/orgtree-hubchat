//! Feeds' write calls on the wire (Mail hub 2.11.0, feature `feeds`; the
//! team's contract feeds-client-contract.md A1, A3, A5, A6 with
//! contract-clarifications.md, which wins). The read path's types are in
//! `crate::hub_feeds` (B1); this file holds what writes: send, and later the
//! files, reactions, removal, name and picture.
//!
//! **Retry keys (A1).** Every mutation carries `op`, made and stored by the
//! caller before the request goes out. Resending the same request value is
//! the retry: these functions never make a key and never retry by themselves.
//!
//! **Refusals (A7, K7).** A feed refusal is `{"code", "detail"}` with
//! `reason` on 409 and `rev` with reason `revision`. `FeedFail` tells a
//! refusal (the hub answered and applied nothing for this request) from an
//! answer that never came or says "later" (the request may have been
//! applied: resend the same).

use std::time::Duration;

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::hub::HubClient;
use crate::hub_feeds::parse_dec;
use crate::{Error, Identity};

/// A feed refusal as the hub says it (A7, K7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedFault {
    pub status: u16,
    /// `feed_conflict`, `feed_invalid`, ...; empty when the answer had none.
    pub code: String,
    /// 409 only: `hub`, `scope`, `revision`, `upload` or `operation`.
    pub reason: Option<String>,
    /// The hub's words (never written to the logs).
    pub detail: String,
}

impl FeedFault {
    /// 409 `operation`: this retry key was already used for a different
    /// request. A fault to show, never a reason for a new key (A1).
    pub fn is_operation(&self) -> bool {
        self.status == 409 && self.reason.as_deref() == Some("operation")
    }
}

/// Why a feed write did not come back with its answer.
#[derive(Debug)]
pub enum FeedFail {
    /// The hub refused: nothing was applied by this request.
    Refused(FeedFault),
    /// No answer, or one that means "later" (a timeout, 401 while the hub
    /// doesn't know us yet, a hub token to fix, 408, 429, 5xx): the request
    /// may have been applied. Resend the same request, with the same key.
    Later(Error),
}

impl std::fmt::Display for FeedFail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FeedFail::Refused(x) if x.detail.is_empty() => write!(f, "the hub refused it ({})", x.status),
            FeedFail::Refused(x) => write!(f, "{}", x.detail),
            FeedFail::Later(e) => write!(f, "{e}"),
        }
    }
}

/// An HTTP error answer as a `FeedFail`.
pub fn feed_fail(status: u16, text: &str) -> FeedFail {
    let v = serde_json::from_str::<serde_json::Value>(text).ok();
    let field = |k: &str| v.as_ref().and_then(|v| v.get(k)).and_then(|x| x.as_str()).map(str::to_owned);
    let code = field("code").unwrap_or_default();
    let detail = field("detail").unwrap_or_default();
    if status == 403 && code.starts_with("hub_token_") {
        return FeedFail::Later(Error::HubToken { code, detail });
    }
    if matches!(status, 401 | 408 | 429) || status >= 500 {
        return FeedFail::Later(Error::Hub { status, detail });
    }
    FeedFail::Refused(FeedFault { status, code, reason: field("reason"), detail })
}

/// `POST /api/feeds/send` (A3 Send; P1 `body_part`; model rev 4 `name`).
/// The hub's canonical arguments are the feed, the text, the body part, the
/// files, the reply, the create flag, the name and `return_unread`: a retry
/// sends this value again unchanged. Absent keys are omitted (K10); a flag
/// is sent only when true (K8). Hubchat never asks for `return_unread` and
/// ignores the unread count an answer carries (design 5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedSendRequest {
    pub hub_id: String,
    pub feed_id: String,
    pub op: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_part: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub create_if_missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The send receipt (A3). `unread` and the returned posts are not read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedSent {
    pub feed_id: String,
    pub post_id: String,
    #[serde(deserialize_with = "dec")]
    pub seq: u64,
    pub at: String,
    /// This post created the feed (a confirmed first post).
    #[serde(default)]
    pub created: bool,
    #[serde(default)]
    pub duplicate: bool,
}

fn dec<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<u64, D::Error> {
    let s = String::deserialize(d)?;
    parse_dec(&s).ok_or_else(|| serde::de::Error::custom("not a decimal string"))
}

/// `POST /api/feeds/files` (A5 Upload): one file for one feed, the raw
/// bytes as the body; its size and SHA-256 go in the query with its retry
/// key. `create_if_missing` stages it for a confirmed first post of a feed
/// that doesn't exist yet (it creates nothing). A retry sends the same query
/// and the same bytes. No `mime`: Hubchat names files as chats do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedUploadRequest {
    pub hub_id: String,
    pub feed_id: String,
    pub op: String,
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    pub create_if_missing: bool,
}

impl FeedUploadRequest {
    /// The query, in a fixed order; a flag only when true (K8).
    pub fn query(&self) -> Vec<(&'static str, String)> {
        let mut q = vec![
            ("hub_id", self.hub_id.clone()),
            ("feed_id", self.feed_id.clone()),
            ("op", self.op.clone()),
            ("name", self.name.clone()),
            ("bytes", self.bytes.to_string()),
            ("sha256", self.sha256.clone()),
        ];
        if self.create_if_missing {
            q.push(("create_if_missing", "true".into()));
        }
        q
    }
}

/// The upload receipt (A5): the staged file, private to us until a post
/// carries it, and when the hub drops it unattached.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedUploaded {
    pub file: crate::hub_feeds::HubFeedFile,
    pub expires_at: String,
    #[serde(default)]
    pub duplicate: bool,
}

/// What an upload sends: a file read from its start, or bytes in memory (a
/// long post's text).
pub enum FeedUploadBody {
    File(crate::rt::fs::File),
    Bytes(Vec<u8>),
}

/// An upload has no total time limit (the hub takes files up to 1 GiB by
/// default, on any line): it fails only when the hub took no data and gave no
/// answer for this long, as the client crate's (`UPLOAD_TIMEOUT`).
pub const UPLOAD_IDLE: Duration = Duration::from_secs(120);

/// Wait for `fut` while `last` (the time a chunk was last handed to the
/// connection) moves; fail once nothing moved and no answer came for `idle`.
async fn idle_bounded<T>(
    fut: impl std::future::Future<Output = reqwest::Result<T>>,
    last: &std::sync::Mutex<crate::rt::Instant>,
    idle: Duration,
) -> crate::Result<T> {
    futures_util::pin_mut!(fut);
    let tick = (idle / 4).max(Duration::from_millis(50));
    loop {
        if let Ok(out) = crate::rt::time::timeout(tick, &mut fut).await {
            return Ok(out?);
        }
        let quiet = last.lock().map(|t| t.elapsed()).unwrap_or_default();
        if quiet >= idle {
            return Err(Error::Unreachable(format!("the hub took no data and gave no answer for {} s", idle.as_secs())));
        }
    }
}

impl HubClient {
    /// Upload one file for a feed (A5). The caller stored `req.op` first and
    /// hashed what it passes; a file is read from its start.
    pub async fn feed_upload(
        &self,
        me: &Identity,
        req: &FeedUploadRequest,
        source: FeedUploadBody,
        progress: Option<crate::hub::Progress>,
        cancel: crate::hub::CancelFlag,
    ) -> std::result::Result<FeedUploaded, FeedFail> {
        self.feed_upload_idle(me, req, source, progress, cancel, UPLOAD_IDLE).await
    }

    /// `feed_upload` with its idle bound given (tests use a short one).
    pub(crate) async fn feed_upload_idle(
        &self,
        me: &Identity,
        req: &FeedUploadRequest,
        source: FeedUploadBody,
        progress: Option<crate::hub::Progress>,
        cancel: crate::hub::CancelFlag,
        idle: Duration,
    ) -> std::result::Result<FeedUploaded, FeedFail> {
        use futures_util::StreamExt;
        let path = "/api/feeds/files";
        let wire = crate::diag::Wire::start(self.address().as_str(), "POST", path);
        let total = req.bytes;
        let stop = cancel.clone();
        let sent = self
            .session_work(stop.run(async move {
                let mut done = 0u64;
                // when a chunk was last handed to the connection
                let last = std::sync::Arc::new(std::sync::Mutex::new(crate::rt::Instant::now()));
                let noted = last.clone();
                let body = match source {
                    FeedUploadBody::Bytes(b) => {
                        if let Some(p) = &progress {
                            p(b.len() as u64, total);
                        }
                        // in chunks, so that the idle bound sees it go
                        let chunks: Vec<std::io::Result<bytes::Bytes>> =
                            b.chunks(256 * 1024).map(|c| Ok(bytes::Bytes::copy_from_slice(c))).collect();
                        let stream = futures_util::stream::iter(chunks).inspect(move |_| {
                            if let Ok(mut t) = noted.lock() {
                                *t = crate::rt::Instant::now();
                            }
                        });
                        crate::hub::stream_body(stream).await?
                    }
                    FeedUploadBody::File(file) => {
                        let stream = tokio_util::io::ReaderStream::with_capacity(file, 256 * 1024).map(move |chunk| {
                            if cancel.is_cancelled() {
                                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
                            }
                            if let Ok(c) = &chunk {
                                done += c.len() as u64;
                                if let Ok(mut t) = noted.lock() {
                                    *t = crate::rt::Instant::now();
                                }
                                if let Some(p) = &progress {
                                    p(done, total);
                                }
                            }
                            chunk
                        });
                        crate::hub::stream_body(stream).await?
                    }
                };
                let mut url = url::Url::parse(&self.address().join(path)).map_err(|e| Error::Invalid(e.to_string()))?;
                url.query_pairs_mut().extend_pairs(req.query());
                let send = self
                    .apply_hub_token(
                        self.http
                            .post(url)
                            .header("X-Org-Auth", me.auth_header())
                            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                            .header(reqwest::header::CONTENT_LENGTH, total)
                            .body(body),
                    )
                    .send();
                let resp = idle_bounded(send, &last, idle).await?;
                let status = resp.status().as_u16();
                let text = resp.text().await?;
                Ok((status, text))
            }))
            .await;
        let (status, text) = match sent {
            Ok(x) => x,
            Err(e) => {
                wire.failed(&e);
                return Err(FeedFail::Later(e));
            }
        };
        if !(200..300).contains(&status) {
            wire.status(status);
            return Err(feed_fail(status, &text));
        }
        let answer = serde_json::from_str::<FeedUploaded>(&text)
            .map_err(|e| Error::Invalid(format!("the hub's answer doesn't read: {e}")))
            .and_then(|u| {
                if u.file.bytes != req.bytes || u.file.sha256.as_deref().is_some_and(|h| h != req.sha256) {
                    Err(Error::Invalid("the hub's upload receipt names other bytes".into()))
                } else {
                    Ok(u)
                }
            });
        wire.answered(status, &answer);
        answer.map_err(FeedFail::Later)
    }

    /// A feed write as JSON: the answer, or why it isn't here.
    pub(crate) async fn feed_post<B: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        me: &Identity,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> std::result::Result<R, FeedFail> {
        let wire = crate::diag::Wire::start(self.address().as_str(), "POST", path);
        let sent = self
            .session_work(async {
                let resp = self
                    .apply_hub_token(
                        self.http
                            .post(self.address().join(path))
                            .header("X-Org-Auth", me.auth_header())
                            .json(body)
                            .timeout(timeout),
                    )
                    .send()
                    .await?;
                let status = resp.status().as_u16();
                let text = resp.text().await?;
                Ok((status, text))
            })
            .await;
        let (status, text) = match sent {
            Ok(x) => x,
            Err(e) => {
                wire.failed(&e);
                return Err(FeedFail::Later(e));
            }
        };
        if !(200..300).contains(&status) {
            wire.status(status);
            return Err(feed_fail(status, &text));
        }
        let answer = serde_json::from_str::<R>(&text).map_err(|e| Error::Invalid(format!("the hub's answer doesn't read: {e}")));
        wire.answered(status, &answer);
        // an answer that doesn't read may still say the post went: resend the same
        answer.map_err(FeedFail::Later)
    }
    /// Send a post (A3). The caller stored `req.op` before this call.
    pub async fn feed_send(&self, me: &Identity, req: &FeedSendRequest) -> std::result::Result<FeedSent, FeedFail> {
        self.feed_post(me, "/api/feeds/send", req, Duration::from_secs(60)).await
    }

    /// Withdraw an own post (A5 Withdraw).
    pub async fn feed_remove(&self, me: &Identity, req: &FeedRemoveRequest) -> std::result::Result<FeedRemoved, FeedFail> {
        self.feed_post(me, "/api/feeds/remove", req, Duration::from_secs(30)).await
    }

    /// Add or remove a reaction (A5 Reaction).
    pub async fn feed_react(&self, me: &Identity, req: &FeedReactRequest) -> std::result::Result<FeedReacted, FeedFail> {
        self.feed_post(me, "/api/feeds/reactions", req, Duration::from_secs(30)).await
    }

    /// Set or clear the display name (A3 Name; K10: null clears).
    pub async fn feed_set_name(&self, me: &Identity, req: &FeedNameRequest) -> std::result::Result<FeedNamed, FeedFail> {
        self.feed_post(me, "/api/feeds/name", req, Duration::from_secs(30)).await
    }

    /// Set or clear the picture (A5 Picture write; K10: null clears; K29).
    pub async fn feed_set_picture(&self, me: &Identity, req: &FeedPictureWrite) -> std::result::Result<FeedPictureChanged, FeedFail> {
        self.feed_post(me, "/api/feeds/picture", req, Duration::from_secs(60)).await
    }

    /// Read the picture (A5 Picture read; K29). Marks nothing read. Bounded
    /// as every picture is (`hub_pictures.rs`): no redirect followed, the
    /// whole request within `PICTURE_WHOLE`, the answer at most
    /// `MAX_WIRE_BYTES`, a refusal's text at most 4 KiB.
    pub async fn feed_picture(&self, me: &Identity, hub_id: &str, feed_id: &str) -> std::result::Result<FeedPicture, FeedFail> {
        use futures_util::StreamExt;
        let path = "/api/feeds/picture";
        let wire = crate::diag::Wire::start(self.address().as_str(), "GET", path);
        let sent = self
            .session_work(async {
                let mut url = url::Url::parse(&self.address().join(path)).map_err(|e| Error::Invalid(e.to_string()))?;
                url.query_pairs_mut().extend_pairs([("hub_id", hub_id), ("feed_id", feed_id)]);
                let asked = url.to_string();
                let resp = self
                    .apply_hub_token(
                        crate::hub::picture_http().get(url).header("X-Org-Auth", me.auth_header()).timeout(crate::hub::PICTURE_WHOLE),
                    )
                    .send()
                    .await?;
                if crate::hub::picture_redirected(&resp, &asked) {
                    return Err(crate::hub::picture_refused());
                }
                let status = resp.status().as_u16();
                if !(200..300).contains(&status) {
                    let mut body = Vec::new();
                    let mut stream = resp.bytes_stream();
                    while let Some(Ok(chunk)) = stream.next().await {
                        let take = chunk.len().min(4096usize.saturating_sub(body.len()));
                        body.extend_from_slice(&chunk[..take]);
                        if body.len() >= 4096 {
                            break;
                        }
                    }
                    return Ok((status, String::from_utf8_lossy(&body).into_owned()));
                }
                let body = crate::hub::read_picture_wire(resp, "Feed picture request failed").await?;
                Ok((status, String::from_utf8(body).map_err(|_| Error::Invalid("Invalid picture response".into()))?))
            })
            .await;
        let (status, text) = match sent {
            Ok(x) => x,
            Err(e) => {
                wire.failed(&e);
                return Err(FeedFail::Later(e));
            }
        };
        if !(200..300).contains(&status) {
            wire.status(status);
            return Err(feed_fail(status, &text));
        }
        let answer = serde_json::from_str::<FeedPicture>(&text).map_err(|e| Error::Invalid(format!("the hub's answer doesn't read: {e}")));
        wire.answered(status, &answer);
        answer.map_err(FeedFail::Later)
    }
}

/// `POST /api/feeds/remove` (A5): only the author removes a post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedRemoveRequest {
    pub hub_id: String,
    pub feed_id: String,
    pub post_id: String,
    pub op: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedRemoved {
    pub post_id: String,
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub duplicate: bool,
}

/// `POST /api/feeds/reactions` (A5): `action` is `add` or `remove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedReactRequest {
    pub hub_id: String,
    pub feed_id: String,
    pub post_id: String,
    pub action: String,
    pub emoji: String,
    pub op: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedReacted {
    pub post_id: String,
    #[serde(default)]
    pub changed: bool,
    /// The post's reactions as the hub sees them for us now; may be absent (K10).
    #[serde(default)]
    pub reactions: Option<Vec<crate::hub_feeds::HubFeedReaction>>,
    #[serde(default)]
    pub duplicate: bool,
}

/// `POST /api/feeds/name` (A3): `name` is always sent; null clears (K10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedNameRequest {
    pub hub_id: String,
    pub feed_id: String,
    pub name: Option<String>,
    pub op: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedNamed {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
    pub at: String,
    #[serde(default)]
    pub duplicate: bool,
}

/// `POST /api/feeds/picture` (A5): `data` (standard base64 PNG) is always
/// sent; null clears (K10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedPictureWrite {
    pub hub_id: String,
    pub feed_id: String,
    pub data: Option<String>,
    pub op: String,
}

/// A picture write's receipt: every set and every clear has a revision (K29).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedPictureChanged {
    #[serde(default)]
    pub revision: Option<String>,
    pub at: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub duplicate: bool,
}

/// A feed's picture (A2, K29): null `revision` only for a feed that never
/// had one; after a clear `data` and `sha256` are null; a filtered setter's
/// is masked (`data`, `sha256`, `by` null) with `revision` and `at` kept.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedPicture {
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default, deserialize_with = "dec_or_zero")]
    pub bytes: u64,
    #[serde(default)]
    pub data: Option<String>,
}

fn dec_or_zero<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<u64, D::Error> {
    match Option::<String>::deserialize(d)? {
        None => Ok(0),
        Some(s) => parse_dec(&s).ok_or_else(|| serde::de::Error::custom("not a decimal string")),
    }
}

impl HubClient {
}

/// A silent connection ends a download or a long text after this long
/// without a byte (team note 2026-12-17: never wait forever, never a fixed
/// total limit on a whole file).
pub const FEED_IDLE: Duration = Duration::from_secs(60);

/// The largest long text `feedBody` holds in memory.
pub const FEED_BODY_MAX: u64 = 256 * 1024 * 1024;

/// `GET /api/feeds/files/{id}` (A5 Download): a file of a live post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedDownloadRequest {
    pub hub_id: String,
    pub feed_id: String,
    pub post_id: String,
    pub file_id: String,
}

/// What a download's headers said: the whole file's size and digest. The
/// caller checks the digest of what it saved before the final rename (A5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedDownloaded {
    pub size: u64,
    pub sha256: String,
}

fn header_str(resp: &reqwest::Response, name: &str) -> Option<String> {
    resp.headers().get(name)?.to_str().ok().map(str::to_owned)
}

fn bad_answer(what: &str) -> FeedFail {
    FeedFail::Later(Error::Invalid(format!("the hub's download answer is inconsistent ({what})")))
}

/// The size and digest headers (A5), both required.
fn size_and_digest(resp: &reqwest::Response) -> std::result::Result<(u64, String), FeedFail> {
    let size = header_str(resp, "x-feed-file-size").and_then(|s| parse_dec(&s)).ok_or_else(|| bad_answer("size"))?;
    let sha = header_str(resp, "x-feed-file-sha256")
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .ok_or_else(|| bad_answer("digest"))?;
    Ok((size, sha))
}

fn content_range_start(resp: &reqwest::Response, total: u64) -> Option<u64> {
    let v = header_str(resp, "content-range")?;
    let (span, size) = v.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let (first, last, size) = (first.parse::<u64>().ok()?, last.parse::<u64>().ok()?, size.parse::<u64>().ok()?);
    (size == total && last + 1 == total && first <= last).then_some(first)
}

impl HubClient {
    /// Download a feed file into `partial`, resuming from `confirmed` bytes
    /// already saved there with a `Range` request (A5). `save` records each
    /// new durable length after flush and sync; a download that restarts from
    /// zero records 0 first. Each piece must come within `FEED_IDLE`.
    #[allow(clippy::too_many_arguments)]
    pub async fn feed_download(
        &self,
        me: &Identity,
        req: &FeedDownloadRequest,
        partial: &std::path::Path,
        total: u64,
        confirmed: u64,
        save: &(dyn Fn(u64) -> crate::Result<()> + Send + Sync),
        progress: Option<crate::hub::Progress>,
        cancel: crate::hub::CancelFlag,
    ) -> std::result::Result<FeedDownloaded, FeedFail> {
        self.feed_download_idle(me, req, partial, total, confirmed, save, progress, cancel, FEED_IDLE).await
    }

    /// `feed_download` with its idle bound given (tests use a short one).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn feed_download_idle(
        &self,
        me: &Identity,
        req: &FeedDownloadRequest,
        partial: &std::path::Path,
        total: u64,
        confirmed: u64,
        save: &(dyn Fn(u64) -> crate::Result<()> + Send + Sync),
        progress: Option<crate::hub::Progress>,
        cancel: crate::hub::CancelFlag,
        idle: Duration,
    ) -> std::result::Result<FeedDownloaded, FeedFail> {
        use futures_util::StreamExt;
        use tokio::io::{AsyncSeekExt, AsyncWriteExt};
        let id: String = url::form_urlencoded::byte_serialize(req.file_id.as_bytes()).collect();
        let path = format!("/api/feeds/files/{id}");
        let wire = crate::diag::Wire::start(self.address().as_str(), "GET", &path);
        let have = crate::rt::fs::metadata(partial).await.map(|m| m.len()).unwrap_or(0);
        let confirmed = if confirmed > total || have < confirmed { 0 } else { confirmed };
        // the last byte again rather than a range past the end (a 416 forever)
        let offset = if total > 0 && confirmed == total { total - 1 } else { confirmed };
        let stop = cancel.clone();
        let r: std::result::Result<FeedDownloaded, FeedFail> = self
            .session_work(stop.run(async {
                let mut url = url::Url::parse(&self.address().join(&path)).map_err(|e| Error::Invalid(e.to_string()))?;
                url.query_pairs_mut().extend_pairs([("hub_id", &req.hub_id), ("feed_id", &req.feed_id), ("post_id", &req.post_id)]);
                let mut get = self.apply_hub_token(self.http.get(url).header("X-Org-Auth", me.auth_header()));
                if offset > 0 {
                    get = get.header("Range", format!("bytes={offset}-"));
                }
                let resp = match crate::rt::time::timeout(idle, get.send()).await {
                    Ok(r) => r?,
                    Err(_) => return Ok(Err(FeedFail::Later(Error::Unreachable("the hub went silent".into())))),
                };
                let status = resp.status().as_u16();
                if status == 416 {
                    save(0)?;
                    return Ok(Err(FeedFail::Later(Error::Unreachable("the download's range is gone; it starts again".into()))));
                }
                if !(200..300).contains(&status) {
                    let text = resp.text().await.unwrap_or_default();
                    return Ok(Err(feed_fail(status, &text)));
                }
                let (size, sha) = match size_and_digest(&resp) {
                    Ok(x) => x,
                    Err(f) => return Ok(Err(f)),
                };
                if size != total {
                    return Ok(Err(FeedFail::Refused(FeedFault {
                        status: 200,
                        code: String::new(),
                        reason: None,
                        detail: "The file on the hub isn't the one this post named.".into(),
                    })));
                }
                let start = match status {
                    206 if offset > 0 => match content_range_start(&resp, total) {
                        Some(s) if s == offset => s,
                        _ => return Ok(Err(bad_answer("range"))),
                    },
                    200 => 0,
                    _ => return Ok(Err(bad_answer("status"))),
                };
                if resp.content_length().is_some_and(|n| n != total - start) {
                    return Ok(Err(bad_answer("length")));
                }
                save(start)?;
                let mut out = crate::rt::fs::OpenOptions::new().create(true).truncate(false).write(true).open(partial).await?;
                out.set_len(start).await?;
                out.seek(std::io::SeekFrom::Start(start)).await?;
                let mut done = start;
                let mut saved = start;
                let mut body = resp.bytes_stream();
                loop {
                    let next = match crate::rt::time::timeout(idle, body.next()).await {
                        Ok(n) => n,
                        Err(_) => {
                            out.flush().await?;
                            out.sync_data().await?;
                            save(done)?;
                            return Ok(Err(FeedFail::Later(Error::Unreachable("the hub went silent".into()))));
                        }
                    };
                    let Some(chunk) = next else { break };
                    let chunk = chunk.map_err(|e| Error::Unreachable(e.to_string()))?;
                    if chunk.len() as u64 > total - done {
                        return Ok(Err(bad_answer("too long")));
                    }
                    out.write_all(&chunk).await?;
                    done += chunk.len() as u64;
                    if let Some(p) = &progress {
                        p(done, total);
                    }
                    if done - saved >= 8 * 1024 * 1024 {
                        out.flush().await?;
                        out.sync_data().await?;
                        save(done)?;
                        saved = done;
                    }
                }
                out.flush().await?;
                out.sync_data().await?;
                save(done)?;
                if done != total {
                    return Ok(Err(FeedFail::Later(Error::Unreachable("the download ended before all bytes arrived".into()))));
                }
                Ok(Ok(FeedDownloaded { size, sha256: sha }))
            }))
            .await
            .unwrap_or_else(|e| Err(FeedFail::Later(e)));
        match &r {
            Ok(_) => wire.status(200),
            Err(FeedFail::Refused(f)) => wire.status(f.status),
            Err(FeedFail::Later(e)) => wire.failed(e),
        }
        r
    }

    /// The whole text of a long post (P1: `GET /api/feeds/body`), checked
    /// against its digest and decoded once assembled (a byte range may cut a
    /// character in two). Marks nothing read.
    pub async fn feed_body(&self, me: &Identity, hub_id: &str, feed_id: &str, post_id: &str) -> std::result::Result<String, FeedFail> {
        use futures_util::StreamExt;
        let path = "/api/feeds/body";
        let wire = crate::diag::Wire::start(self.address().as_str(), "GET", path);
        let r: std::result::Result<String, FeedFail> = self
            .session_work(async {
                let mut url = url::Url::parse(&self.address().join(path)).map_err(|e| Error::Invalid(e.to_string()))?;
                url.query_pairs_mut().extend_pairs([("hub_id", hub_id), ("feed_id", feed_id), ("post_id", post_id)]);
                let get = self.apply_hub_token(self.http.get(url).header("X-Org-Auth", me.auth_header()));
                let resp = match crate::rt::time::timeout(FEED_IDLE, get.send()).await {
                    Ok(r) => r?,
                    Err(_) => return Ok(Err(FeedFail::Later(Error::Unreachable("the hub went silent".into())))),
                };
                let status = resp.status().as_u16();
                if !(200..300).contains(&status) {
                    let text = resp.text().await.unwrap_or_default();
                    return Ok(Err(feed_fail(status, &text)));
                }
                let (size, sha) = match size_and_digest(&resp) {
                    Ok(x) => x,
                    Err(f) => return Ok(Err(f)),
                };
                if size > FEED_BODY_MAX {
                    return Ok(Err(bad_answer("size")));
                }
                let mut all = Vec::with_capacity(size as usize);
                let mut body = resp.bytes_stream();
                loop {
                    let next = match crate::rt::time::timeout(FEED_IDLE, body.next()).await {
                        Ok(n) => n,
                        Err(_) => return Ok(Err(FeedFail::Later(Error::Unreachable("the hub went silent".into())))),
                    };
                    let Some(chunk) = next else { break };
                    let chunk = chunk.map_err(|e| Error::Unreachable(e.to_string()))?;
                    if (all.len() + chunk.len()) as u64 > size {
                        return Ok(Err(bad_answer("too long")));
                    }
                    all.extend_from_slice(&chunk);
                }
                if all.len() as u64 != size {
                    return Ok(Err(FeedFail::Later(Error::Unreachable("the text ended before all of it arrived".into()))));
                }
                {
                    use sha2::{Digest, Sha256};
                    if hex::encode(Sha256::digest(&all)) != sha {
                        return Ok(Err(bad_answer("digest")));
                    }
                }
                match String::from_utf8(all) {
                    Ok(t) => Ok(Ok(t)),
                    Err(_) => Ok(Err(bad_answer("not UTF-8"))),
                }
            })
            .await
            .unwrap_or_else(|e| Err(FeedFail::Later(e)));
        match &r {
            Ok(_) => wire.status(200),
            Err(FeedFail::Refused(f)) => wire.status(f.status),
            Err(FeedFail::Later(e)) => wire.failed(e),
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_omits_what_it_doesnt_say_and_a_flag_that_is_false() {
        let r = FeedSendRequest {
            hub_id: "h".into(),
            feed_id: "build".into(),
            op: "m1".into(),
            body: "Ready".into(),
            body_part: None,
            files: vec![],
            reply_to: Some("p8".into()),
            create_if_missing: false,
            name: None,
        };
        assert_eq!(serde_json::to_value(&r).unwrap(), serde_json::json!({"hub_id": "h", "feed_id": "build", "op": "m1", "body": "Ready", "reply_to": "p8"}));
        let first = FeedSendRequest { create_if_missing: true, name: Some("Build updates".into()), reply_to: None, ..r };
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            serde_json::json!({"hub_id": "h", "feed_id": "build", "op": "m1", "body": "Ready", "create_if_missing": true, "name": "Build updates"})
        );
    }

    #[test]
    fn a_receipt_reads_as_the_hub_writes_it() {
        let s: FeedSent = serde_json::from_value(serde_json::json!({
            "feed_id": "build", "post_id": "p9", "seq": "9", "at": "2026-12-17T11:10:00Z", "created": false, "duplicate": false, "unread": 3
        }))
        .unwrap();
        assert_eq!((s.post_id.as_str(), s.seq, s.created), ("p9", 9, false));
        assert!(serde_json::from_value::<FeedSent>(serde_json::json!({"feed_id": "b", "post_id": "p", "seq": 9, "at": "t"})).is_err());
    }

    #[test]
    fn an_upload_query_says_size_and_digest_and_a_flag_only_when_true() {
        let mut r = FeedUploadRequest {
            hub_id: "h".into(),
            feed_id: "build".into(),
            op: "u1".into(),
            name: "plan.pdf".into(),
            bytes: 1040,
            sha256: "ab".repeat(32),
            create_if_missing: false,
        };
        let keys: Vec<&str> = r.query().iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, ["hub_id", "feed_id", "op", "name", "bytes", "sha256"]);
        assert_eq!(r.query()[4].1, "1040");
        r.create_if_missing = true;
        assert_eq!(r.query().last().unwrap(), &("create_if_missing", "true".to_string()));
    }

    #[test]
    fn a_clear_sends_an_explicit_null() {
        let n = FeedNameRequest { hub_id: "h".into(), feed_id: "build".into(), name: None, op: "n1".into() };
        assert_eq!(serde_json::to_value(&n).unwrap(), serde_json::json!({"hub_id": "h", "feed_id": "build", "name": null, "op": "n1"}));
        let p = FeedPictureWrite { hub_id: "h".into(), feed_id: "build".into(), data: None, op: "i1".into() };
        assert_eq!(serde_json::to_value(&p).unwrap(), serde_json::json!({"hub_id": "h", "feed_id": "build", "data": null, "op": "i1"}));
    }

    #[test]
    fn a_picture_reads_as_the_hub_writes_it() {
        let never: FeedPicture = serde_json::from_value(serde_json::json!({
            "revision": null, "by": null, "at": null, "sha256": null, "width": 0, "height": 0, "bytes": "0", "data": null
        }))
        .unwrap();
        assert_eq!((never.revision, never.bytes), (None, 0));
        let cleared: FeedPicture = serde_json::from_value(serde_json::json!({
            "revision": "00000000000000000002-1234567890abcdef1234567890abcdef", "by": "team.123abc", "at": "2026-12-17T11:30:00Z",
            "sha256": null, "width": 0, "height": 0, "bytes": "0", "data": null
        }))
        .unwrap();
        assert!(cleared.revision.is_some() && cleared.data.is_none() && cleared.by.is_some(), "K29 as corrected: a clear keeps its setter");
        let r: FeedReacted = serde_json::from_value(serde_json::json!({"post_id": "p9", "changed": true, "duplicate": false})).unwrap();
        assert_eq!(r.reactions, None, "reactions may be omitted (K10)");
    }

    #[test]
    fn refusals_and_laters() {
        let op = feed_fail(409, r#"{"code":"feed_conflict","reason":"operation","detail":"this op was already used for a different request"}"#);
        assert!(matches!(&op, FeedFail::Refused(f) if f.is_operation()));
        let rev = feed_fail(409, r#"{"code":"feed_conflict","reason":"revision","rev":"6","detail":"x"}"#);
        assert!(matches!(&rev, FeedFail::Refused(f) if !f.is_operation() && f.reason.as_deref() == Some("revision")));
        assert!(matches!(feed_fail(422, r#"{"code":"feed_invalid","detail":"x"}"#), FeedFail::Refused(_)));
        assert!(matches!(feed_fail(410, "not json"), FeedFail::Refused(FeedFault { status: 410, .. })));
        for s in [401, 408, 429, 500, 502, 503] {
            assert!(matches!(feed_fail(s, "{}"), FeedFail::Later(_)), "{s}");
        }
        assert!(matches!(feed_fail(403, r#"{"code":"hub_token_expired","detail":"x"}"#), FeedFail::Later(Error::HubToken { .. })));
        assert!(matches!(feed_fail(403, r#"{"code":"feed_forbidden","detail":"x"}"#), FeedFail::Refused(_)));
    }
}

//! Threads on the wire (Mail hub 2.7.0, feature `threads`; the hub repo's
//! docs/v2-additions.md, "Threads"). A thread is a named side conversation
//! with one contact on one hub; mail that names none is the main
//! conversation. Used only with a hub that lists the feature.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;

use crate::hub::{HubClient, Outgoing, SendResult};
use crate::hub_v2::{Before, HistoryPage, SyncedMessage};
use crate::{Error, Identity, Result};

/// The hub feature.
pub const FEATURE: &str = "threads";
/// The hub feature for thread pictures (Mail hub 2.8.0+).
pub const FEATURE_PICTURES: &str = "thread_pictures";

/// A thread as a hub tells it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HubThread {
    /// The hub's id of this thread: a name used again later is another id.
    pub id: String,
    /// The other side's address.
    pub with: String,
    /// Scoped peer identity token on this hub (address turnover guard).
    #[serde(default)]
    pub peer_owner: Option<String>,
    /// Its name.
    pub thread: String,
    /// `open` or `closed`.
    pub state: String,
    #[serde(default)]
    pub rev: i64,
    #[serde(default)]
    pub created_by: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub state_by: Option<String>,
    #[serde(default)]
    pub state_at: Option<String>,
    /// When the other side was last active in this thread (Mail hub 2.8.0,
    /// feature `client_kinds`; absent on older hubs or under lockdown).
    #[serde(default)]
    pub active_at: Option<String>,
    /// Thread picture metadata (Mail hub 2.8.0+, feature `thread_pictures`).
    #[serde(default)]
    pub picture: Option<crate::pictures::PictureMeta>,
}

/// Verified answer from `GET` or `POST /api/threads/picture`.
#[derive(Debug, Clone)]
pub struct ThreadPictureAnswer {
    pub id: String,
    pub with: String,
    pub peer_owner: String,
    pub thread: String,
    pub picture: Option<crate::pictures::PictureRecord>,
    pub thread_row: Option<HubThread>,
}

impl HubThread {
    pub fn open(&self) -> bool {
        self.state != "closed"
    }
}

/// One entry of thread news: a thread as it is now, or one the hub removed.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadChange {
    Is(HubThread),
    Gone { id: String, with: String, thread: String },
}

impl<'de> Deserialize<'de> for ThreadChange {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        if v.get("gone").and_then(|g| g.as_bool()) == Some(true) {
            let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
            return Ok(ThreadChange::Gone { id: text("id"), with: text("with"), thread: text("thread") });
        }
        serde_json::from_value(v).map(ThreadChange::Is).map_err(serde::de::Error::custom)
    }
}

/// A sync answer's `threads`: what changed since the cursor we sent.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ThreadNews {
    pub cursor: String,
    #[serde(default, deserialize_with = "known_changes")]
    pub changes: Vec<ThreadChange>,
    #[serde(default)]
    pub more: bool,
    /// Our cursor was not from this hub's news: this is everything, anew.
    #[serde(default)]
    pub reset: bool,
}

/// An entry this client cannot read is left out, like a change type it
/// does not know.
fn known_changes<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<ThreadChange>, D::Error> {
    let raw = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(raw.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// A sync answer's `thread_active` (Mail hub 2.8.0, feature `client_kinds`):
/// contact address -> thread names where that peer is active now.
pub type ThreadActiveMap = BTreeMap<String, Vec<String>>;

/// One row of `GET /api/threads`: the thread, how many of its messages we
/// have not read, its newest message, and whether the peer is active in it now.
#[derive(Debug, Clone, Deserialize)]
pub struct ListedThread {
    #[serde(flatten)]
    pub thread: HubThread,
    #[serde(default)]
    pub unread: i64,
    #[serde(default)]
    pub last: Option<SyncedMessage>,
    #[serde(default)]
    pub active: bool,
}

/// Which of a pair's mail a history page, the chat list or a delete takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scope<'a> {
    /// All of it, as a hub without threads has it.
    Pair,
    /// The main conversation only.
    Main,
    /// One thread.
    Thread(&'a str),
}

impl Scope<'_> {
    /// The query a request adds for it ("" for the whole pair).
    fn query(&self) -> String {
        match self {
            Scope::Pair => String::new(),
            Scope::Main => "&main=1".into(),
            Scope::Thread(t) => format!("&thread={}", urlencode(t)),
        }
    }
}

/// How a thread request ended when the hub did not simply do it.
#[derive(Debug)]
pub enum Refused {
    /// Create: that name already exists with this contact; the hub's copy.
    Exists(Box<HubThread>),
    /// Create: hit the hub's rate limit (HTTP 429); wait `retry_after_secs` before retrying.
    RateLimited { retry_after_secs: u64, detail: String },
    /// Anything else.
    Other(Error),
}

impl From<Error> for Refused {
    fn from(e: Error) -> Self {
        Refused::Other(e)
    }
}

impl HubClient {
    async fn thread_post(&self, me: &Identity, path: &str, body: &serde_json::Value) -> std::result::Result<HubThread, Refused> {
        #[derive(Deserialize)]
        struct R {
            thread: HubThread,
        }
        let r: Result<(u16, Option<u64>, String)> = self
            .session_work(async {
                let wire = crate::diag::Wire::start(self.address().as_str(), "POST", path);
                let resp = match self
                    .apply_hub_token(
                        self.http
                            .post(self.address().join(path))
                            .header("X-Org-Auth", me.auth_header())
                            .json(body)
                            .timeout(Duration::from_secs(20)),
                    )
                    .send()
                    .await
                {
                    Ok(resp) => resp,
                    Err(e) => {
                        let e = Error::from(e);
                        wire.failed(&e);
                        return Err(e);
                    }
                };
                let status = resp.status().as_u16();
                let retry_hdr = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok());
                wire.status(status);
                Ok((status, retry_hdr, resp.text().await.unwrap_or_default()))
            })
            .await;
        let (status, retry_hdr, text) = r?;
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if (200..300).contains(&status) {
            return serde_json::from_value::<R>(v).map(|r| r.thread).map_err(|e| Refused::Other(Error::NotAHub(e.to_string())));
        }
        // a name that exists comes back with the thread it names
        if status == 409 {
            if let Some(t) = v.get("thread").cloned().and_then(|t| serde_json::from_value::<HubThread>(t).ok()) {
                return Err(Refused::Exists(Box::new(t)));
            }
        }
        let detail = v.get("detail").map(|d| d.as_str().map(str::to_owned).unwrap_or_else(|| d.to_string())).unwrap_or_else(|| text.clone());
        if status == 429 {
            let retry_after_secs = retry_hdr
                .or_else(|| v.get("retry_after").and_then(|x| x.as_u64()))
                .unwrap_or(10)
                .clamp(1, 300);
            return Err(Refused::RateLimited { retry_after_secs, detail });
        }
        Err(Refused::Other(crate::hub::parse_hub_error(status, text)))
    }

    /// Make an open, empty thread with `with`. `op` makes a repeat of the
    /// same request safe (the hub answers with the thread it already made).
    pub async fn create_thread(&self, me: &Identity, with: &str, thread: &str, op: &str, age_ms: Option<i64>) -> std::result::Result<HubThread, Refused> {
        let mut body = serde_json::json!({ "with": with, "thread": thread, "op": op });
        // a copy of a thread another hub has: how old its newest state is
        if let Some(age) = age_ms {
            body["age_ms"] = age.into();
        }
        self.thread_post(me, "/api/threads", &body).await
    }

    /// Close or reopen a thread, for both sides. Asking for the state it
    /// already has changes nothing and is no error. `if_rev`: the revision
    /// the choice was made at; the hub applies the change only to that
    /// revision and otherwise answers with the thread as it is now, which
    /// comes back here unchanged (the caller sees that its state is not the
    /// one it asked for).
    pub async fn set_thread_state(&self, me: &Identity, with: &str, thread: &str, open: bool, if_rev: Option<i64>, thread_ref: Option<&str>, age_ms: Option<i64>) -> Result<HubThread> {
        let mut body = serde_json::json!({ "with": with, "thread": thread, "state": if open { "open" } else { "closed" } });
        if let Some(rev) = if_rev {
            body["if_rev"] = rev.into();
        }
        // how long ago the person decided: hubs with multi-hub delivery order by that, not by `if_rev`
        if let Some(age) = age_ms {
            body["age_ms"] = age.into();
        }
        // the id of the thread the choice was made about: a thread made later under the same name starts at
        // the same revision, and is another thread (the hub refuses it as unknown, 422)
        if let Some(id) = thread_ref {
            body["thread_ref"] = id.into();
        }
        match self.thread_post(me, "/api/threads/state", &body).await {
            Ok(t) => Ok(t),
            Err(Refused::Exists(t)) => Ok(*t),
            Err(Refused::RateLimited { detail, .. }) => Err(Error::Hub { status: 429, detail }),
            Err(Refused::Other(e)) => Err(e),
        }
    }

    /// One page of our threads on this hub, open and closed, by contact
    /// then name, with each one's unread count and newest message; the
    /// cursor for the next page (None at the end).
    pub async fn threads(&self, me: &Identity, after: Option<&str>, limit: u32) -> Result<(Vec<ListedThread>, Option<String>)> {
        self.session_work(async {
            #[derive(Deserialize)]
            struct R {
                #[serde(default)]
                threads: Vec<ListedThread>,
                #[serde(default)]
                after: Option<String>,
            }
            let mut path = format!("/api/threads?state=all&limit={limit}");
            if let Some(a) = after {
                path.push_str(&format!("&after={}", urlencode(a)));
            }
            let resp = self
                .apply_hub_token(
                    self.http
                        .get(self.address().join(&path))
                        .header("X-Org-Auth", me.auth_header())
                        .timeout(Duration::from_secs(60)),
                )
                .send()
                .await?;
            let r = crate::hub::check(resp).await?.json::<R>().await?;
            Ok((r.threads, r.after))
        })
        .await
    }

    /// Send into a thread (`msg.thread_id` names it): the thread route, which
    /// only a hub with threads has, so a message meant for a thread never
    /// goes out as a plain one.
    pub async fn send_in_thread(&self, me: &Identity, msg: &Outgoing) -> Result<SendResult> {
        self.session_work(async {
            #[derive(serde::Serialize)]
            struct Req<'a> {
                from: String,
                #[serde(flatten)]
                msg: &'a Outgoing,
            }
            self.post_json(me, "/api/threads/send", &Req { from: me.address(), msg }, Duration::from_secs(60)).await
        })
        .await
    }

    /// `history` for one part of the pair's mail (`Scope`).
    pub async fn history_in(&self, me: &Identity, with: &str, scope: Scope<'_>, before: &Before, limit: u32) -> Result<HistoryPage> {
        self.history_in_with_reactions(me, with, scope, before, limit, false).await
    }

    /// `history_in`, optionally requesting `reactions=1` for hubs with `reactions`.
    pub async fn history_in_with_reactions(
        &self,
        me: &Identity,
        with: &str,
        scope: Scope<'_>,
        before: &Before,
        limit: u32,
        include_reactions: bool,
    ) -> Result<HistoryPage> {
        self.session_work(async {
            let before = match before {
                Before::Time(ms) => ms.to_string(),
                Before::Cursor(c) => c.clone(),
            };
            let rx_q = if include_reactions { "&reactions=1" } else { "" };
            let path = format!("/api/history?with={}&before={}&limit={}{}{}", urlencode(with), urlencode(&before), limit, scope.query(), rx_q);
            let resp = self
                .apply_hub_token(
                    self.http
                        .get(self.address().join(&path))
                        .header("X-Org-Auth", me.auth_header())
                        .timeout(Duration::from_secs(60)),
                )
                .send()
                .await?;
            Ok(crate::hub::check(resp).await?.json().await?)
        })
        .await
    }

    /// `conversations` for the main conversations only: each contact's
    /// newest message and unread count outside its threads.
    pub async fn main_conversations(&self, me: &Identity) -> Result<Vec<crate::hub_v2::Conversation>> {
        self.session_work(async {
            #[derive(Deserialize)]
            struct R {
                #[serde(default)]
                conversations: Vec<crate::hub_v2::Conversation>,
            }
            let resp = self
                .apply_hub_token(
                    self.http
                        .get(self.address().join("/api/conversations?main=1"))
                        .header("X-Org-Auth", me.auth_header())
                        .timeout(Duration::from_secs(60)),
                )
                .send()
                .await?;
            Ok(crate::hub::check(resp).await?.json::<R>().await?.conversations)
        })
        .await
    }

    /// `delete_conversation` for one part of the pair's mail.
    pub async fn delete_conversation_in(&self, me: &Identity, with: &str, scope: Scope<'_>) -> Result<u64> {
        let q = scope.query();
        let path = format!("/api/conversations/{}{}", urlencode(with), if q.is_empty() { String::new() } else { format!("?{}", &q[1..]) });
        self.delete(me, &path).await
    }

    /// One typing heartbeat for a draft in a thread.
    pub async fn typing_in(&self, me: &Identity, to: &str, thread: &str, timeout: Duration) -> Result<()> {
        let _: serde_json::Value = self.post_json(me, "/api/typing", &serde_json::json!({ "to": [to], "thread": thread }), timeout).await?;
        Ok(())
    }

    /// Fetch the picture bytes for one thread on this hub (`GET /api/threads/picture`), bounded and validated.
    pub async fn thread_picture(&self, me: &Identity, with: &str, thread: &str, thread_ref: Option<&str>) -> Result<ThreadPictureAnswer> {
        self.session_work(async {
            let asked = self.address().join("/api/threads/picture");
            let mut q: Vec<(&str, &str)> = vec![("with", with), ("thread", thread)];
            if let Some(id) = thread_ref {
                q.push(("thread_ref", id));
            }
            let response = self
                .apply_hub_token(
                    crate::hub::picture_http()
                        .get(&asked)
                        .query(&q)
                        .header("X-Org-Auth", me.auth_header())
                        .timeout(crate::hub::PICTURE_WHOLE),
                )
                .send()
                .await?;
            if crate::hub::picture_redirected(&response, &asked) {
                return Err(crate::hub::picture_refused());
            }
            let body = crate::hub::read_picture_wire(response, "Thread picture request failed").await?;
            parse_thread_picture_answer(&body, with, thread, thread_ref, false)
        })
        .await
    }

    /// Set or remove the picture of one thread on this hub (`POST /api/threads/picture`).
    pub async fn set_thread_picture(&self, me: &Identity, with: &str, thread: &str, thread_ref: Option<&str>, record: &crate::pictures::PictureRecord) -> Result<ThreadPictureAnswer> {
        self.session_work(async {
            record.decoded()?;
            let asked = self.address().join("/api/threads/picture");
            let mut payload = serde_json::json!({ "with": with, "thread": thread, "picture": record });
            if let Some(id) = thread_ref {
                payload["thread_ref"] = id.into();
            }
            let response = self
                .apply_hub_token(
                    crate::hub::picture_http()
                        .post(&asked)
                        .header("X-Org-Auth", me.auth_header())
                        .json(&payload)
                        .timeout(crate::hub::PICTURE_WHOLE),
                )
                .send()
                .await?;
            if crate::hub::picture_redirected(&response, &asked) {
                return Err(crate::hub::picture_refused());
            }
            let body = crate::hub::read_picture_wire(response, "Thread picture request failed").await?;
            parse_thread_picture_answer(&body, with, thread, thread_ref, true)
        })
        .await
    }
}

fn parse_thread_picture_answer(body: &[u8], expected_with: &str, expected_thread: &str, expected_ref: Option<&str>, require_record: bool) -> Result<ThreadPictureAnswer> {
    #[derive(Deserialize)]
    struct Raw {
        id: String,
        with: String,
        peer_owner: String,
        thread: serde_json::Value,
        picture: Option<crate::pictures::PictureRecord>,
    }
    let mut raw: Raw = serde_json::from_slice(body).map_err(|_| Error::Invalid("Invalid thread picture response".into()))?;
    if raw.id.is_empty() || raw.with != expected_with || !crate::pictures::valid_owner(&raw.peer_owner) {
        return Err(Error::Invalid("Mismatched thread picture identity".into()));
    }
    if expected_ref.is_some_and(|r| r != raw.id) {
        return Err(Error::Invalid("Thread changed on the hub".into()));
    }
    let (thread, thread_row) = match raw.thread {
        serde_json::Value::String(s) => (s, None),
        v @ serde_json::Value::Object(_) => {
            let row: HubThread = serde_json::from_value(v).map_err(|_| Error::Invalid("Invalid thread picture response".into()))?;
            if row.id != raw.id || row.with != raw.with {
                return Err(Error::Invalid("Mismatched thread picture identity".into()));
            }
            (row.thread.clone(), Some(row))
        }
        _ => return Err(Error::Invalid("Invalid thread picture response".into())),
    };
    if thread != expected_thread {
        return Err(Error::Invalid("Mismatched thread picture name".into()));
    }
    if let Some(p) = &mut raw.picture {
        p.meta.picture_owner = None;
        p.decoded()?;
    } else if require_record {
        return Err(Error::Invalid("Missing thread picture acknowledgement".into()));
    }
    Ok(ThreadPictureAnswer {
        id: raw.id,
        with: raw.with,
        peer_owner: raw.peer_owner,
        thread,
        picture: raw.picture,
        thread_row,
    })
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_reads_threads_and_removals_and_skips_what_it_cannot_read() {
        let n: ThreadNews = serde_json::from_value(serde_json::json!({
            "cursor": "7", "more": false,
            "changes": [
                { "id": "3", "with": "acme.111111", "peer_owner": "x", "thread": "release-notes", "state": "closed", "rev": 4,
                  "created_by": "me.000000", "created_at": "2026-12-03T10:00:00.000Z", "state_by": "acme.111111", "state_at": "2026-12-03T11:00:00.000Z" },
                { "id": "2", "with": "acme.111111", "thread": "billing", "gone": true },
                { "something": "new" }
            ]
        }))
        .unwrap();
        assert_eq!(n.cursor, "7");
        assert_eq!(n.changes.len(), 2);
        assert!(matches!(&n.changes[0], ThreadChange::Is(t) if t.thread == "release-notes" && !t.open() && t.rev == 4));
        assert_eq!(n.changes[1], ThreadChange::Gone { id: "2".into(), with: "acme.111111".into(), thread: "billing".into() });
    }

    #[test]
    fn a_scope_adds_its_filter() {
        assert_eq!(Scope::Pair.query(), "");
        assert_eq!(Scope::Main.query(), "&main=1");
        assert_eq!(Scope::Thread("release-notes").query(), "&thread=release-notes");
    }

    #[test]
    fn thread_pictures_feature_and_metadata_parse() {
        assert_eq!(FEATURE_PICTURES, "thread_pictures");
        let t: HubThread = serde_json::from_value(serde_json::json!({
            "id": "3", "with": "acme.111111", "peer_owner": "a".repeat(64), "thread": "release-notes", "state": "open", "rev": 2,
            "picture": { "revision": "00000000000000000100-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "sha256": "c".repeat(64), "width": 64, "height": 64, "bytes": 120 }
        })).unwrap();
        assert_eq!(t.peer_owner.as_deref(), Some("a".repeat(64).as_str()));
        assert_eq!(t.picture.as_ref().and_then(|p| p.sha256.as_deref()), Some("c".repeat(64).as_str()));
    }
}

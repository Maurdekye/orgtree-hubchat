//! Mail hub v2.0 additions (hub repo docs/v2-additions.md): sync, history
//! deletion, whole long bodies, the device list and resumable uploads. Each
//! is used only when the hub lists the feature in /healthz `features`.

use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::hub::{check, AttachmentMeta, CancelFlag, Envelope, HubClient, Progress, RosterEntry};
use crate::{Error, Identity, Result};

/// A message as sync reports it: poll's envelope plus the receipts as they
/// stand now, and `body_bytes` when the body was cut for the answer.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncedMessage {
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub thread_ref: Option<String>,
    #[serde(default)]
    pub content_digest: Option<String>,
    #[serde(default)]
    pub route_facts: serde_json::Value,
    #[serde(flatten)]
    pub env: Envelope,
    #[serde(default)]
    pub fetched_at: Option<String>,
    #[serde(default)]
    pub delivered_at: Option<String>,
    #[serde(default)]
    pub read_at: Option<String>,
    /// When we, its reader, marked it read on our own devices only (Mail hub
    /// 2.8.0, feature `private_read`; Read receipts off): told only to us.
    #[serde(default)]
    pub seen_at: Option<String>,
    #[serde(default)]
    pub body_bytes: Option<u64>,
    /// Its translation for us, its reader (Mail hub 2.4.0, feature
    /// `translate`): only in our own sync and history, and only when we read
    /// in a language. Untrusted: one that fails its checks is left out.
    #[serde(default, deserialize_with = "checked_translation")]
    pub translation: Option<Translation>,
    /// The thread it is in (Mail hub 2.7.0, feature `threads`), told only
    /// to a client that asked for thread news; absent: the main
    /// conversation. Not `thread_id`, which stays whatever its sender put
    /// there.
    #[serde(default)]
    pub thread: Option<String>,
    /// Active reactions on this message when returned by
    /// `GET /api/history?reactions=1` (Mail hub 2.9.0, feature `reactions`).
    #[serde(default)]
    pub reactions: Vec<crate::reactions::Reaction>,
}

/// The hub keeps a read mark only our own devices see (receipt `seen`,
/// Mail hub 2.8.0): Read receipts off still syncs our devices.
pub const PRIVATE_READ: &str = "private_read";

/// The hub can atomically cancel sending an unread message (`POST /api/messages/{id}/cancel`,
/// Mail hub 2.9.0) and honours `read_receipts` on `delivered` receipts.
pub const CANCEL_SEND: &str = "cancel_send";

impl SyncedMessage {
    /// Read by its reader on any of the reader's devices: a read receipt, or
    /// (Read receipts off) the private mark. For mail we received.
    pub fn read_by_reader(&self) -> bool {
        self.read_at.is_some() || self.seen_at.is_some()
    }

    /// The chat it belongs to as `me` holds it: the other side's address,
    /// and its thread when it is in one (`crate::chat`).
    pub fn chat_key(&self, me: &str) -> String {
        let contact = if self.env.from == me { &self.env.to } else { &self.env.from };
        crate::chat::key(contact, self.thread.as_deref().filter(|t| crate::chat::valid_thread(t)))
    }
}

/// A message's translation for its reader, as the hub tells it
/// (hub docs/v2-additions.md, Translation between people): `status` is
/// pending, translated (with `body` and `source_lang`), too_long, limit or
/// failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Translation {
    pub lang: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// The outcomes a hub tells.
pub const TRANSLATION_STATUSES: [&str; 5] = ["pending", "translated", "too_long", "limit", "failed"];

impl Translation {
    /// What passes the checks of a received `translation`, if anything: a
    /// known outcome in a language tag; a translated one with its text (at
    /// most TRANSLATION_MAX bytes) and a source language that is a tag.
    pub fn checked(v: &serde_json::Value) -> Option<Self> {
        let t: Translation = serde_json::from_value(v.clone()).ok()?;
        if !is_language_tag(&t.lang) || !TRANSLATION_STATUSES.contains(&t.status.as_str()) {
            return None;
        }
        if t.source_lang.as_deref().is_some_and(|s| !is_language_tag(s)) {
            return None;
        }
        if t.status == "translated" {
            let body = t.body.as_deref()?;
            if body.is_empty() || body.len() > TRANSLATION_MAX {
                return None;
            }
            Some(t)
        } else {
            // only a translated one has text
            Some(Translation { body: None, ..t })
        }
    }

    /// As Hubchat shows it beside the message: a reply's one-line quote off,
    /// as from the original (`questions::shown`). A message whose plain-text
    /// part stands for a card keeps no translation: that part can't be found
    /// in the translated text, so it is shown untranslated. A forward whose
    /// plain first line was taken off (`forward`) loses the translation's
    /// first line with it, and keeps no translation when that has no such
    /// line to find.
    pub fn as_shown(&self, reply_to: Option<&str>, card_text: bool, forward: bool) -> Option<Self> {
        let Some(body) = self.body.as_deref() else { return Some(self.clone()) };
        if card_text {
            return None;
        }
        let body = if forward {
            let (first, rest) = body.split_once('\n')?;
            if first.len() >= crate::forward::HEAD_MAX {
                return None;
            }
            rest
        } else if reply_to.is_some() {
            crate::engine::strip_quote(body)
        } else {
            body
        };
        Some(Translation { body: Some(body.to_owned()), ..self.clone() })
    }
}

/// The longest translation taken (bytes): the hub translates bodies of up
/// to 10,000 characters.
pub const TRANSLATION_MAX: usize = 200_000;

fn checked_translation<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Translation>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(Translation::checked(&v))
}

/// A language tag as the hub takes one (BCP 47: `en`, `he`, `pt-BR`): a 2-3
/// letter language, then subtags of 2-8 letters or digits, at most 35
/// characters.
pub fn is_language_tag(s: &str) -> bool {
    if s.len() > 35 {
        return false;
    }
    let mut parts = s.split('-');
    let lang = parts.next().unwrap_or("");
    (2..=3).contains(&lang.len())
        && lang.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// A field that may be null: absent is None, null Some(None), a string
/// Some(Some(..)); anything else is taken as absent.
fn present_text<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Option<String>>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Null => Some(None),
        serde_json::Value::String(s) => Some(Some(s)),
        _ => None,
    })
}

#[derive(Debug, Clone)]
pub enum Change {
    Message(Box<SyncedMessage>),
    Deleted {
        id: String,
        /// Present on recipient cancel tombstones (Mail hub 2.9.0) so lazy-history
        /// devices can decrement `old_unread` for a message not stored locally.
        from: Option<String>,
        thread: Option<String>,
    },
    /// A change type this client doesn't know (ignored, per the contract).
    Other,
}

impl<'de> Deserialize<'de> for Change {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(match v.get("type").and_then(|t| t.as_str()) {
            Some("message") => match v.get("message").cloned().map(serde_json::from_value) {
                Some(Ok(m)) => Change::Message(Box::new(m)),
                _ => Change::Other,
            },
            Some("deleted") => match v.get("id").and_then(|i| i.as_str()) {
                Some(id) => Change::Deleted {
                    id: id.to_owned(),
                    from: v.get("from").and_then(|f| f.as_str()).map(str::to_owned),
                    thread: v.get("thread").and_then(|t| t.as_str()).map(str::to_owned),
                },
                None => Change::Other,
            },
            _ => Change::Other,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncResult {
    #[serde(default)]
    pub route_updates: serde_json::Value,
    #[serde(default)]
    pub routes: Option<serde_json::Value>,
    #[serde(default)]
    pub push_dedup: Option<serde_json::Value>,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    pub cursor: String,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub roster: Vec<RosterEntry>,
    #[serde(default)]
    pub roster_removed: Vec<String>,
    /// Every address online now; only present when that set changed.
    #[serde(default)]
    pub online: Option<Vec<String>>,
    /// The online addresses that are busy now (Mail hub 2.3.0): it comes
    /// with `online`, so `online` without it is a hub before busy.
    #[serde(default)]
    pub busy: Option<Vec<String>>,
    /// The online addresses on Do not disturb now (Mail hub 2.3.0; in `busy`
    /// too): it comes with `online`, so `online` without it is a hub before
    /// DND.
    #[serde(default)]
    pub dnd: Option<Vec<String>>,
    /// The online addresses active now (Mail hub 2.6.0, feature
    /// `last_active`; never ourselves): it comes with `online` from a hub
    /// with the feature. Not `active`, which is our own devices in use.
    #[serde(default)]
    pub active_now: Option<Vec<String>>,
    /// Whom we block here (Mail hub 2.6.0, feature `blocking`): with
    /// `online`, in a first answer and whenever it changed.
    #[serde(default)]
    pub blocks: Option<Vec<String>>,
    /// Who blocks us here (Mail hub 2.6.0): likewise.
    #[serde(default)]
    pub blocked_by: Option<Vec<String>>,
    /// Who is in lockdown here as we see it (Mail hub 2.6.0, `lockdown`): `{address: open|closed}`, with the
    /// presence sets (`online`); a hub without the feature sends presence without it.
    #[serde(default)]
    pub locked: Option<std::collections::BTreeMap<String, String>>,
    /// Our own lockdown here (`{on, allow, since, rev}`), with the presence sets; absent when none.
    #[serde(default)]
    pub lockdown: Option<serde_json::Value>,
    /// The status we picked, as this hub keeps it (Mail hub 2.3.0, feature
    /// `status`): in every answer; absent from a hub before it.
    #[serde(default)]
    pub status: Option<String>,
    /// The language we read in, as this hub keeps it (Mail hub 2.4.0,
    /// feature `translate`): null for none; absent from a hub before it.
    #[serde(default, deserialize_with = "present_text")]
    pub language: Option<Option<String>>,
    /// When it was picked (Mail hub 2.6.1, feature `profile_at`, unix ms).
    #[serde(default)]
    pub language_at: Option<i64>,
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub reset: bool,
    /// The address's OTHER devices in use as of this answer (hubs with the
    /// "active" feature): a message it brings needs no notification here.
    #[serde(default)]
    pub active: Vec<String>,
    /// The hub's clock in unix ms when it answered (v2.0.1).
    #[serde(default)]
    pub now: Option<i64>,
    /// "now" when the hub honoured a first sync's `start: "now"` (lazy
    /// history); absent when it synced from the beginning.
    #[serde(default)]
    pub start: Option<String>,
    /// The typing heartbeats this answer relays, one row per sender (hubs
    /// with "typing", when the sync asked; 2026-10-13).
    #[serde(default)]
    pub typing: Option<Vec<TypingRow>>,
    /// The mark the next sync sends back as `typing`, so that each
    /// heartbeat is told once.
    #[serde(default)]
    pub typing_seq: Option<u64>,
    /// Nothing but heartbeats came: the cursor is the one sent and there
    /// are no changes (the hub answered from memory).
    #[serde(default)]
    pub typing_only: bool,
    /// Thread news (Mail hub 2.7.0, feature `threads`): only when the sync
    /// asked for it (`threads`).
    #[serde(default)]
    pub threads: Option<crate::hub_threads::ThreadNews>,
    /// Feed news (Mail hub 2.11.0, feature `feeds`, contract A6): only when
    /// the sync asked for it (`feeds`).
    #[serde(default)]
    pub feeds: Option<crate::hub_feeds::FeedNews>,
    /// The named feeds that have something to say (Mail hub 2.11.0, feature
    /// `feed_view`, K66 V2): only when the sync named feeds in `feeds_view`.
    #[serde(default)]
    pub feeds_view: Option<Vec<crate::hub_feeds::FeedViewHint>>,
    /// Which threads the other side is active in right now (Mail hub 2.8.0,
    /// feature `client_kinds`): with the presence sets (`online`), for a sync
    /// that asked for thread news.
    #[serde(default)]
    pub thread_active: Option<crate::hub_threads::ThreadActiveMap>,
    /// Reaction news (Mail hub 2.9.0, feature `reactions`): only when the sync
    /// asked for it (`reactions`).
    #[serde(default)]
    pub reactions: Option<crate::reactions::ReactionNews>,
}

/// A sender whose typing heartbeat an answer relays (`typing`).
#[derive(Debug, Clone, Deserialize)]
pub struct TypingRow {
    pub from: String,
    /// The thread the draft is in (to a sync that asked for thread news).
    #[serde(default)]
    pub thread: Option<String>,
}

/// The body of a typing heartbeat: the addresses and nothing else, never
/// a word of the draft.
pub(crate) fn typing_body(to: &[String]) -> serde_json::Value {
    serde_json::json!({ "to": to })
}

/// Where a history page ends: before a time on the hub's clock (unix ms,
/// strictly before it) or before an exact cursor from an earlier page.
#[derive(Debug, Clone, PartialEq)]
pub enum Before {
    Time(i64),
    Cursor(String),
}

/// One chat in the hub's chat list (`/api/conversations`).
#[derive(Debug, Clone, Deserialize)]
pub struct Conversation {
    pub with: String,
    #[serde(default)]
    pub unread: i64,
    #[serde(default)]
    pub last: Option<SyncedMessage>,
}

/// One page of a conversation, newest first.
#[derive(Debug, Clone, Deserialize)]
pub struct HistoryPage {
    #[serde(default)]
    pub messages: Vec<SyncedMessage>,
    /// The exact cursor for the next older page; None at the start.
    #[serde(default)]
    pub before: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DeviceEntry {
    pub device_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub last_seen: Option<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub public_key: Option<String>,
    #[serde(default)]
    pub signed_out_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UploadState {
    pub id: String,
    pub bytes: u64,
    pub offset: u64,
    #[serde(default)]
    pub complete: bool,
}

/// Receives only validated hub-confirmed offsets, never bytes merely written to a socket.
pub type UploadCheckpoint = std::sync::Arc<dyn Fn(&UploadState) -> Result<()> + Send + Sync>;

impl HubClient {
    /// Every change for our address since `cursor` (None: from the start,
    /// or with `start_now` from now on, on hubs with lazy_history).
    // one argument per field of the sync request
    #[allow(clippy::too_many_arguments)]
    pub async fn sync(
        &self,
        me: &Identity,
        device_id: &str,
        device_name: &str,
        cursor: Option<&str>,
        start_now: bool,
        wait_secs: u64,
        typing: Option<serde_json::Value>,
    ) -> Result<SyncResult> {
        self.sync_with(me, device_id, device_name, cursor, start_now, wait_secs, typing, None).await
    }

    /// `sync`, asking for thread news too (hubs with `threads`): `threads`
    /// is the last answer's thread cursor, "" for everything from the start.
    #[allow(clippy::too_many_arguments)]
    pub async fn sync_with(
        &self,
        me: &Identity,
        device_id: &str,
        device_name: &str,
        cursor: Option<&str>,
        start_now: bool,
        wait_secs: u64,
        typing: Option<serde_json::Value>,
        threads: Option<&str>,
    ) -> Result<SyncResult> {
        self.sync_with_reactions(me, device_id, device_name, cursor, start_now, wait_secs, typing, threads, None, None, None).await
    }

    /// `sync_with`, also asking for reaction news (hubs with `reactions`):
    /// `reactions` is the last answer's reaction cursor, "" from the start;
    /// and feed news (hubs with `feeds`, A6): `feeds` is the last answer's
    /// feed news cursor, "" for a snapshot of this account's feed state.
    /// `feeds_view` (hubs with `feed_view`, K66 V2): the feeds whose window
    /// is on screen, by id, with the change cursor held for each.
    #[allow(clippy::too_many_arguments)]
    pub async fn sync_with_reactions(
        &self,
        me: &Identity,
        device_id: &str,
        device_name: &str,
        cursor: Option<&str>,
        start_now: bool,
        wait_secs: u64,
        typing: Option<serde_json::Value>,
        threads: Option<&str>,
        reactions: Option<&str>,
        feeds: Option<&str>,
        feeds_view: Option<&std::collections::BTreeMap<String, String>>,
    ) -> Result<SyncResult> {
        self.sync_route_page(me,device_id,device_name,cursor,start_now,wait_secs,typing,
            threads,reactions,feeds,feeds_view,None,None).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn sync_route_page(
        &self,
        me: &Identity,
        device_id: &str,
        device_name: &str,
        cursor: Option<&str>,
        start_now: bool,
        wait_secs: u64,
        typing: Option<serde_json::Value>,
        threads: Option<&str>,
        reactions: Option<&str>,
        feeds: Option<&str>,
        feeds_view: Option<&std::collections::BTreeMap<String, String>>,
        route_cursor: Option<&str>,
        members: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Result<SyncResult> {
        self.session_work(async {
        let wait = wait_secs.min(crate::hub::POLL_WAIT_SECS);
        let mut body = serde_json::json!({
            "device_id": device_id,
            "device_name": device_name,
            "cursor": cursor,
            "wait": wait,
            "client_kinds": true,
        });
        // the hub refuses `start` alongside a cursor
        if start_now && cursor.is_none() {
            body["start"] = "now".into();
        }
        // typing heartbeats for us (hubs with "typing"): true, then the
        // last answer's typing_seq
        if let Some(t) = typing {
            body["typing"] = t;
        }
        if let Some(t) = threads {
            body["threads"] = t.into();
        }
        if let Some(r) = reactions {
            body["reactions"] = r.into();
        }
        if let Some(f) = feeds {
            body["feeds"] = f.into();
        }
        if let Some(v) = feeds_view.filter(|v| !v.is_empty()) {
            body["feeds_view"] = serde_json::json!(v);
        }
        if let Some(cursor) = route_cursor {
            body["route_updates"] = cursor.into();
        }
        // Multi-hub delivery (multi-hub-v1 section 2): this device shows a message
        // once however many hubs bring it, is reachable here, and asks who else is.
        for (k, v) in members.into_iter().flatten() {
            body[k.as_str()] = v.clone();
        }
        // the stream when the hub lists it, the long poll otherwise
        self.carrier.sync(self, me, body, wait).await
        }).await
    }

    /// Add or remove an emoji reaction on `message_id` (hub feature
    /// `reactions`, Mail hub 2.9.0).
    pub async fn react(
        &self,
        me: &Identity,
        message_id: &str,
        emoji: &str,
        op: &str,
    ) -> Result<crate::reactions::ReactionPostResult> {
        self.session_work(async {
            self.post_json(
                me,
                "/api/reactions",
                &serde_json::json!({
                    "message_id": message_id,
                    "emoji": emoji,
                    "op": op,
                }),
                Duration::from_secs(20),
            )
            .await
        })
        .await
    }

    /// One typing heartbeat (hubs with "typing"): we are writing to `to`
    /// right now. Sent about every 500 ms while we do; only the addresses go.
    pub async fn typing(&self, me: &Identity, to: &[String], timeout: Duration) -> Result<()> {
        let _: serde_json::Value = self.post_json(me, "/api/typing", &typing_body(to), timeout).await?;
        Ok(())
    }

    /// One page of our conversation with `with`, older than `before`
    /// (hubs with "history"; a time needs "lazy_history").
    pub async fn history(
        &self,
        me: &Identity,
        with: &str,
        before: &Before,
        limit: u32,
    ) -> Result<HistoryPage> {
        self.session_work(async {
        let before = match before {
            Before::Time(ms) => ms.to_string(),
            Before::Cursor(c) => c.clone(),
        };
        let resp = self
            .apply_hub_token(
                self.http
                    .get(self.address().join(&format!(
                        "/api/history?with={}&before={}&limit={}",
                        urlencode(with),
                        urlencode(&before),
                        limit
                    )))
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(60)),
            )
            .send()
            .await?;
        Ok(check(resp).await?.json().await?)
        }).await
    }

    /// Our chats on this hub, newest first (at most 1000), each with its
    /// newest message and how many of its messages we haven't read.
    pub async fn conversations(&self, me: &Identity) -> Result<Vec<Conversation>> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            conversations: Vec<Conversation>,
        }
        let resp = self
            .apply_hub_token(
                self.http
                    .get(self.address().join("/api/conversations"))
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(60)),
            )
            .send()
            .await?;
        Ok(check(resp).await?.json::<R>().await?.conversations)
        }).await
    }

    /// This device is in use (true; it counts for 90 s, so repeat it about
    /// every minute) or not any more (false). Hubs with the "active" feature.
    pub async fn set_active(&self, me: &Identity, device_id: &str, active: bool) -> Result<()> {
        self.set_active_in(me, device_id, active, None).await
    }

    /// `set_active`, optionally naming the foreground `(with, thread, thread_ref)`
    /// for a hub with `client_kinds` (Mail hub 2.8.0).
    pub async fn set_active_in(
        &self,
        me: &Identity,
        device_id: &str,
        active: bool,
        thread: Option<(&str, &str, Option<&str>)>,
    ) -> Result<()> {
        self.session_work(async {
        let mut body = serde_json::json!({ "device_id": device_id, "active": active });
        if let Some((with, name, thread_ref)) = thread {
            let mut obj = serde_json::json!({ "with": with, "thread": name });
            if let Some(r) = thread_ref {
                obj["thread_ref"] = serde_json::json!(r);
            }
            body["thread"] = obj;
        }
        let _: serde_json::Value = self
            .post_json(me, "/api/devices/active", &body, Duration::from_secs(20))
            .await?;
        Ok(())
        }).await
    }

    /// Block or unblock an address (hub feature `blocking`, Mail hub 2.6.0):
    /// the hub's list of whom we block, after the change.
    pub async fn set_block(&self, me: &Identity, address: &str, blocked: bool) -> Result<Vec<String>> {
        self.session_work(async {
        #[derive(serde::Deserialize)]
        struct R {
            blocked: Vec<String>,
        }
        let r: R = self
            .post_json(me, "/api/blocks", &serde_json::json!({ "address": address, "blocked": blocked }), Duration::from_secs(20))
            .await?;
        Ok(r.blocked)
        }).await
    }

    /// Our status (hub feature `status`, Mail hub 2.3.0): auto, online, busy
    /// or dnd, kept by the hub until we pick again.
    pub async fn set_status(&self, me: &Identity, status: &str) -> Result<()> {
        self.session_work(async {
        let _: serde_json::Value = self
            .post_json(me, "/api/status", &serde_json::json!({ "status": status }), Duration::from_secs(20))
            .await?;
        Ok(())
        }).await
    }

    /// The language we read in (Mail hub 2.4.0, feature `translate`): the
    /// profile call with the language alone, "" for none, and (2.6.1) when
    /// it was picked. Answers the language the hub now keeps and its time:
    /// a newer pick made on another device wins there.
    pub async fn set_language(&self, me: &Identity, language: &str, at: Option<i64>) -> Result<(Option<String>, Option<i64>)> {
        self.session_work(async {
        #[derive(serde::Deserialize)]
        struct R {
            #[serde(default)]
            language: Option<String>,
            #[serde(default)]
            language_at: Option<i64>,
        }
        let mut body = serde_json::json!({ "language": language });
        if let Some(t) = at { body["language_at"] = t.into(); }
        let r: R = self.post_json(me, "/api/profile", &body, Duration::from_secs(20)).await?;
        Ok((r.language, r.language_at))
        }).await
    }

    /// Our own directory entry (feature `directory`), read with our
    /// credentials before registering again: `None` when the hub has none.
    pub async fn own_entry(&self, me: &Identity) -> Result<Option<crate::hub::RosterEntry>> {
        self.session_work(async {
        #[derive(serde::Deserialize)]
        struct R {
            #[serde(default)]
            entries: Vec<crate::hub::RosterEntry>,
        }
        let address = me.address();
        let resp = self
            .apply_hub_token(
                self.http
                    .get(self.address().join("/api/directory"))
                    .query(&[("q", address.as_str()), ("limit", "100"), ("client_kinds", "1")])
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(20)),
            )
            .send()
            .await?;
        let r = crate::hub::check(resp).await?.json::<R>().await?;
        Ok(r.entries.into_iter().find(|e| e.slug == address))
        }).await
    }

    /// Only direct, retained copies on an enrolled endpoint are eligible.
    pub(crate) async fn route_manifest(&self, me:&Identity, id:&str) -> Result<Option<serde_json::Value>> {
        if !orgtree_mailhub_routing::wire::valid_route_id(id) {
            return Err(Error::Invalid("invalid route ID".into()));
        }
        self.session_work(async {
            let url = self.address().join(&format!("/api/messages/{id}/routes"));
            let resp = self.apply_hub_token(self.http.get(url)
                .header("X-Org-Auth",me.auth_header()).timeout(Duration::from_secs(10))).send().await?;
            if resp.status()==reqwest::StatusCode::NOT_FOUND {return Ok(None)}
            let mut stream=check(resp).await?.bytes_stream();
            let mut raw=Vec::new();
            while let Some(chunk)=stream.next().await {
                let chunk=chunk?;
                if raw.len()+chunk.len()>1024*1024 {return Err(Error::BodyTooLarge(1024*1024))}
                raw.extend_from_slice(&chunk);
            }
            let mut v=orgtree_mailhub_routing::wire::parse_unique(&raw)
                .map_err(|_| Error::Invalid("invalid route metadata".into()))?;
            Ok(Some(v["route_facts"].take()))
        }).await
    }

    /// The whole body of a long message (sync cut it at 20,000 characters).
    pub async fn message_body(&self, me: &Identity, id: &str, max_bytes: u64) -> Result<String> {
        self.session_work(async {
        let resp = self
            .apply_hub_token(
                self.http
                    .get(
                        self.address()
                            .join(&format!("/api/messages/{}/body", urlencode(id))),
                    )
                    .header("X-Org-Auth", me.auth_header()),
            )
            .send()
            .await?;
        let resp = check(resp).await?;
        if resp.content_length().is_some_and(|n| n > max_bytes) {
            return Err(Error::BodyTooLarge(max_bytes));
        }
        let mut out = Vec::new();
        let mut s = resp.bytes_stream();
        while let Some(c) = s.next().await {
            let c = c.map_err(|e| Error::Unreachable(e.to_string()))?;
            if (out.len() + c.len()) as u64 > max_bytes {
                return Err(Error::BodyTooLarge(max_bytes));
            }
            out.extend_from_slice(&c);
        }
        String::from_utf8(out).map_err(|_| Error::Invalid("message body is not UTF-8".into()))
        }).await
    }

    /// Delete our copy of one message (the other side keeps theirs).
    pub async fn delete_message(&self, me: &Identity, id: &str) -> Result<u64> {
        self.session_work(async {
        self.delete(me, &format!("/api/messages/{}", urlencode(id)))
            .await
        }).await
    }
}

/// Structured 409 refusal from `POST /api/messages/{id}/cancel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelRefusal {
    pub detail: String,
    pub reason: Option<String>,
    pub read_at: Option<String>,
    /// Hub clock in Unix milliseconds when the hub refused (`now`), if returned.
    pub hub_now_ms: Option<i64>,
}

/// Outcome of `HubClient::cancel_message`: either cancelled on the hub, or
/// permanently refused with HTTP 409 and structured refusal metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubCancelOutcome {
    Cancelled,
    Refused(CancelRefusal),
}

/// Cancel sending an unread message on this hub (Mail hub 2.9.0, feature
/// `cancel_send`): removes the message on both sides if still unread.
/// 409 returns `Ok(HubCancelOutcome::Refused(_))` preserving `reason`,
/// `read_at`, and hub `now` so callers can suppress stale already-read notices.
impl HubClient {
    pub async fn cancel_message(&self, me: &Identity, id: &str) -> Result<HubCancelOutcome> {
        self.session_work(async {
            let path = format!("/api/messages/{}/cancel", urlencode(id));
            let wire = crate::diag::Wire::start(self.address().as_str(), "POST", &path);
            let resp = match self
                .apply_hub_token(
                    self.http
                        .post(self.address().join(&path))
                        .header("X-Org-Auth", me.auth_header())
                        .timeout(Duration::from_secs(30)),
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
            let answer: Result<HubCancelOutcome> = if resp.status().is_success() {
                Ok(HubCancelOutcome::Cancelled)
            } else if status == 409 {
                let text = resp.text().await.unwrap_or_default();
                let parsed = serde_json::from_str::<serde_json::Value>(&text).ok();
                let detail = parsed
                    .as_ref()
                    .and_then(|v| v.get("detail"))
                    .and_then(|d| d.as_str().map(str::to_owned).or_else(|| Some(d.to_string())))
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        let t = text.trim();
                        if t.is_empty() { None } else { Some(t.to_owned()) }
                    })
                    .unwrap_or_else(|| "Message can't be unsent".into());
                let reason = parsed
                    .as_ref()
                    .and_then(|v| v.get("reason"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let read_at = parsed
                    .as_ref()
                    .and_then(|v| v.get("read_at"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let hub_now_ms = parsed.as_ref().and_then(|v| v.get("now")).and_then(|n| {
                    n.as_i64()
                        .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
                        .or_else(|| n.as_str().and_then(crate::engine::parse_rfc3339_ms))
                });
                Ok(HubCancelOutcome::Refused(CancelRefusal {
                    detail,
                    reason,
                    read_at,
                    hub_now_ms,
                }))
            } else {
                match check(resp).await {
                    Ok(_) => Ok(HubCancelOutcome::Cancelled),
                    Err(Error::Hub { status: 404, .. }) => {
                        Err(Error::Refused("This message is no longer on the hub".into()))
                    }
                    Err(Error::Hub { status: 405, .. }) => Err(Error::Refused(
                        "This hub doesn't support unsending messages yet".into(),
                    )),
                    Err(e) => Err(e),
                }
            };
            wire.answered(status, &answer);
            answer
        })
        .await
    }
}

impl HubClient {

    /// Delete our copy of a whole conversation.
    pub async fn delete_conversation(&self, me: &Identity, with: &str) -> Result<u64> {
        self.session_work(async {
        self.delete(me, &format!("/api/conversations/{}", urlencode(with)))
            .await
        }).await
    }

    pub(crate) async fn delete(&self, me: &Identity, path: &str) -> Result<u64> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            deleted: u64,
        }
        let wire = crate::diag::Wire::start(self.address().as_str(), "DELETE", path);
        let resp = match self
            .apply_hub_token(
                self.http
                    .delete(self.address().join(path))
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(60)),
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
        match resp.status().as_u16() {
            404 => wire.expected(404),
            status => wire.status(status),
        }
        match check(resp).await {
            Ok(r) => Ok(r.json::<R>().await?.deleted),
            Err(e) if e.status() == Some(404) => Ok(0),
            Err(e) => Err(e),
        }
        }).await
    }

    /// The devices that have synced as this address.
    pub async fn devices(&self, me: &Identity) -> Result<Vec<DeviceEntry>> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            devices: Vec<DeviceEntry>,
        }
        let resp = self
            .apply_hub_token(
                self.http
                    .get(self.address().join("/api/devices"))
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(20)),
            )
            .send()
            .await?;
        Ok(check(resp).await?.json::<R>().await?.devices)
        }).await
    }

    /// Upload a long body as a text part (v2, G6); returns its id for
    /// `Outgoing::body_part`.
    pub async fn upload_body(&self, me: &Identity, body: String) -> Result<String> {
        self.session_work(async {
        #[derive(Deserialize)]
        struct R {
            id: String,
        }
        let len = body.len();
        let resp = self
            .apply_hub_token(
                self.http
                    .post(self.address().join("/api/attachments?name=body.txt"))
                    .header("X-Org-Auth", me.auth_header())
                    .header(reqwest::header::CONTENT_LENGTH, len)
                    .body(body),
            )
            .send()
            .await?;
        Ok(check(resp).await?.json::<R>().await?.id)
        }).await
    }

    /// Take a device off the address's device list: the plain form, no key
    /// change (user ruling 2026-10-08 22:23Z; Hubchat sets no identity key,
    /// so the hub asks for no rotation).
    pub async fn sign_out_device(&self, me: &Identity, device_id: &str) -> Result<()> {
        self.session_work(async {
        let resp = self
            .apply_hub_token(
                self.http
                    .delete(
                        self.address()
                            .join(&format!("/api/devices/{}", urlencode(device_id))),
                    )
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(30)),
            )
            .send()
            .await?;
        match check(resp).await {
            Ok(_) => Ok(()),
            Err(e) if matches!(e.status(), Some(404) | Some(409)) => Ok(()),
            Err(e) => Err(e),
        }
        }).await
    }

    /// Register this device's UnifiedPush capability. Endpoint and auth are
    /// secrets: keep them out of debug output and shell state.
    pub async fn register_push(
        &self,
        me: &Identity,
        device_id: &str,
        endpoint: &str,
        p256dh: &str,
        auth: &str,
    ) -> Result<()> {
        self.register_push_with_reactions(me, device_id, endpoint, p256dh, auth, false)
            .await
    }

    /// `register_push`, also carrying the per-device opt-in `reactions` flag
    /// (Mail hub 2.9.0; older hubs ignore the field).
    pub async fn register_push_with_reactions(
        &self,
        me: &Identity,
        device_id: &str,
        endpoint: &str,
        p256dh: &str,
        auth: &str,
        reactions: bool,
    ) -> Result<()> {
        self.session_work(async {
        let _: serde_json::Value = self
            .post_json(
                me,
                "/api/push",
                &serde_json::json!({
                    "device_id": device_id, "endpoint": endpoint,
                    "p256dh": p256dh, "auth": auth,
                    "reactions": reactions,
                    // this device understands feeds: the hub may wake it for new
                    // posts of subscribed feeds (Mail hub 2.11.0, K25; an older hub
                    // ignores the key)
                    "feeds": true,
                }),
                Duration::from_secs(15),
            )
            .await?;
        Ok(())
        }).await
    }

    /// Register a browser's push subscription (hub feature `webpush`): the
    /// hub sends this device's notifications there itself. All of it is
    /// secret: keep it out of debug output and shell state.
    pub async fn register_web_push(&self, me: &Identity, device_id: &str, s: &crate::engine::WebPush) -> Result<()> {
        self.session_work(async {
        let _: serde_json::Value = self
            .post_json(
                me,
                "/api/push",
                &serde_json::json!({
                    "kind": "webpush", "device_id": device_id, "endpoint": s.endpoint,
                    "p256dh": s.p256dh, "auth": s.auth, "vapid": s.vapid,
                    "navigate": s.navigate, "preview": s.preview,
                    // a notification names its thread and opens it (Mail hub 2.7.0;
                    // an older hub ignores the key)
                    "threads": true,
                    // the service worker supports clear/silent retraction pushes on cancel
                    // (Mail hub 2.9.0; an older hub ignores the key)
                    "cancel_send": true,
                    // opt-in reaction notifications (Mail hub 2.9.0; default false)
                    "reactions": s.reactions,
                    // the page opens a feed from a notification (`#/feed/<hub_id>/<slug>`):
                    // new posts of subscribed feeds are pushed too (Mail hub 2.11.0, P3,
                    // K26; an older hub ignores the key)
                    "feeds": true,
                }),
                Duration::from_secs(15),
            )
            .await?;
        Ok(())
        }).await
    }

    /// Idempotently remove this device's push capability from a hub.
    pub async fn unregister_push(&self, me: &Identity, device_id: &str) -> Result<()> {
        self.session_work(async {
        let response = self
            .apply_hub_token(
                self.http
                    .delete(
                        self.address()
                            .join(&format!("/api/push?device_id={}", urlencode(device_id))),
                    )
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(15)),
            )
            .send()
            .await?;
        match check(response).await {
            Ok(_) => Ok(()),
            // Older hubs have no registration to remove.
            Err(e) if e.status() == Some(404) => Ok(()),
            Err(e) => Err(e),
        }
        }).await
    }

    // ---------------------------------------------------- resumable uploads

    pub async fn open_upload(&self, me: &Identity, name: &str, bytes: u64) -> Result<UploadState> {
        self.session_work(async {
        self.open_upload_checked(me, name, bytes, None).await
        }).await
    }

    pub async fn open_upload_checked(&self, me: &Identity, name: &str, bytes: u64, sha256: Option<&str>) -> Result<UploadState> {
        self.session_work(async {
        self.post_json(
            me,
            "/api/uploads",
            &serde_json::json!({ "bytes": bytes, "name": name, "sha256": sha256 }),
            Duration::from_secs(30),
        )
        .await
        }).await
    }

    pub async fn upload_state(&self, me: &Identity, id: &str) -> Result<UploadState> {
        self.session_work(async {
        let resp = self
            .apply_hub_token(
                self.http
                    .get(
                        self.address()
                            .join(&format!("/api/uploads/{}", urlencode(id))),
                    )
                    .header("X-Org-Auth", me.auth_header())
                    .timeout(Duration::from_secs(30)),
            )
            .send()
            .await?;
        Ok(check(resp).await?.json().await?)
        }).await
    }

    /// Send the file from where the upload stands. On a dropped connection
    /// call again: it asks the hub for the offset and continues from there.
    /// A hub still finishing a broken earlier attempt answers 409; that is
    /// waited out (briefly) rather than reported.
    pub async fn resume_upload(
        &self,
        me: &Identity,
        upload_id: &str,
        file: crate::rt::fs::File,
        progress: Option<Progress>,
        cancel: CancelFlag,
    ) -> Result<UploadState> {
        self.session_work(async {
        self.resume_upload_confirmed(me, upload_id, file, progress, cancel, None)
            .await
        }).await
    }

    /// Send bounded pieces and expose each durable hub acknowledgement. The
    /// checkpoint must be saved before another piece may be sent.
    pub async fn resume_upload_confirmed(
        &self,
        me: &Identity,
        upload_id: &str,
        file: crate::rt::fs::File,
        progress: Option<Progress>,
        cancel: CancelFlag,
        confirmed: Option<UploadCheckpoint>,
    ) -> Result<UploadState> {
        self.session_work(async {
        let stop = cancel.clone();
        stop.run(async move {
            #[cfg(not(target_arch = "wasm32"))]
            let std_file = file.into_std().await;
            let mut tries = 0;
            loop {
                #[cfg(not(target_arch = "wasm32"))]
                let f = crate::rt::fs::File::from_std(std_file.try_clone()?);
                // a browser's file is not std's: the same open file, again
                #[cfg(target_arch = "wasm32")]
                let f = file.try_clone().await?;
                match self
                    .resume_once(
                        me,
                        upload_id,
                        f,
                        progress.clone(),
                        cancel.clone(),
                        confirmed.clone(),
                    )
                    .await
                {
                    Err(e) if e.status() == Some(409) && tries < 20 && !cancel.is_cancelled() => {
                        tries += 1;
                        crate::rt::time::sleep(Duration::from_millis(500)).await;
                    }
                    r => return r,
                }
            }
        })
        .await
        }).await
    }

    async fn resume_once(
        &self,
        me: &Identity,
        upload_id: &str,
        mut file: crate::rt::fs::File,
        progress: Option<Progress>,
        cancel: CancelFlag,
        confirmed: Option<UploadCheckpoint>,
    ) -> Result<UploadState> {
        self.session_work(async {
        let total = file.metadata().await?.len();
        let mut st = self.upload_state(me, upload_id).await?;
        validate_upload(&st, upload_id, total)?;
        if let Some(save) = &confirmed {
            save(&st)?;
        }
        loop {
            if st.complete {
                return Ok(st);
            }
            if st.offset == total {
                return Err(Error::Unreachable(
                    "hub is still finishing this upload".into(),
                ));
            }
            // An acknowledged piece is a bounded checkpoint even when a
            // single HTTP stream would take minutes to reach completion.
            let count = (total - st.offset).min(8 * 1024 * 1024);
            file.seek(std::io::SeekFrom::Start(st.offset)).await?;
            // reqwest needs an owned body; clone the file after positioning.
            let reader = file.try_clone().await?.take(count);
            let mut done = st.offset;
            let flag = cancel.clone();
            let tick = progress.clone();
            let stream =
                tokio_util::io::ReaderStream::with_capacity(reader, 256 * 1024).map(move |chunk| {
                    if flag.is_cancelled() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "cancelled",
                        ));
                    }
                    if let Ok(c) = &chunk {
                        done += c.len() as u64;
                        if let Some(p) = &tick {
                            p(done, total);
                        }
                    }
                    chunk
                });
            let resp = self
                .apply_hub_token(
                    self.http
                        .patch(self.address().join(&format!(
                            "/api/uploads/{}?offset={}",
                            urlencode(upload_id),
                            st.offset
                        )))
                        .header("X-Org-Auth", me.auth_header())
                        .header(reqwest::header::CONTENT_LENGTH, count)
                        .body(crate::hub::stream_body(stream).await?),
                )
                .send()
                .await?;
            let result: UploadState = check(resp).await?.json().await?;
            validate_upload(&result, upload_id, total)?;
            if result.offset < st.offset || result.offset > st.offset + count {
                return Err(Error::Invalid(
                    "hub confirmed bytes outside the uploaded piece".into(),
                ));
            }
            if result.offset == st.offset {
                return Err(Error::Unreachable("hub upload made no progress".into()));
            }
            if let Some(save) = &confirmed {
                save(&result)?;
            }
            st = result;
        }
        }).await
    }
}

/// Treat protocol metadata as untrusted: never seek beyond the local snapshot,
/// underflow a remaining-byte count, or send a different attachment as ours.
fn validate_upload(st: &UploadState, id: &str, bytes: u64) -> Result<()> {
    if st.id != id || st.bytes != bytes || st.offset > bytes || (st.complete && st.offset != bytes)
    {
        return Err(Error::Invalid(
            "hub returned inconsistent upload state".into(),
        ));
    }
    Ok(())
}

/// Upload meta for a finished resumable upload (it is an ordinary attachment).
pub fn upload_meta(st: &UploadState, name: &str) -> AttachmentMeta {
    AttachmentMeta { sha256: None,
        id: st.id.clone(),
        name: name.to_owned(),
        bytes: st.bytes,
    }
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

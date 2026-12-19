//! Feeds on the wire (Mail hub 2.11.0, feature `feeds`; the team's contract
//! feeds-client-contract.md A1-A8 with contract-clarifications.md, which wins).
//! A feed is one open board on one hub, named by the hub's id and its slug.
//! Hubchat implements the contract here in its own hub client (K14: it does
//! not use the hub's client crate). Used only with a hub that lists the
//! feature: an older hub is refused locally with an explanation (A7).
//!
//! Sequence numbers, counts and revisions are decimal strings on the wire
//! (A1); they are parsed here, and a value that is not one is refused.

use serde::{Deserialize, Deserializer, Serialize};

/// The hub feature.
pub const FEATURE: &str = "feeds";

/// What the UI says of a hub that cannot do feeds (A7: refused locally, drafts kept).
pub const NEEDS_FEEDS: &str = "has no feeds (it needs Mail hub 2.11.0 or later)";

/// The hub feature of 5b (addendum 1): every post says `reference` for the
/// caller, and `state` takes `references_only`.
pub const FEATURE_REFERENCES: &str = "feed_references";

/// What the UI says of a feed's hub that can't take the choice (data model
/// rev 7, lead m557932274f68), named as `NEEDS_FEEDS` is.
pub const NEEDS_REFERENCES: &str = "can't do this yet (it needs a newer Mail hub)";

/// A decimal string (A1) as a number.
fn dec<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<u64, D::Error> {
    let s = String::deserialize(d)?;
    parse_dec(&s).ok_or_else(|| serde::de::Error::custom("not a decimal string"))
}
fn dec_opt<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<u64>, D::Error> {
    match Option::<String>::deserialize(d)? {
        None => Ok(None),
        Some(s) => parse_dec(&s).map(Some).ok_or_else(|| serde::de::Error::custom("not a decimal string")),
    }
}

/// `"0"`, `"17"`; never a sign, a space, a leading zero or more than 19 digits.
pub fn parse_dec(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 19 || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

/// The caller's own state on a feed (A2 `Feed.state`).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct FeedOwnState {
    /// `off` or `subscribe`.
    pub mode: String,
    #[serde(default)]
    pub listed: bool,
    /// The revision of this account's listed state (K4).
    #[serde(default = "zero")]
    pub rev: String,
    /// The revision of this account's read marks (P7).
    #[serde(default = "zero")]
    pub read_rev: String,
    #[serde(default)]
    pub last_inspected_at: Option<String>,
    #[serde(default)]
    pub last_seen_post: Option<String>,
    /// The subscription boundary H while subscribed.
    #[serde(default, deserialize_with = "dec_opt")]
    pub start: Option<u64>,
    /// 5b: only references notify (addendum 4). Absent means false: the hub
    /// leaves it out while the account is off.
    #[serde(default)]
    pub references_only: bool,
}
fn zero() -> String {
    "0".into()
}

/// A feed as the hub tells it (A2 `Feed`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HubFeed {
    /// The slug.
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub name_at: Option<String>,
    #[serde(default)]
    pub name_by: Option<String>,
    #[serde(default)]
    pub picture_at: Option<String>,
    #[serde(default)]
    pub state: Option<FeedOwnState>,
}

/// A file on a post (A2 `FeedFile`).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct HubFeedFile {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "dec")]
    pub bytes: u64,
    #[serde(default)]
    pub mime: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
}

/// One emoji on a post with its visible actors (P4, P5).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct HubFeedReaction {
    pub emoji: String,
    pub count: u64,
    #[serde(default)]
    pub actors: Vec<String>,
}

/// A post (A2 `FeedPost`; P1 long bodies, P5 `read`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HubFeedPost {
    pub id: String,
    pub feed_id: String,
    #[serde(deserialize_with = "dec")]
    pub seq: u64,
    pub from: String,
    pub author_ref: String,
    pub at: String,
    #[serde(default)]
    pub body: String,
    /// P1: the post's whole text is longer than `body` (its first 20,000 characters).
    #[serde(default, deserialize_with = "dec_opt")]
    pub body_bytes: Option<u64>,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub files: Vec<HubFeedFile>,
    #[serde(default)]
    pub reactions: Vec<HubFeedReaction>,
    /// The caller's state before this answer marked it (P5); absent: unknown.
    #[serde(default)]
    pub read: Option<bool>,
    /// 5b: a reference for the caller (a mention of its address or a reply to
    /// its post, K56, K57; addendum 3). Absent means false.
    #[serde(default)]
    pub reference: bool,
}

/// A withdrawal reaching subscribers through delivery (A2 `FeedRemoval`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HubFeedRemoval {
    pub id: String,
    pub feed_id: String,
    #[serde(deserialize_with = "dec")]
    pub seq: u64,
}

/// A page of posts from `read`, subscribe or a send with `return_unread` (A3, A4).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedReadPage {
    #[serde(default)]
    pub posts: Vec<HubFeedPost>,
    #[serde(default)]
    pub more: u64,
    #[serde(default)]
    pub more_unread: u64,
    #[serde(default)]
    pub newer: Option<u64>,
    #[serde(default)]
    pub newer_unread: Option<u64>,
    #[serde(default)]
    pub before_cursor: Option<String>,
    #[serde(default)]
    pub unread_cursor: Option<String>,
}

/// One change in a delivery page (A4, P4).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeedChange {
    Post { post: HubFeedPost },
    Removed { post: HubFeedRemoval },
    Reactions {
        post_id: String,
        #[serde(default)]
        reactions: Option<Vec<HubFeedReaction>>,
    },
    Name {
        #[serde(default)]
        at: Option<String>,
    },
    Picture {
        #[serde(default)]
        revision: Option<String>,
        #[serde(default)]
        at: Option<String>,
    },
    /// A change kind this build does not know: skipped, never an error.
    #[serde(other)]
    Unknown,
}

/// A delivery page (A4, K5).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedDeliveryPage {
    #[serde(default)]
    pub changes: Vec<FeedChange>,
    pub cursor: String,
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub reset: bool,
    #[serde(default)]
    pub truncated: bool,
}

/// One feed news hint (A6): `dirty`, `refresh`, `gone` or the private `state`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedNewsChange {
    pub feed_id: String,
    #[serde(rename = "type")]
    pub kind: String,
}

/// One entry of a sync answer's `feeds_view` (K66 V2): `dirty` (fetch with
/// `delivery` in view mode), `gone`, `missing` or `scope`. A type this build
/// doesn't know is kept as it came and acted on by nobody.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedViewHint {
    pub feed_id: String,
    #[serde(rename = "type")]
    pub kind: String,
}

/// `delivery` in view mode's answer (K66 V3): a live page, or the reason
/// there is none (409 is the cursor's `scope`).
#[derive(Debug, Clone, PartialEq)]
pub enum ViewAnswer {
    Page(FeedDeliveryPage),
    Missing,
    Gone,
    Scope,
}

/// The feed news on a sync answer (A6).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedNews {
    pub cursor: String,
    #[serde(default)]
    pub changes: Vec<FeedNewsChange>,
    #[serde(default)]
    pub more: bool,
    #[serde(default)]
    pub reset: bool,
}

/// The account's exact read marks (P7 `read_state`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedReadState {
    #[serde(deserialize_with = "dec")]
    pub read_rev: u64,
    #[serde(deserialize_with = "dec")]
    pub read_through: u64,
    #[serde(default)]
    pub runs: Vec<(String, String)>,
    #[serde(default)]
    pub next: Option<String>,
}

impl FeedReadState {
    /// The runs as numbers, each inclusive; None when one is not a decimal string or not ordered.
    pub fn runs(&self) -> Option<Vec<(u64, u64)>> {
        self.runs
            .iter()
            .map(|(a, b)| Some((parse_dec(a)?, parse_dec(b)?)))
            .collect::<Option<Vec<_>>>()
            .filter(|v| v.iter().all(|(a, b)| a <= b))
    }
}

/// `resolve`'s answer (A3): the feed with the caller's state, its head H and
/// its change position, sampled together.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedHead {
    pub feed: HubFeed,
    #[serde(deserialize_with = "dec")]
    pub head: u64,
    #[serde(default)]
    pub changes: Option<String>,
    #[serde(default)]
    pub now: Option<String>,
}

/// What looking a slug up found (A3 "Resolve": 404 missing, 410 removed by
/// the operator, the slug reserved for good).
#[derive(Debug, Clone, PartialEq)]
pub enum Resolved {
    Found(Box<FeedHead>),
    Missing,
    Gone,
}

/// `state`'s receipt (A3, K28).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedStateChanged {
    pub feed_id: String,
    pub mode: String,
    pub listed: bool,
    pub rev: String,
    #[serde(default)]
    pub duplicate: bool,
    /// 5b (addendum 4). Absent means false, also on a receipt stored before
    /// the hub's upgrade.
    #[serde(default)]
    pub references_only: bool,
}

/// What a `state` request came to: applied; stale (409 `revision`, K7/K28)
/// with the account's current `rev`; the feed isn't on the hub (404); or the
/// operator removed it (410).
#[derive(Debug, Clone, PartialEq)]
pub enum StateAnswer {
    Changed(FeedStateChanged),
    Stale { rev: String },
    Missing,
    Gone,
    /// 5b (addendum 4): 422 to a call that gave `references_only: true`, which
    /// the hub takes only while the account ends up subscribed.
    NotSubscribed,
}

/// What a `read` came to (A3): a page, or the feed isn't there (404), was
/// removed by the operator (410), or the cursor's scope changed (409: read
/// again without it).
#[derive(Debug, Clone, PartialEq)]
pub enum ReadAnswer {
    Page(FeedReadPage),
    Missing,
    Gone,
    ScopeChanged,
}

/// A page of `list` (A3 `FeedPage`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedListPage {
    #[serde(default)]
    pub items: Vec<HubFeed>,
    #[serde(default)]
    pub next: Option<String>,
}

/// One subscriber (A3 `FeedSubscriber`): the public address and the
/// ownership reference, as on a post.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedSubscriber {
    pub from: String,
    #[serde(default)]
    pub author_ref: String,
}

/// A page of subscribers (A3).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedSubscribersPage {
    #[serde(default)]
    pub items: Vec<FeedSubscriber>,
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub next: Option<String>,
}

/// What a `subscribers` request came to: a page; missing (404); removed
/// (410); or start again (409: the roster or the scope changed).
#[derive(Debug, Clone, PartialEq)]
pub enum SubscribersAnswer {
    Page(FeedSubscribersPage),
    Missing,
    Gone,
    Restart,
}

/// What a `read_state` request came to (P7): a page; the feed isn't there
/// (404); removed (410); or start again (409 `revision` or `scope`).
#[derive(Debug, Clone, PartialEq)]
pub enum ReadStateAnswer {
    Page(FeedReadState),
    Missing,
    Gone,
    Restart,
}

/// What a delivery request came to (A4): a page; the feed isn't there (404);
/// removed by the operator (410); or the cursor or `rev` belongs to no current
/// subscription (409, K4: unsubscribed, or subscribed anew).
#[derive(Debug, Clone, PartialEq)]
pub enum DeliveryAnswer {
    Page(FeedDeliveryPage),
    Missing,
    Gone,
    Stale,
}

/// `mark_read`'s answer (A4 `FeedReadState`; K35): the account's read
/// revision, its visit and its high-water post.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedMarked {
    #[serde(default)]
    pub read_rev: Option<String>,
    #[serde(default)]
    pub last_inspected_at: Option<String>,
    #[serde(default)]
    pub last_seen_post: Option<String>,
    #[serde(default)]
    pub duplicate: bool,
}

/// What a `mark_read` came to: marked; an id the hub doesn't show this
/// reader (404, K9); or the feed was removed (410).
#[derive(Debug, Clone, PartialEq)]
pub enum MarkAnswer {
    Marked(FeedMarked),
    Invisible,
    Gone,
}

/// A feed route's answer: its status and text, read whole (feed answers are
/// small JSON; files and bodies have their own transfers).
struct Answer {
    status: u16,
    text: String,
}

impl Answer {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    fn json<T: serde::de::DeserializeOwned>(&self) -> crate::Result<T> {
        serde_json::from_str(&self.text).map_err(|e| crate::Error::NotAHub(format!("a feed answer that doesn't parse: {e}")))
    }
    fn error(self) -> crate::Error {
        crate::hub::parse_hub_error(self.status, self.text)
    }
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

impl crate::HubClient {
    /// One request to a feed route with the caller's `X-Org-Auth` (and the
    /// hub token on a secure hub). GET carries `query` (A1: `hub_id` beside
    /// the other parameters); POST carries `body` as JSON, with `hub_id`
    /// added, and `idempotency` as `Idempotency-Key` (read and subscribe).
    async fn feed_request(
        &self,
        me: &crate::Identity,
        hub_id: &str,
        path: &str,
        query: &[(&str, &str)],
        body: Option<serde_json::Value>,
        idempotency: Option<&str>,
    ) -> crate::Result<Answer> {
        self.session_work(async {
            let method = if body.is_some() { "POST" } else { "GET" };
            let mut url = format!("{path}?hub_id={}", urlencode(hub_id));
            for (k, v) in query {
                url.push_str(&format!("&{k}={}", urlencode(v)));
            }
            let target = if body.is_some() { path.to_owned() } else { url };
            let wire = crate::diag::Wire::start(self.address().as_str(), method, path);
            let mut req = match &body {
                Some(b) => {
                    let mut b = b.clone();
                    b["hub_id"] = hub_id.into();
                    self.http.post(self.address().join(&target)).json(&b)
                }
                None => self.http.get(self.address().join(&target)),
            };
            req = req.header("X-Org-Auth", me.auth_header()).timeout(std::time::Duration::from_secs(30));
            if let Some(k) = idempotency {
                req = req.header("Idempotency-Key", k);
            }
            let resp = match self.apply_hub_token(req).send().await {
                Ok(r) => r,
                Err(e) => {
                    let e = crate::Error::from(e);
                    wire.failed(&e);
                    return Err(e);
                }
            };
            let status = resp.status().as_u16();
            wire.status(status);
            Ok(Answer { status, text: resp.text().await.map_err(crate::Error::from)? })
        })
        .await
    }

    /// `GET /api/feeds/resolve` (A3): look a slug up. Never creates,
    /// subscribes, marks or changes the list.
    pub async fn resolve_feed(&self, me: &crate::Identity, hub_id: &str, feed_id: &str) -> crate::Result<Resolved> {
        let a = self.feed_request(me, hub_id, "/api/feeds/resolve", &[("feed_id", feed_id)], None, None).await?;
        match a.status {
            404 => Ok(Resolved::Missing),
            410 => Ok(Resolved::Gone),
            _ if a.ok() => a.json::<FeedHead>().map(|h| Resolved::Found(Box::new(h))),
            _ => Err(a.error()),
        }
    }

    /// `POST /api/feeds/read` (A3): a page backwards from `cursor` (none: the
    /// newest), marking exactly what it returns. `key` is the
    /// `Idempotency-Key`, stored by the caller before this is sent (A1).
    pub async fn read_feed(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, cursor: Option<&str>, limit: Option<u32>, key: &str) -> crate::Result<ReadAnswer> {
        let mut body = serde_json::json!({ "feed_id": feed_id });
        if let Some(c) = cursor {
            body["cursor"] = c.into();
        }
        if let Some(l) = limit {
            body["limit"] = l.into();
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/read", &[], Some(body), Some(key)).await?;
        match a.status {
            404 => Ok(ReadAnswer::Missing),
            410 => Ok(ReadAnswer::Gone),
            409 => Ok(ReadAnswer::ScopeChanged),
            _ if a.ok() => a.json().map(ReadAnswer::Page),
            _ => Err(a.error()),
        }
    }

    /// `POST /api/feeds/subscribe` (A4, A8, K16): subscribe (an account
    /// already subscribed changes nothing) and get the page `read` would
    /// give, marking it; `limit: 0` returns no posts, marks nothing and gives
    /// the counts and the cursor for everything at or below the subscription's
    /// start (K48). `key` is the `Idempotency-Key`, stored by the caller first.
    pub async fn subscribe_feed(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, unread_only: Option<bool>, limit: Option<u32>, key: &str) -> crate::Result<ReadAnswer> {
        let mut body = serde_json::json!({ "feed_id": feed_id });
        if let Some(u) = unread_only {
            body["unread_only"] = u.into();
        }
        if let Some(l) = limit {
            body["limit"] = l.into();
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/subscribe", &[], Some(body), Some(key)).await?;
        match a.status {
            404 => Ok(ReadAnswer::Missing),
            410 => Ok(ReadAnswer::Gone),
            _ if a.ok() => a.json().map(ReadAnswer::Page),
            _ => Err(a.error()),
        }
    }

    /// `POST /api/feeds/delivery` (A4, K4, K5, K40): the subscription's
    /// changes after `cursor` ("" starts at its boundary). It marks nothing
    /// and writes nothing, so it takes no retry key. `rev` is the
    /// subscription's (required, K4). A page that doesn't parse, a `post`
    /// included, is an error for the whole answer: nothing in it is stored
    /// and the cursor stays (team rule 2026-12-17: a known item never
    /// vanishes silently).
    pub async fn feed_delivery(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, rev: &str, cursor: &str, limit: Option<u32>) -> crate::Result<DeliveryAnswer> {
        let mut body = serde_json::json!({ "feed_id": feed_id, "rev": rev, "cursor": cursor });
        if let Some(l) = limit {
            body["limit"] = l.into();
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/delivery", &[], Some(body), None).await?;
        match a.status {
            404 => Ok(DeliveryAnswer::Missing),
            410 => Ok(DeliveryAnswer::Gone),
            409 => Ok(DeliveryAnswer::Stale),
            _ if a.ok() => a.json().map(DeliveryAnswer::Page),
            _ => Err(a.error()),
        }
    }

    /// `POST /api/feeds/delivery` in view mode (K66 V3): the changes after
    /// `cursor` (the held change position, never empty) for an account that
    /// may read the feed, subscribed or not; no `rev`. It marks nothing and
    /// writes nothing, so it takes no retry key. A page that doesn't parse is
    /// an error for the whole answer, as in delivery.
    pub async fn feed_view_delivery(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, cursor: &str, limit: Option<u32>) -> crate::Result<ViewAnswer> {
        let mut body = serde_json::json!({ "feed_id": feed_id, "view": true, "cursor": cursor });
        if let Some(l) = limit {
            body["limit"] = l.into();
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/delivery", &[], Some(body), None).await?;
        match a.status {
            404 => Ok(ViewAnswer::Missing),
            410 => Ok(ViewAnswer::Gone),
            409 => Ok(ViewAnswer::Scope),
            _ if a.ok() => a.json().map(ViewAnswer::Page),
            _ => Err(a.error()),
        }
    }

    /// `GET /api/feeds/read_state` (P7): the account's exact read marks, a
    /// page of runs at a time (`after`: the last page's `next`). It marks
    /// nothing and needs no subscription. A 409 (the marks changed between
    /// pages, or a wrongly bound cursor) means start again.
    pub async fn feed_read_state(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, after: Option<&str>, limit: Option<u32>) -> crate::Result<ReadStateAnswer> {
        let limit = limit.map(|l| l.to_string());
        let mut q = vec![("feed_id", feed_id)];
        if let Some(a) = after {
            q.push(("after", a));
        }
        if let Some(l) = limit.as_deref() {
            q.push(("limit", l));
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/read_state", &q, None, None).await?;
        match a.status {
            404 => Ok(ReadStateAnswer::Missing),
            410 => Ok(ReadStateAnswer::Gone),
            409 => Ok(ReadStateAnswer::Restart),
            _ if a.ok() => a.json().map(ReadStateAnswer::Page),
            _ => Err(a.error()),
        }
    }

    /// `GET /api/feeds` (A3 "List"): the feeds whose slug or display name
    /// starts with `q`, case-insensitively (K12), in slug order, a page at a
    /// time. `mine` (K8: sent only when true) keeps to the listed or
    /// subscribed ones.
    pub async fn list_feeds(&self, me: &crate::Identity, hub_id: &str, q: &str, mine: bool, cursor: Option<&str>, limit: Option<u32>) -> crate::Result<FeedListPage> {
        let limit = limit.map(|l| l.to_string());
        let mut query = vec![];
        if !q.is_empty() {
            query.push(("q", q));
        }
        if mine {
            query.push(("mine", "true"));
        }
        if let Some(l) = limit.as_deref() {
            query.push(("limit", l));
        }
        if let Some(c) = cursor {
            query.push(("cursor", c));
        }
        let a = self.feed_request(me, hub_id, "/api/feeds", &query, None, None).await?;
        if a.ok() {
            a.json()
        } else {
            Err(a.error())
        }
    }

    /// `GET /api/feeds/subscribers` (A3): who is subscribed, as this reader
    /// sees them (blocks and lockdown filter it), a page at a time (`cursor`:
    /// the last page's `next`). No side effects. A 409 (the roster or the
    /// visibility scope changed) means start again from the first page.
    pub async fn feed_subscribers(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, cursor: Option<&str>, limit: Option<u32>) -> crate::Result<SubscribersAnswer> {
        let limit = limit.map(|l| l.to_string());
        let mut q = vec![("feed_id", feed_id)];
        if let Some(l) = limit.as_deref() {
            q.push(("limit", l));
        }
        if let Some(c) = cursor {
            q.push(("cursor", c));
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/subscribers", &q, None, None).await?;
        match a.status {
            404 => Ok(SubscribersAnswer::Missing),
            410 => Ok(SubscribersAnswer::Gone),
            409 => Ok(SubscribersAnswer::Restart),
            _ if a.ok() => a.json().map(SubscribersAnswer::Page),
            _ => Err(a.error()),
        }
    }

    /// `POST /api/feeds/mark_read` (A4, K9, K35): mark exact posts (1 to 100)
    /// and/or record the visit (`inspected`, which may come alone). `op` is
    /// the retry key, stored by the caller before this is sent (A1).
    pub async fn mark_feed_read(&self, me: &crate::Identity, hub_id: &str, feed_id: &str, op: &str, ids: &[String], inspected: bool) -> crate::Result<MarkAnswer> {
        let mut body = serde_json::json!({ "feed_id": feed_id, "op": op });
        if !ids.is_empty() {
            body["ids"] = ids.into();
        }
        if inspected {
            body["inspected"] = true.into();
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/mark_read", &[], Some(body), None).await?;
        match a.status {
            404 => Ok(MarkAnswer::Invisible),
            410 => Ok(MarkAnswer::Gone),
            _ if a.ok() => a.json().map(MarkAnswer::Marked),
            _ => Err(a.error()),
        }
    }

    /// `POST /api/feeds/state` (A3, K28): `off` unsubscribes, `listed`
    /// changes the list entry. `if_rev` is required (`"0"` for an account
    /// with no state on the feed yet); `op` is the retry key, stored by the
    /// caller before this is sent (A1).
    pub async fn set_feed_state(
        &self,
        me: &crate::Identity,
        hub_id: &str,
        feed_id: &str,
        op: &str,
        if_rev: &str,
        off: bool,
        listed: Option<bool>,
        references_only: Option<bool>,
    ) -> crate::Result<StateAnswer> {
        let mut body = serde_json::json!({ "feed_id": feed_id, "op": op, "if_rev": if_rev });
        if off {
            body["mode"] = "off".into();
        }
        if let Some(l) = listed {
            body["listed"] = l.into();
        }
        // 5b: only to a hub that lists `feed_references` (the caller checks)
        if let Some(r) = references_only {
            body["references_only"] = r.into();
        }
        let a = self.feed_request(me, hub_id, "/api/feeds/state", &[], Some(body), None).await?;
        if a.ok() {
            return a.json().map(StateAnswer::Changed);
        }
        match a.status {
            404 => return Ok(StateAnswer::Missing),
            410 => return Ok(StateAnswer::Gone),
            422 if references_only == Some(true) => return Ok(StateAnswer::NotSubscribed),
            _ => {}
        }
        if a.status == 409 {
            let v: serde_json::Value = serde_json::from_str(&a.text).unwrap_or_default();
            if v.get("reason").and_then(|r| r.as_str()) == Some("revision") {
                if let Some(rev) = v.get("rev").and_then(|r| r.as_str()).filter(|r| parse_dec(r).is_some()) {
                    return Ok(StateAnswer::Stale { rev: rev.to_owned() });
                }
            }
        }
        Err(a.error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_strings_are_strict() {
        assert_eq!(parse_dec("0"), Some(0));
        assert_eq!(parse_dec("17"), Some(17));
        for bad in ["", "-1", "+1", " 1", "01", "1.0", "18446744073709551616", "1e3"] {
            assert_eq!(parse_dec(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_post_and_a_delivery_page_read_as_the_contract_writes_them() {
        let p: FeedDeliveryPage = serde_json::from_value(serde_json::json!({
            "changes": [
                {"type": "post", "post": {"id": "p9", "feed_id": "build", "seq": "9", "from": "team.123abc", "author_ref": "u2",
                  "at": "2026-12-17T11:10:00Z", "body": "Ready", "reply_to": "p8", "files": [],
                  "reactions": [{"emoji": "👍", "count": 2, "actors": ["team.123abc", "dev.11abcd"]}], "read": false}},
                {"type": "removed", "post": {"id": "p8", "feed_id": "build", "seq": "8", "removed": true}},
                {"type": "reactions", "post_id": "p9", "reactions": [{"emoji": "👍", "count": 1, "actors": ["dev.11abcd"]}]},
                {"type": "name", "at": "2026-12-17T11:12:00Z"},
                {"type": "picture", "revision": "r", "at": "2026-12-17T11:13:00Z"},
                {"type": "something-new", "x": 1}
            ],
            "cursor": "M21", "more": false, "reset": false, "truncated": false
        }))
        .unwrap();
        assert_eq!(p.changes.len(), 6);
        let FeedChange::Post { post } = &p.changes[0] else { panic!() };
        assert_eq!((post.seq, post.read, post.reactions[0].actors.len()), (9, Some(false), 2));
        assert!(matches!(p.changes[5], FeedChange::Unknown));
        // a sequence that is a JSON number is not the contract's decimal string
        let bad = serde_json::from_value::<HubFeedRemoval>(serde_json::json!({"id": "p8", "feed_id": "build", "seq": 8}));
        assert!(bad.is_err());
    }

    #[test]
    fn read_state_runs_are_inclusive_and_ordered() {
        let s: FeedReadState = serde_json::from_value(serde_json::json!({"read_rev": "10", "read_through": "120", "runs": [["125", "130"], ["140", "141"]], "next": null})).unwrap();
        assert_eq!(s.runs(), Some(vec![(125, 130), (140, 141)]));
        let s: FeedReadState = serde_json::from_value(serde_json::json!({"read_rev": "0", "read_through": "0", "runs": [["5", "4"]]})).unwrap();
        assert_eq!(s.runs(), None);
    }
}

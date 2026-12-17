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

//! Feeds as this device keeps them (Mail hub 2.11.0, feature `feeds`; the
//! team's feeds-data-model.md rev 2). A feed is named by the hub's own id and
//! its slug (`#<hub_id>/<slug>` is its key, `feed_key`); one hub under two
//! saved URLs is one row, routed through `feeds.hub` (lead 2026-12-17,
//! question 1 = A). Store migration 33 (feeds.sql) holds the whole feature.
//! The hub's wire types are in `crate::hub_feeds`.
use super::*;

use crate::hub_feeds::{HubFeed, HubFeedPost, HubFeedReaction};
use crate::pictures::PictureMeta;

// RED STUB (tests first): the real bodies come in the next commit.
pub fn feed_key(_hub_id: &str, _slug: &str) -> String { String::new() }
pub fn feed_of(_key: &str) -> Option<(&str, &str)> { None }
pub fn feed_mention_hub(_hub_id: &str, _my_hub_ids: &[String]) -> String { String::new() }
pub fn feed_mention(_hub_id: &str, _slug: &str, _my_hub_ids: &[String]) -> String { String::new() }
pub fn feed_link(_hub_id: &str, _slug: &str) -> String { String::new() }

/// The last post a feed row shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedLast {
    pub post_id: String,
    pub from: String,
    pub preview: String,
    pub files: u64,
    pub at: String,
    pub removed: bool,
    pub outgoing: bool,
}

/// One feed in this device's list, as the window shows it (api.ts `Feed`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Feed {
    pub key: String,
    pub hub: String,
    pub hub_id: String,
    pub slug: String,
    pub name: Option<String>,
    pub name_by: Option<String>,
    pub name_at: Option<String>,
    pub picture: Option<PictureMeta>,
    pub picture_by: Option<String>,
    pub picture_at: Option<String>,
    /// `inspecting` or `subscribed`.
    pub state: String,
    pub listed: bool,
    /// Subscribed feeds only; 0 while inspecting (design 5.1).
    pub unread: u64,
    pub sort_at: Option<String>,
    pub last: Option<FeedLast>,
    pub mention: String,
    pub link: String,
    pub pending_create: bool,
    pub gone: bool,
    /// Filled by the engine from the hub's connection; the store says None.
    pub unavailable: Option<String>,
}

/// A file on a post (api.ts `FeedFile`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedFile {
    pub id: Option<String>,
    pub local_id: String,
    pub name: String,
    pub bytes: u64,
    pub mime: Option<String>,
    pub source: Option<String>,
    pub local_path: Option<String>,
    pub state: String,
    pub error: Option<String>,
}

/// One emoji on a post (api.ts `FeedReaction`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedReaction {
    pub emoji: String,
    pub count: u64,
    pub actors: Vec<String>,
    pub mine: bool,
}

/// What a reply quotes (api.ts `FeedQuote`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedQuote {
    pub id: String,
    pub seq: Option<String>,
    pub from: Option<String>,
    pub preview: Option<String>,
}

/// A cached post as the window shows it (api.ts `FeedPost`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedPost {
    pub id: String,
    pub key: String,
    pub seq: String,
    pub from: String,
    pub author_ref: String,
    pub outgoing: bool,
    pub at: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_bytes: Option<u64>,
    pub reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<FeedQuote>,
    pub files: Vec<FeedFile>,
    pub reactions: Vec<FeedReaction>,
    pub removed: bool,
    pub unread: bool,
    pub was_unread: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skipped_above: bool,
}

/// How posts came to this device: a marking `read` (subscribe and a send's
/// returned posts too) marks what it returns; delivery marks nothing (A3, A4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Came {
    Read,
    Delivery,
}

/// What `put_posts` did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PutPosts {
    /// Posts new to this device.
    pub added: u64,
    /// Of the posts a read returned: those that were unread before it.
    pub were_unread: u64,
}

// Per-URL keys (forget_hub_sync forgets every one with its URL).
pub(crate) fn hub_id_key(url: &str) -> String {
    format!("hub.hub_id.{url}")
}
pub(crate) fn hub_feeds_key(url: &str) -> String {
    format!("hub.feeds.{url}")
}
pub(crate) fn hub_max_feed_history_key(url: &str) -> String {
    format!("hub.max_feed_history.{url}")
}
/// The opt-in feed news cursor on that URL's sync (A6).
pub(crate) fn feeds_news_key(url: &str) -> String {
    format!("feeds.news.{url}")
}
/// A news reset is being rebuilt from that URL (A6: saved with the replacement cursor).
pub(crate) fn feeds_news_rebuild_key(url: &str) -> String {
    format!("feeds.news_rebuild.{url}")
}

pub(super) fn forget_hub(_tx: &rusqlite::Transaction, _url: &str) -> rusqlite::Result<()> { Ok(()) }

impl Store {
    pub fn set_hub_feeds(&self, _url: &str, _hub_id: Option<&str>, _feeds: bool, _max_feed_history: Option<u32>) -> Result<()> { Ok(()) }
    pub fn hub_feeds(&self, _url: &str) -> Result<(Option<String>, bool, Option<u32>)> { Ok((None, false, None)) }
    pub fn hear_feed(&self, _url: &str, _hub_id: &str, _f: &HubFeed) -> Result<bool> { Ok(false) }
    pub fn feeds(&self, _me: &str) -> Result<Vec<Feed>> { Ok(vec![]) }
    pub fn put_posts(&self, _hub_id: &str, _slug: &str, _posts: &[HubFeedPost], _came: Came, _me: &str) -> Result<PutPosts> { Ok(PutPosts::default()) }
    pub fn remove_feed_post(&self, _hub_id: &str, _slug: &str, _id: &str) -> Result<bool> { Ok(false) }
    pub fn set_feed_reactions(&self, _hub_id: &str, _slug: &str, _id: &str, _reactions: &[HubFeedReaction]) -> Result<bool> { Ok(false) }
    pub fn feed_posts(&self, _hub_id: &str, _slug: &str, _me: &str) -> Result<Vec<FeedPost>> { Ok(vec![]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub_feeds::FeedOwnState;

    const HUB: &str = "http://one.invalid:7370";
    const HUB2: &str = "http://two.invalid:7370";
    const OTHER: &str = "http://three.invalid:7370";
    const ID: &str = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
    const ID3: &str = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
    const ME: &str = "me.000000";
    const ORG: &str = "acme.111111";

    fn store() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.add_hub(HUB, "t0").unwrap();
        s.add_hub(HUB2, "t1").unwrap();
        s.add_hub(OTHER, "t2").unwrap();
        // one hub under two saved URLs, and another hub
        s.set_hub_feeds(HUB, Some(ID), true, Some(256)).unwrap();
        s.set_hub_feeds(HUB2, Some(ID), true, Some(256)).unwrap();
        s.set_hub_feeds(OTHER, Some(ID3), true, None).unwrap();
        s
    }
    fn feed(slug: &str, mode: &str, listed: bool) -> HubFeed {
        HubFeed {
            id: slug.into(),
            name: None,
            name_at: None,
            name_by: None,
            picture_at: None,
            state: Some(FeedOwnState {
                mode: mode.into(),
                listed,
                rev: "1".into(),
                read_rev: "0".into(),
                last_inspected_at: Some("2026-12-17T09:00:00.000Z".into()),
                last_seen_post: None,
                start: (mode == "subscribe").then_some(0),
            }),
        }
    }
    fn post(slug: &str, seq: u64, from: &str, read: Option<bool>) -> HubFeedPost {
        serde_json::from_value(serde_json::json!({
            "id": format!("p{seq}"), "feed_id": slug, "seq": seq.to_string(), "from": from, "author_ref": "u1",
            "at": format!("2026-12-17T10:{:02}:00.000Z", seq % 60), "body": format!("post {seq}"), "reply_to": null,
            "files": [], "reactions": [], "read": read
        }))
        .unwrap()
    }

    #[test]
    fn a_feed_key_is_the_hub_id_and_the_slug_and_never_a_chat_key() {
        assert_eq!(feed_key(ID, "shop-app"), format!("#{ID}/shop-app"));
        assert_eq!(feed_of(&feed_key(ID, "shop-app")), Some((ID, "shop-app")));
        for k in ["acme.111111", "acme.111111/release-notes", "#", "#x", "#/a", "#a/Bad", "#a/a--b"] {
            assert_eq!(feed_of(k), None, "{k}");
        }
        assert_eq!(feed_link(ID, "shop-app"), format!("hubchat://feed?hub={ID}&feed=shop-app"));
    }

    /// K18 and the team's shared fixture (tools/feed-mention-fixture.json, pinned by tools/feedkey.test.ts too).
    #[test]
    fn the_mention_follows_k18_and_every_write_row_of_the_shared_fixture() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../tools/feed-mention-fixture.json")).unwrap();
        let id = |h: &str| fx["_hubs"][h].as_str().map(str::to_owned).unwrap_or_else(|| h.to_owned());
        let rows = fx["write"].as_array().unwrap();
        assert!(rows.len() >= 13);
        for row in rows {
            let hubs: Vec<String> = row["hubs"].as_array().unwrap().iter().map(|h| id(h.as_str().unwrap())).collect();
            let got = feed_mention(&id(row["hub"].as_str().unwrap()), row["slug"].as_str().unwrap(), &hubs);
            assert_eq!(got, row["mention"].as_str().unwrap(), "{row}");
        }
    }

    #[test]
    fn a_listed_or_subscribed_feed_is_a_row_and_one_hub_under_two_urls_keeps_one() {
        let s = store();
        assert!(s.hear_feed(HUB, ID, &feed("shop-app", "off", true)).unwrap());
        // the same feed heard through the hub's second URL: still one row, routed as before
        s.hear_feed(HUB2, ID, &feed("shop-app", "off", true)).unwrap();
        // the same slug on another hub is another feed
        s.hear_feed(OTHER, ID3, &feed("shop-app", "subscribe", false)).unwrap();
        // known to this device but neither listed nor subscribed: no row
        s.hear_feed(HUB, ID, &feed("design-review", "off", false)).unwrap();
        let rows = s.feeds(ME).unwrap();
        let got: Vec<_> = rows.iter().map(|f| (f.key.as_str(), f.hub.as_str(), f.state.as_str(), f.listed)).collect();
        let k1 = feed_key(ID3, "shop-app");
        let k2 = feed_key(ID, "shop-app");
        let mut want = vec![(k1.as_str(), OTHER, "subscribed", true), (k2.as_str(), HUB, "inspecting", true)];
        want.sort();
        assert_eq!(got, want);
        let f = rows.iter().find(|f| f.hub_id == ID).unwrap();
        assert_eq!(f.mention, "@feed:96f6f426/shop-app");
        // nothing the list shows changed: said so
        assert!(!s.hear_feed(HUB2, ID, &feed("shop-app", "off", true)).unwrap());
    }

    #[test]
    fn unread_counts_only_while_subscribed_and_never_our_own_posts() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.hear_feed(HUB, ID, &feed("notes", "off", true)).unwrap();
        let did = s.put_posts(ID, "build", &[post("build", 1, ORG, Some(false)), post("build", 2, ME, Some(false)), post("build", 3, ORG, None)], Came::Delivery, ME).unwrap();
        assert_eq!(did.added, 3);
        s.put_posts(ID, "notes", &[post("notes", 1, ORG, Some(false))], Came::Delivery, ME).unwrap();
        let rows = s.feeds(ME).unwrap();
        let unread = |slug: &str| rows.iter().find(|f| f.slug == slug).unwrap().unread;
        assert_eq!(unread("build"), 2);
        assert_eq!(unread("notes"), 0, "an inspected feed never counts");
        let posts = s.feed_posts(ID, "build", ME).unwrap();
        assert_eq!(posts.iter().map(|p| (p.seq.as_str(), p.unread, p.outgoing, p.was_unread)).collect::<Vec<_>>(), [("1", true, false, false), ("2", false, true, false), ("3", true, false, false)]);
    }

    #[test]
    fn a_read_page_marks_what_it_returns_and_keeps_the_pre_read_flags_while_delivery_never_undoes_a_mark() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let did = s.put_posts(ID, "build", &[post("build", 1, ORG, Some(true)), post("build", 2, ORG, Some(false)), post("build", 3, ME, Some(false))], Came::Read, ME).unwrap();
        assert_eq!(did, PutPosts { added: 3, were_unread: 1 });
        // a later delivery of the same post with the hub's older flag: still read here
        s.put_posts(ID, "build", &[post("build", 2, ORG, Some(false))], Came::Delivery, ME).unwrap();
        let posts = s.feed_posts(ID, "build", ME).unwrap();
        assert_eq!(posts.iter().map(|p| (p.seq.as_str(), p.unread, p.was_unread)).collect::<Vec<_>>(), [("1", false, false), ("2", false, true), ("3", false, false)]);
        assert_eq!(s.feeds(ME).unwrap()[0].unread, 0);
    }

    #[test]
    fn a_subscribed_row_sorts_by_its_newest_post_and_an_inspected_one_by_your_last_visit() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let mut notes = feed("notes", "off", true);
        notes.state.as_mut().unwrap().last_seen_post = Some("p1".into());
        s.hear_feed(HUB, ID, &notes).unwrap();
        s.put_posts(ID, "build", &[post("build", 7, ORG, None), post("build", 9, ORG, None)], Came::Delivery, ME).unwrap();
        s.put_posts(ID, "notes", &[post("notes", 1, ORG, Some(true)), post("notes", 2, ORG, Some(false))], Came::Read, ME).unwrap();
        let rows = s.feeds(ME).unwrap();
        let build = rows.iter().find(|f| f.slug == "build").unwrap();
        assert_eq!((build.sort_at.as_deref(), build.last.as_ref().map(|l| l.post_id.as_str())), (Some("2026-12-17T10:09:00.000Z"), Some("p9")));
        // the inspected row stays as you left it: the post you last saw, and when you were there
        let notes = rows.iter().find(|f| f.slug == "notes").unwrap();
        assert_eq!((notes.sort_at.as_deref(), notes.last.as_ref().map(|l| l.post_id.as_str())), (Some("2026-12-17T09:00:00.000Z"), Some("p1")));
    }

    #[test]
    fn a_removed_post_keeps_its_line_without_text_and_a_later_copy_does_not_bring_it_back() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ORG, None)], Came::Delivery, ME).unwrap();
        assert!(s.remove_feed_post(ID, "build", "p1").unwrap());
        s.put_posts(ID, "build", &[post("build", 1, ORG, None)], Came::Delivery, ME).unwrap();
        let p = &s.feed_posts(ID, "build", ME).unwrap()[0];
        assert_eq!((p.removed, p.body.as_str(), p.unread), (true, "", false));
        assert_eq!(s.feeds(ME).unwrap()[0].unread, 0);
    }

    #[test]
    fn removing_a_saved_url_moves_its_feeds_to_another_url_of_the_same_hub_or_forgets_them() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.hear_feed(OTHER, ID3, &feed("notes", "off", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ORG, None)], Came::Delivery, ME).unwrap();
        s.set_meta(&feeds_news_key(HUB), "N7").unwrap();
        s.remove_hub(HUB).unwrap();
        let rows = s.feeds(ME).unwrap();
        // rows come in key order: the other hub's id sorts first
        assert_eq!(rows.iter().map(|f| (f.slug.as_str(), f.hub.as_str())).collect::<Vec<_>>(), [("notes", OTHER), ("build", HUB2)]);
        assert_eq!(s.feed_posts(ID, "build", ME).unwrap().len(), 1, "the cache stays with the feed");
        // every per-URL feed key went with the URL
        for k in [feeds_news_key(HUB), hub_id_key(HUB), hub_feeds_key(HUB), hub_max_feed_history_key(HUB)] {
            assert_eq!(s.meta(&k).unwrap(), None, "{k}");
        }
        // the last URL of a hub: its feeds go with it
        s.remove_hub(OTHER).unwrap();
        assert_eq!(s.feeds(ME).unwrap().iter().map(|f| f.slug.as_str()).collect::<Vec<_>>(), ["build"]);
    }
}

//! Feeds as this device keeps them (Mail hub 2.11.0, feature `feeds`; the
//! team's feeds-data-model.md rev 2). A feed is named by the hub's own id and
//! its slug (`#<hub_id>/<slug>` is its key, `feed_key`); one hub under two
//! saved URLs is one row, routed through `feeds.hub` (lead 2026-12-17,
//! question 1 = A). Store migration 33 (feeds.sql) holds the whole feature.
//! The hub's wire types are in `crate::hub_feeds`.
use super::*;

use crate::hub_feeds::{FeedChange, FeedDeliveryPage, FeedReadPage, HubFeed, HubFeedPost, HubFeedReaction};
use crate::hub_names::HubNames;
use crate::pictures::PictureMeta;

/// A feed's key: `#<hub_id>/<slug>`. A client address never holds `#`, so a
/// feed key is never a chat key (src/lib/feedkey.ts is its twin).
pub fn feed_key(hub_id: &str, slug: &str) -> String {
    format!("#{hub_id}/{slug}")
}

/// A feed key split back into the hub's id and the slug.
pub fn feed_of(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix('#')?;
    let (hub_id, slug) = rest.rsplit_once('/')?;
    let hub_ok = !hub_id.is_empty() && !hub_id.chars().any(|c| c.is_whitespace() || matches!(c, '/' | '#' | '?' | '&'));
    (hub_ok && crate::chat::valid_thread(slug)).then_some((hub_id, slug))
}

/// `@feed:<h>/<slug>` as the owner of the hubs `mine` writes it (K18, hub_names.rs).
pub fn feed_mention(hub_id: &str, slug: &str, mine: &[(String, HubNames)]) -> String {
    format!("@feed:{}/{slug}", crate::hub_names::mention_hub(hub_id, mine))
}

/// `hubchat://feed?hub=<hub_id>&feed=<slug>` (lead 2026-12-17, question 2 = A).
/// What `Store::wipe` deletes of the feeds: every feed table, by plain DELETEs
/// so their triggers queue the on-disk leftovers (`feed_stage_deleted`: staged
/// copies to staging_gc; `feed_download_partial_deleted` and
/// `feed_abandon_export_delete`: partials to download_gc, half-done exports to
/// export_abandoned). The jobs go first, before a cascade could take them.
pub(super) const WIPE_FEEDS: &str = "DELETE FROM feed_download_jobs; DELETE FROM feed_files;
     DELETE FROM feed_pending_reactions; DELETE FROM feed_outbox; DELETE FROM feed_marks_owed; DELETE FROM feed_ops;
     DELETE FROM feed_gaps; DELETE FROM feed_read_runs; DELETE FROM feed_news_due; DELETE FROM feed_transfer_failures; DELETE FROM feed_posts;
     DELETE FROM feeds;";

pub fn feed_link(hub_id: &str, slug: &str) -> String {
    format!("hubchat://feed?hub={hub_id}&feed={slug}")
}

/// A feed row's link in the lists of one identity (the tray, the Jump List, Android's shortcuts; K53): the
/// feed link with `owner`, so an entry left over after an identity switch opens nothing. None: not a feed key.
pub fn owned_feed_link(key: &str, owner: &str) -> Option<String> {
    let (hub_id, slug) = feed_of(key)?;
    let mut url = url::Url::parse(&feed_link(hub_id, slug)).ok()?;
    url.query_pairs_mut().append_pair("owner", owner);
    Some(url.into())
}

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
    /// None, or a meta whose `sha256` is None (a clear's record, K29): no picture.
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
    /// This device knows the feed has no post (its head is 0); with `last`
    /// null and this false the row leaves its preview blank (lead m39a9c1c44869).
    pub empty: bool,
    pub mention: String,
    pub link: String,
    pub pending_create: bool,
    pub gone: bool,
    /// Filled by the engine from the hub's connection; the store says None.
    pub unavailable: Option<String>,
    /// 5b (data model rev 7): only references notify; false while inspecting.
    pub references_only: bool,
    /// 5b: of `unread`, the posts the hub marked as a reference; 0 while inspecting.
    pub unread_references: u64,
    /// 5b: why the choice can't be made on this feed's hub now; filled by the
    /// engine as `unavailable` is, the store says None.
    pub references_unavailable: Option<String>,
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
    /// The download's durable state (write path, `feed_download_jobs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<crate::store::DownloadStatus>,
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
    /// Own post not on the hub yet: queued | sending | failed (write path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Reactions queued to go out (write path).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending_reactions: Vec<FeedPendingReaction>,
}

/// A reaction waiting to go out (api.ts `FeedPost.pending_reactions`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedPendingReaction {
    pub emoji: String,
    /// "add" | "remove"
    pub op: String,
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
    /// Of the posts new to this device that a read returned: those that were
    /// unread before it (api.ts `FeedLoaded.were_unread`).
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
/// The short names the hub announced (hub_names.rs), as JSON.
pub(crate) fn hub_names_key(url: &str) -> String {
    format!("hub.names.{url}")
}
/// The URL's last /healthz listed `feed_references` (5b).
pub(crate) fn hub_feed_references_key(url: &str) -> String {
    format!("hub.feed_references.{url}")
}
/// The opt-in feed news cursor on that URL's sync (A6).
pub(crate) fn feeds_news_key(url: &str) -> String {
    format!("feeds.news.{url}")
}
/// A news reset is being rebuilt from that URL (A6: saved with the replacement cursor).
pub(crate) fn feeds_news_rebuild_key(url: &str) -> String {
    format!("feeds.news_rebuild.{url}")
}

/// Every saved URL's hub id (empty: never told) and names (the K18 writer's hubs).
fn known_hubs(c: &Connection) -> rusqlite::Result<Vec<(String, HubNames)>> {
    let mut q = c.prepare(
        "SELECT COALESCE(m.value, ''), n.value FROM hubs h LEFT JOIN meta m ON m.key = 'hub.hub_id.' || h.url
           LEFT JOIN meta n ON n.key = 'hub.names.' || h.url ORDER BY h.added_at, h.url",
    )?;
    let v = q.query_map([], |r| Ok((r.get(0)?, names_of(r.get::<_, Option<String>>(1)?.as_deref()))))?.collect();
    v
}

fn names_of(kept: Option<&str>) -> HubNames {
    kept.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_else(HubNames::unknown)
}

/// Each reply's quote, from the table (one lookup for the cached posts and
/// the outbox's): shown (from, seq, preview), removed (seq only), not on
/// this device (id only).
fn quote_replies(c: &Connection, hub_id: &str, slug: &str, posts: &mut [FeedPost]) -> rusqlite::Result<()> {
    for p in posts.iter_mut() {
        let Some(parent) = p.reply_to.clone() else { continue };
        let q = c
            .query_row(
                "SELECT seq, sender, body, removed FROM feed_posts WHERE hub_id=? AND slug=? AND id=?",
                [hub_id, slug, parent.as_str()],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?)),
            )
            .optional()?;
        p.quote = Some(match q {
            Some((seq, from, body, false)) => {
                let line = post_line(c, hub_id, slug, &parent, &body)?;
                FeedQuote { id: parent, seq: Some(seq.to_string()), from: Some(from), preview: Some(line) }
            }
            Some((seq, _, _, true)) => FeedQuote { id: parent, seq: Some(seq.to_string()), from: None, preview: None },
            None => FeedQuote { id: parent, seq: None, from: None, preview: None },
        });
    }
    Ok(())
}

fn preview(body: &str) -> String {
    let one: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(120).collect()
}

/// A post in one line, for the feed's row and for a quote of a post that isn't loaded: its text, or the file name of a
/// voice note posted without any, as a chat's row and quotes have it (docs/voice-notes.md).
fn post_line(c: &Connection, hub_id: &str, slug: &str, id: &str, body: &str) -> rusqlite::Result<String> {
    let line = preview(body);
    if !line.is_empty() {
        return Ok(line);
    }
    let mut q = c.prepare("SELECT name FROM feed_files WHERE hub_id=? AND slug=? AND post_id=? ORDER BY position")?;
    let names = q.query_map([hub_id, slug, id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(match &names[..] {
        [name] if crate::media::is_voice_note(name) => name.clone(),
        _ => line,
    })
}

/// Remove a saved URL's feeds (called with `remove_hub`): a feed reached
/// through it moves to another saved URL with the same hub id; with none left,
/// the feed and everything kept for it go.
pub(super) fn forget_hub(tx: &rusqlite::Transaction, url: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE feeds SET hub = (SELECT h.url FROM hubs h JOIN meta m ON m.key = 'hub.hub_id.' || h.url
                                  WHERE m.value = feeds.hub_id AND h.url <> ?1 ORDER BY h.added_at, h.url LIMIT 1)
         WHERE hub = ?1 AND EXISTS (SELECT 1 FROM hubs h JOIN meta m ON m.key = 'hub.hub_id.' || h.url
                                    WHERE m.value = feeds.hub_id AND h.url <> ?1)",
        [url],
    )?;
    tx.execute("DELETE FROM feeds WHERE hub = ?1", [url])?;
    tx.execute(
        "DELETE FROM feed_news_due WHERE hub_id NOT IN (SELECT m.value FROM hubs h JOIN meta m ON m.key = 'hub.hub_id.' || h.url WHERE h.url <> ?1)",
        [url],
    )?;
    Ok(())
}

impl Store {
    /// What a saved URL's /healthz said for feeds: the hub's own id, whether it
    /// has `feeds`, and its `max_feed_history` (A1). Kept per URL; written by
    /// every session (`Engine::session`, a reprobe too). Returns whether the
    /// record changed.
    pub fn set_hub_feeds(&self, url: &str, hub_id: Option<&str>, feeds: bool, max_feed_history: Option<u32>) -> Result<bool> {
        let before = self.hub_feeds(url)?;
        let after = (hub_id.map(str::to_owned), feeds, max_feed_history);
        if before == after {
            return Ok(false);
        }
        self.with(|c| {
            let tx = c.transaction()?;
            let put = |k: String, v: Option<String>| match v {
                Some(v) => tx.execute("INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [k, v]).map(|_| ()),
                None => tx.execute("DELETE FROM meta WHERE key=?", [k]).map(|_| ()),
            };
            if before.0 != after.0 {
                super::store_membership::detach(&tx, url)?;
            }
            put(hub_id_key(url), hub_id.map(str::to_owned))?;
            put(hub_feeds_key(url), feeds.then(|| "yes".to_owned()))?;
            put(hub_max_feed_history_key(url), max_feed_history.map(|m| m.to_string()))?;
            tx.commit()
        })?;
        Ok(true)
    }

    /// Whether a saved URL's last /healthz listed `feed_references` (5b).
    /// Returns whether the record changed.
    pub fn set_hub_feed_references(&self, url: &str, on: bool) -> Result<bool> {
        if self.hub_feed_references(url)? == on {
            return Ok(false);
        }
        let key = hub_feed_references_key(url);
        self.with(|c| match on {
            true => c.execute("INSERT INTO meta(key,value) VALUES(?,'yes') ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key]).map(|_| ()),
            false => c.execute("DELETE FROM meta WHERE key=?", [key]).map(|_| ()),
        })?;
        Ok(true)
    }

    /// Whether a saved URL's last /healthz listed `feed_references` (5b).
    pub fn hub_feed_references(&self, url: &str) -> Result<bool> {
        Ok(self.meta(&hub_feed_references_key(url))?.is_some())
    }

    /// The short names a saved URL's hub announced, kept while it can't be reached. Kept too when it announced
    /// none, which isn't the same as never having told. Returns whether they changed.
    pub fn set_hub_names(&self, url: &str, names: &HubNames) -> Result<bool> {
        if self.hub_names(url)? == *names {
            return Ok(false);
        }
        let (key, kept) = (hub_names_key(url), serde_json::to_string(names).unwrap_or_default());
        self.with(|c| c.execute("INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key, kept]))?;
        Ok(true)
    }

    pub fn hub_names(&self, url: &str) -> Result<HubNames> {
        Ok(names_of(self.meta(&hub_names_key(url))?.as_deref()))
    }

    /// The hub id a saved URL last reported, whether it has feeds, and its cap.
    pub fn hub_feeds(&self, url: &str) -> Result<(Option<String>, bool, Option<u32>)> {
        Ok((
            self.meta(&hub_id_key(url))?,
            self.meta(&hub_feeds_key(url))?.is_some(),
            self.meta(&hub_max_feed_history_key(url))?.and_then(|m| m.parse().ok()),
        ))
    }

    /// The hub's word on a feed (list, resolve, open): its name, picture time
    /// and our own state. `url` is the saved URL it came through: the row is
    /// routed through it unless another enabled one already routes it. Returns
    /// whether anything the list shows changed.
    pub fn hear_feed(&self, url: &str, hub_id: &str, f: &HubFeed) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let changed = hear_feed_in(&tx, url, hub_id, f)?;
            tx.commit()?;
            Ok(changed)
        })
    }
}

/// 5b: the row says subscribed with only references notifying (no row: no).
fn refs_only_in(c: &rusqlite::Connection, hub_id: &str, slug: &str) -> rusqlite::Result<bool> {
    c.query_row("SELECT mode='subscribe' AND references_only=1 FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0))
        .optional()
        .map(|v| v.unwrap_or(false))
}

/// `hear_feed` inside the caller's transaction (5b: `hear_feed_head` writes
/// the head and the alert floor in the same one).
fn hear_feed_in(tx: &rusqlite::Transaction, url: &str, hub_id: &str, f: &HubFeed) -> rusqlite::Result<bool> {
    let before = feed_row_sig(tx, hub_id, &f.id)?;
    tx.execute(
        "INSERT INTO feeds(hub_id, slug, hub) VALUES(?,?,?) ON CONFLICT(hub_id, slug) DO NOTHING",
        params![hub_id, f.id, url],
    )?;
    tx.execute(
        "UPDATE feeds SET name=?3, name_by=?4, name_at=?5, picture_at=?6, gone=0 WHERE hub_id=?1 AND slug=?2",
        params![hub_id, f.id, f.name, f.name_by, f.name_at, f.picture_at],
    )?;
    if let Some(s) = &f.state {
        let subscribed = s.mode == "subscribe";
        tx.execute(
            // 5b: a row that is off never holds the choice (a new subscription starts with every post)
            "UPDATE feeds SET mode=?3, listed=?4, rev=?5, start=?6, last_inspected_at=COALESCE(?7, last_inspected_at),
               last_seen_post=COALESCE(?8, last_seen_post), references_only=?9 WHERE hub_id=?1 AND slug=?2",
            params![hub_id, f.id, if subscribed { "subscribe" } else { "off" }, s.listed || subscribed, s.rev, s.start.map(|v| v as i64),
                s.last_inspected_at, s.last_seen_post, subscribed && s.references_only],
        )?;
        sweep_unlisted(tx, hub_id, &f.id)?;
    }
    let after = feed_row_sig(tx, hub_id, &f.id)?;
    Ok(before != after)
}

impl Store {
    /// Every feed in this device's list (listed, or subscribed), all hubs, in
    /// key order. `me`: our own address (own posts are never unread).
    pub fn feeds(&self, me: &str) -> Result<Vec<Feed>> {
        self.with(|c| {
            feed_rows(
                c,
                "listed=1 OR mode='subscribe'
                      OR (pending_create=1 AND EXISTS(SELECT 1 FROM feed_outbox o WHERE o.hub_id=f.hub_id AND o.slug=f.slug))
                      OR EXISTS(SELECT 1 FROM feed_ops o WHERE o.hub_id=f.hub_id AND o.slug=f.slug AND o.kind='list')",
                &[],
                me,
            )
        })
    }

    /// One feed's row as the window shows it, listed or not (what `openFeed`
    /// and `resolveFeed` answer with); None when this device has no row for it.
    pub fn feed_row(&self, hub_id: &str, slug: &str, me: &str) -> Result<Option<Feed>> {
        self.with(|c| Ok(feed_rows(c, "f.hub_id=?1 AND f.slug=?2", &[hub_id, slug], me)?.pop()))
    }

    /// What `resolve` told of a feed (A3): the feed with our state, as
    /// `hear_feed`, and its head H, which never goes down. A feed that is on
    /// the hub is not pending any more (K20).
    ///
    /// 5b (addendum 6, lead mcce5720c7b9c): a head that turns the choice off
    /// on a row that stays subscribed raises the alert floor to the head it
    /// states, in the same transaction as the flag, so no delivery page can
    /// run between the two and alert what came before the change.
    pub fn hear_feed_head(&self, url: &str, hub_id: &str, h: &crate::hub_feeds::FeedHead) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let refs_before = refs_only_in(&tx, hub_id, &h.feed.id)?;
            hear_feed_in(&tx, url, hub_id, &h.feed)?;
            tx.execute(
                "UPDATE feeds SET head=MAX(COALESCE(head, 0), ?3), pending_create=0, pending_name=NULL WHERE hub_id=?1 AND slug=?2",
                params![hub_id, h.feed.id, h.head as i64],
            )?;
            let subscribed = tx
                .query_row("SELECT mode='subscribe' FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, h.feed.id.as_str()], |r| r.get::<_, bool>(0))
                .optional()?
                .unwrap_or(false);
            if refs_before && subscribed && !refs_only_in(&tx, hub_id, &h.feed.id)? {
                tx.execute(
                    "UPDATE feeds SET alerted_seq=MAX(alerted_seq, ?3) WHERE hub_id=?1 AND slug=?2",
                    params![hub_id, h.feed.id, h.head as i64],
                )?;
            }
            tx.commit()
        })
    }

    /// The hub's operator removed this feed (410): a row this device has is
    /// kept, read-only, with what it holds. Returns whether there was one.
    pub fn feed_gone(&self, hub_id: &str, slug: &str) -> Result<bool> {
        self.with(|c| Ok(c.execute("UPDATE feeds SET gone=1, pending_create=0, pending_name=NULL WHERE hub_id=?1 AND slug=?2", [hub_id, slug])? > 0))
    }

    /// Forget a feed here: its row and everything kept for it (a removed
    /// feed, or one its hub doesn't have, taken out of the list).
    pub fn forget_feed(&self, hub_id: &str, slug: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug]).map(|_| ()))
    }

    /// A feed confirmed in the create step and not on the hub yet (K20, model
    /// rev 4), through `url`; `name` is the create step's Name (None: none).
    pub fn pending_feed(&self, url: &str, hub_id: &str, slug: &str, name: Option<&str>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO feeds(hub_id, slug, hub, pending_create, pending_name) VALUES(?1, ?2, ?3, 1, ?4)
                 ON CONFLICT(hub_id, slug) DO UPDATE SET pending_create=1, pending_name=excluded.pending_name, gone=0",
                params![hub_id, slug, url, name],
            )
            .map(|_| ())
        })
    }

    /// Our own state on a feed as a `state` receipt gave it (K28), with the
    /// choice of 5b (absent on the wire means false; a row that is off never
    /// holds it).
    pub fn heard_feed_state(&self, hub_id: &str, slug: &str, subscribed: bool, listed: bool, references_only: bool, rev: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                // off: delivery's cursor belonged to that subscription (K4); a later one starts afresh
                "UPDATE feeds SET mode=?3, listed=?4, rev=?5, references_only=?6,
                   delivery_cursor=CASE WHEN ?3='off' THEN NULL ELSE delivery_cursor END,
                   delivery_rev=CASE WHEN ?3='off' THEN NULL ELSE delivery_rev END,
                   start=CASE WHEN ?3='off' THEN NULL ELSE start END
                 WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, if subscribed { "subscribe" } else { "off" }, listed || subscribed, rev, subscribed && references_only],
            )?;
            sweep_unlisted(c, hub_id, slug)
        })
    }

    /// 5b: the row says subscribed with only references notifying.
    pub fn feed_references_only(&self, hub_id: &str, slug: &str) -> Result<bool> {
        self.with(|c| refs_only_in(c, hub_id, slug))
    }

    /// 5b (addendum 6): the choice went from on to off, so nothing at or below
    /// `head` may alert (the head the hub stated then; None: the head this
    /// device knows).
    pub fn raise_alert_floor(&self, hub_id: &str, slug: &str, head: Option<u64>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feeds SET alerted_seq=MAX(alerted_seq, COALESCE(?3, head, 0)) WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, head.map(|h| h as i64)],
            )
            .map(|_| ())
        })
    }

    /// The retry key of a feed request (A1: stored before it is sent). A
    /// request of the same `kind` and canonical `args` whose answer never came
    /// keeps its key, so trying again is the retry; otherwise `fresh` is stored.
    pub fn feed_op(&self, hub_id: &str, slug: &str, kind: &str, args: &str, fresh: &str, at: &str) -> Result<String> {
        self.with(|c| {
            let tx = c.transaction()?;
            let op = op_in(&tx, hub_id, slug, kind, args, fresh, at)?;
            tx.commit()?;
            Ok(op)
        })
    }

    /// `owe_list_in` in a transaction of its own (`list_created_feed`).
    pub(crate) fn owe_feed_list(&self, hub_id: &str, slug: &str, fresh: &str, at: &str) -> Result<String> {
        self.with(|c| {
            let tx = c.transaction()?;
            let op = owe_list_in(&tx, hub_id, slug, fresh, at)?;
            tx.commit()?;
            Ok(op)
        })
    }

    /// How many feed requests hold a retry key (tests).
    #[cfg(test)]
    pub(crate) fn feed_ops_held(&self) -> Result<i64> {
        self.with(|c| c.query_row("SELECT COUNT(*) FROM feed_ops", [], |r| r.get(0)))
    }

    /// A feed request's answer came: its retry key goes.
    pub fn feed_op_done(&self, op: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM feed_ops WHERE op=?", [op]).map(|_| ()))
    }
    /// A feed's unread number as its row shows it: subscribed only, never our
    /// own posts; 0 for a feed without a row (B4's notification clearing).
    /// "Unread that would alert" (5b, data model rev 7): every unread post, or
    /// under `references_only` the unread references; 0 while not subscribed.
    /// It closes a shown notification and decides the tray or taskbar dot.
    pub fn feed_alerting_unread(&self, hub_id: &str, slug: &str, me: &str) -> Result<u64> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM feed_posts p JOIN feeds f ON f.hub_id=p.hub_id AND f.slug=p.slug
                  WHERE p.hub_id=?1 AND p.slug=?2 AND f.mode='subscribe' AND p.read=0 AND p.removed=0 AND p.sender<>?3
                    AND (f.references_only=0 OR p.reference=1)",
                params![hub_id, slug, me],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as u64)
        })
    }

    pub fn feed_unread(&self, hub_id: &str, slug: &str, me: &str) -> Result<u64> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM feed_posts p JOIN feeds f ON f.hub_id=p.hub_id AND f.slug=p.slug
                  WHERE p.hub_id=?1 AND p.slug=?2 AND f.mode='subscribe' AND p.read=0 AND p.removed=0 AND p.sender<>?3",
                params![hub_id, slug, me],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as u64)
        })
    }

    /// Cache posts of a feed this device has a row for. `Came::Read`: the hub
    /// marked them by returning them, so they are read here, and each that its
    /// pre-read flag (P5 `read: false`) says was unread is `was_unread`.
    /// `Came::Delivery`: unread unless ours, already read here or delivered
    /// `read: true` (read on another device); a delivered `read: false` never
    /// undoes a mark this device holds (P5). Text, files
    /// and reactions are the hub's newest word; a removed post stays removed.
    pub fn put_posts(&self, hub_id: &str, slug: &str, posts: &[HubFeedPost], came: Came, me: &str) -> Result<PutPosts> {
        self.with(|c| {
            let tx = c.transaction()?;
            let did = put_posts_in(&tx, hub_id, slug, posts, came, me)?;
            tx.commit()?;
            Ok(did)
        })
    }

    /// A post its author removed (delivery's `removed`, or our own removal):
    /// its line stays, without text, files or reactions. A post this device
    /// never had leaves nothing. Returns whether a cached post changed.
    pub fn remove_feed_post(&self, hub_id: &str, slug: &str, id: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE feed_posts SET removed=1, body='', body_bytes=NULL, full_body=NULL, reply_to=NULL, reactions='[]', read=1 WHERE hub_id=? AND slug=? AND id=? AND removed=0",
                [hub_id, slug, id],
            )?;
            tx.execute("DELETE FROM feed_files WHERE hub_id=? AND slug=? AND post_id=?", [hub_id, slug, id])?;
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// A post's current reactions, as the hub says them (P4).
    pub fn set_feed_reactions(&self, hub_id: &str, slug: &str, id: &str, reactions: &[HubFeedReaction]) -> Result<bool> {
        let json = serde_json::to_string(reactions).unwrap_or_else(|_| "[]".into());
        self.with(|c| {
            c.execute(
                "UPDATE feed_posts SET reactions=?4 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0 AND reactions<>?4",
                params![hub_id, slug, id, json],
            )
            .map(|n| n > 0)
        })
    }

    /// The cached posts of a feed's window (seq at or above its floor), oldest
    /// first, as the window shows them.
    pub fn feed_posts(&self, hub_id: &str, slug: &str, me: &str) -> Result<Vec<FeedPost>> {
        self.feed_posts_scoped(hub_id, slug, me, None)
    }

    /// `feedFiles` (the info panel, no hub call, marks nothing): this
    /// device's stored posts with files, newest first, `FILES_PAGE` at a time
    /// below `before` (a post's seq, the last page's `next`). Removed posts
    /// are left out.
    pub fn feed_files_page(&self, hub_id: &str, slug: &str, me: &str, before: Option<i64>) -> Result<(Vec<FeedPost>, Option<String>)> {
        let posts = self.feed_posts_scoped(hub_id, slug, me, Some(before.unwrap_or(i64::MAX)))?;
        let next = (posts.len() == FILES_PAGE).then(|| posts.last().map(|p| p.seq.clone())).flatten();
        Ok((posts, next))
    }

    /// Fill the quotes of replies from the table, also of a quoted post below
    /// the window's floor: the window's outbox replies (`feed_timeline`), as
    /// `feed_posts_scoped` does for the cached ones.
    pub fn fill_feed_quotes(&self, hub_id: &str, slug: &str, posts: &mut [FeedPost]) -> Result<()> {
        if posts.iter().all(|p| p.reply_to.is_none()) {
            return Ok(());
        }
        self.with(|c| quote_replies(c, hub_id, slug, posts))
    }

    /// The window's posts (`files_before` None), or a `feedFiles` page.
    fn feed_posts_scoped(&self, hub_id: &str, slug: &str, me: &str, files_before: Option<i64>) -> Result<Vec<FeedPost>> {
        self.with(|c| {
            let key = feed_key(hub_id, slug);
            let (scope, before, limit) = match files_before {
                None => ("p.seq >= COALESCE(f.win_floor, 0) AND p.seq < ?3 ORDER BY p.seq LIMIT ?4", i64::MAX, -1),
                Some(b) => (
                    "p.removed=0 AND p.seq < ?3 AND EXISTS(SELECT 1 FROM feed_files x WHERE x.hub_id=p.hub_id AND x.slug=p.slug AND x.post_id=p.id)
                     ORDER BY p.seq DESC LIMIT ?4",
                    b,
                    FILES_PAGE as i64,
                ),
            };
            let mut q = c.prepare(&format!(
                "SELECT p.id, p.seq, p.sender, p.author_ref, p.at, p.body, p.body_bytes, p.reply_to, p.reactions, p.removed, p.read, p.was_unread,
                        EXISTS(SELECT 1 FROM feed_gaps g WHERE g.hub_id=p.hub_id AND g.slug=p.slug AND g.above=p.seq)
                   FROM feed_posts p JOIN feeds f ON f.hub_id=p.hub_id AND f.slug=p.slug
                  WHERE p.hub_id=?1 AND p.slug=?2 AND {scope}"
            ))?;
            let mut posts = q
                .query_map(params![hub_id, slug, before, limit], |r| {
                    let from: String = r.get(2)?;
                    let removed: bool = r.get(9)?;
                    let reactions: Vec<HubFeedReaction> = serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default();
                    Ok(FeedPost {
                        id: r.get(0)?,
                        key: key.clone(),
                        seq: r.get::<_, i64>(1)?.to_string(),
                        outgoing: from == me,
                        unread: !removed && from != me && !r.get::<_, bool>(10)?,
                        from,
                        author_ref: r.get(3)?,
                        at: r.get(4)?,
                        body: r.get(5)?,
                        body_bytes: r.get::<_, Option<i64>>(6)?.map(|b| b as u64),
                        reply_to: r.get(7)?,
                        quote: None,
                        files: vec![],
                        reactions: reactions
                            .into_iter()
                            .map(|x| FeedReaction { mine: x.actors.iter().any(|a| a == me), emoji: x.emoji, count: x.count, actors: x.actors })
                            .collect(),
                        removed,
                        was_unread: r.get(11)?,
                        skipped_above: r.get(12)?,
                        state: None,
                        error: None,
                        pending_reactions: vec![],
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let at: std::collections::HashMap<String, usize> = posts.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
            // only the files of the posts read above (feed_files_by_post), not every file of the feed
            let seqs: Vec<i64> = posts.iter().filter_map(|p| p.seq.parse().ok()).collect();
            let (lo, hi) = (seqs.iter().min().copied().unwrap_or(0), seqs.iter().max().copied().unwrap_or(-1));
            let mut fq = c.prepare(
                "SELECT ff.post_id, ff.file_id, ff.local_id, ff.name, ff.bytes, ff.mime, ff.source, ff.local_path, ff.state, ff.error
                   FROM feed_posts p
                   JOIN feed_files ff ON ff.hub_id=p.hub_id AND ff.slug=p.slug AND ff.post_id=p.id
                  WHERE p.hub_id=?1 AND p.slug=?2 AND p.seq BETWEEN ?3 AND ?4 ORDER BY ff.post_id, ff.position",
            )?;
            let files = fq
                .query_map(params![hub_id, slug, lo, hi], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        FeedFile {
                            id: r.get(1)?,
                            local_id: r.get(2)?,
                            name: r.get(3)?,
                            bytes: r.get::<_, i64>(4)? as u64,
                            mime: r.get(5)?,
                            source: r.get(6)?,
                            local_path: r.get(7)?,
                            state: r.get(8)?,
                            error: r.get(9)?,
                            download: None,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (post, f) in files {
                if let Some(&i) = at.get(&post) {
                    posts[i].files.push(f);
                }
            }
            quote_replies(c, hub_id, slug, &mut posts)?;
            Ok(posts)
        })
        .and_then(|mut posts| {
            // reactions queued to go out (B4's store_feeds_write.rs); `reactions` stays the hub's word
            let at: std::collections::HashMap<String, usize> = posts.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
            for (post, r) in self.feed_pending_reactions(hub_id, slug)? {
                if let Some(&i) = at.get(&post) {
                    posts[i].pending_reactions.push(r);
                }
            }
            Ok(posts)
        })
    }
}

/// The numbers a feed's window shows besides its posts (api.ts
/// `FeedTimeline`), and what `feedOpen` judges currency by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedWindow {
    /// Retained posts older than the oldest loaded one: those cached below
    /// the floor, plus the hub's `more` at the window's older edge (unknown
    /// edge: the oldest cached post's seq less one, an upper bound like `more`).
    pub older: u64,
    /// Unread posts not loaded: delivered ones below the floor, plus the
    /// hub's `more_unread` at the older edge.
    pub unread_behind: u64,
    /// The hub gave an `unread_cursor` at the older edge.
    pub unread_skips: bool,
    /// The newest post this device holds, removed or not.
    pub top: Option<u64>,
    /// Subscribed with a delivery cursor: delivery keeps the window current.
    pub delivering: bool,
    pub pending_create: bool,
    pub gone: bool,
    /// The oldest post this device holds, removed or not.
    pub lowest: Option<u64>,
    /// The hub's `before_cursor` at the older edge (None with `edge_known`:
    /// the start of what the hub keeps is loaded).
    pub edge_cursor: Option<String>,
    /// A page has set the older edge.
    pub edge_known: bool,
    /// Subscribed, the listed state's revision (K28 `if_rev`).
    pub subscribed: bool,
    pub rev: String,
    /// resolve's change position at the last newest read (K45).
    pub read_changes: Option<String>,
    /// The older edge's `unread_cursor` (A3): the next unread posts aren't right behind.
    pub unread_cursor: Option<String>,
    /// The lowest post of the page that set the older edge.
    pub edge_lo: Option<i64>,
    /// Delivery's cursor for the subscription ("": start at its boundary).
    pub delivery_cursor: Option<String>,
}

/// A new post of someone else that delivery brought (K33: it may notify).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedAlert {
    pub post_id: String,
    pub from: String,
    pub preview: String,
    pub seq: u64,
}

/// What one delivery page did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeliveryPut {
    /// The new posts that may notify, in page order.
    pub alerts: Vec<FeedAlert>,
    /// Posts, removals or reactions changed what the window shows.
    pub changed: bool,
    /// The name changed (or a picture change came without its time): resolve
    /// the feed again.
    pub meta: bool,
    /// A `picture` change moved the row's picture time: the list and the
    /// window show it again and `feedPicture` asks the hub (B4).
    pub pictured: bool,
    /// The page was a reset: start again with the empty cursor at once (K40).
    pub reset: bool,
    /// The rebuild ended and this many cached posts it didn't show again left.
    pub reconciled: u64,
}

/// The stored arguments of a `list` request (`state` listed, K28) before
/// its `if_rev`: the engine's `state_args(false, Some(true), rev)`.
pub(crate) const LIST_ARGS: &str = "listed ";

/// A page of the info panel's files (`feedFiles`).
pub const FILES_PAGE: usize = 50;

/// The reactions' retry ladder (ms), for feed news work that failed.
pub(crate) const NEWS_RETRY_MS: [i64; 4] = [2_000, 5_000, 15_000, 30_000];

impl Store {
    /// Feed news work that failed (A6): kept by feed and kind before the news
    /// cursor moves on, due again after the next step of the ladder.
    pub(crate) fn feed_work_failed(&self, hub_id: &str, slug: &str, kind: &str, now_ms: i64) -> Result<()> {
        self.with(|c| {
            let tries: i64 = c
                .query_row("SELECT tries + 1 FROM feed_news_due WHERE hub_id=?1 AND slug=?2 AND kind=?3", [hub_id, slug, kind], |r| r.get(0))
                .optional()?
                .unwrap_or(0);
            let wait = NEWS_RETRY_MS[(tries as usize).min(NEWS_RETRY_MS.len() - 1)];
            c.execute(
                "INSERT INTO feed_news_due(hub_id, slug, kind, tries, next_at) VALUES(?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(hub_id, slug, kind) DO UPDATE SET tries=excluded.tries, next_at=excluded.next_at",
                params![hub_id, slug, kind, tries, now_ms + wait],
            )?;
            Ok(())
        })
    }

    /// The feed news work of a hub that is due at `now_ms`: (slug, kind), in order.
    pub(crate) fn feed_work_due(&self, hub_id: &str, now_ms: i64) -> Result<Vec<(String, String)>> {
        self.with(|c| {
            c.prepare("SELECT slug, kind FROM feed_news_due WHERE hub_id=?1 AND next_at<=?2 ORDER BY slug, kind")?
                .query_map(params![hub_id, now_ms], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
    }

    /// That work succeeded: no longer due.
    pub(crate) fn feed_work_done(&self, hub_id: &str, slug: &str, kind: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM feed_news_due WHERE hub_id=?1 AND slug=?2 AND kind=?3", [hub_id, slug, kind]).map(|_| ()))
    }
}

/// What putting the newest page did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewestPage {
    pub put: PutPosts,
    /// The page didn't reach the posts this device held, or the window held a
    /// skipped stretch below it: the window starts again at it, and the posts
    /// below it went from the cache.
    pub restarted: bool,
    /// Joined: the window's posts below the page, to read again (K45).
    pub below: u64,
}

impl Store {
    /// A feed's window numbers; None when this device has no row for it.
    pub fn feed_window(&self, hub_id: &str, slug: &str, me: &str) -> Result<Option<FeedWindow>> {
        self.with(|c| {
            let row = c
                .query_row(
                    "SELECT win_floor, edge_more, edge_more_unread, edge_unread_cursor, mode='subscribe' AND delivery_cursor IS NOT NULL,
                            pending_create, gone,
                            (SELECT MIN(seq) FROM feed_posts p WHERE p.hub_id=f.hub_id AND p.slug=f.slug),
                            (SELECT MAX(seq) FROM feed_posts p WHERE p.hub_id=f.hub_id AND p.slug=f.slug),
                            edge_cursor, mode='subscribe', rev, head, edge_lo, read_changes, delivery_cursor
                       FROM feeds f WHERE hub_id=?1 AND slug=?2",
                    [hub_id, slug],
                    |r| {
                        Ok((
                            r.get::<_, Option<i64>>(0)?,
                            r.get::<_, Option<i64>>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, bool>(4)?,
                            r.get::<_, bool>(5)?,
                            r.get::<_, bool>(6)?,
                            r.get::<_, Option<i64>>(7)?,
                            r.get::<_, Option<i64>>(8)?,
                            r.get::<_, Option<String>>(9)?,
                            r.get::<_, bool>(10)?,
                            r.get::<_, String>(11)?,
                            r.get::<_, Option<i64>>(12)?,
                            r.get::<_, Option<i64>>(13)?,
                            r.get::<_, Option<String>>(14)?,
                            r.get::<_, Option<String>>(15)?,
                        ))
                    },
                )
                .optional()?;
            let Some((floor, more, more_unread, unread_cursor, delivering, pending_create, gone, lowest, top, edge_cursor, subscribed, rev, head, edge_lo, read_changes, delivery_cursor)) = row else {
                return Ok(None);
            };
            let floor = floor.unwrap_or(0);
            // posts below the edge page are among its `more` already: count the cache only above it
            let from = if more.is_some() { edge_lo.unwrap_or(i64::MIN) } else { i64::MIN };
            let (below, below_unread): (i64, i64) = c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(read=0 AND sender<>?4), 0) FROM feed_posts
                  WHERE hub_id=?1 AND slug=?2 AND seq < ?3 AND seq >= ?5 AND removed=0",
                params![hub_id, slug, floor, me, from],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            // no edge yet: an upper bound from the oldest cached post, or the head with none cached
            let hub_older = more.unwrap_or_else(|| lowest.map(|l| l - 1).unwrap_or_else(|| head.unwrap_or(0)));
            Ok(Some(FeedWindow {
                older: (below + hub_older.max(0)) as u64,
                unread_behind: (below_unread + more_unread.unwrap_or(0).max(0)) as u64,
                unread_skips: unread_cursor.is_some(),
                top: top.map(|t| t as u64),
                delivering,
                pending_create,
                gone,
                lowest: lowest.map(|l| l as u64),
                edge_cursor,
                edge_known: more.is_some(),
                subscribed,
                rev,
                read_changes,
                unread_cursor,
                edge_lo,
                delivery_cursor,
            }))
        })
    }

    /// The reader opens the feed again: what was unread before this visit
    /// stops being marked so (api.ts `was_unread`: kept until the next open).
    pub fn feed_visit(&self, hub_id: &str, slug: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_posts SET was_unread=0 WHERE hub_id=?1 AND slug=?2 AND was_unread=1", [hub_id, slug]).map(|_| ()))
    }

    /// The newest page a `read` without a cursor returned (it marked them),
    /// as K45 has it. The page is the hub's word for its range: a cached post
    /// between its lowest and highest post that it didn't return leaves the
    /// cache (a "Post removed" line stays). When it doesn't reach the posts
    /// this device holds (more new posts than a page), or the window holds a
    /// skipped stretch below it, the window starts again at it and the posts
    /// below leave. When it joins them, `below` says how many posts the window
    /// holds below it: the engine reads them again (`put_reread_page`); with
    /// none, the cached posts below the page leave and it is the older edge.
    /// A page reaching below the floor lowers it, so everything it marked is
    /// shown. The high-water post moves up as the hub's does (K35).
    pub fn put_newest_page(&self, hub_id: &str, slug: &str, page: &FeedReadPage, me: &str) -> Result<NewestPage> {
        self.with(|c| {
            let tx = c.transaction()?;
            let (floor, lowest, top): (Option<i64>, Option<i64>, Option<i64>) = match tx
                .query_row(
                    "SELECT win_floor, (SELECT MIN(seq) FROM feed_posts p WHERE p.hub_id=f.hub_id AND p.slug=f.slug),
                            (SELECT MAX(seq) FROM feed_posts p WHERE p.hub_id=f.hub_id AND p.slug=f.slug)
                       FROM feeds f WHERE hub_id=?1 AND slug=?2",
                    [hub_id, slug],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
            {
                Some(v) => v,
                None => return Ok(NewestPage::default()),
            };
            let mine: Vec<&HubFeedPost> = page.posts.iter().filter(|p| p.feed_id == slug).collect();
            let page_lo = mine.iter().map(|p| p.seq as i64).min();
            let page_hi = mine.iter().max_by_key(|p| p.seq);
            let reaches = match (top, page_lo) {
                (None, _) | (_, None) => true,
                (Some(t), Some(lo)) => lo <= t + 1 || page.before_cursor.is_none(),
            };
            let skipped_below = match page_lo {
                Some(lo) => tx
                    .query_row("SELECT 1 FROM feed_gaps WHERE hub_id=?1 AND slug=?2 AND above < ?3 LIMIT 1", params![hub_id, slug, lo], |_| Ok(()))
                    .optional()?
                    .is_some(),
                None => false,
            };
            let restarted = top.is_some() && (!reaches || skipped_below);
            let mut below = 0;
            match page_lo {
                Some(lo) if restarted => {
                    drop_cached_below(&tx, hub_id, slug, lo)?;
                    tx.execute("DELETE FROM feed_gaps WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
                }
                Some(lo) => {
                    // stretches the page covers are filled by it
                    tx.execute("DELETE FROM feed_gaps WHERE hub_id=?1 AND slug=?2 AND above >= ?3", params![hub_id, slug, lo])?;
                    if page.before_cursor.is_some() {
                        below = tx.query_row(
                            "SELECT COUNT(*) FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq >= ?3 AND seq < ?4 AND removed=0",
                            params![hub_id, slug, floor.unwrap_or(0), lo],
                            |r| r.get::<_, i64>(0),
                        )? as u64;
                    }
                    if below == 0 {
                        // nothing of the window lies below: older cached posts leave and come from the hub again (K45)
                        drop_cached_below(&tx, hub_id, slug, lo)?;
                    }
                }
                None if page.before_cursor.is_none() => {
                    // the hub shows this reader no post of the feed at all
                    drop_cached_below(&tx, hub_id, slug, i64::MAX)?;
                    tx.execute("DELETE FROM feed_gaps WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
                }
                None => {}
            }
            if let (Some(lo), Some(hi)) = (page_lo, page_hi) {
                drop_unreturned(&tx, hub_id, slug, lo, hi.seq as i64, &mine)?;
            }
            let put = put_posts_in(&tx, hub_id, slug, &page.posts, Came::Read, me)?;
            // the page is the older edge unless the window's posts below it are read again
            let is_edge = restarted || top.is_none() || below == 0 || matches!((page_lo, lowest), (Some(lo), Some(l)) if lo <= l);
            if is_edge {
                tx.execute(
                    "UPDATE feeds SET edge_cursor=?3, edge_more=?4, edge_more_unread=?5, edge_unread_cursor=?6, edge_lo=?7 WHERE hub_id=?1 AND slug=?2",
                    params![hub_id, slug, page.before_cursor, page.more as i64, page.more_unread as i64, page.unread_cursor, page_lo],
                )?;
            }
            let floor_now = match (restarted || top.is_none() || below == 0, floor, page_lo) {
                (true, _, Some(lo)) => Some(lo),
                (true, f, None) => f,
                (false, Some(f), Some(lo)) if lo < f => Some(lo),
                (false, f, _) => f,
            };
            tx.execute("UPDATE feeds SET win_floor=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, floor_now])?;
            if let Some(hi) = page_hi {
                tx.execute(
                    "UPDATE feeds SET last_seen_post=?3 WHERE hub_id=?1 AND slug=?2
                       AND COALESCE((SELECT seq FROM feed_posts p WHERE p.hub_id=?1 AND p.slug=?2 AND p.id=feeds.last_seen_post), -1) < ?4",
                    params![hub_id, slug, hi.id, hi.seq as i64],
                )?;
            }
            tx.commit()?;
            Ok(NewestPage { put, restarted, below })
        })
    }

    /// The page read again below a joined newest page (K45): `limit` = the
    /// window's posts below `above` (the newest page's lowest post). It is the
    /// hub's word from its lowest post up to `above`; cached posts older than
    /// it leave the cache and come from the hub again as the reader scrolls
    /// up. It is the older edge now and the floor comes to it. They were read
    /// before, so nothing new is marked unread.
    pub fn put_reread_page(&self, hub_id: &str, slug: &str, page: &FeedReadPage, above: i64, me: &str) -> Result<PutPosts> {
        self.with(|c| {
            let tx = c.transaction()?;
            if tx.query_row("SELECT 1 FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |_| Ok(())).optional()?.is_none() {
                return Ok(PutPosts::default());
            }
            let mine: Vec<&HubFeedPost> = page.posts.iter().filter(|p| p.feed_id == slug).collect();
            let lo = mine.iter().map(|p| p.seq as i64).min().unwrap_or(above);
            drop_unreturned(&tx, hub_id, slug, lo, above - 1, &mine)?;
            drop_cached_below(&tx, hub_id, slug, lo)?;
            tx.execute("DELETE FROM feed_gaps WHERE hub_id=?1 AND slug=?2 AND above < ?3", params![hub_id, slug, above])?;
            let put = put_posts_in(&tx, hub_id, slug, &page.posts, Came::Read, me)?;
            tx.execute(
                "UPDATE feeds SET edge_cursor=?3, edge_more=?4, edge_more_unread=?5, edge_unread_cursor=?6, edge_lo=?7, win_floor=?7 WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, page.before_cursor, page.more as i64, page.more_unread as i64, page.unread_cursor, lo],
            )?;
            tx.commit()?;
            Ok(put)
        })
    }

    /// The change position the newest page was read at (K45), or none.
    pub fn set_read_changes(&self, hub_id: &str, slug: &str, changes: Option<&str>) -> Result<()> {
        self.with(|c| c.execute("UPDATE feeds SET read_changes=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, changes]).map(|_| ()))
    }

    /// This account's blocks or lockdown changed on a hub (K45): what it sees
    /// there may have changed, so every feed of that hub is read again at its
    /// next open.
    pub fn forget_feed_changes(&self, url: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feeds SET read_changes=NULL WHERE hub_id=(SELECT value FROM meta WHERE key=?1)",
                [hub_id_key(url)],
            )
            .map(|_| ())
        })
    }

    /// K48: a subscribed feed's older edge from `subscribe` with `limit: 0`
    /// (no posts; everything at or below the subscription's start counts as
    /// older).
    pub fn put_feed_edge(&self, hub_id: &str, slug: &str, page: &FeedReadPage) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feeds SET edge_cursor=?3, edge_more=?4, edge_more_unread=?5, edge_unread_cursor=NULL, edge_lo=NULL WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, page.before_cursor, page.more as i64, page.more_unread as i64],
            )
            .map(|_| ())
        })
    }

    /// `feedShown`: these posts are on screen. A delivered post not read yet
    /// is read here now (unread false, was_unread true) and its mark is owed
    /// to the hub (`feed_marks_owed`); one already read, removed or our own
    /// owes nothing (the core dedupes). Returns how many were marked.
    pub fn feed_shown(&self, hub_id: &str, slug: &str, ids: &[String], me: &str) -> Result<u64> {
        self.with(|c| {
            let tx = c.transaction()?;
            let mut n = 0;
            for id in ids {
                if tx.execute(
                    "UPDATE feed_posts SET read=1, was_unread=1 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND read=0 AND removed=0 AND sender<>?4",
                    params![hub_id, slug, id, me],
                )? > 0
                {
                    tx.execute("INSERT OR IGNORE INTO feed_marks_owed(hub_id, slug, post_id) VALUES(?1, ?2, ?3)", [hub_id, slug, id.as_str()])?;
                    n += 1;
                }
            }
            tx.commit()?;
            Ok(n)
        })
    }

    /// Up to `limit` read marks owed to the hub for a feed, in post order.
    pub fn owed_feed_marks(&self, hub_id: &str, slug: &str, limit: usize) -> Result<Vec<String>> {
        self.with(|c| {
            c.prepare(
                "SELECT o.post_id FROM feed_marks_owed o LEFT JOIN feed_posts p ON p.hub_id=o.hub_id AND p.slug=o.slug AND p.id=o.post_id
                  WHERE o.hub_id=?1 AND o.slug=?2 ORDER BY p.seq, o.post_id LIMIT ?3",
            )?
            .query_map(params![hub_id, slug, limit as i64], |r| r.get(0))?
            .collect()
        })
    }

    /// The hub took these marks (or can't take them: a post it doesn't show
    /// this reader any more): they are owed no longer.
    pub fn feed_marks_sent(&self, hub_id: &str, slug: &str, ids: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            for id in ids {
                tx.execute("DELETE FROM feed_marks_owed WHERE hub_id=?1 AND slug=?2 AND post_id=?3", [hub_id, slug, id.as_str()])?;
            }
            tx.commit()
        })
    }

    /// `feedTrim` (long-chat rule, K20): keep the newest `keep` loaded posts
    /// in the window; the rest stay cached below the floor and come back
    /// first on `feedLoadOlder`. Loaded posts are read, so no unread number
    /// changes. Returns whether the floor moved.
    pub fn feed_trim(&self, hub_id: &str, slug: &str, keep: usize) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let floor: Option<i64> = match tx.query_row("SELECT win_floor FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0)).optional()? {
                Some(f) => f,
                None => return Ok(false),
            };
            let cut: Option<i64> = tx
                .query_row(
                    "SELECT seq FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq >= ?3 ORDER BY seq DESC LIMIT 1 OFFSET ?4",
                    params![hub_id, slug, floor.unwrap_or(0), keep.saturating_sub(1) as i64],
                    |r| r.get(0),
                )
                .optional()?;
            let moved = match cut {
                Some(cut) if keep > 0 && Some(cut) != floor && cut > floor.unwrap_or(0) => {
                    tx.execute("UPDATE feeds SET win_floor=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, cut])?;
                    true
                }
                _ => false,
            };
            tx.commit()?;
            Ok(moved)
        })
    }

    /// `feedLoadOlder` from the store: up to `page` cached posts just below
    /// the floor rejoin the window. Returns how many (removed lines too).
    pub fn feed_older_cached(&self, hub_id: &str, slug: &str, page: usize) -> Result<u64> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(Some(floor)) = tx.query_row("SELECT win_floor FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get::<_, Option<i64>>(0)).optional()? else {
                return Ok(0);
            };
            let below: Vec<i64> = tx
                .prepare("SELECT seq FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq < ?3 ORDER BY seq DESC LIMIT ?4")?
                .query_map(params![hub_id, slug, floor, page as i64], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            if let Some(lo) = below.last() {
                tx.execute("UPDATE feeds SET win_floor=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, lo])?;
            }
            tx.commit()?;
            Ok(below.len() as u64)
        })
    }

    /// An older page `read` returned (it marked them): its posts join the
    /// window, whose floor comes down to them, and it is the older edge now.
    pub fn put_older_page(&self, hub_id: &str, slug: &str, page: &FeedReadPage, me: &str) -> Result<PutPosts> {
        self.with(|c| {
            let tx = c.transaction()?;
            if tx.query_row("SELECT 1 FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |_| Ok(())).optional()?.is_none() {
                return Ok(PutPosts::default());
            }
            let mine: Vec<&HubFeedPost> = page.posts.iter().filter(|p| p.feed_id == slug).collect();
            if let (Some(lo), Some(hi)) = (mine.iter().map(|p| p.seq as i64).min(), mine.iter().map(|p| p.seq as i64).max()) {
                drop_unreturned(&tx, hub_id, slug, lo, hi, &mine)?;
            }
            let put = put_posts_in(&tx, hub_id, slug, &page.posts, Came::Read, me)?;
            let lo = mine.iter().map(|p| p.seq as i64).min();
            tx.execute(
                "UPDATE feeds SET edge_cursor=?3, edge_more=?4, edge_more_unread=?5, edge_unread_cursor=?6, edge_lo=COALESCE(?7, edge_lo),
                   win_floor=CASE WHEN ?7 IS NULL THEN win_floor WHEN win_floor IS NULL THEN NULL ELSE MIN(win_floor, ?7) END
                 WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, page.before_cursor, page.more as i64, page.more_unread as i64, page.unread_cursor, lo],
            )?;
            tx.commit()?;
            Ok(put)
        })
    }

    /// Tests: a skipped stretch below post `above` and above `floor`.
    #[cfg(test)]
    pub(crate) fn with_gap_for_test(&self, hub_id: &str, slug: &str, above: i64, floor: i64, cursor: &str) {
        self.with(|c| c.execute("INSERT INTO feed_gaps(hub_id, slug, above, floor, cursor) VALUES(?1, ?2, ?3, ?4, ?5)", params![hub_id, slug, above, floor, cursor]))
            .unwrap();
    }

    /// Tests: the row as a first post's receipt leaves it (B4's
    /// `feed_post_sent`): created on the hub, not in the list yet.
    #[cfg(test)]
    pub(crate) fn feed_created_for_test(&self, hub_id: &str, slug: &str) {
        self.with(|c| c.execute("UPDATE feeds SET pending_create=0, pending_name=NULL, head=1 WHERE hub_id=?1 AND slug=?2", [hub_id, slug]))
            .unwrap();
    }

    /// The `list` requests of a hub's feeds whose answer never came (A1):
    /// (slug, the `if_rev` they were sent with).
    pub(crate) fn owed_lists(&self, hub_id: &str) -> Result<Vec<(String, String)>> {
        let rows: Vec<(String, String)> = self.with(|c| {
            c.prepare("SELECT slug, args FROM feed_ops WHERE hub_id=?1 AND kind='list' ORDER BY slug")?
                .query_map([hub_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?;
        Ok(rows.into_iter().filter_map(|(slug, args)| Some((slug, args.strip_prefix(LIST_ARGS)?.to_owned()))).collect())
    }

    /// Remove from list: a `list` request still owed for the feed is ended
    /// (it would put the feed back in the list on connect).
    pub(crate) fn drop_owed_list(&self, hub_id: &str, slug: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM feed_ops WHERE hub_id=?1 AND slug=?2 AND kind='list'", [hub_id, slug]).map(|_| ()))
    }

    /// Tests: `owe_list_in` in a transaction of its own, committed.
    #[cfg(test)]
    pub(crate) fn owe_list_for_test(&self, hub_id: &str, slug: &str, fresh: &str) -> String {
        self.with(|c| {
            let tx = c.transaction()?;
            let op = owe_list_in(&tx, hub_id, slug, fresh, "now")?;
            tx.commit()?;
            Ok(op)
        })
        .unwrap()
    }

    /// Tests: every due feed news work is due now.
    #[cfg(test)]
    pub(crate) fn feed_work_due_now_for_test(&self) {
        self.with(|c| c.execute("UPDATE feed_news_due SET next_at=0", [])).unwrap();
    }

    /// The divider and the jump from the store: when cached posts below the
    /// floor hold an unread one (delivered, not shown yet), the window comes
    /// down to the oldest unread post of the newest such run (at most `cap`
    /// posts of it). Returns how many posts joined the window and that post;
    /// None when no cached post below the floor is unread.
    pub fn feed_restore_unread(&self, hub_id: &str, slug: &str, me: &str, cap: usize) -> Result<Option<(u64, String)>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(Some(floor)) = tx.query_row("SELECT win_floor FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get::<_, Option<i64>>(0)).optional()? else {
                return Ok(None);
            };
            let rows: Vec<(String, i64, bool, bool, String)> = tx
                .prepare("SELECT id, seq, read, removed, sender FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq < ?3 ORDER BY seq DESC")?
                .query_map(params![hub_id, slug, floor], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let unread = |r: &(String, i64, bool, bool, String)| !r.2 && !r.3 && r.4 != me;
            let Some(first) = rows.iter().position(unread) else { return Ok(None) };
            let mut land: Option<(String, i64)> = None;
            for r in rows[first..].iter().take(cap.max(1)) {
                if r.3 || r.4 == me {
                    continue;
                }
                if !unread(r) {
                    break;
                }
                land = Some((r.0.clone(), r.1));
            }
            let Some((id, seq)) = land else { return Ok(None) };
            let added = rows.iter().filter(|r| r.1 >= seq).count() as u64;
            tx.execute("UPDATE feeds SET win_floor=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, seq])?;
            tx.commit()?;
            Ok(Some((added, id)))
        })
    }

    /// Before the divider or a jump reads from the hub: every trimmed post
    /// comes back first (they lie between the window and the older edge).
    /// Returns how many joined the window.
    pub fn feed_restore_all(&self, hub_id: &str, slug: &str) -> Result<u64> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(Some(floor)) = tx.query_row("SELECT win_floor FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get::<_, Option<i64>>(0)).optional()? else {
                return Ok(0);
            };
            let (n, lowest): (i64, Option<i64>) =
                tx.query_row("SELECT COUNT(*), MIN(seq) FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq < ?3", params![hub_id, slug, floor], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if let Some(lo) = lowest {
                tx.execute("UPDATE feeds SET win_floor=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, lo])?;
            }
            tx.commit()?;
            Ok(n as u64)
        })
    }

    /// A page the divider or a jump read (it marked them): as an older page,
    /// and with `skipped` (the older edge's `before_cursor`, when the read went
    /// through `unread_cursor`) the read posts between it and the window stay
    /// behind a dashed line: a skipped stretch below the window's oldest post,
    /// filled later from that cursor (design 5.3, contract A3).
    pub fn put_unread_page(&self, hub_id: &str, slug: &str, page: &FeedReadPage, me: &str, skipped: Option<&str>) -> Result<PutPosts> {
        if let Some(cursor) = skipped {
            let hi = page.posts.iter().filter(|p| p.feed_id == slug).map(|p| p.seq as i64).max();
            self.with(|c| {
                let lowest: Option<i64> = c.query_row("SELECT MIN(seq) FROM feed_posts WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0))?;
                if let (Some(hi), Some(lowest)) = (hi, lowest) {
                    if hi + 1 < lowest {
                        c.execute(
                            "INSERT OR REPLACE INTO feed_gaps(hub_id, slug, above, floor, cursor) VALUES(?1, ?2, ?3, ?4, ?5)",
                            params![hub_id, slug, lowest, hi, cursor],
                        )?;
                    }
                }
                Ok(())
            })?;
        }
        self.put_older_page(hub_id, slug, page, me)
    }

    /// The skipped stretch whose dashed line stands above post `above_id`:
    /// (its upper post's seq, the newest seq of the stretch below it, the
    /// cursor that fills it).
    pub fn feed_gap_of(&self, hub_id: &str, slug: &str, above_id: &str) -> Result<Option<(i64, i64, String)>> {
        self.with(|c| {
            c.query_row(
                "SELECT g.above, g.floor, g.cursor FROM feed_gaps g JOIN feed_posts p ON p.hub_id=g.hub_id AND p.slug=g.slug AND p.seq=g.above
                  WHERE g.hub_id=?1 AND g.slug=?2 AND p.id=?3",
                [hub_id, slug, above_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })
    }

    /// Every skipped stretch of a feed, the newest first.
    pub fn feed_gaps(&self, hub_id: &str, slug: &str) -> Result<Vec<(i64, i64, String)>> {
        self.with(|c| {
            c.prepare("SELECT above, floor, cursor FROM feed_gaps WHERE hub_id=?1 AND slug=?2 ORDER BY above DESC")?
                .query_map([hub_id, slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })
    }

    /// A page that fills the skipped stretch below post `above` (it marked
    /// them; they had been read). The stretch is filled when the page reaches
    /// the stretch below it or the start; otherwise its line moves down to the
    /// page's oldest post, with the page's cursor. Returns what was put and,
    /// unless filled, the stretch's new (above, cursor).
    pub fn put_gap_page(&self, hub_id: &str, slug: &str, above: i64, page: &FeedReadPage, me: &str) -> Result<(PutPosts, Option<(i64, String)>)> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(floor) = tx.query_row("SELECT floor FROM feed_gaps WHERE hub_id=?1 AND slug=?2 AND above=?3", params![hub_id, slug, above], |r| r.get::<_, i64>(0)).optional()? else {
                return Ok((PutPosts::default(), None));
            };
            let mine: Vec<&HubFeedPost> = page.posts.iter().filter(|p| p.feed_id == slug).collect();
            let lo = mine.iter().map(|p| p.seq as i64).min();
            if let (Some(lo), Some(hi)) = (lo, mine.iter().map(|p| p.seq as i64).max()) {
                drop_unreturned(&tx, hub_id, slug, lo, hi, &mine)?;
            }
            let put = put_posts_in(&tx, hub_id, slug, &page.posts, Came::Read, me)?;
            if let Some(lo) = lo {
                tx.execute("UPDATE feeds SET win_floor=MIN(win_floor, ?3) WHERE hub_id=?1 AND slug=?2 AND win_floor IS NOT NULL", params![hub_id, slug, lo])?;
            }
            tx.execute("DELETE FROM feed_gaps WHERE hub_id=?1 AND slug=?2 AND above=?3", params![hub_id, slug, above])?;
            let filled = page.before_cursor.is_none() || lo.is_some_and(|lo| lo <= floor + 1);
            let next = match (&page.before_cursor, filled) {
                (Some(cursor), false) => {
                    let to = lo.unwrap_or(above);
                    tx.execute(
                        "INSERT OR REPLACE INTO feed_gaps(hub_id, slug, above, floor, cursor) VALUES(?1, ?2, ?3, ?4, ?5)",
                        params![hub_id, slug, to, floor, cursor],
                    )?;
                    Some((to, cursor.clone()))
                }
                _ => None,
            };
            tx.commit()?;
            Ok((put, next))
        })
    }

    /// Where a cached post is: its seq, and whether the window shows it
    /// (at or above the floor). None: not cached.
    pub fn feed_post_place(&self, hub_id: &str, slug: &str, id: &str) -> Result<Option<(i64, bool)>> {
        self.with(|c| {
            c.query_row(
                "SELECT p.seq, p.seq >= COALESCE(f.win_floor, 0) FROM feed_posts p JOIN feeds f ON f.hub_id=p.hub_id AND f.slug=p.slug
                  WHERE p.hub_id=?1 AND p.slug=?2 AND p.id=?3",
                [hub_id, slug, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })
    }

    /// The window comes down to `seq` (a trimmed post revealed). Returns how
    /// many posts joined it.
    pub fn feed_lower_floor(&self, hub_id: &str, slug: &str, seq: i64) -> Result<u64> {
        self.with(|c| {
            let tx = c.transaction()?;
            let floor: Option<i64> = tx.query_row("SELECT win_floor FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0)).optional()?.flatten();
            let Some(floor) = floor.filter(|f| *f > seq) else { return Ok(0) };
            let n: i64 = tx.query_row("SELECT COUNT(*) FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq >= ?3 AND seq < ?4", params![hub_id, slug, seq, floor], |r| r.get(0))?;
            tx.execute("UPDATE feeds SET win_floor=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, seq])?;
            tx.commit()?;
            Ok(n as u64)
        })
    }

    /// K47: subscribe's page never carries `unread_cursor`. When it ended at
    /// the same post as the window's older edge, the cursor that edge had
    /// stays valid (A3: "Ordinary read marks and new posts do not invalidate
    /// the boundary") and is kept.
    pub fn keep_edge_unread_cursor(&self, hub_id: &str, slug: &str, cursor: &str, edge_lo: i64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feeds SET edge_unread_cursor=?3 WHERE hub_id=?1 AND slug=?2 AND edge_lo=?4 AND edge_unread_cursor IS NULL",
                params![hub_id, slug, cursor, edge_lo],
            )
            .map(|_| ())
        })
    }

    /// One delivery page (A4), in one transaction with its cursor ("Persist
    /// cache and pending deliveries before advancing the cursor"): posts
    /// (marking nothing, P5), removals, reactions (P4); a changed name or
    /// picture says so (`meta`: resolve again). A reset (K5, K40) starts again
    /// with the empty cursor; when the rebuild that follows reaches its end
    /// (`more: false`), a cached post above the subscription's start that it
    /// didn't show again was withdrawn, expired or is hidden now and leaves
    /// the cache. `alerts`: the new posts of others above the start and the
    /// last alert, which may notify (K33; never our own, K6).
    pub fn hear_delivery_page(&self, hub_id: &str, slug: &str, page: &FeedDeliveryPage, me: &str) -> Result<DeliveryPut> {
        self.with(|c| {
            let tx = c.transaction()?;
            let mut did = DeliveryPut::default();
            let Some((rebuild, start, alerted, subscribed, refs_only)) = tx
                .query_row("SELECT rebuild, start, alerted_seq, mode='subscribe', references_only FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| {
                    Ok((r.get::<_, bool>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?, r.get::<_, bool>(4)?))
                })
                .optional()?
            else {
                return Ok(did);
            };
            // K54: a page asked for under a subscription that is gone (its
            // unsubscribe was answered while the page was on its way) is the
            // hub's word for that subscription only, which it would now answer
            // 409 (K4). Nothing of it is kept: no alert, no cursor, no post and
            // no rebuild, so the row stays as the unsubscribe left it, and the
            // window reads the range by the hub's word at its next open (K45).
            if !subscribed {
                return Ok(did);
            }
            if page.reset {
                tx.execute("UPDATE feeds SET delivery_cursor='', rebuild=1 WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
                tx.execute("UPDATE feed_posts SET rebuilt=0 WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
                tx.commit()?;
                did.reset = true;
                return Ok(did);
            }
            let floor = start.unwrap_or(0).max(alerted);
            let mut top = alerted;
            for change in &page.changes {
                match change {
                    FeedChange::Post { post } if post.feed_id == slug => {
                        let had = tx.query_row("SELECT 1 FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND id=?3", [hub_id, slug, post.id.as_str()], |_| Ok(())).optional()?.is_some();
                        put_posts_in(&tx, hub_id, slug, std::slice::from_ref(post), Came::Delivery, me)?;
                        tx.execute("UPDATE feed_posts SET rebuilt=1 WHERE hub_id=?1 AND slug=?2 AND id=?3", [hub_id, slug, post.id.as_str()])?;
                        did.changed = true;
                        // 5b: under the choice only a post the hub marked as a reference alerts
                        if !had && post.from != me && post.seq as i64 > floor && (!refs_only || post.reference) {
                            top = top.max(post.seq as i64);
                            did.alerts.push(FeedAlert { post_id: post.id.clone(), from: post.from.clone(), preview: preview(&post.body), seq: post.seq });
                        }
                    }
                    FeedChange::Removed { post } if post.feed_id == slug => {
                        if tx.execute(
                            "UPDATE feed_posts SET removed=1, body='', body_bytes=NULL, full_body=NULL, reply_to=NULL, reactions='[]', read=1 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0",
                            [hub_id, slug, post.id.as_str()],
                        )? > 0
                        {
                            tx.execute("DELETE FROM feed_files WHERE hub_id=?1 AND slug=?2 AND post_id=?3", [hub_id, slug, post.id.as_str()])?;
                            did.changed = true;
                        }
                    }
                    FeedChange::Reactions { post_id, reactions: Some(r) } => {
                        let text = serde_json::to_string(r).unwrap_or_else(|_| "[]".into());
                        did.changed |= tx.execute("UPDATE feed_posts SET reactions=?4 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0", params![hub_id, slug, post_id, text])? > 0;
                    }
                    FeedChange::Name { .. } | FeedChange::Picture { at: None, .. } => did.meta = true,
                    // only the picture's time moves here; feedPicture (B4) asks the hub for the rest
                    FeedChange::Picture { at: Some(at), .. } => {
                        did.pictured |= tx.execute(
                            "UPDATE feeds SET picture_at=?3 WHERE hub_id=?1 AND slug=?2 AND (picture_at IS NULL OR picture_at < ?3)",
                            params![hub_id, slug, at],
                        )? > 0;
                    }
                    // another feed's change, a reactions change without its list, or a kind this build doesn't know
                    _ => {}
                }
            }
            tx.execute("UPDATE feeds SET delivery_cursor=?3, alerted_seq=?4 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, page.cursor, top])?;
            if rebuild && !page.more {
                let gone: Vec<String> = tx
                    .prepare("SELECT id FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq > ?3 AND rebuilt=0 AND removed=0")?
                    .query_map(params![hub_id, slug, start.unwrap_or(0)], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                did.reconciled = gone.len() as u64;
                drop_cached_posts(&tx, hub_id, slug, &gone)?;
                tx.execute("UPDATE feeds SET rebuild=0 WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
                did.changed |= did.reconciled > 0;
            }
            tx.commit()?;
            Ok(did)
        })
    }

    /// One page of `delivery` in view mode (K66 V3, V5.7) for an inspected
    /// feed whose window is on screen, applied as a delivery page in one
    /// transaction with the kept change position (K45 `read_changes`), which
    /// moves to the page's cursor: posts with their `read` flag (unread unless
    /// our own; nothing is marked), removals, reactions; a changed name or
    /// picture says so. Nothing alerts and the row's place, last post and
    /// time stay (K54). `None`: kept nothing, because the feed is subscribed
    /// or gone now, or its kept position is no longer `from` (an opening's
    /// load moved it, or a hole forgot it).
    pub fn hear_view_page(&self, hub_id: &str, slug: &str, from: &str, page: &FeedDeliveryPage, me: &str) -> Result<Option<DeliveryPut>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let held: Option<Option<String>> = tx
                .query_row("SELECT read_changes FROM feeds WHERE hub_id=?1 AND slug=?2 AND mode<>'subscribe' AND gone=0", [hub_id, slug], |r| r.get(0))
                .optional()?;
            if held.flatten().as_deref() != Some(from) || page.reset {
                return Ok(None);
            }
            let mut did = DeliveryPut::default();
            for change in &page.changes {
                match change {
                    FeedChange::Post { post } if post.feed_id == slug => {
                        put_posts_in(&tx, hub_id, slug, std::slice::from_ref(post), Came::Delivery, me)?;
                        did.changed = true;
                    }
                    FeedChange::Removed { post } if post.feed_id == slug => {
                        if tx.execute(
                            "UPDATE feed_posts SET removed=1, body='', body_bytes=NULL, full_body=NULL, reply_to=NULL, reactions='[]', read=1 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0",
                            [hub_id, slug, post.id.as_str()],
                        )? > 0
                        {
                            tx.execute("DELETE FROM feed_files WHERE hub_id=?1 AND slug=?2 AND post_id=?3", [hub_id, slug, post.id.as_str()])?;
                            did.changed = true;
                        }
                    }
                    FeedChange::Reactions { post_id, reactions: Some(r) } => {
                        let text = serde_json::to_string(r).unwrap_or_else(|_| "[]".into());
                        did.changed |= tx.execute("UPDATE feed_posts SET reactions=?4 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0", params![hub_id, slug, post_id, text])? > 0;
                    }
                    FeedChange::Name { .. } | FeedChange::Picture { at: None, .. } => did.meta = true,
                    FeedChange::Picture { at: Some(at), .. } => {
                        did.pictured |= tx.execute(
                            "UPDATE feeds SET picture_at=?3 WHERE hub_id=?1 AND slug=?2 AND (picture_at IS NULL OR picture_at < ?3)",
                            params![hub_id, slug, at],
                        )? > 0;
                    }
                    _ => {}
                }
            }
            tx.execute("UPDATE feeds SET read_changes=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, page.cursor])?;
            tx.commit()?;
            Ok(Some(did))
        })
    }

    /// The read marks' revision this device last took from `read_state` (P7).
    pub fn feed_read_rev(&self, hub_id: &str, slug: &str) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT read_rev FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0)).optional())
    }

    /// The account's exact read marks from every page of one `read_state`
    /// (P7): kept with their revision; cached posts they cover are read here
    /// (newer local marks and owed ones are kept: nothing is unmarked).
    /// Returns whether a cached post changed.
    pub fn put_read_state(&self, hub_id: &str, slug: &str, read_rev: &str, through: u64, runs: &[(u64, u64)]) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE feeds SET read_rev=?3, read_through=?4 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, read_rev, through as i64])?;
            tx.execute("DELETE FROM feed_read_runs WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
            for (lo, hi) in runs {
                tx.execute("INSERT OR REPLACE INTO feed_read_runs(hub_id, slug, lo, hi) VALUES(?1, ?2, ?3, ?4)", params![hub_id, slug, *lo as i64, *hi as i64])?;
            }
            let n = tx.execute(
                "UPDATE feed_posts SET read=1 WHERE hub_id=?1 AND slug=?2 AND read=0
                   AND (seq <= ?3 OR EXISTS(SELECT 1 FROM feed_read_runs r WHERE r.hub_id=?1 AND r.slug=?2 AND feed_posts.seq BETWEEN r.lo AND r.hi))",
                params![hub_id, slug, through as i64],
            )?;
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// The feeds this device holds on a hub (by its id), with whether each is
    /// subscribed; removed and not yet created ones left out.
    pub fn feeds_of_hub(&self, hub_id: &str) -> Result<Vec<(String, bool)>> {
        self.with(|c| {
            c.prepare("SELECT slug, mode='subscribe' FROM feeds WHERE hub_id=?1 AND gone=0 AND pending_create=0 ORDER BY slug")?
                .query_map([hub_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
    }

    /// Delivery starts again: at the current subscription's boundary (the
    /// empty cursor) while subscribed, none otherwise (K4). With `rebuild`
    /// (the hub's `refresh` hint: what this reader sees changed) it is a
    /// rebuild, reconciled at its end as after a reset (K40, K45), and the
    /// kept change position is forgotten.
    pub fn restart_delivery(&self, hub_id: &str, slug: &str, rebuild: bool) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "UPDATE feeds SET delivery_cursor=CASE WHEN mode='subscribe' THEN '' ELSE NULL END, rebuild=(?3 AND mode='subscribe'),
                   read_changes=CASE WHEN ?3 THEN NULL ELSE read_changes END
                 WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, rebuild],
            )?;
            if rebuild {
                tx.execute("UPDATE feed_posts SET rebuilt=0 WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
            }
            tx.commit()
        })
    }

    /// A read cursor's scope changed (409, A3): every cursor of the feed is
    /// dead. In one transaction: the older edge is forgotten, the skipped
    /// stretches end, and the posts below the highest one leave the window
    /// and the cache (`drop_cached_posts`' rule), so they can't rejoin it as
    /// if they were next to the posts above. The window keeps the run from
    /// that stretch up; the next load starts from the newest page.
    pub fn feed_scope_changed(&self, hub_id: &str, slug: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "UPDATE feeds SET edge_cursor=NULL, edge_more=NULL, edge_more_unread=NULL, edge_unread_cursor=NULL, edge_lo=NULL WHERE hub_id=?1 AND slug=?2",
                [hub_id, slug],
            )?;
            let top: Option<i64> = tx.query_row("SELECT MAX(above) FROM feed_gaps WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0))?;
            if let Some(top) = top {
                drop_cached_below(&tx, hub_id, slug, top)?;
                tx.execute("DELETE FROM feed_gaps WHERE hub_id=?1 AND slug=?2", [hub_id, slug])?;
            }
            tx.commit()
        })
    }

    /// The visit `mark_read {inspected}` recorded (K35): the hub's visit time
    /// and high-water post. Returns whether the list's row changed.
    pub fn heard_visit(&self, hub_id: &str, slug: &str, m: &crate::hub_feeds::FeedMarked) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let before = feed_row_sig(&tx, hub_id, slug)?;
            tx.execute(
                "UPDATE feeds SET last_inspected_at=COALESCE(?3, last_inspected_at), last_seen_post=COALESCE(?4, last_seen_post) WHERE hub_id=?1 AND slug=?2",
                params![hub_id, slug, m.last_inspected_at, m.last_seen_post],
            )?;
            let after = feed_row_sig(&tx, hub_id, slug)?;
            tx.commit()?;
            Ok(before != after)
        })
    }
}

/// `Store::put_posts` inside the caller's transaction.
/// Posts that leave this device's cache without being removed on the hub (a
/// restarted window, K45's page range): the rule agreed with B4
/// (m69cbc936fd7d). Their file rows go, except one with a running download
/// or a finished local copy, which waits for the post to come back (put_posts
/// finds it by post and position) or for the feed to leave the list; their
/// failed-file notices go, except one still owed (K30); pending reactions
/// stay with their retry keys (A1); owed marks go by trigger (K46).
pub(crate) fn drop_cached_posts(tx: &rusqlite::Connection, hub_id: &str, slug: &str, ids: &[String]) -> rusqlite::Result<()> {
    for id in ids {
        tx.execute(
            "DELETE FROM feed_files WHERE hub_id=?1 AND slug=?2 AND post_id=?3 AND local_path IS NULL
               AND NOT EXISTS(SELECT 1 FROM feed_download_jobs j WHERE j.local_id=feed_files.local_id)",
            [hub_id, slug, id.as_str()],
        )?;
        tx.execute(
            "DELETE FROM feed_transfer_failures WHERE hub_id=?1 AND slug=?2 AND post_id=?3 AND NOT (pending=1 AND delivered=0)",
            [hub_id, slug, id.as_str()],
        )?;
        tx.execute("DELETE FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND id=?3", [hub_id, slug, id.as_str()])?;
    }
    Ok(())
}

/// K45: a cached post in `lo..=hi` that an ordinary page covering that range
/// didn't return was withdrawn, expired or is hidden from this reader now: it
/// leaves the cache. A "Post removed" line already shown stays.
fn drop_unreturned(tx: &rusqlite::Connection, hub_id: &str, slug: &str, lo: i64, hi: i64, returned: &[&HubFeedPost]) -> rusqlite::Result<()> {
    let ids: Vec<String> = tx
        .prepare("SELECT id FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq >= ?3 AND seq <= ?4 AND removed=0")?
        .query_map(params![hub_id, slug, lo, hi], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|id| !returned.iter().any(|p| &p.id == id))
        .collect();
    drop_cached_posts(tx, hub_id, slug, &ids)
}

/// Every cached post below `seq` leaves the cache (`drop_cached_posts`).
pub(crate) fn drop_cached_below(tx: &rusqlite::Connection, hub_id: &str, slug: &str, seq: i64) -> rusqlite::Result<()> {
    let ids: Vec<String> = tx
        .prepare("SELECT id FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND seq < ?3")?
        .query_map(params![hub_id, slug, seq], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    drop_cached_posts(tx, hub_id, slug, &ids)
}

/// A created feed's `list` request (`state` listed at the row's `rev`, K28),
/// owed inside the caller's transaction (B4's `feed_post_sent`, K52) by
/// `feed_op`'s rule: a `list` key with the same arguments stays, any other
/// `list` key of the feed is replaced. Returns the key; `list_created_feed`
/// then sends with it.
pub(crate) fn owe_list_in(tx: &rusqlite::Connection, hub_id: &str, slug: &str, fresh: &str, at: &str) -> rusqlite::Result<String> {
    let rev: String = tx.query_row("SELECT rev FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0))?;
    op_in(tx, hub_id, slug, "list", &format!("{LIST_ARGS}{rev}"), fresh, at)
}

/// `feed_op`'s rule, inside the caller's transaction: a request of `kind`
/// with the same arguments keeps its stored key (A1: the retry is the same
/// request); one with other arguments is another request, and the old key
/// goes. Returns the key to send with.
fn op_in(tx: &rusqlite::Connection, hub_id: &str, slug: &str, kind: &str, args: &str, fresh: &str, at: &str) -> rusqlite::Result<String> {
    let held: Option<String> = tx
        .query_row("SELECT op FROM feed_ops WHERE hub_id=?1 AND slug=?2 AND kind=?3 AND args=?4", [hub_id, slug, kind, args], |r| r.get(0))
        .optional()?;
    if let Some(op) = held {
        return Ok(op);
    }
    tx.execute("DELETE FROM feed_ops WHERE hub_id=?1 AND slug=?2 AND kind=?3", [hub_id, slug, kind])?;
    tx.execute(
        "INSERT INTO feed_ops(op, hub_id, slug, kind, args, created_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        [fresh, hub_id, slug, kind, args, at],
    )?;
    Ok(fresh.to_owned())
}

/// A feed off the list and not subscribed: what `drop_cached_posts` kept for
/// posts no longer cached goes now (own posts still in the outbox keep theirs).
fn sweep_unlisted(tx: &rusqlite::Connection, hub_id: &str, slug: &str) -> rusqlite::Result<()> {
    let off: bool = tx
        .query_row("SELECT listed=0 AND mode='off' FROM feeds WHERE hub_id=?1 AND slug=?2", [hub_id, slug], |r| r.get(0))
        .optional()?
        .unwrap_or(false);
    if !off {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM feed_files WHERE hub_id=?1 AND slug=?2
           AND NOT EXISTS(SELECT 1 FROM feed_posts p WHERE p.hub_id=?1 AND p.slug=?2 AND p.id=feed_files.post_id)
           AND NOT EXISTS(SELECT 1 FROM feed_outbox o WHERE o.hub_id=?1 AND o.slug=?2 AND o.id=feed_files.post_id)",
        [hub_id, slug],
    )?;
    tx.execute(
        "DELETE FROM feed_pending_reactions WHERE hub_id=?1 AND slug=?2
           AND NOT EXISTS(SELECT 1 FROM feed_posts p WHERE p.hub_id=?1 AND p.slug=?2 AND p.id=feed_pending_reactions.post_id)",
        [hub_id, slug],
    )?;
    Ok(())
}

fn put_posts_in(tx: &rusqlite::Transaction, hub_id: &str, slug: &str, posts: &[HubFeedPost], came: Came, me: &str) -> rusqlite::Result<PutPosts> {
    let mut did = PutPosts::default();
    if tx.query_row("SELECT 1 FROM feeds WHERE hub_id=? AND slug=?", [hub_id, slug], |_| Ok(())).optional()?.is_none() {
        return Ok(did);
    }
    for p in posts {
        if p.feed_id != slug {
            continue;
        }
        let had: Option<(bool, bool)> = tx
            .query_row("SELECT read, removed FROM feed_posts WHERE hub_id=? AND slug=? AND id=?", [hub_id, slug, p.id.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if had.map(|(_, removed)| removed).unwrap_or(false) {
            continue;
        }
        let own = p.from == me;
        let was_read_here = had.map(|(read, _)| read).unwrap_or(false);
        let (read, was_unread) = match came {
            Came::Read => (true, !own && !was_read_here && p.read == Some(false)),
            // P5: a delivered post carries the account's read state at that moment
            Came::Delivery => (own || was_read_here || p.read == Some(true), false),
        };
        // api.ts `FeedLoaded`: of the posts new here, those unread before the read
        if came == Came::Read && was_unread && had.is_none() {
            did.were_unread += 1;
        }
        let reactions = serde_json::to_string(&p.reactions).unwrap_or_else(|_| "[]".into());
        if had.is_none() {
            did.added += 1;
            tx.execute(
                "INSERT INTO feed_posts(hub_id, slug, id, seq, sender, author_ref, at, body, body_bytes, reply_to, reactions, read, was_unread, delivered, reference)
                 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![hub_id, slug, p.id, p.seq as i64, p.from, p.author_ref, p.at, p.body, p.body_bytes.map(|b| b as i64), p.reply_to,
                    reactions, read, was_unread, came == Came::Delivery, p.reference],
            )?;
        } else {
            tx.execute(
                // an own post the write path stored from its send receipt has no author_ref yet (A3 returns none)
                // 5b: the mark is the hub's word for this account, as the text is
                "UPDATE feed_posts SET body=?4, body_bytes=?5, reactions=?6, read=MAX(read, ?7), was_unread=MAX(was_unread, ?8),
                   author_ref=CASE WHEN author_ref='' THEN ?9 ELSE author_ref END, reference=?10
                 WHERE hub_id=?1 AND slug=?2 AND id=?3",
                params![hub_id, slug, p.id, p.body, p.body_bytes.map(|b| b as i64), reactions, read, was_unread, p.author_ref, p.reference],
            )?;
        }
        for (i, f) in p.files.iter().enumerate() {
            tx.execute(
                "INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, file_id, name, bytes, mime, sha256, state)
                 VALUES(?,?,?,?,?,?,?,?,?,?,'remote')
                 ON CONFLICT(hub_id, slug, post_id, position) DO UPDATE SET file_id=excluded.file_id, name=excluded.name,
                   bytes=excluded.bytes, mime=excluded.mime, sha256=excluded.sha256",
                params![uuid::Uuid::new_v4().simple().to_string(), hub_id, slug, p.id, i as i64, f.id, f.name, f.bytes as i64, f.mime, f.sha256],
            )?;
        }
        tx.execute("UPDATE feeds SET head=MAX(COALESCE(head, 0), ?3) WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, p.seq as i64])?;
    }
    Ok(did)
}

/// The rows of the feeds `filter` picks (SQL over `feeds f`, `args` its
/// parameters), in key order, as the window shows them.
fn feed_rows(c: &rusqlite::Connection, filter: &str, args: &[&str], me: &str) -> rusqlite::Result<Vec<Feed>> {
    let ids = known_hubs(c)?;
    let mut q = c.prepare(&format!(
        "SELECT hub_id, slug, hub, COALESCE(name, pending_name), name_by, name_at, picture_meta, picture_by, picture_at, mode, listed, gone,
                last_inspected_at, last_seen_post, pending_create, head, references_only
           FROM feeds f WHERE {filter}
          ORDER BY hub_id, slug"
    ))?;
    let rows = q
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?, r.get::<_, Option<String>>(8)?, r.get::<_, String>(9)?, r.get::<_, bool>(10)?,
                r.get::<_, bool>(11)?, r.get::<_, Option<String>>(12)?, r.get::<_, Option<String>>(13)?, r.get::<_, bool>(14)?, r.get::<_, Option<i64>>(15)?,
                r.get::<_, bool>(16)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for (hub_id, slug, hub, name, name_by, name_at, pic, picture_by, picture_at, mode, listed, gone, inspected_at, seen, pending_create, head, refs_only) in rows {
        let subscribed = mode == "subscribe";
        // the row's number, and of it the posts the hub marked as references (5b)
        let (unread, unread_references): (u64, u64) = if subscribed {
            c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(reference), 0) FROM feed_posts WHERE hub_id=? AND slug=? AND read=0 AND removed=0 AND sender<>?",
                params![hub_id, slug, me],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
            )?
        } else {
            (0, 0)
        };
        // subscribed: the newest post; inspecting: the last one you saw (`?3` stands for any id when subscribed)
        let last = c
            .query_row(
                "SELECT id, sender, body, removed, at, (SELECT COUNT(*) FROM feed_files f WHERE f.hub_id=p.hub_id AND f.slug=p.slug AND f.post_id=p.id)
                   FROM feed_posts p WHERE hub_id=?1 AND slug=?2 AND (?4 OR id=?3) ORDER BY seq DESC LIMIT 1",
                params![hub_id, slug, seen.as_deref().unwrap_or(""), subscribed],
                |r| {
                let removed: bool = r.get(3)?;
                let from: String = r.get(1)?;
                Ok(FeedLast {
                    post_id: r.get(0)?,
                    outgoing: from == me,
                    from,
                    preview: if removed { String::new() } else { post_line(c, &hub_id, &slug, &r.get::<_, String>(0)?, &r.get::<_, String>(2)?)? },
                    files: r.get::<_, i64>(5)? as u64,
                    at: r.get(4)?,
                    removed,
                })
            })
            .optional()?;
        // the row's post's time, as a chat's (user 2026-12-19 14:23:38Z: an open moves a row only for posts you
        // hadn't seen): subscribed, the newest cached post; inspecting, the last one you were shown. The visit is
        // only the fallback while no such post is cached (a feed with no post yet keeps its place);
        // K60: a feed that isn't created yet sorts by the queue time of its newest waiting post, null with none
        let sort_at = if pending_create {
            c.query_row("SELECT MAX(created_at) FROM feed_outbox WHERE hub_id=? AND slug=?", params![hub_id, slug], |r| r.get::<_, Option<String>>(0))?
        } else {
            last.as_ref().map(|l| l.at.clone()).or(inspected_at)
        };
        out.push(Feed {
            key: feed_key(&hub_id, &slug),
            mention: feed_mention(&hub_id, &slug, &ids),
            link: feed_link(&hub_id, &slug),
            hub,
            name,
            name_by,
            name_at,
            picture: pic.and_then(|j| serde_json::from_str(&j).ok()),
            picture_by,
            picture_at,
            state: if subscribed { "subscribed" } else { "inspecting" }.into(),
            listed: listed || subscribed,
            unread,
            sort_at,
            // this device knows the feed has no post at all (its head is 0); K60: nor has a feed that isn't created
            // yet (a waiting post is in no feed's row)
            empty: (pending_create || head == Some(0)) && last.is_none(),
            last,
            pending_create,
            gone,
            unavailable: None,
            references_only: subscribed && refs_only,
            unread_references,
            references_unavailable: None,
            hub_id,
            slug,
        });
    }
    Ok(out)
}

/// What the list shows of one feed row, to tell whether a hub's word changed it.
fn feed_row_sig(tx: &rusqlite::Transaction, hub_id: &str, slug: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT name, name_by, name_at, picture_at, mode, listed, gone, last_inspected_at, last_seen_post, references_only FROM feeds WHERE hub_id=? AND slug=?",
        [hub_id, slug],
        |r| {
            let mut sig = String::new();
            for i in 0..10 {
                sig.push_str(&format!("{:?}|", r.get_ref(i)?));
            }
            Ok(sig)
        },
    )
    .optional()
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
                references_only: false,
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

    /// K53: the recent lists' feed links name the identity they belong to.
    #[test]
    fn a_recent_lists_feed_link_names_its_owner() {
        assert_eq!(owned_feed_link(&feed_key(ID, "shop-app"), ME).as_deref(), Some(format!("hubchat://feed?hub={ID}&feed=shop-app&owner={ME}").as_str()));
        assert_eq!(owned_feed_link("pat.4d5e6f", ME), None, "a chat key has no feed link");
    }

    /// K18 and the team's shared fixture (tools/feed-mention-fixture.json, pinned by tools/feedkey.test.ts too).
    #[test]
    fn the_mention_follows_k18_and_every_write_row_of_the_shared_fixture() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../tools/feed-mention-fixture.json")).unwrap();
        let id = |h: &str| fx["_hubs"][h].as_str().map(str::to_owned).unwrap_or_else(|| h.to_owned());
        let rows = fx["write"].as_array().unwrap();
        assert!(rows.len() >= 27);
        for row in rows {
            let hubs: Vec<(String, HubNames)> = row["hubs"].as_array().unwrap().iter().map(|h| h.as_str().unwrap())
                .map(|h| (id(h), match row["unknown"].as_array().is_some_and(|u| u.contains(&h.into())) {
                    true => HubNames::unknown(),
                    false => serde_json::from_value(fx["_names"][h].clone()).unwrap_or_default(),
                })).collect();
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
    fn a_delivered_post_read_on_another_device_arrives_read() {
        // P5: a delivered post carries the account's read state at that moment (lead review m952d6e82d45d, 1)
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ORG, Some(true)), post("build", 2, ORG, Some(false))], Came::Delivery, ME).unwrap();
        let posts = s.feed_posts(ID, "build", ME).unwrap();
        assert_eq!(posts.iter().map(|p| (p.seq.as_str(), p.unread)).collect::<Vec<_>>(), [("1", false), ("2", true)]);
        assert_eq!(s.feeds(ME).unwrap()[0].unread, 1);
        assert_eq!(s.feed_unread(ID, "build", ME).unwrap(), 1);
    }

    #[test]
    fn feed_unread_is_the_rows_count_subscribed_only_and_never_our_own() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.hear_feed(HUB, ID, &feed("notes", "off", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ORG, None), post("build", 2, ME, None), post("build", 3, ORG, None)], Came::Delivery, ME).unwrap();
        s.put_posts(ID, "notes", &[post("notes", 1, ORG, Some(false))], Came::Delivery, ME).unwrap();
        assert_eq!(s.feed_unread(ID, "build", ME).unwrap(), 2);
        assert_eq!(s.feed_unread(ID, "notes", ME).unwrap(), 0);
        assert_eq!(s.feed_unread(ID, "absent", ME).unwrap(), 0);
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

    /// K20: the list's feeds are rows of the tray, the Jump List and the shortcuts, by name or `#slug`; only
    /// a subscribed feed counts, never our own posts; the totals add subscribed feeds' unread only.
    #[test]
    fn the_lists_feeds_are_recent_rows_and_only_subscribed_ones_count() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let mut notes = feed("notes", "off", true);
        notes.name = Some("Release notes".into());
        s.hear_feed(HUB, ID, &notes).unwrap();
        s.hear_feed(HUB, ID, &feed("away", "off", false)).unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ORG, None), post("build", 2, ME, None), post("build", 3, ORG, None)], Came::Delivery, ME).unwrap();
        s.put_posts(ID, "notes", &[post("notes", 4, ORG, Some(false))], Came::Delivery, ME).unwrap();
        let rows = s.recent_feeds(ME).unwrap();
        let got: Vec<_> = rows.iter().map(|r| (r.key.as_str(), r.name.as_str(), r.unread, r.at.as_deref())).collect();
        let build = feed_key(ID, "build");
        let nk = feed_key(ID, "notes");
        assert_eq!(got, [
            (build.as_str(), "#build", 2, Some("2026-12-17T10:03:00.000Z")),
            (nk.as_str(), "Release notes", 0, Some("2026-12-17T09:00:00.000Z")),
        ], "the unlisted, unsubscribed one isn't a row");
        assert_eq!(rows.iter().map(|r| r.unread).sum::<u64>(), 2, "the totals (tray_recent sums the rows): the inspected feed's unread post counts nothing");
        // the shortcut rows: chats and feeds by time, the limit after the merge
        s.with(|c| {
            c.execute("INSERT INTO messages(id,peer,outgoing,body,kind,state,created_at,seen)
                VALUES('m1','pat.4d5e6f',0,'','message','received','2026-12-17T09:30:00.000Z',1)", [])?;
            Ok(())
        })
        .unwrap();
        let rows = s.shortcut_rows(true, Some(2), ME).unwrap();
        assert_eq!(rows.iter().map(|r| r.peer.as_str()).collect::<Vec<_>>(), [build.as_str(), "pat.4d5e6f"]);
        assert_eq!(rows[0].name, "#build");
    }

    /// Hand-in 3 (K20): a feed row's picture in the recent lists is its row's word and the bytes the write
    /// path keeps for this identity (`feedPicture`); a chat row's stays its contact's.
    #[test]
    fn a_recent_rows_picture_is_the_feeds_kept_picture_for_this_identity() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "off", true)).unwrap();
        let key = feed_key(ID, "build");
        assert_eq!(s.recent_picture_meta(ME, &key).unwrap(), None, "no picture yet");
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 1, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[1, 2, 3, 255]).unwrap();
        }
        let record = crate::pictures::from_png(crate::pictures::next_revision(None).unwrap(), bytes, 1).unwrap();
        s.keep_feed_picture_for_test(ME, ID, "build", &record);
        assert_eq!(s.recent_picture_meta(ME, &key).unwrap().as_ref(), Some(&record.meta), "the row's word");
        assert_eq!(s.recent_picture(ME, &key).unwrap().and_then(|r| r.data), record.data.clone(), "the kept bytes");
        assert!(s.recent_picture("other.111111", &key).unwrap().is_none(), "kept per identity");
        assert_eq!(s.recent_picture_meta(ME, "pat.4d5e6f").unwrap(), s.picture_meta("pat.4d5e6f").unwrap(), "a chat row's picture is its contact's");
    }

    #[test]
    fn a_subscribed_row_sorts_by_its_newest_post_and_an_inspected_one_by_the_last_post_you_saw() {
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
        // the inspected row stays as you left it: the post you last saw, and its time (user 2026-12-19: not the visit)
        let notes = rows.iter().find(|f| f.slug == "notes").unwrap();
        assert_eq!((notes.sort_at.as_deref(), notes.last.as_ref().map(|l| l.post_id.as_str())), (Some("2026-12-17T10:01:00.000Z"), Some("p1")));
    }

    #[test]
    fn an_own_post_stored_from_its_send_receipt_takes_its_author_ref_from_the_hub_copy_once() {
        // the write path stores an accepted own post before the hub returns it, without author_ref (A3's receipt has none)
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "off", true)).unwrap();
        s.with(|c| {
            c.execute(
                "INSERT INTO feed_posts(hub_id, slug, id, seq, sender, author_ref, at, body, read) VALUES(?1, 'build', 'p1', 1, ?2, '', '2026-12-17T10:01:00.000Z', 'post 1', 1)",
                rusqlite::params![ID, ME],
            )?;
            Ok(())
        })
        .unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ME, Some(true))], Came::Read, ME).unwrap();
        assert_eq!(s.feed_posts(ID, "build", ME).unwrap()[0].author_ref, "u1");
        let mut again = post("build", 1, ME, Some(true));
        again.author_ref = "u2".into();
        s.put_posts(ID, "build", &[again], Came::Read, ME).unwrap();
        assert_eq!(s.feed_posts(ID, "build", ME).unwrap()[0].author_ref, "u1", "a filled author_ref never changes");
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
        s.feed_work_failed(ID, "build", "dirty", 0).unwrap();
        s.feed_work_failed(ID3, "notes", "state", 0).unwrap();
        s.remove_hub(HUB).unwrap();
        assert_eq!(s.feed_work_due(ID, i64::MAX).unwrap().len(), 1, "HUB2 still reaches the hub: its due work stays");
        let rows = s.feeds(ME).unwrap();
        // rows come in key order: the other hub's id sorts first
        assert_eq!(rows.iter().map(|f| (f.slug.as_str(), f.hub.as_str())).collect::<Vec<_>>(), [("notes", OTHER), ("build", HUB2)]);
        assert_eq!(s.feed_posts(ID, "build", ME).unwrap().len(), 1, "the cache stays with the feed");
        // every per-URL feed key went with the URL
        for k in [feeds_news_key(HUB), hub_id_key(HUB), hub_names_key(HUB), hub_feeds_key(HUB), hub_max_feed_history_key(HUB)] {
            assert_eq!(s.meta(&k).unwrap(), None, "{k}");
        }
        // the last URL of a hub: its feeds go with it, and their leftovers go
        // to the sweeps through the cascades (lead m9cb2bf25144f, 2)
        s.with(|c| {
            c.execute_batch(&format!(
                "INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, state, staged_path)
                   VALUES('n1', '{ID3}', 'notes', 'o1', 0, 'a.txt', 3, 'queued', 'staging/n1');
                 INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, state)
                   VALUES('n2', '{ID3}', 'notes', 'p1', 0, 'b.txt', 3, 'remote');
                 INSERT INTO feed_download_jobs(local_id, partial, destination) VALUES('n2', 'downloads/n2.part', 'out/b.txt');"
            ))
        })
        .unwrap();
        s.remove_hub(OTHER).unwrap();
        assert!(s.feed_work_due(ID3, i64::MAX).unwrap().is_empty(), "the hub's last URL went: so did its due work");
        assert_eq!(s.feeds(ME).unwrap().iter().map(|f| f.slug.as_str()).collect::<Vec<_>>(), ["build"]);
        let queued = |sql: &str| s.with(|c| c.query_row(sql, [], |r| r.get::<_, i64>(0))).unwrap();
        assert_eq!(queued("SELECT COUNT(*) FROM feed_files WHERE local_id IN ('n1','n2')"), 0, "the feed's files go with it");
        assert_eq!(queued("SELECT COUNT(*) FROM staging_gc WHERE path='staging/n1'"), 1, "the staged copy goes to the staging sweep");
        assert_eq!(queued("SELECT COUNT(*) FROM download_gc WHERE path='downloads/n2.part'"), 1, "the partial goes to the download sweep");
    }

    /// Each window post carries its own files in order; the window's floor
    /// bounds what is read (lead review me5943e8f13fb, 2).
    #[test]
    fn the_windows_posts_carry_their_own_files_in_order() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let with_files = |seq: u64, names: &[&str]| {
            let mut p = post("build", seq, ORG, None);
            p.files = names
                .iter()
                .map(|n| serde_json::from_value(serde_json::json!({ "id": format!("{n}-id"), "name": n, "bytes": "3" })).unwrap())
                .collect();
            p
        };
        s.put_posts(ID, "build", &[with_files(1, &["old.txt"]), with_files(2, &[]), with_files(3, &["b.png", "a.txt"])], Came::Delivery, ME).unwrap();
        s.with(|c| c.execute("UPDATE feeds SET win_floor=2 WHERE hub_id=?1 AND slug='build'", [ID])).unwrap();
        let posts = s.feed_posts(ID, "build", ME).unwrap();
        let shown: Vec<(&str, Vec<&str>)> = posts.iter().map(|p| (p.seq.as_str(), p.files.iter().map(|f| f.name.as_str()).collect())).collect();
        assert_eq!(shown, [("2", vec![]), ("3", vec!["b.png", "a.txt"])]);
    }

    /// Lead review of hand-in 1 (me5943e8f13fb, 3): a subscribed feed with no
    /// cached post sorts by the last visit, not to the bottom.
    #[test]
    fn a_subscribed_feed_with_no_cached_post_sorts_by_its_last_visit() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let row = s.feeds(ME).unwrap().into_iter().find(|f| f.slug == "build").unwrap();
        assert_eq!((row.last.is_none(), row.sort_at.as_deref()), (true, Some("2026-12-17T09:00:00.000Z")));
        s.put_posts(ID, "build", &[post("build", 1, ORG, None)], Came::Delivery, ME).unwrap();
        let row = s.feeds(ME).unwrap().into_iter().find(|f| f.slug == "build").unwrap();
        assert_eq!(row.sort_at.as_deref(), Some("2026-12-17T10:01:00.000Z"), "a cached post wins");
    }

    /// The window's numbers (api.ts `FeedTimeline`): delivered posts with no
    /// known older edge, then a newest page that joins them and reaches below
    /// the floor, which comes down so every post it marked is shown.
    #[test]
    fn the_windows_older_edge_and_floor_follow_the_pages() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 5, ORG, None), post("build", 6, ORG, None), post("build", 7, ORG, None)], Came::Delivery, ME).unwrap();
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!((w.older, w.unread_behind, w.top), (4, 0, Some(7)), "no edge yet: an upper bound from the oldest cached post");
        s.with(|c| c.execute("UPDATE feeds SET win_floor=7 WHERE hub_id=?1 AND slug='build'", [ID])).unwrap();
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!((w.older, w.unread_behind), (6, 2), "two delivered posts below the floor, both unread");
        let page = FeedReadPage {
            posts: vec![post("build", 4, ORG, Some(true)), post("build", 5, ORG, Some(false)), post("build", 6, ORG, Some(false)), post("build", 7, ORG, Some(false))],
            more: 3,
            more_unread: 1,
            newer: None,
            newer_unread: None,
            before_cursor: Some("B4".into()),
            unread_cursor: Some("U2".into()),
        };
        let did = s.put_newest_page(ID, "build", &page, ME).unwrap();
        assert_eq!((did.restarted, did.put.added, did.put.were_unread), (false, 1, 0), "5 to 7 were here already; 4 was read");
        let shown: Vec<String> = s.feed_posts(ID, "build", ME).unwrap().into_iter().map(|p| p.seq).collect();
        assert_eq!(shown, ["4", "5", "6", "7"], "the floor came down to the page");
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!((w.older, w.unread_behind, w.unread_skips), (3, 1, true), "the page reached below everything held: it is the edge");
        assert_eq!(s.feed_unread(ID, "build", ME).unwrap(), 0, "a read marks what it returns");
    }

    /// Sign-out and adopting another identity wipe the store: the next identity
    /// never gets this one's feeds (lead review m0d332ac305fa / me5943e8f13fb).
    #[test]
    fn a_wipe_leaves_no_feed_row_and_queues_staged_copies_and_partials_for_deletion() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 1, ORG, None)], Came::Delivery, ME).unwrap();
        s.with(|c| {
            c.execute_batch(&format!(
                "INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, state, staged_path)
                   VALUES('f1', '{ID}', 'build', 'o1', 0, 'a.txt', 3, 'queued', 'staging/s1');
                 INSERT INTO feed_download_jobs(local_id, partial, destination) VALUES('f1', 'downloads/0123.part', 'out/a.txt');
                 INSERT INTO feed_transfer_failures(hub_id, slug, post_id) VALUES('{ID}', 'build', 'p1');
                 INSERT INTO feed_read_runs(hub_id, slug, lo, hi) VALUES('{ID}', 'build', 1, 1);
                 INSERT INTO feed_gaps(hub_id, slug, above, floor, cursor) VALUES('{ID}', 'build', 9, 2, 'B9');
                 INSERT INTO feed_ops(op, hub_id, slug, kind, args, created_at) VALUES('op1', '{ID}', 'build', 'read', '{{}}', 'now');
                 INSERT INTO feed_marks_owed(hub_id, slug, post_id) VALUES('{ID}', 'build', 'p1');
                 INSERT INTO feed_news_due(hub_id, slug, kind) VALUES('{ID}', 'build', 'dirty');
                 INSERT INTO feed_outbox(id, hub_id, slug, body, op, state, created_at) VALUES('o1', '{ID}', 'build', 'hi', 'm1', 'queued', 'now');
                 INSERT INTO feed_pending_reactions(hub_id, slug, post_id, emoji, op, op_key) VALUES('{ID}', 'build', 'p1', 'x', 'add', 'r1');"
            ))
        })
        .unwrap();
        let counts = |s: &Store| {
            s.with(|c| {
                let tables: Vec<String> = c
                    .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'feed%' ORDER BY name")?
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                tables.into_iter().map(|t| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).map(|n| (t, n))).collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap()
        };
        let before = counts(&s);
        assert!(before.len() >= 11 && before.iter().all(|(_, n)| *n > 0), "every feed table holds a row before the wipe: {before:?}");
        s.wipe().unwrap();
        let after = counts(&s);
        assert!(after.iter().all(|(_, n)| *n == 0), "no feed row survives a wipe: {after:?}");
        let queued = |sql: &str| s.with(|c| c.query_row(sql, [], |r| r.get::<_, i64>(0))).unwrap();
        assert_eq!(queued("SELECT COUNT(*) FROM staging_gc WHERE path='staging/s1'"), 1, "the staged copy goes to the staging sweep");
        assert_eq!(queued("SELECT COUNT(*) FROM download_gc WHERE path='downloads/0123.part'"), 1, "the partial goes to the download sweep");
    }

    fn page(posts: Vec<HubFeedPost>, more: u64, more_unread: u64, before: Option<&str>) -> FeedReadPage {
        FeedReadPage { posts, more, more_unread, newer: None, newer_unread: None, before_cursor: before.map(str::to_owned), unread_cursor: None }
    }

    /// Lead review of 0e24d55, finding 4: a page whose oldest post is the
    /// cached top plus one is contiguous with it.
    #[test]
    fn a_newest_page_right_above_the_cache_joins_it() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 6, ORG, None), post("build", 7, ORG, None)], Came::Delivery, ME).unwrap();
        let newest: Vec<HubFeedPost> = (8..=11).map(|n| post("build", n, ORG, Some(true))).collect();
        let did = s.put_newest_page(ID, "build", &page(newest, 7, 0, Some("B8")), ME).unwrap();
        assert!(!did.restarted, "8 follows 7");
        let shown: Vec<String> = s.feed_posts(ID, "build", ME).unwrap().into_iter().map(|p| p.seq).collect();
        assert_eq!(shown, ["6", "7", "8", "9", "10", "11"]);
    }

    /// Finding 3: delivered posts below the edge page are among the hub's
    /// `more` and `more_unread` already; the window counts them once.
    #[test]
    fn delivered_posts_below_the_edge_page_are_counted_once() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let newest: Vec<HubFeedPost> = (10..=12).map(|n| post("build", n, ORG, Some(true))).collect();
        s.put_newest_page(ID, "build", &page(newest, 9, 2, Some("B10")), ME).unwrap();
        // the first drain brings two older posts, unread, below the edge page
        s.put_posts(ID, "build", &[post("build", 3, ORG, None), post("build", 4, ORG, None)], Came::Delivery, ME).unwrap();
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!((w.older, w.unread_behind), (9, 2), "3 and 4 are two of the hub's 9 and of its 2 unread");
    }

    /// Lead ruling on choice 2: with no cached post and no edge, `older` is
    /// the feed's head, so the first page can load.
    #[test]
    fn with_nothing_cached_older_is_the_feeds_head() {
        let s = store();
        let h = crate::hub_feeds::FeedHead { feed: feed("build", "subscribe", true), head: 40, changes: Some("M7".into()), now: None };
        s.hear_feed_head(HUB, ID, &h).unwrap();
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!(w.older, 40);
    }

    /// Lead ruling on choice 3 (K46): a post that becomes "Post removed" or
    /// leaves the cache owes no read mark any more.
    #[test]
    fn a_post_removed_or_gone_from_the_cache_owes_no_mark() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 5, ORG, None), post("build", 6, ORG, None)], Came::Delivery, ME).unwrap();
        assert_eq!(s.feed_shown(ID, "build", &["p5".into(), "p6".into()], ME).unwrap(), 2);
        assert_eq!(s.owed_feed_marks(ID, "build", 100).unwrap(), ["p5", "p6"]);
        assert!(s.remove_feed_post(ID, "build", "p5").unwrap());
        assert_eq!(s.owed_feed_marks(ID, "build", 100).unwrap(), ["p6"], "a removed post");
        // more than a page of new posts: the window starts again and 6 leaves the cache
        let newest: Vec<HubFeedPost> = (40..=43).map(|n| post("build", n, ORG, Some(true))).collect();
        assert!(s.put_newest_page(ID, "build", &page(newest, 39, 0, Some("B40")), ME).unwrap().restarted);
        assert!(s.owed_feed_marks(ID, "build", 100).unwrap().is_empty(), "a post no longer cached");
    }

    /// The rule agreed with B4 (m69cbc936fd7d) for a post that leaves the
    /// cache (it isn't removed on the hub): its file rows go, except one with
    /// a running download or a finished local copy; its failed-file notices
    /// go, except one still owed (K30); its pending reactions stay (they hold
    /// their retry keys). When the feed leaves the list, what was kept for
    /// posts no longer cached goes too.
    #[test]
    fn a_post_leaving_the_cache_keeps_only_a_local_copy_an_owed_notice_and_its_pending_reactions() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "off", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 5, ORG, Some(true))], Came::Read, ME).unwrap();
        s.with(|c| {
            c.execute_batch(&format!(
                "DELETE FROM feed_files WHERE post_id='p5';
                 INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, state) VALUES('f-plain', '{ID}', 'build', 'p5', 0, 'a.txt', 1, 'remote');
                 INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, state, local_path) VALUES('f-saved', '{ID}', 'build', 'p5', 1, 'b.txt', 1, 'done', 'C:/x/b.txt');
                 INSERT INTO feed_transfer_failures(hub_id, slug, post_id, pending, delivered) VALUES('{ID}', 'build', 'p5', 1, 0);
                 INSERT INTO feed_pending_reactions(hub_id, slug, post_id, emoji, op, op_key) VALUES('{ID}', 'build', 'p5', 'x', 'add', 'k1');"
            ))
        })
        .unwrap();
        let count = |s: &Store, sql: &str| -> i64 { s.with(|c| c.query_row(sql, [], |r| r.get(0))).unwrap() };
        let newest: Vec<HubFeedPost> = (40..=43).map(|n| post("build", n, ORG, Some(true))).collect();
        assert!(s.put_newest_page(ID, "build", &page(newest, 39, 0, Some("B40")), ME).unwrap().restarted);
        assert_eq!(count(&s, "SELECT COUNT(*) FROM feed_posts WHERE id='p5'"), 0, "5 left the cache");
        let kept: Vec<String> = s.with(|c| c.prepare("SELECT local_id FROM feed_files WHERE post_id='p5' ORDER BY local_id")?.query_map([], |r| r.get(0))?.collect()).unwrap();
        assert_eq!(kept, ["f-saved"], "a finished local copy stays");
        assert_eq!(count(&s, "SELECT COUNT(*) FROM feed_transfer_failures WHERE post_id='p5'"), 1, "the owed notice stays");
        assert_eq!(count(&s, "SELECT COUNT(*) FROM feed_pending_reactions WHERE post_id='p5'"), 1, "the pending reaction stays");
        s.heard_feed_state(ID, "build", false, false, false, "9").unwrap();
        assert_eq!(count(&s, "SELECT COUNT(*) FROM feed_files WHERE post_id='p5'"), 0, "out of the list: the kept file row goes");
        assert_eq!(count(&s, "SELECT COUNT(*) FROM feed_pending_reactions WHERE post_id='p5'"), 0);
    }

    fn delivery(changes: serde_json::Value, cursor: &str, more: bool, reset: bool) -> crate::hub_feeds::FeedDeliveryPage {
        serde_json::from_value(serde_json::json!({ "changes": changes, "cursor": cursor, "more": more, "reset": reset, "truncated": false })).unwrap()
    }
    fn change_post(seq: u64, from: &str) -> serde_json::Value {
        let p = post("build", seq, from, Some(false));
        serde_json::json!({ "type": "post", "post": {
            "id": p.id, "feed_id": "build", "seq": seq.to_string(), "from": from, "author_ref": "u1", "at": p.at, "body": p.body,
            "files": [], "reactions": [], "read": false } })
    }

    #[test]
    fn a_voice_note_without_text_is_named_in_the_row_and_in_a_quote() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let with = |seq: u64, body: &str, names: &[&str], reply_to: Option<&str>| {
            let mut p = post("build", seq, ORG, Some(true));
            p.body = body.into();
            p.reply_to = reply_to.map(Into::into);
            p.files = serde_json::from_value(names.iter().map(|n| serde_json::json!({ "id": format!("{seq}-{n}"), "name": n, "bytes": "10" })).collect()).unwrap();
            p
        };
        let row = |p: HubFeedPost| {
            s.put_posts(ID, "build", &[p], Came::Read, ME).unwrap();
            let last = s.feeds(ME).unwrap().remove(0).last.unwrap();
            (last.preview, last.files)
        };
        let note = "voice-note-1766484000000.webm";
        assert_eq!(row(with(1, "", &[note], None)), ("Voice note".into(), 1));
        assert_eq!(row(with(2, "Listen", &[note], None)), ("Listen".into(), 1), "its text goes first");
        assert_eq!(row(with(3, "", &["report.pdf"], None)), (String::new(), 1), "any other file is counted by the row");
        assert_eq!(row(with(4, "", &[note, "report.pdf"], None)), (String::new(), 2));
        assert_eq!(row(with(5, "Thanks", &[], Some("p1"))), ("Thanks".into(), 0));
        let quote = s.feed_posts(ID, "build", ME).unwrap().pop().unwrap().quote.unwrap();
        assert_eq!(quote.preview.as_deref(), Some("Voice note"));
    }

    /// A delivery page is stored in one transaction with its cursor (A4:
    /// "Persist cache and pending deliveries before advancing the cursor"):
    /// posts, removals and reactions. New posts of others above the
    /// subscription's start and the last alert may notify; own posts never (K33, K6).
    #[test]
    fn a_delivery_page_is_stored_with_its_cursor_and_says_which_new_posts_may_notify() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.put_posts(ID, "build", &[post("build", 3, ORG, Some(true))], Came::Read, ME).unwrap();
        let page = delivery(
            serde_json::json!([
                change_post(4, ORG),
                change_post(5, ME),
                { "type": "removed", "post": { "id": "p3", "feed_id": "build", "seq": "3" } },
                { "type": "reactions", "post_id": "p4", "reactions": [{ "emoji": "x", "count": 1, "actors": [ME] }] },
                { "type": "name", "at": "2026-12-17T12:00:00Z" },
                { "type": "something_new" },
            ]),
            "M9",
            false,
            false,
        );
        let did = s.hear_delivery_page(ID, "build", &page, ME).unwrap();
        assert_eq!(did.alerts.iter().map(|a| a.post_id.as_str()).collect::<Vec<_>>(), ["p4"], "never our own post");
        assert!(did.meta, "the name changed: the feed is resolved again");
        let posts = s.feed_posts(ID, "build", ME).unwrap();
        let shown: Vec<(&str, bool, bool)> = posts.iter().map(|p| (p.id.as_str(), p.removed, p.unread)).collect();
        assert_eq!(shown, [("p3", true, false), ("p4", false, true), ("p5", false, false)]);
        assert!(posts[1].reactions[0].mine);
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert!(w.delivering, "the cursor is kept");
        // the same posts again (a retry, a rebuild) notify nothing more
        assert!(s.hear_delivery_page(ID, "build", &delivery(serde_json::json!([change_post(4, ORG)]), "M10", false, false), ME).unwrap().alerts.is_empty());
    }

    /// K54 ("what was queued before must not alert after"): a delivery page
    /// asked for under a subscription and heard after the unsubscribe's answer
    /// belongs to a subscription that is gone (the hub would answer it 409,
    /// K4). It alerts nothing, writes no cursor back and leaves the row as the
    /// unsubscribe left it; a reset page for it starts no rebuild.
    #[test]
    fn a_delivery_page_heard_after_the_unsubscribe_alerts_nothing_and_leaves_the_row_as_it_is() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let first = s.hear_delivery_page(ID, "build", &delivery(serde_json::json!([change_post(4, ORG)]), "M1", false, false), ME).unwrap();
        assert_eq!(first.alerts.len(), 1, "subscribed: a new post may notify");
        s.heard_feed_state(ID, "build", false, true, false, "3").unwrap();
        let late = s
            .hear_delivery_page(ID, "build", &delivery(serde_json::json!([change_post(5, ORG), { "type": "name", "at": "2026-12-17T12:00:00Z" }]), "M2", false, false), ME)
            .unwrap();
        assert!(late.alerts.is_empty(), "K54: nothing alerts once the subscription is gone: {:?}", late.alerts);
        assert!(!late.changed && !late.meta && !late.pictured, "nothing of the page is heard");
        let ids: Vec<String> = s.feed_posts(ID, "build", ME).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["p4"], "the gone subscription's page stores no post");
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!((w.subscribed, w.delivery_cursor.as_deref()), (false, None), "no cursor of the gone subscription is written back");
        let reset = s.hear_delivery_page(ID, "build", &delivery(serde_json::json!([]), "M3", false, true), ME).unwrap();
        assert!(!reset.reset, "a reset page of the gone subscription starts no rebuild");
        assert_eq!(s.feed_window(ID, "build", ME).unwrap().unwrap().delivery_cursor, None);
    }

    /// K52 (lead m8411c82491c9): a created feed's `list` key is owed inside
    /// the caller's transaction (a rollback takes it away), in `feed_op`'s
    /// form and by its rule: the same arguments keep their key, other `list`
    /// arguments of the feed are replaced.
    #[test]
    fn a_list_key_is_owed_inside_the_callers_transaction_by_feed_ops_rule() {
        let s = store();
        s.pending_feed(HUB, ID, "build", Some("Build")).unwrap();
        s.with(|c| {
            let tx = c.transaction()?;
            owe_list_in(&tx, ID, "build", "k1", "now")?;
            tx.rollback()
        })
        .unwrap();
        assert_eq!(s.feed_ops_held().unwrap(), 0, "a rollback takes it away");
        assert_eq!(s.owe_list_for_test(ID, "build", "k1"), "k1");
        assert_eq!(s.owed_lists(ID).unwrap(), [("build".to_string(), "0".to_string())], "listed at the row's rev");
        assert_eq!(s.feed_op(ID, "build", "list", "listed 0", "k2", "now").unwrap(), "k1", "feed_op finds it");
        assert_eq!(s.owe_list_for_test(ID, "build", "k3"), "k1", "the same arguments keep their key");
        s.heard_feed_state(ID, "build", false, false, false, "4").unwrap();
        assert_eq!(s.owe_list_for_test(ID, "build", "k4"), "k4", "another rev is another request");
        assert_eq!(s.owed_lists(ID).unwrap(), [("build".to_string(), "4".to_string())]);
        assert_eq!(s.feed_ops_held().unwrap(), 1, "the old key went");
    }

    /// A6: feed news work that failed stays due by feed and kind on the
    /// reactions' ladder (2, 5, 15, then 30 s), listed once its time comes;
    /// done ends it.
    #[test]
    fn failed_feed_news_work_stays_due_on_the_ladder() {
        let s = store();
        s.feed_work_failed(ID, "build", "dirty", 1_000).unwrap();
        assert!(s.feed_work_due(ID, 2_999).unwrap().is_empty(), "not before its time");
        assert_eq!(s.feed_work_due(ID, 3_000).unwrap(), [("build".to_string(), "dirty".to_string())]);
        s.feed_work_failed(ID, "build", "dirty", 3_000).unwrap();
        assert!(s.feed_work_due(ID, 7_999).unwrap().is_empty());
        assert_eq!(s.feed_work_due(ID, 8_000).unwrap().len(), 1, "5 s after the second failure");
        for t in [8_000, 23_000, 53_000] {
            s.feed_work_failed(ID, "build", "dirty", t).unwrap();
        }
        assert!(s.feed_work_due(ID, 82_999).unwrap().is_empty());
        assert_eq!(s.feed_work_due(ID, 83_000).unwrap().len(), 1, "the ladder stops at 30 s");
        assert!(s.feed_work_due(ID3, i64::MAX).unwrap().is_empty(), "by hub");
        s.feed_work_done(ID, "build", "dirty").unwrap();
        assert!(s.feed_work_due(ID, i64::MAX).unwrap().is_empty());
    }

    /// A `picture` change moves only the row's picture time (the metadata):
    /// no resolve, and `feedPicture` asks the hub again because the row's
    /// time is later than the kept picture's. An older time moves nothing; a
    /// change without a time resolves the feed as a name change does.
    #[test]
    fn a_picture_change_moves_only_the_picture_time() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        let at = |s: &Store| -> Option<String> {
            s.with(|c| c.query_row("SELECT picture_at FROM feeds WHERE hub_id=?1 AND slug='build'", [ID], |r| r.get(0))).unwrap()
        };
        let pic = |t: serde_json::Value| delivery(serde_json::json!([{ "type": "picture", "revision": "r2", "at": t }]), "M1", false, false);
        let did = s.hear_delivery_page(ID, "build", &pic(serde_json::json!("2026-12-17T12:00:00Z")), ME).unwrap();
        assert!(did.pictured && !did.meta, "the picture time moved; nothing is resolved");
        assert_eq!(at(&s).as_deref(), Some("2026-12-17T12:00:00Z"));
        let older = s.hear_delivery_page(ID, "build", &pic(serde_json::json!("2026-12-17T11:00:00Z")), ME).unwrap();
        assert!(!older.pictured && !older.meta);
        assert_eq!(at(&s).as_deref(), Some("2026-12-17T12:00:00Z"), "an older change moves nothing");
        let untimed = s.hear_delivery_page(ID, "build", &pic(serde_json::Value::Null), ME).unwrap();
        assert!(untimed.meta && !untimed.pictured, "no time: resolve again");
    }

    /// K40: a reset starts again with the empty cursor; the rebuild is
    /// followed to its end, then a cached post above the subscription's start
    /// that it didn't show again leaves the cache. Nothing it replays notifies again.
    #[test]
    fn a_reset_rebuilds_and_then_a_cached_post_it_did_not_show_again_leaves() {
        let s = store();
        s.hear_feed(HUB, ID, &feed("build", "subscribe", true)).unwrap();
        s.with(|c| c.execute("UPDATE feeds SET start=4 WHERE hub_id=?1", [ID])).unwrap();
        s.put_posts(ID, "build", &[post("build", 2, ORG, Some(true))], Came::Read, ME).unwrap();
        let first = delivery(serde_json::json!([change_post(5, ORG), change_post(6, ORG), change_post(7, ORG)]), "M3", false, false);
        assert_eq!(s.hear_delivery_page(ID, "build", &first, ME).unwrap().alerts.len(), 3);
        let did = s.hear_delivery_page(ID, "build", &delivery(serde_json::json!([]), "", true, true), ME).unwrap();
        assert!(did.reset);
        let w = s.feed_window(ID, "build", ME).unwrap().unwrap();
        assert_eq!(w.delivery_cursor.as_deref(), Some(""), "start again with the empty cursor");
        let rebuilt = s.hear_delivery_page(ID, "build", &delivery(serde_json::json!([change_post(5, ORG)]), "R1", true, false), ME).unwrap();
        assert_eq!(rebuilt.reconciled, 0, "the rebuild isn't over");
        let end = s.hear_delivery_page(ID, "build", &delivery(serde_json::json!([change_post(7, ORG)]), "M8", false, false), ME).unwrap();
        assert_eq!(end.reconciled, 1, "6 wasn't shown again");
        assert!(rebuilt.alerts.is_empty() && end.alerts.is_empty(), "already announced");
        let seqs: Vec<String> = s.feed_posts(ID, "build", ME).unwrap().into_iter().map(|p| p.seq).collect();
        assert_eq!(seqs, ["2", "5", "7"], "2 lies at or below the start: a rebuild doesn't cover it");
    }

    // ---- 5b: "only mentions and replies notify me" (K56, addendum 6, data model rev 7)

    fn refs_feed(slug: &str, mode: &str, refs: bool) -> HubFeed {
        let mut f = feed(slug, mode, true);
        f.state.as_mut().unwrap().references_only = refs;
        f
    }
    fn marked(seq: u64, from: &str, reference: bool, read: bool) -> serde_json::Value {
        let mut c = change_post(seq, from);
        c["post"]["reference"] = reference.into();
        c["post"]["read"] = read.into();
        c
    }
    fn stored_mark(s: &Store, id: &str) -> bool {
        s.with(|c| c.query_row("SELECT reference FROM feed_posts WHERE hub_id=?1 AND slug='build' AND id=?2", [ID, id], |r| r.get(0))).unwrap()
    }

    /// The choice rides every head: a head that changes only it is a change
    /// the list hears (the row signature), and the row shows it.
    #[test]
    fn a_head_keeps_the_references_choice_and_a_change_of_it_alone_changes_the_row() {
        let s = store();
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", false)).unwrap();
        assert!(!s.feeds(ME).unwrap()[0].references_only);
        assert!(s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", true)).unwrap(), "only the choice moved: the list hears it");
        assert!(s.feeds(ME).unwrap()[0].references_only);
        assert!(!s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", true)).unwrap(), "the same head again changes nothing");
    }

    /// The choice goes wherever the row goes off: a receipt that says off, a
    /// head that says off (the hub leaves the field out then), and the
    /// receipt of a change that keeps it.
    #[test]
    fn going_off_clears_the_references_choice() {
        let s = store();
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", true)).unwrap();
        assert!(s.feeds(ME).unwrap()[0].references_only);
        s.heard_feed_state(ID, "build", false, true, false, "2").unwrap();
        assert!(!s.feeds(ME).unwrap()[0].references_only, "off: no choice");
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", false)).unwrap();
        assert!(!s.feeds(ME).unwrap()[0].references_only, "a new subscription starts with every post");
        s.hear_feed(HUB, ID, &refs_feed("notes", "subscribe", true)).unwrap();
        let mut off = refs_feed("notes", "off", false);
        off.state.as_mut().unwrap().references_only = true;
        s.hear_feed(HUB, ID, &off).unwrap();
        let notes = s.feeds(ME).unwrap().into_iter().find(|f| f.slug == "notes").unwrap();
        assert!(!notes.references_only, "a row that is off never holds the choice");
    }

    /// Under the choice only a post marked as a reference alerts, never an own
    /// one; without it every post of others alerts as before.
    #[test]
    fn under_the_choice_a_delivery_page_alerts_only_the_posts_marked_as_references() {
        let s = store();
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", true)).unwrap();
        let page = delivery(serde_json::json!([marked(5, ORG, true, false), marked(6, ORG, false, false), marked(7, ME, true, false)]), "M1", false, false);
        let did = s.hear_delivery_page(ID, "build", &page, ME).unwrap();
        let ids: Vec<&str> = did.alerts.iter().map(|a| a.post_id.as_str()).collect();
        assert_eq!(ids, ["p5"], "only the marked post of another");
        s.hear_feed(HUB, ID, &refs_feed("notes", "subscribe", false)).unwrap();
        let page = serde_json::json!({ "changes": [marked(5, ORG, true, false), marked(6, ORG, false, false)], "cursor": "N1", "more": false, "reset": false, "truncated": false });
        let mut page: crate::hub_feeds::FeedDeliveryPage = serde_json::from_value(page).unwrap();
        for c in &mut page.changes {
            if let FeedChange::Post { post } = c {
                post.feed_id = "notes".into();
            }
        }
        let did = s.hear_delivery_page(ID, "notes", &page, ME).unwrap();
        assert_eq!(did.alerts.len(), 2, "without the choice every post of others alerts");
    }

    /// A head that turns the choice off raises the alert floor to the head it
    /// states in the same store call (lead mcce5720c7b9c): a device back after
    /// being away hears the `state` hint and drains its backlog at once, and a
    /// delivery page between the flag and the floor would alert all of it.
    #[test]
    fn a_head_that_turns_the_choice_off_raises_the_floor_with_the_flag() {
        let s = store();
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", true)).unwrap();
        let page = delivery(serde_json::json!([marked(5, ORG, true, false)]), "M1", false, false);
        assert_eq!(s.hear_delivery_page(ID, "build", &page, ME).unwrap().alerts.len(), 1, "the floor is at 5");
        let off = crate::hub_feeds::FeedHead { feed: refs_feed("build", "subscribe", false), head: 9, changes: None, now: None };
        s.hear_feed_head(HUB, ID, &off).unwrap();
        let page = delivery(serde_json::json!([marked(6, ORG, false, false), marked(7, ORG, true, false), marked(8, ORG, false, false), marked(9, ORG, false, false)]), "M2", false, false);
        assert_eq!(s.hear_delivery_page(ID, "build", &page, ME).unwrap().alerts.len(), 0, "what came before the change alerts nothing");
        let page = delivery(serde_json::json!([marked(10, ORG, false, false)]), "M3", false, false);
        let ids: Vec<String> = s.hear_delivery_page(ID, "build", &page, ME).unwrap().alerts.into_iter().map(|a| a.post_id).collect();
        assert_eq!(ids, ["p10"], "a post after it alerts, marked or not");
    }

    /// Every cached post keeps its mark, from delivery and from a read page;
    /// the row counts the unread references, and what would alert follows the
    /// choice (the notification close, the tray dot).
    #[test]
    fn every_cached_post_keeps_its_mark_and_the_counts_follow_the_choice() {
        let s = store();
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", true)).unwrap();
        let page = delivery(serde_json::json!([marked(1, ORG, true, false), marked(2, ORG, false, false), marked(3, ORG, true, true)]), "M1", false, false);
        s.hear_delivery_page(ID, "build", &page, ME).unwrap();
        let mut read = post("build", 9, ORG, Some(false));
        read.reference = true;
        s.put_posts(ID, "build", &[read], Came::Read, ME).unwrap();
        assert!(stored_mark(&s, "p1") && !stored_mark(&s, "p2") && stored_mark(&s, "p9"), "the mark is kept from both");
        let f = s.feeds(ME).unwrap().into_iter().find(|f| f.slug == "build").unwrap();
        assert_eq!((f.unread, f.unread_references), (2, 1), "the number stays every unread post; of them one reference");
        assert_eq!(s.feed_alerting_unread(ID, "build", ME).unwrap(), 1, "under the choice: the unread references");
        assert_eq!(s.recent_feeds(ME).unwrap()[0].alerting, 1, "the tray dot counts the same");
        assert_eq!(s.recent_feeds(ME).unwrap()[0].unread, 2, "the tray row keeps its number");
        s.hear_feed(HUB, ID, &refs_feed("build", "subscribe", false)).unwrap();
        assert_eq!(s.feed_alerting_unread(ID, "build", ME).unwrap(), 2, "without it: every unread post");
        s.heard_feed_state(ID, "build", false, true, false, "3").unwrap();
        let f = s.feeds(ME).unwrap().into_iter().find(|f| f.slug == "build").unwrap();
        assert_eq!((f.unread, f.unread_references), (0, 0), "inspecting counts nothing");
        assert_eq!(s.feed_alerting_unread(ID, "build", ME).unwrap(), 0);
    }

    /// The capability is kept per saved URL beside `feeds`, and forgotten with it.
    #[test]
    fn the_references_capability_is_kept_per_saved_url() {
        let s = store();
        assert!(!s.hub_feed_references(HUB).unwrap());
        assert!(s.set_hub_feed_references(HUB, true).unwrap());
        assert!(!s.set_hub_feed_references(HUB, true).unwrap(), "unchanged");
        assert!(s.hub_feed_references(HUB).unwrap() && !s.hub_feed_references(HUB2).unwrap());
    }
}

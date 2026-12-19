//! Delivery for subscribed feeds (Mail hub 2.11.0 feeds; contract A4, K4,
//! K5, K40; design 5.3; K33): the subscription's changes, page by page, into
//! the store, then the window's and the list's events and one `FeedIncoming`
//! per drain for the new posts of others. Delivery marks nothing read (P5).

use super::{Engine, Event};
use crate::hub_feeds::{DeliveryAnswer, FeedNews, ReadStateAnswer, Resolved};
use crate::Result;

/// The most `read_state` pages one fetch reads (100 runs each), and how many
/// times it starts again after the marks changed between pages.
const READ_STATE_PAGES: usize = 50;
const READ_STATE_TRIES: usize = 3;

/// The most delivery pages one drain reads (50 changes each by default); the
/// next hint or connect goes on from the stored cursor.
const DRAIN_PAGES: usize = 200;

impl Engine {
    /// Drain a subscribed feed's delivery from its stored cursor ("" from the
    /// subscription's boundary) until a page says `more: false`. A reset page
    /// starts again at once with the empty cursor and the rebuild is followed
    /// to its end (K40). A 409 (K4: the cursor or `rev` belongs to no current
    /// subscription) resolves the state: still subscribed, delivery starts
    /// again at the new subscription's boundary; unsubscribed, it stops. A
    /// page that doesn't parse ends the drain with its error, the cursor
    /// unmoved, and the next hint or connect tries again: nothing is passed
    /// over. `catch_up`: what came while this device was away (K33: one
    /// summary per feed).
    pub(crate) async fn drain_feed(&self, hub_id: &str, slug: &str, catch_up: bool) -> Result<()> {
        let key = crate::store::feed_key(hub_id, slug);
        let Some((url, client, _)) = self.feed_route(hub_id)? else { return Ok(()) };
        let me = self.me();
        let addr = me.address();
        let mut alerts = Vec::new();
        let (mut changed, mut meta, mut full, mut restarted, mut pictured) = (false, false, false, false, false);
        for _ in 0..DRAIN_PAGES {
            let Some(w) = self.store().feed_window(hub_id, slug, &addr)? else { return Ok(()) };
            if !w.subscribed || w.gone {
                break;
            }
            let cursor = w.delivery_cursor.clone().unwrap_or_default();
            match client.feed_delivery(me, hub_id, slug, &w.rev, &cursor, None).await? {
                DeliveryAnswer::Page(p) => {
                    let did = self.store().hear_delivery_page(hub_id, slug, &p, &addr)?;
                    alerts.extend(did.alerts);
                    changed |= did.changed;
                    meta |= did.meta;
                    changed |= did.pictured;
                    pictured |= did.pictured;
                    if did.reset {
                        full = true;
                        continue;
                    }
                    full |= did.reconciled > 0;
                    if !p.more {
                        break;
                    }
                }
                DeliveryAnswer::Stale => {
                    if restarted {
                        break;
                    }
                    restarted = true;
                    match client.resolve_feed(me, hub_id, slug).await? {
                        Resolved::Found(h) => {
                            self.hear_feed_head(&url, hub_id, &h)?;
                            self.store().restart_delivery(hub_id, slug, false)?;
                            self.host.event(Event::Feeds);
                        }
                        Resolved::Gone => {
                            self.feed_is_gone(hub_id, slug)?;
                            return Ok(());
                        }
                        Resolved::Missing => break,
                    }
                }
                DeliveryAnswer::Missing => break,
                DeliveryAnswer::Gone => {
                    self.feed_is_gone(hub_id, slug)?;
                    return Ok(());
                }
            }
        }
        if meta {
            if let Resolved::Found(h) = client.resolve_feed(me, hub_id, slug).await? {
                self.hear_feed_head(&url, hub_id, &h)?;
            }
        }
        if changed || full || meta {
            self.host.event(Event::Feed { key: key.clone(), full, stale: false });
            self.host.event(Event::Feeds);
        }
        if pictured {
            // the change carries only when; the picture itself is fetched (E2E fault 2)
            self.spawn_owed_feed_pictures(hub_id, vec![slug.to_owned()]);
        }
        // K54: an alert is said only to a feed that is subscribed when it is
        // said. A page heard while subscribed can wait here for later pages or
        // the resolve above while an unsubscribe is answered; its alert then
        // goes unsaid. Looked at once more after it is said: an unsubscribe
        // answered in between closes what was shown (the shells close a feed's
        // notification on `Feed` when it counts nothing unread, and an
        // unsubscribed feed counts nothing).
        let subscribed = || self.store().feed_window(hub_id, slug, &addr).ok().flatten().is_some_and(|w| w.subscribed && !w.gone);
        if let Some(last) = alerts.last().filter(|_| subscribed()) {
            self.host.event(Event::FeedIncoming {
                owner: addr.clone(),
                key: key.clone(),
                post_id: last.post_id.clone(),
                from: last.from.clone(),
                count: alerts.len() as u64,
                preview: last.preview.clone(),
                quiet: false,
                catch_up,
            });
            if !subscribed() {
                self.host.event(Event::Feed { key, full: false, stale: false });
            }
        }
        Ok(())
    }

    /// A6: the feed news of one sync answer. `dirty` drains the subscribed
    /// feed's delivery; `refresh` (what this reader sees changed) starts it
    /// again as a rebuild (K40, K45); `gone` keeps the feed read-only; the
    /// private `state` resolves it (a subscription, a list entry or read
    /// marks changed on another device). One answer's duplicates are one
    /// action. A hint never alerts by itself; the posts it fetches may. A news
    /// reset rebuilds the state of every feed this device holds on that hub
    /// and its subscribed feeds' delivery. A failed action is logged and tried
    /// again at the next hint for that feed or the next connect.
    pub(crate) async fn hear_feed_news(&self, url: &str, news: &FeedNews) {
        let Ok((Some(hub_id), true, _)) = self.store().hub_feeds(url) else { return };
        if news.reset {
            for (slug, _) in self.store().feeds_of_hub(&hub_id).unwrap_or_default() {
                self.feed_work(url, &hub_id, &slug, "reset").await;
            }
            return;
        }
        let mut done = std::collections::BTreeSet::new();
        for ch in &news.changes {
            if !done.insert((ch.feed_id.as_str(), ch.kind.as_str())) {
                continue;
            }
            match ch.kind.as_str() {
                "dirty" | "refresh" | "state" => self.feed_work(url, &hub_id, &ch.feed_id, &ch.kind).await,
                "gone" => {
                    let r = self.feed_is_gone(&hub_id, &ch.feed_id);
                    self.feed_news_failed("gone", &hub_id, &ch.feed_id, r);
                }
                // a hint kind this build doesn't know
                _ => {}
            }
        }
    }

    /// One piece of feed news work: `dirty` (drain), `catch_up` (drain as
    /// what came while away), `refresh` (a rebuild, then drain), `state`
    /// (resolve) or `reset` (resolve, then a rebuild if subscribed). A
    /// failure is logged and kept due (A6: before the news cursor moves on),
    /// as what is left of it: a drain that fails after its rebuild started is
    /// due as `dirty`; a success ends the kind's due row.
    async fn feed_work(&self, url: &str, hub_id: &str, slug: &str, kind: &str) {
        let mut left = kind;
        let r = async {
            match kind {
                "dirty" => self.drain_feed(hub_id, slug, false).await,
                "catch_up" => self.drain_feed(hub_id, slug, true).await,
                "refresh" => {
                    self.store().restart_delivery(hub_id, slug, true)?;
                    left = "dirty";
                    self.drain_feed(hub_id, slug, false).await
                }
                "state" => self.feed_state_hint(url, hub_id, slug).await,
                "reset" => {
                    self.feed_state_hint(url, hub_id, slug).await?;
                    if self.store().feed_window(hub_id, slug, &self.me().address())?.is_some_and(|w| w.subscribed) {
                        self.store().restart_delivery(hub_id, slug, true)?;
                        left = "dirty";
                        self.drain_feed(hub_id, slug, false).await?;
                    }
                    Ok(())
                }
                _ => Ok(()),
            }
        }
        .await;
        let kept = match &r {
            Ok(()) => self.store().feed_work_done(hub_id, slug, kind),
            Err(_) => {
                if left != kind {
                    let _ = self.store().feed_work_done(hub_id, slug, kind);
                }
                self.store().feed_work_failed(hub_id, slug, left, super::unix_ms() as i64)
            }
        };
        self.feed_news_failed(kind, hub_id, slug, r);
        self.feed_news_failed("due", hub_id, slug, kept);
    }

    /// At a sync answer that isn't a session's first: the feed news work of
    /// this hub that failed earlier and is due now is tried again (A6).
    pub(crate) async fn retry_feed_news(&self, url: &str) {
        let Ok((Some(hub_id), true, _)) = self.store().hub_feeds(url) else { return };
        let due = match self.store().feed_work_due(&hub_id, super::unix_ms() as i64) {
            Ok(d) => d,
            Err(e) => return self.feed_news_failed("due", &hub_id, "", Err(e)),
        };
        for (slug, kind) in due {
            self.feed_work(url, &hub_id, &slug, &kind).await;
        }
    }

    fn feed_news_failed(&self, kind: &str, hub_id: &str, slug: &str, r: Result<()>) {
        if let Err(e) = r {
            crate::diag::failure(&format!("feed news {kind} for {}", crate::diag::tag("feed", &crate::store::feed_key(hub_id, slug))), &e);
        }
    }

    /// The private `state` hint (A6): resolve the feed and keep what it says
    /// (a feed listed on another device joins the list here). Subscribed with
    /// no delivery yet: drain from the boundary. No longer subscribed:
    /// delivery's cursor goes (K4).
    async fn feed_state_hint(&self, url: &str, hub_id: &str, slug: &str) -> Result<()> {
        let Some((_, client, _)) = self.feed_route(hub_id)? else { return Ok(()) };
        match client.resolve_feed(self.me(), hub_id, slug).await? {
            Resolved::Found(h) => {
                self.hear_feed_head(url, hub_id, &h)?;
                self.host.event(Event::Feeds);
                let read_rev = h.feed.state.as_ref().map(|s| s.read_rev.clone());
                if read_rev.is_some() && read_rev != self.store().feed_read_rev(hub_id, slug)? {
                    self.sync_read_state(hub_id, slug).await?;
                }
                match self.store().feed_window(hub_id, slug, &self.me().address())? {
                    Some(w) if !w.subscribed && w.delivery_cursor.is_some() => self.store().restart_delivery(hub_id, slug, false)?,
                    Some(w) if w.subscribed && w.delivery_cursor.is_none() => self.drain_feed(hub_id, slug, false).await?,
                    _ => {}
                }
                Ok(())
            }
            Resolved::Gone => self.feed_is_gone(hub_id, slug),
            Resolved::Missing => Ok(()),
        }
    }

    /// A hub connected (a session's first answer): what came while this
    /// device was away. Every subscribed feed there is drained from its saved
    /// cursor (`catch_up`: at most one summary per feed, A4 "While away"),
    /// and the read marks owed for any of its feeds go (lead me62d37abb86f).
    pub(crate) async fn feeds_on_connect(&self, url: &str) {
        // chips that couldn't be resolved may resolve now
        self.forget_feed_refs(None);
        let Ok((Some(hub_id), true, _)) = self.store().hub_feeds(url) else { return };
        // a created or opened feed whose `list` answer never came (A1)
        let r = self.send_owed_lists(&hub_id).await;
        self.feed_news_failed("list", &hub_id, "", r);
        for (slug, subscribed) in self.store().feeds_of_hub(&hub_id).unwrap_or_default() {
            if subscribed {
                self.feed_work(url, &hub_id, &slug, "catch_up").await;
            }
            let r = self.send_feed_marks(&hub_id, &slug).await;
            self.feed_news_failed("marks", &hub_id, &slug, r);
            // No read_state here: the marks of other devices come with a
            // state hint whose read_rev moved (P7), through the kept news cursor.
        }
        // the pictures this device owes itself for the hub's feeds it holds (E2E fault 2)
        let slugs = self.store().feeds_of_hub(&hub_id).unwrap_or_default().into_iter().map(|(slug, _)| slug).collect();
        self.spawn_owed_feed_pictures(&hub_id, slugs);
    }

    /// P7: the account's exact read marks, every page, kept only after the
    /// last one with its revision; a 409 (they changed between pages) starts
    /// again, at most `READ_STATE_TRIES` times.
    pub(crate) async fn sync_read_state(&self, hub_id: &str, slug: &str) -> Result<()> {
        let Some((_, client, _)) = self.feed_route(hub_id)? else { return Ok(()) };
        let me = self.me();
        'again: for _ in 0..READ_STATE_TRIES {
            let (mut after, mut runs, mut rev) = (None::<String>, Vec::new(), None::<u64>);
            for _ in 0..READ_STATE_PAGES {
                match client.feed_read_state(me, hub_id, slug, after.as_deref(), Some(100)).await? {
                    ReadStateAnswer::Page(p) => {
                        let Some(r) = p.runs() else {
                            return Err(crate::Error::Invalid("the hub's read marks are out of order".into()));
                        };
                        if rev.is_some_and(|v| v != p.read_rev) {
                            continue 'again;
                        }
                        rev = Some(p.read_rev);
                        runs.extend(r);
                        match p.next {
                            Some(n) => after = Some(n),
                            None => {
                                if self.store().put_read_state(hub_id, slug, &p.read_rev.to_string(), p.read_through, &runs)? {
                                    self.host.event(Event::Feed { key: crate::store::feed_key(hub_id, slug), full: false, stale: false });
                                    self.host.event(Event::Feeds);
                                }
                                return Ok(());
                            }
                        }
                    }
                    ReadStateAnswer::Restart => continue 'again,
                    ReadStateAnswer::Missing => return Ok(()),
                    ReadStateAnswer::Gone => return self.feed_is_gone(hub_id, slug),
                }
            }
            return Ok(());
        }
        Ok(())
    }

    /// The operator removed the feed (410): kept read-only, said once.
    fn feed_is_gone(&self, hub_id: &str, slug: &str) -> Result<()> {
        if self.store().feed_gone(hub_id, slug)? {
            self.host.event(Event::Feeds);
        }
        self.forget_feed_refs(Some(&crate::store::feed_key(hub_id, slug)));
        self.host.event(Event::FeedGone { key: crate::store::feed_key(hub_id, slug) });
        Ok(())
    }
}

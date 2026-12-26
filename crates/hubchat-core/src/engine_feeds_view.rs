//! The viewing room (Mail hub 2.11.0 `feed_view`; K66,
//! feed-view-addendum.md V5 to V7): while an inspected feed's window is on
//! screen, its hub's `sync` names the feed and the change cursor this device
//! holds (K45's `read_changes`); the hub answers when the feed moved, and the
//! core fetches the difference with `delivery` in view mode and applies it as
//! a delivery: unread, no alert, no row change. Marks stay with reading
//! (`feedShown`). Nothing about viewing is stored.

use super::{Engine, Event};
use crate::hub_feeds::{FeedViewHint, ViewAnswer};
use crate::{Error, Result};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The hub feature of the viewing room (V1).
pub const FEATURE_VIEW: &str = "feed_view";
/// V5.3: past this many view pages the copy is not current.
const VIEW_PAGES: usize = 4;
/// V5.3: at most one hole signal per feed in this time.
const STALE_EVERY_MS: u64 = 10_000;
/// V5.4: a failed fetch waits this long before the feed is named again,
/// doubling up to `BACKOFF_MAX_MS`.
const BACKOFF_FIRST_MS: u64 = 2_000;
const BACKOFF_MAX_MS: u64 = 60_000;
/// V5.5: early requests on one connection are at least this far apart, and
/// after a hint the feed isn't named for this long by any request (rev 4).
pub(crate) const EARLY_GAP_MS: u64 = 2_000;

/// What the room keeps in memory.
#[derive(Default)]
pub(crate) struct Room {
    /// The feed whose window is on screen (`feedViewing`, V7).
    on_screen: Option<String>,
    /// Each followed feed's fetch and back-off, by key.
    feeds: HashMap<String, Follow>,
    /// The hubs (by URL) that answered 422 to a request with `feeds_view`
    /// (V5.6): left out until the app restarts.
    refused: HashSet<String>,
}

#[derive(Default)]
struct Follow {
    /// A view fetch runs: the feed isn't named (V5.4).
    fetching: bool,
    /// After a failed fetch: not named before this (ms since the epoch).
    retry_at_ms: u64,
    /// The last wait after a failure; 0 after a success.
    backoff_ms: u64,
    /// When the last hole signal went (V5.3).
    stale_at_ms: Option<u64>,
    /// After a hint of any type: not named before this (V5.5, rev 4).
    quiet_until_ms: u64,
}

fn now_ms() -> u64 {
    super::unix_ms()
}

impl Engine {
    /// `feedViewing(key | null)` (V7): the feed whose window is on screen
    /// now (open, and the document visible, focused or not), or none. The
    /// view says it when a feed's window opens, another feed takes its place,
    /// the window closes, and the document is hidden or shown again. One feed
    /// at a time; memory only. A feed coming on screen wakes the parked syncs
    /// (the joining request, V5.5); leaving restarts nothing.
    pub fn feed_viewing(&self, key: Option<&str>) -> Result<()> {
        if let Some(k) = key {
            if crate::store::feed_of(k).is_none() {
                return Err(Error::Invalid(format!("not a feed key: {k}")));
            }
        }
        let joined = {
            let mut room = self.feed_room.lock().unwrap();
            let joined = key.is_some() && room.on_screen.as_deref() != key;
            room.on_screen = key.map(str::to_owned);
            joined
        };
        if joined {
            self.wake_room();
        }
        Ok(())
    }

    /// The feed whose window is on screen now, as the view last said
    /// (`feedViewing`, V7), or none.
    pub(crate) fn feed_viewed(&self) -> Option<String> {
        self.feed_room.lock().unwrap().on_screen.clone()
    }

    /// Something the room's naming depends on changed: each hub's parked
    /// sync looks again (`view_restart`).
    pub(crate) fn wake_room(&self) {
        self.room_wake.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub(crate) fn room_watch(&self) -> tokio::sync::watch::Receiver<u64> {
        self.room_wake.subscribe()
    }

    /// What the next `sync` on `url` names in `feeds_view` (V5.1): the feed
    /// on screen, when this hub lists `feed_view` and hasn't refused it, the
    /// feed's calls go through `url`, it exists, isn't gone, isn't created
    /// yet or subscribed by this account, a change position is held for it,
    /// no fetch of it runs or waits out a failure (V5.4), no opening's load
    /// of it runs (V5.2, rev 4: its end names it from the position it kept),
    /// and no hint for it came in the last 2 s (V5.5, rev 4).
    pub(crate) fn feeds_view_for(&self, url: &str, features: &[String]) -> Option<BTreeMap<String, String>> {
        if !features.iter().any(|f| f == FEATURE_VIEW) {
            return None;
        }
        let key = {
            let room = self.feed_room.lock().unwrap();
            if room.refused.contains(url) {
                return None;
            }
            let key = room.on_screen.clone()?;
            let now = now_ms();
            if room.feeds.get(&key).is_some_and(|f| f.fetching || now < f.retry_at_ms || now < f.quiet_until_ms) {
                return None;
            }
            key
        };
        if self.feed_loads.lock().unwrap().get(&key).is_some_and(|l| l.loading) {
            return None;
        }
        let (hub_id, slug) = crate::store::feed_of(&key)?;
        let (id, feeds, _) = self.store().hub_feeds(url).ok()?;
        if !feeds || id.as_deref() != Some(hub_id) {
            return None;
        }
        if self.feed_route(hub_id).ok()??.0 != url {
            return None;
        }
        let w = self.store().feed_window(hub_id, slug, &self.me().address()).ok()??;
        if w.gone || w.pending_create || w.subscribed {
            return None;
        }
        let cursor = w.read_changes.filter(|c| !c.is_empty())?;
        Some(BTreeMap::from([(slug.to_owned(), cursor)]))
    }

    /// V5.6: `url` answered 422 to a request that carried `feeds_view`; it
    /// is left out for that hub until the app restarts.
    pub(crate) fn room_refused(&self, url: &str) {
        self.feed_room.lock().unwrap().refused.insert(url.to_owned());
    }

    /// The parked sync on `url` that named `sent` is asked again early when
    /// the room would now name a feed it didn't (joining, or naming a feed
    /// again after its fetch), no sooner than `EARLY_GAP_MS` after the
    /// connection's previous early request (V5.5). Leaving restarts nothing.
    pub(crate) async fn view_restart(
        &self,
        url: &str,
        features: &[String],
        sent: Option<&BTreeMap<String, String>>,
        rx: &mut tokio::sync::watch::Receiver<u64>,
        early_at: &mut Option<u64>,
    ) {
        loop {
            if rx.changed().await.is_err() {
                return std::future::pending().await;
            }
            let want = self.feeds_view_for(url, features);
            let adds = want.as_ref().is_some_and(|w| w.iter().any(|(k, v)| sent.and_then(|s| s.get(k)) != Some(v)));
            if !adds {
                continue;
            }
            if let Some(at) = *early_at {
                let next = at + EARLY_GAP_MS;
                let now = now_ms();
                if next > now {
                    crate::rt::time::sleep(std::time::Duration::from_millis(next - now)).await;
                }
            }
            *early_at = Some(now_ms());
            return;
        }
    }

    /// A sync answer's `feeds_view` (V2, V5.2, V5.3, V5.5). Each hint's feed
    /// isn't named for 2 s, whatever comes of the hint. A hint for a feed that
    /// isn't on screen any more is dropped. `dirty` starts a view fetch,
    /// unless an opening's load of the feed runs (its own result answers the
    /// hint); `gone` and `missing` are `resolve`'s 410 and 404; `scope` is a
    /// hole.
    pub(crate) fn hear_view_hints(&self, url: &str, hints: &[FeedViewHint]) {
        let Ok((Some(hub_id), true, _)) = self.store().hub_feeds(url) else { return };
        // V5.5 (rev 4): whatever a hint is and whatever comes of it, its feed
        // isn't named for 2 s; then the room looks again
        {
            let until = now_ms() + EARLY_GAP_MS;
            let mut room = self.feed_room.lock().unwrap();
            for h in hints {
                room.feeds.entry(crate::store::feed_key(&hub_id, &h.feed_id)).or_default().quiet_until_ms = until;
            }
        }
        if !hints.is_empty() {
            if let Some(me) = self.this.upgrade() {
                crate::rt::spawn(async move {
                    crate::rt::time::sleep(std::time::Duration::from_millis(EARLY_GAP_MS)).await;
                    me.wake_room();
                });
            }
        }
        let Some(viewed) = self.feed_viewed() else { return };
        for h in hints {
            let key = crate::store::feed_key(&hub_id, &h.feed_id);
            if key != viewed {
                continue;
            }
            match h.kind.as_str() {
                "dirty" => self.start_view_fetch(&hub_id, &h.feed_id, &key),
                "gone" => self.view_gone(&hub_id, &h.feed_id),
                "missing" => self.view_missing(&hub_id, &h.feed_id),
                "scope" => self.view_hole(&hub_id, &h.feed_id),
                _ => {}
            }
        }
    }

    /// V5.2: a view fetch and an opening's load of one feed never run
    /// together; both take this lock (`feed_open`), and a load already
    /// running answers the hint itself.
    pub(crate) fn view_lock(&self, key: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        self.paging.lock().unwrap().entry(format!("view {key}")).or_default().clone()
    }

    fn start_view_fetch(&self, hub_id: &str, slug: &str, key: &str) {
        let Some(me) = self.this.upgrade() else { return };
        if self.feed_loads.lock().unwrap().get(key).is_some_and(|l| l.loading) {
            return;
        }
        let Ok(guard) = self.view_lock(key).try_lock_owned() else { return };
        self.feed_room.lock().unwrap().feeds.entry(key.to_owned()).or_default().fetching = true;
        let (hub_id, slug, key) = (hub_id.to_owned(), slug.to_owned(), key.to_owned());
        crate::rt::spawn(async move {
            let r = me.view_pages(&hub_id, &slug, &key).await;
            drop(guard);
            me.view_fetched(&key, r);
        });
    }

    /// A view fetch ended: a success clears the back-off; a failure (the
    /// hub out of reach, a 5xx, or a fetch that moved nothing: `more: false`
    /// at the cursor it started from) waits 2 s, doubling to 60 s, before the
    /// feed is named again (V5.4, addendum revision 3). Either way the parked syncs look again.
    fn view_fetched(&self, key: &str, r: Result<()>) {
        let wait = {
            let mut room = self.feed_room.lock().unwrap();
            let f = room.feeds.entry(key.to_owned()).or_default();
            f.fetching = false;
            match &r {
                Ok(()) => {
                    f.backoff_ms = 0;
                    f.retry_at_ms = 0;
                    None
                }
                Err(_) => {
                    f.backoff_ms = if f.backoff_ms == 0 { BACKOFF_FIRST_MS } else { (f.backoff_ms * 2).min(BACKOFF_MAX_MS) };
                    f.retry_at_ms = now_ms() + f.backoff_ms;
                    Some(f.backoff_ms)
                }
            }
        };
        if let Err(e) = &r {
            crate::diag::failure(&format!("following {} (named again later)", crate::diag::tag("feed", key)), e);
        }
        self.wake_room();
        if let (Some(ms), Some(me)) = (wait, self.this.upgrade()) {
            crate::rt::spawn(async move {
                crate::rt::time::sleep(std::time::Duration::from_millis(ms)).await;
                me.wake_room();
            });
        }
    }

    /// V5.2, V5.7: view pages from the held position while `more` is true,
    /// each applied as a delivery in one transaction with the position. Past
    /// `VIEW_PAGES` pages, a `reset` or a 409 `scope` is a hole (V5.3). A
    /// changed name or picture is read again, as delivery does. No `read` is
    /// sent, nothing alerts, and the row doesn't move.
    async fn view_pages(&self, hub_id: &str, slug: &str, key: &str) -> Result<()> {
        let Some((url, client, _)) = self.feed_route(hub_id)? else { return Ok(()) };
        let me = self.me();
        let addr = me.address();
        let Some(mut from) = self.store().feed_window(hub_id, slug, &addr)?.and_then(|w| w.read_changes).filter(|c| !c.is_empty()) else {
            return Ok(());
        };
        let started = from.clone();
        let (mut changed, mut meta, mut pictured, mut moved_nothing) = (false, false, false, false);
        for page in 0..=VIEW_PAGES {
            if page == VIEW_PAGES {
                self.view_hole(hub_id, slug);
                break;
            }
            match client.feed_view_delivery(me, hub_id, slug, &from, None).await? {
                ViewAnswer::Page(p) if p.reset => {
                    self.view_hole(hub_id, slug);
                    break;
                }
                ViewAnswer::Page(p) => {
                    let Some(did) = self.store().hear_view_page(hub_id, slug, &from, &p, &addr)? else { break };
                    changed |= did.changed || did.pictured;
                    meta |= did.meta;
                    pictured |= did.pictured;
                    from = p.cursor;
                    if !p.more {
                        // V5.4 (rev 3): a fetch that ends where it started moved nothing
                        moved_nothing = from == started;
                        break;
                    }
                }
                ViewAnswer::Scope => {
                    self.view_hole(hub_id, slug);
                    break;
                }
                ViewAnswer::Gone => {
                    self.view_gone(hub_id, slug);
                    return Ok(());
                }
                ViewAnswer::Missing => {
                    self.view_missing(hub_id, slug);
                    break;
                }
            }
        }
        if meta {
            if let crate::hub_feeds::Resolved::Found(h) = client.resolve_feed(me, hub_id, slug).await? {
                self.hear_feed_head(&url, hub_id, &h)?;
                self.host.event(Event::Feeds);
            }
        }
        if changed || meta {
            self.host.event(Event::Feed { key: key.to_owned(), full: false, stale: false });
        }
        if pictured {
            self.spawn_owed_feed_pictures(hub_id, vec![slug.to_owned()]);
        }
        if moved_nothing {
            // counted as a failed fetch: backs off before the feed is named again
            return Err(Error::Refused(format!("the hub said {slug} moved, and its view page moved nothing")));
        }
        Ok(())
    }

    /// V5.3: a hole. The held position is forgotten, so the feed isn't named
    /// and the next `feedOpen` reads the newest page (K45); the view is told
    /// (`stale`), at most once per feed in 10 s. Viewing goes on from the
    /// position that load keeps.
    fn view_hole(&self, hub_id: &str, slug: &str) {
        let key = crate::store::feed_key(hub_id, slug);
        if let Err(e) = self.store().set_read_changes(hub_id, slug, None) {
            crate::diag::failure("forgetting a followed feed's position", &e);
        }
        let tell = {
            let mut room = self.feed_room.lock().unwrap();
            let f = room.feeds.entry(key.clone()).or_default();
            let now = now_ms();
            let tell = f.stale_at_ms.map_or(true, |at| now >= at + STALE_EVERY_MS);
            if tell {
                f.stale_at_ms = Some(now);
            }
            tell
        };
        if tell {
            self.host.event(Event::Feed { key, full: false, stale: true });
        }
    }

    /// The held positions of `url`'s feeds were forgotten (`forget_feed_changes`: the blocks or our own lockdown
    /// changed). The feed on screen can't be followed without one, so its view is told to read it again: every time,
    /// where a hole met while following is told once in 10 s.
    pub(crate) fn view_forgotten(&self, url: &str) {
        let Some(key) = self.feed_viewed() else { return };
        let Some((hub_id, slug)) = crate::store::feed_of(&key) else { return };
        if !matches!(self.store().hub_feeds(url), Ok((Some(id), true, _)) if id == hub_id) {
            return;
        }
        let lost = matches!(self.store().feed_window(hub_id, slug, &self.me().address()),
            Ok(Some(w)) if w.read_changes.is_none() && !(w.gone || w.pending_create || w.subscribed));
        // a load under way keeps a position of its own
        if lost && !self.feed_loads.lock().unwrap().get(&key).is_some_and(|l| l.loading) {
            self.host.event(Event::Feed { key, full: false, stale: true });
        }
    }

    /// `gone`, or a view fetch's 410: as `resolve`'s 410.
    fn view_gone(&self, hub_id: &str, slug: &str) {
        let key = crate::store::feed_key(hub_id, slug);
        match self.store().feed_gone(hub_id, slug) {
            Ok(true) => self.host.event(Event::Feeds),
            Ok(false) => {}
            Err(e) => crate::diag::failure("a followed feed was removed", &e),
        }
        self.forget_feed_refs(Some(&key));
        self.host.event(Event::FeedGone { key });
    }

    /// `missing`, or a view fetch's 404: as `resolve`'s 404, the window says
    /// so; the feed isn't followed until an opening finds it again.
    fn view_missing(&self, hub_id: &str, slug: &str) {
        let key = crate::store::feed_key(hub_id, slug);
        if let Err(e) = self.store().set_read_changes(hub_id, slug, None) {
            crate::diag::failure("forgetting a followed feed's position", &e);
        }
        self.feed_loads.lock().unwrap().insert(key.clone(), super::engine_feeds::FeedLoad { loading: false, error: Some(super::engine_feeds::MISSING_WORDS.into()) });
        self.host.event(Event::Feed { key, full: false, stale: false });
    }
}

#[cfg(test)]
#[path = "engine_feeds_view_tests.rs"]
mod tests;

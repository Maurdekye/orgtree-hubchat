//! Delivery for subscribed feeds (Mail hub 2.11.0 feeds; contract A4, K4,
//! K5, K40; design 5.3; K33): the subscription's changes, page by page, into
//! the store, then the window's and the list's events and one `FeedIncoming`
//! per drain for the new posts of others. Delivery marks nothing read (P5).

use super::{Engine, Event};
use crate::hub_feeds::{DeliveryAnswer, Resolved};
use crate::Result;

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
        let _ = crate::engine::engine_feeds::not_built;
        Err(crate::engine::engine_feeds::not_built("drain"))
    }

    /// The operator removed the feed (410): kept read-only, said once.
    fn feed_is_gone(&self, hub_id: &str, slug: &str) -> Result<()> {
        if self.store().feed_gone(hub_id, slug)? {
            self.host.event(Event::Feeds);
        }
        self.host.event(Event::FeedGone { key: crate::store::feed_key(hub_id, slug) });
        Ok(())
    }
}

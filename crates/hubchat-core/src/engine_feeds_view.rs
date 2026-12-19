//! The viewing room (Mail hub 2.11.0 `feed_view`; K66,
//! feed-view-addendum.md V5 to V7): while an inspected feed's window is on
//! screen, its hub's `sync` names the feed and the change cursor this device
//! holds; the hub answers when the feed moved, and the core fetches the
//! difference with `delivery` in view mode. Nothing about viewing is stored.

use super::Engine;
use crate::{Error, Result};

impl Engine {
    /// `feedViewing(key | null)` (V7): the feed whose window is on screen
    /// now (open, and the document visible, focused or not), or none. The
    /// view says it when a feed's window opens, another feed takes its place,
    /// the window closes, and the document is hidden or shown again. One feed
    /// at a time; memory only.
    pub fn feed_viewing(&self, key: Option<&str>) -> Result<()> {
        if let Some(k) = key {
            if crate::store::feed_of(k).is_none() {
                return Err(Error::Invalid(format!("not a feed key: {k}")));
            }
        }
        *self.feed_viewing.lock().unwrap() = key.map(str::to_owned);
        Ok(())
    }

    /// The feed whose window is on screen now, as the view last said
    /// (`feedViewing`, V7), or none.
    pub(crate) fn feed_viewed(&self) -> Option<String> {
        self.feed_viewing.lock().unwrap().clone()
    }
}

#[cfg(test)]
#[path = "engine_feeds_view_tests.rs"]
mod tests;

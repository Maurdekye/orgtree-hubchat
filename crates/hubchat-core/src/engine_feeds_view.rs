//! The viewing room (Mail hub 2.11.0 `feed_view`; K66,
//! feed-view-addendum.md V5 to V7): while an inspected feed's window is on
//! screen, its hub's `sync` names the feed and the change cursor this device
//! holds; the hub answers when the feed moved, and the core fetches the
//! difference with `delivery` in view mode. Nothing about viewing is stored.

use super::Engine;

impl Engine {
    /// The feed whose window is on screen now, as the view last said
    /// (`feedViewing`, V7), or none.
    pub(crate) fn feed_viewed(&self) -> Option<String> {
        self.feed_viewing.lock().unwrap().clone()
    }
}

#[cfg(test)]
#[path = "engine_feeds_view_tests.rs"]
mod tests;

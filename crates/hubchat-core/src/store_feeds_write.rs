//! Feeds: the write path's store (B4, owned by the write path's seat; a
//! placeholder from B1 so that the read path can call it). Own posts not on
//! the hub yet and reactions queued to go out, as the window shows them.

use super::{FeedPendingReaction, FeedPost, Store};
use crate::Result;

impl Store {
    /// Own posts of a feed not on the hub yet (feed_outbox), oldest first, as
    /// the window shows them (`seq` empty, `state` set). `feedTimeline`
    /// appends them after the cached posts.
    pub fn feed_outbox_posts(&self, _hub_id: &str, _slug: &str, _me: &str) -> Result<Vec<FeedPost>> {
        Ok(vec![])
    }

    /// Reactions queued to go out, by post id (feed_pending_reactions).
    pub fn feed_pending_reactions(&self, _hub_id: &str, _slug: &str) -> Result<Vec<(String, FeedPendingReaction)>> {
        Ok(vec![])
    }
}

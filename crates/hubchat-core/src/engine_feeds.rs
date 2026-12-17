//! Feeds (Hubchat 1.9.0, Mail hub 2.11.0 feature `feeds`; the team's
//! feeds-data-model.md rev 3, contract A1-A8 with contract-clarifications.md).
//! A feed is one open board on one hub, named by the hub's own id and its
//! slug; its key is `#<hub_id>/<slug>` (`store_feeds::feed_key`).
//!
//! **The bridge.** Every feed command the window has (src/api.ts) comes
//! through `Engine::feed_call` with its Tauri name and arguments, from the
//! desktop and Android shell (src-tauri commands.rs) and from Hubchat Web's
//! (crates/hubchat-web shell.rs) alike, so the shells never change as the
//! core grows. A command whose core is not written yet answers
//! `"Feeds: <call> isn't built yet."` (`not_built`), never a pretend success.

use serde_json::{json, Value};

use super::Engine;
use crate::hub_feeds::NEEDS_FEEDS;
use crate::store::Feed;
use crate::{Error, Result};

/// Every feed command: its Tauri name and the api.ts call it serves.
pub const FEED_COMMANDS: &[(&str, &str)] = &[
    ("hc_feeds", "feeds"),
    ("hc_find_feeds", "findFeeds"),
    ("hc_resolve_feed", "resolveFeed"),
    ("hc_open_feed", "openFeed"),
    ("hc_feed_refs", "feedRefs"),
    ("hc_feed_timeline", "feedTimeline"),
    ("hc_feed_open", "feedOpen"),
    ("hc_feed_load_older", "feedLoadOlder"),
    ("hc_feed_load_unread", "feedLoadUnread"),
    ("hc_feed_jump", "feedJump"),
    ("hc_feed_show_skipped", "feedShowSkipped"),
    ("hc_feed_reveal", "feedReveal"),
    ("hc_feed_trim", "feedTrim"),
    ("hc_feed_shown", "feedShown"),
    ("hc_feed_subscribe", "feedSubscribe"),
    ("hc_feed_unsubscribe", "feedUnsubscribe"),
    ("hc_feed_remove_from_list", "feedRemoveFromList"),
    ("hc_feed_subscribers", "feedSubscribers"),
    ("hc_feed_files", "feedFiles"),
    ("hc_feed_picture", "feedPicture"),
    ("hc_feed_send", "feedSend"),
    ("hc_feed_retry", "feedRetry"),
    ("hc_feed_remove_post", "feedRemovePost"),
    ("hc_feed_react", "feedReact"),
    ("hc_feed_set_name", "feedSetName"),
    ("hc_feed_set_picture", "feedSetPicture"),
    ("hc_feed_body", "feedBody"),
    ("hc_feed_download", "feedDownload"),
    ("hc_feed_cancel_transfer", "feedCancelTransfer"),
    ("hc_feed_open_file", "feedOpenFile"),
    ("hc_feed_file_preview", "feedFilePreview"),
];

/// Whether `cmd` is a feed command (the shells route it to `feed_call`).
pub fn is_feed_command(cmd: &str) -> bool {
    FEED_COMMANDS.iter().any(|(c, _)| *c == cmd)
}

/// What a feed command whose core is not written yet answers.
pub fn not_built(cmd: &str) -> Error {
    let call = FEED_COMMANDS.iter().find(|(c, _)| *c == cmd).map(|(_, u)| *u).unwrap_or(cmd);
    Error::Refused(format!("Feeds: {call} isn't built yet."))
}

impl Engine {
    /// One feed command from a shell: its Tauri name and its arguments as the
    /// window sent them. The answer is what api.ts expects, as JSON.
    pub async fn feed_call(&self, cmd: &str, _args: &Value) -> Result<Value> {
        match cmd {
            "hc_feeds" => Ok(json!(self.feeds()?)),
            // the write path's commands (B4, engine_feeds_write.rs); it answers
            // `not_built` for anything else
            _ => self.feed_write_call(cmd, _args).await,
        }
    }

    /// The client for a feed's hub: the first saved URL (in saved order) that
    /// is connected now and whose last /healthz reported this `hub_id` with
    /// `feeds`. `(url, client, max_attachment_bytes)`, as `connected_hubs`.
    pub(crate) fn feed_route(&self, hub_id: &str) -> Result<Option<(String, crate::HubClient, u64)>> {
        let connected = self.connected_hubs();
        for h in self.store().hubs()? {
            if !h.enabled {
                continue;
            }
            let Some(c) = connected.iter().find(|(u, _, _)| *u == h.url) else { continue };
            let (id, feeds, _) = self.store().hub_feeds(&h.url)?;
            if feeds && id.as_deref() == Some(hub_id) {
                return Ok(Some(c.clone()));
            }
        }
        Ok(None)
    }

    /// Every feed in this device's list, with why its controls are off now
    /// (a saved hub whose last /healthz had no `feeds`, or a hub that is
    /// disabled).
    pub fn feeds(&self) -> Result<Vec<Feed>> {
        let me = self.me().address();
        let mut rows = self.store().feeds(&me)?;
        let mut saved = vec![];
        for h in self.store().hubs()? {
            let (hub_id, feeds, _) = self.store().hub_feeds(&h.url)?;
            saved.push(Reach { url: h.url, name: h.name, enabled: h.enabled, hub_id, feeds });
        }
        for f in &mut rows {
            // `Feed.hub` is the URL the row routes through now; the stored
            // `feeds.hub` stays the URL it was last heard through
            let (url, why) = row_reach(&f.hub_id, &f.hub, &saved);
            f.hub = url;
            if !f.gone {
                f.unavailable = why;
            }
        }
        Ok(rows)
    }
}

/// One saved URL as the feed list sees it: its name, whether it is turned on
/// here, the hub id its last /healthz reported and whether that had `feeds`.
#[derive(Debug, Clone)]
pub(crate) struct Reach {
    pub url: String,
    pub name: String,
    pub enabled: bool,
    pub hub_id: Option<String>,
    pub feeds: bool,
}

/// Which saved URL a feed's row goes through, and why its controls are off,
/// by `feed_route`'s rule without the connection (K20): the first enabled URL
/// in saved order that reported this hub id with `feeds`. Otherwise the
/// reason: an enabled URL of that hub without feeds, then every URL of it
/// turned off, then none left (`stored`, the URL it was last heard through,
/// names the row then).
pub(crate) fn row_reach(hub_id: &str, stored: &str, saved: &[Reach]) -> (String, Option<String>) {
    let of_hub: Vec<&Reach> = saved.iter().filter(|h| h.hub_id.as_deref() == Some(hub_id)).collect();
    let name = |h: &Reach| if h.name.is_empty() { "This hub".to_owned() } else { h.name.clone() };
    if let Some(h) = of_hub.iter().find(|h| h.enabled && h.feeds) {
        return (h.url.clone(), None);
    }
    if let Some(h) = of_hub.iter().find(|h| h.enabled) {
        return (h.url.clone(), Some(format!("{} {NEEDS_FEEDS}.", name(h))));
    }
    if let Some(h) = of_hub.iter().find(|h| h.url == stored).or(of_hub.first()) {
        return (h.url.clone(), Some(format!("{} is turned off on this device.", name(h))));
    }
    (stored.to_owned(), Some("This hub isn't one of your hubs any more.".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(url: &str, enabled: bool, hub_id: Option<&str>, feeds: bool) -> Reach {
        Reach { url: url.into(), name: format!("hub {url}"), enabled, hub_id: hub_id.map(Into::into), feeds }
    }

    /// K20 (lead review m952d6e82d45d, 2): one hub under two saved URLs. The
    /// row is judged by the route's rule, not by the URL it was heard through.
    #[test]
    fn a_feed_row_is_judged_by_every_saved_url_of_its_hub_as_its_route_is() {
        let saved = [reach("a", false, Some("H"), true), reach("b", true, Some("H"), true), reach("c", true, Some("X"), true)];
        assert_eq!(row_reach("H", "a", &saved), ("b".into(), None), "the first URL is off, the second carries it");
        let saved = [reach("a", true, Some("H"), false), reach("b", true, Some("H"), true)];
        assert_eq!(row_reach("H", "a", &saved), ("b".into(), None), "the first answered without feeds");
        let saved = [reach("a", false, Some("H"), true), reach("b", false, Some("H"), true)];
        assert_eq!(row_reach("H", "a", &saved), ("a".into(), Some("hub a is turned off on this device.".into())));
        let saved = [reach("a", true, Some("H"), false)];
        assert_eq!(row_reach("H", "a", &saved), ("a".into(), Some(format!("hub a {NEEDS_FEEDS}."))));
        let saved = [reach("c", true, Some("X"), true)];
        assert_eq!(row_reach("H", "a", &saved), ("a".into(), Some("This hub isn't one of your hubs any more.".into())));
    }

    /// Every feed call the window has (src/api.ts) has a command here, and no
    /// command here lacks its call: the shells route by this list.
    #[test]
    fn every_feed_call_of_the_window_has_its_command() {
        let api = include_str!("../../../src/api.ts");
        let mut asked: Vec<&str> = api
            .split("invoke<")
            .skip(1)
            .filter_map(|s| s.split("(\"").nth(1).and_then(|t| t.split('"').next()))
            .filter(|c| c.starts_with("hc_feed") || *c == "hc_find_feeds" || *c == "hc_resolve_feed" || *c == "hc_open_feed")
            .collect();
        asked.sort();
        asked.dedup();
        let mut known: Vec<&str> = FEED_COMMANDS.iter().map(|(c, _)| *c).collect();
        known.sort();
        assert_eq!(asked, known);
        for (cmd, call) in FEED_COMMANDS {
            assert!(api.contains(&format!("  {call}: (")), "api.ts has no call {call} for {cmd}");
        }
    }

    #[test]
    fn a_command_not_built_yet_says_so_by_its_call() {
        assert_eq!(not_built("hc_feed_send").to_string(), "Feeds: feedSend isn't built yet.");
        assert!(is_feed_command("hc_feed_jump") && is_feed_command("hc_find_feeds"));
        assert!(!is_feed_command("hc_threads"));
    }
}

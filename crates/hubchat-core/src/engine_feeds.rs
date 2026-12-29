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

use serde::Serialize;
use serde_json::{json, Value};

use super::Engine;
use crate::hub_feeds::{FeedReadPage, MarkAnswer, ReadAnswer, Resolved, StateAnswer, SubscribersAnswer, NEEDS_FEEDS, NEEDS_REFERENCES};
use crate::hub_names::HubPart;
use crate::store::Feed;
use crate::{Error, Result};

/// Every feed command: its Tauri name and the api.ts call it serves.
pub const FEED_COMMANDS: &[(&str, &str)] = &[
    ("hc_feeds", "feeds"),
    ("hc_feed_row", "feedRow"),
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
    ("hc_feed_viewing", "feedViewing"),
    ("hc_feed_subscribe", "feedSubscribe"),
    ("hc_feed_unsubscribe", "feedUnsubscribe"),
    ("hc_feed_set_references_only", "feedSetReferencesOnly"),
    ("hc_feed_remove_from_list", "feedRemoveFromList"),
    ("hc_feed_subscribers", "feedSubscribers"),
    ("hc_feed_files", "feedFiles"),
    ("hc_feed_picture", "feedPicture"),
    ("hc_feed_send", "feedSend"),
    ("hc_feed_retry", "feedRetry"),
    ("hc_feed_discard_post", "feedDiscardPost"),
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
    pub async fn feed_call(self: &std::sync::Arc<Self>, cmd: &str, _args: &Value) -> Result<Value> {
        let text = |k: &str| _args.get(k).and_then(Value::as_str).ok_or_else(|| Error::Invalid(format!("{cmd}: `{k}` is missing")));
        match cmd {
            "hc_feeds" => Ok(json!(self.feeds()?)),
            "hc_feed_row" => Ok(json!(self.feed_row_of(text("key")?)?)),
            "hc_feed_timeline" => Ok(json!(self.feed_timeline(text("key")?)?)),
            "hc_feed_open" => Ok(json!(self.feed_open(text("key")?)?)),
            "hc_feed_load_older" => Ok(json!(self.feed_load_older(text("key")?).await?)),
            "hc_feed_load_unread" => Ok(json!(self.feed_load_unread(text("key")?).await?)),
            "hc_feed_jump" => Ok(json!(self.feed_jump(text("key")?).await?)),
            "hc_feed_show_skipped" => Ok(json!(self.feed_show_skipped(text("key")?, text("above")?).await?)),
            "hc_feed_reveal" => Ok(json!(self.feed_reveal(text("key")?, text("id")?).await?)),
            "hc_feed_subscribe" => Ok(json!(self.feed_subscribe(text("key")?).await?)),
            "hc_feed_refs" => {
                let refs: Vec<RefAsk> = _args
                    .get("refs")
                    .and_then(Value::as_array)
                    .ok_or_else(|| Error::Invalid(format!("{cmd}: `refs` is missing")))?
                    .iter()
                    .filter_map(|r| serde_json::from_value(r.clone()).ok())
                    .collect();
                Ok(json!(self.feed_refs(&refs).await?))
            }
            "hc_find_feeds" => Ok(json!(self.find_feeds(_args.get("q").and_then(Value::as_str).unwrap_or("")).await?)),
            "hc_feed_subscribers" => Ok(json!(self.feed_subscribers(text("key")?, _args.get("after").and_then(Value::as_str)).await?)),
            "hc_feed_files" => Ok(json!(self.feed_files(text("key")?, _args.get("before").and_then(Value::as_str))?)),
            "hc_feed_trim" => {
                let keep = _args.get("keep").and_then(Value::as_u64).ok_or_else(|| Error::Invalid(format!("{cmd}: `keep` is missing")))?;
                self.feed_trim(text("key")?, keep as usize).map(|()| Value::Null)
            }
            "hc_feed_shown" => {
                let ids: Vec<String> = _args
                    .get("ids")
                    .and_then(Value::as_array)
                    .ok_or_else(|| Error::Invalid(format!("{cmd}: `ids` is missing")))?
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                self.feed_shown(text("key")?, &ids).await.map(|()| Value::Null)
            }
            "hc_feed_viewing" => self.feed_viewing(_args.get("key").and_then(Value::as_str)).map(|()| Value::Null),
            "hc_feed_unsubscribe" => self.feed_unsubscribe(text("key")?).await.map(|()| Value::Null),
            "hc_feed_set_references_only" => {
                let on = _args.get("on").and_then(Value::as_bool).ok_or_else(|| Error::Invalid(format!("{cmd}: `on` is missing")))?;
                self.feed_set_references_only(text("key")?, on).await.map(|()| Value::Null)
            }
            "hc_feed_remove_from_list" => self.feed_remove_from_list(text("key")?).await.map(|()| Value::Null),
            "hc_resolve_feed" => Ok(json!(self.resolve_feed(text("hub")?, text("slug")?).await?)),
            "hc_open_feed" => {
                let create = _args.get("create").and_then(Value::as_bool).unwrap_or(false);
                let name = _args.get("name").and_then(Value::as_str);
                Ok(json!(self.open_feed(text("hub")?, text("slug")?, create, name).await?))
            }
            // the write path's commands (B4, engine_feeds_write.rs); it answers
            // `not_built` for anything else
            _ => self.feed_write_call(cmd, _args).await,
        }
    }

    /// Every head the hub tells this device about is kept through here:
    /// resolve, open and their kin, the drain's resolves and the `state`
    /// hint (how a new device learns the account's feeds). Its picture
    /// follows when this device owes itself one (E2E fault 2, lead
    /// m574df7c1489d: the hub's head carries only `picture_at`).
    pub(crate) fn hear_feed_head(&self, url: &str, hub_id: &str, h: &crate::hub_feeds::FeedHead) -> Result<()> {
        let was = self.subscribed_here(hub_id, &h.feed.id);
        // 5b (addendum 6): a head that turns the choice off raises the alert
        // floor to the head it states, inside the store's own transaction
        self.store().hear_feed_head(url, hub_id, h)?;
        self.subscription_ended(hub_id, &h.feed.id, was);
        self.spawn_owed_feed_pictures(hub_id, vec![h.feed.id.clone()]);
        Ok(())
    }

    /// Whether this device's row says the account subscribes to the feed now
    /// (a store error reads as no).
    fn subscribed_here(&self, hub_id: &str, slug: &str) -> bool {
        self.store().feed_window(hub_id, slug, &self.me().address()).ok().flatten().is_some_and(|w| w.subscribed)
    }

    /// K54 (lead m0bf119bafb3d): wherever this device learns that a
    /// subscription ended, `Feed{key}` fires once the row says so, so the
    /// shells close what showed (a feed's notification goes on `Feed` when it
    /// counts nothing unread, and a feed not subscribed, or no longer here,
    /// counts nothing). `was`: the row's word before the write. Every mode
    /// change passes here: a head (`hear_feed_head`), a `state` receipt
    /// (`put_feed_state`), a row forgotten (`feed_remove_from_list`).
    fn subscription_ended(&self, hub_id: &str, slug: &str, was: bool) {
        if was && !self.subscribed_here(hub_id, slug) {
            self.host.event(crate::engine::Event::Feed { key: crate::store::feed_key(hub_id, slug), full: false, stale: false });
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
        let saved = self.reach()?;
        for f in &mut rows {
            reached(f, &saved);
        }
        Ok(rows)
    }

    /// `feedRow`: one feed's row as this device has it, in the list or not
    /// (the row `openFeed` answers with: the same `unavailable`,
    /// `pending_create` and `name` from the create step); None when this
    /// device has none. Asks the hub nothing. It is how a window open on a
    /// feed the list doesn't hold gets its row: one confirmed in the create
    /// step and not posted to yet (K20; lead m6f9250c0ffa8).
    pub fn feed_row_of(&self, key: &str) -> Result<Option<Feed>> {
        let Some((hub_id, slug)) = crate::store::feed_of(key) else {
            return Err(Error::Invalid(format!("not a feed key: {key}")));
        };
        self.feed_row(hub_id, slug)
    }

    /// Every saved URL as the feed list sees it.
    fn reach(&self) -> Result<Vec<Reach>> {
        let mut saved = vec![];
        for h in self.store().hubs()? {
            let (hub_id, feeds, _) = self.store().hub_feeds(&h.url)?;
            let references = self.store().hub_feed_references(&h.url)?;
            let names = self.store().hub_names(&h.url)?;
            saved.push(Reach { url: h.url, name: h.name, enabled: h.enabled, hub_id, names, feeds, references });
        }
        Ok(saved)
    }

    /// One feed's row, listed or not, routed as the list's rows are.
    fn feed_row(&self, hub_id: &str, slug: &str) -> Result<Option<Feed>> {
        let saved = self.reach()?;
        Ok(self.store().feed_row(hub_id, slug, &self.me().address())?.map(|mut f| {
            reached(&mut f, &saved);
            f
        }))
    }

    /// Where a call naming `hub` goes (model rev 5): a saved URL, or a full
    /// hub id as a feed link names it. Either way the hub's id picks the route
    /// by `feed_route`'s rule (K20); nothing connects (K19).
    fn feed_target(&self, hub: &str) -> Result<Target> {
        let saved = self.reach()?;
        let by_url = hub.contains("://");
        let hub_id = if by_url {
            let Some(h) = saved.iter().find(|h| h.url == hub) else {
                return Ok(Target::Unavailable(NOT_YOURS.into()));
            };
            match &h.hub_id {
                Some(id) => id.clone(),
                // never heard from: its /healthz names the hub
                None => return Ok(Target::Unavailable(format!("{} isn't connected.", hub_name(h)))),
            }
        } else {
            hub.to_owned()
        };
        if let Some((url, client, _)) = self.feed_route(&hub_id)? {
            return Ok(Target::Route { url, client, hub_id });
        }
        if !saved.iter().any(|h| h.hub_id.as_deref() == Some(hub_id.as_str())) {
            return Ok(Target::Unavailable(if by_url { NOT_YOURS.into() } else { LINK_NOT_CONNECTED.into() }));
        }
        let at = if by_url { hub } else { "" };
        Ok(Target::Unavailable(match row_reach(&hub_id, at, &saved) {
            (_, Some(why)) => why,
            // usable, only not connected now
            (url, None) => match saved.iter().find(|h| h.url == url) {
                Some(h) if by_url => format!("{} isn't connected.", hub_name(h)),
                _ => LINK_NOT_CONNECTED.into(),
            },
        }))
    }

    /// `resolveFeed`: look a slug up on one hub without adding it to the list
    /// (the create step's "open that feed instead"). Creates nothing; a found
    /// feed's row is kept on this device, unlisted, as the hub told it.
    pub async fn resolve_feed(&self, hub: &str, slug: &str) -> Result<FeedOpened> {
        check_slug(slug)?;
        let (url, client, hub_id) = match self.feed_target(hub)? {
            Target::Unavailable(reason) => return Ok(FeedOpened::Unavailable { reason }),
            Target::Route { url, client, hub_id } => (url, client, hub_id),
        };
        match client.resolve_feed(self.me(), &hub_id, slug).await? {
            Resolved::Missing => Ok(FeedOpened::Missing),
            Resolved::Gone => self.gone(&hub_id, slug),
            Resolved::Found(h) => {
                self.hear_feed_head(&url, &hub_id, &h)?;
                self.opened(&hub_id, slug)
            }
        }
    }

    /// `openFeed` (New chat, a chip, a link): the feed joins the list as
    /// inspected on every device of the account (`state` listed, K28) and is
    /// never subscribed. `create`: the create step's Confirm, with its `name`;
    /// a slug the hub doesn't have opens as `pending_create`, and nothing goes
    /// to the hub until the first post (K20, model rev 4). A hub id (a link)
    /// never creates: `create` with one is refused (model rev 5).
    pub async fn open_feed(&self, hub: &str, slug: &str, create: bool, name: Option<&str>) -> Result<FeedOpened> {
        if create && !hub.contains("://") {
            return Err(Error::Refused(LINK_CANT_CREATE.into()));
        }
        check_slug(slug)?;
        let name = if create { create_name(name, slug)? } else { None };
        let (url, client, hub_id) = match self.feed_target(hub)? {
            Target::Unavailable(reason) => return Ok(FeedOpened::Unavailable { reason }),
            Target::Route { url, client, hub_id } => (url, client, hub_id),
        };
        match client.resolve_feed(self.me(), &hub_id, slug).await? {
            Resolved::Missing if create => {
                self.store().pending_feed(&url, &hub_id, slug, name)?;
                self.opened(&hub_id, slug)
            }
            Resolved::Missing => Ok(FeedOpened::Missing),
            Resolved::Gone => self.gone(&hub_id, slug),
            Resolved::Found(h) => {
                self.hear_feed_head(&url, &hub_id, &h)?;
                let st = h.feed.state.clone();
                let listed = st.as_ref().is_some_and(|s| s.listed || s.mode == "subscribe");
                if !listed {
                    let rev = st.map(|s| s.rev).unwrap_or_else(|| "0".into());
                    self.list_feed(&client, &hub_id, slug, rev).await?;
                }
                self.host.event(crate::engine::Event::Feeds);
                self.opened(&hub_id, slug)
            }
        }
    }

    /// Put an inspected feed on the account's list (`state` with `listed`,
    /// K28). The retry key is stored first (A1); a stale `if_rev` is tried
    /// once more at the hub's current revision.
    async fn list_feed(&self, client: &crate::HubClient, hub_id: &str, slug: &str, rev: String) -> Result<()> {
        let end = self.put_feed_state(client, hub_id, slug, "list", false, Some(true), None, rev).await?;
        self.state_end(hub_id, slug, end)
    }

    /// A first post created the feed (B4's receipt, also `created: false`):
    /// it goes in the list as inspected on every device of the account
    /// (`state` listed, K28). The retry key is stored first (A1) and keeps
    /// the feed listed here until an answer comes; a failure is logged, and
    /// the owed request goes again on connect with its key and arguments.
    pub(crate) async fn list_created_feed(&self, hub_id: &str, slug: &str) {
        let r = async {
            // owed before anything can fail (B4 owes it in the receipt's
            // transaction already: the same key then): the feed stays listed
            let fresh = uuid::Uuid::new_v4().simple().to_string();
            self.store().owe_feed_list(hub_id, slug, &fresh, &crate::engine::now())?;
            let rev = self.store().feed_window(hub_id, slug, &self.me().address())?.map(|w| w.rev).unwrap_or_else(|| "0".into());
            let client = self.feed_client(hub_id, slug)?;
            self.list_feed(&client, hub_id, slug, rev).await
        }
        .await;
        if let Err(e) = r {
            crate::diag::failure(&format!("listing the created feed {} (owed for the next connect)", crate::diag::tag("feed", &crate::store::feed_key(hub_id, slug))), &e);
        }
        self.host.event(crate::engine::Event::Feeds);
    }

    /// On connect: every `list` request of the hub whose answer never came
    /// goes again with its stored key and arguments (A1).
    pub(crate) async fn send_owed_lists(&self, hub_id: &str) -> Result<()> {
        let owed = self.store().owed_lists(hub_id)?;
        if owed.is_empty() {
            return Ok(());
        }
        for (slug, rev) in owed {
            let r = async {
                let client = self.feed_client(hub_id, &slug)?;
                self.list_feed(&client, hub_id, &slug, rev).await
            }
            .await;
            if let Err(e) = r {
                crate::diag::failure(&format!("an owed list request of {}", crate::diag::tag("feed", &crate::store::feed_key(hub_id, &slug))), &e);
            }
        }
        self.host.event(crate::engine::Event::Feeds);
        Ok(())
    }

    /// A `state` change that found no feed: refused with the window's words
    /// (a removed one is kept read-only first).
    fn state_end(&self, hub_id: &str, slug: &str, end: StateEnd) -> Result<()> {
        match end {
            StateEnd::Changed => Ok(()),
            StateEnd::Missing => Err(Error::Refused(MISSING_WORDS.into())),
            StateEnd::Gone => {
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key: crate::store::feed_key(hub_id, slug) });
                Err(Error::Refused(GONE_WORDS.into()))
            }
            StateEnd::NotSubscribed => Err(Error::Refused(NOT_SUBSCRIBED_WORDS.into())),
        }
    }

    /// One `state` change (K28) with its retry key stored first (A1) under
    /// `kind`; a stale `if_rev` is tried once more at the hub's revision.
    #[allow(clippy::too_many_arguments)]
    async fn put_feed_state(&self, client: &crate::HubClient, hub_id: &str, slug: &str, kind: &str, off: bool, listed: Option<bool>, refs: Option<bool>, mut rev: String) -> Result<StateEnd> {
        for _ in 0..2 {
            let fresh = uuid::Uuid::new_v4().simple().to_string();
            let op = self.store().feed_op(hub_id, slug, kind, &state_args(off, listed, refs, &rev), &fresh, &crate::engine::now())?;
            match client.set_feed_state(self.me(), hub_id, slug, &op, &rev, off, listed, refs).await? {
                StateAnswer::Changed(r) => {
                    let was = self.subscribed_here(hub_id, slug);
                    let was_refs = self.store().feed_references_only(hub_id, slug).unwrap_or(false);
                    self.store().heard_feed_state(hub_id, slug, r.mode == "subscribe", r.listed, r.references_only, &r.rev)?;
                    self.subscription_ended(hub_id, slug, was);
                    self.store().feed_op_done(&op)?;
                    if was_refs && r.mode == "subscribe" && !r.references_only {
                        self.references_turned_off(client, hub_id, slug).await?;
                    }
                    return Ok(StateEnd::Changed);
                }
                StateAnswer::Stale { rev: now } => {
                    self.store().feed_op_done(&op)?;
                    rev = now;
                }
                StateAnswer::Missing => {
                    self.store().feed_op_done(&op)?;
                    return Ok(StateEnd::Missing);
                }
                StateAnswer::Gone => {
                    self.store().feed_op_done(&op)?;
                    return Ok(StateEnd::Gone);
                }
                StateAnswer::NotSubscribed => {
                    self.store().feed_op_done(&op)?;
                    return Ok(StateEnd::NotSubscribed);
                }
            }
        }
        Err(Error::Refused("This feed's state kept changing on the hub. Try again.".into()))
    }

    /// 5b (addendum 6): a receipt said the choice went from on to off. Nothing
    /// that came before the change may alert, so the floor rises to the head
    /// the hub states now, through one more resolve; without an answer, to
    /// the head this device knows (the change itself is done: no error).
    async fn references_turned_off(&self, client: &crate::HubClient, hub_id: &str, slug: &str) -> Result<()> {
        let head = match client.resolve_feed(self.me(), hub_id, slug).await {
            Ok(Resolved::Found(h)) => Some(h.head),
            Ok(_) => None,
            Err(e) => {
                crate::diag::failure(&format!("the resolve after the choice of {} went off", crate::diag::tag("feed", &crate::store::feed_key(hub_id, slug))), &e);
                None
            }
        };
        self.store().raise_alert_floor(hub_id, slug, head)
    }

    /// The hub's operator removed the feed (410): a row this device has is
    /// kept read-only, and the list hears of it.
    fn gone(&self, hub_id: &str, slug: &str) -> Result<FeedOpened> {
        if self.store().feed_gone(hub_id, slug)? {
            self.host.event(crate::engine::Event::Feeds);
        }
        Ok(FeedOpened::Gone)
    }

    fn opened(&self, hub_id: &str, slug: &str) -> Result<FeedOpened> {
        match self.feed_row(hub_id, slug)? {
            Some(feed) => Ok(FeedOpened::Opened { feed: Box::new(feed) }),
            None => Err(Error::Store(format!("the row of #{slug} went missing"))),
        }
    }

    /// A recent row's picture, fetched (the tray, the Jump List, Android's shortcuts): a feed key's through
    /// `feedPicture`, which keeps it per identity; a chat's through its contact's picture.
    pub async fn recent_picture_fetch(&self, peer: &str) -> Result<()> {
        if crate::store::feed_of(peer).is_some() {
            self.feed_picture(peer).await.map(|_| ())
        } else {
            self.picture(peer).await.map(|_| ())
        }
    }

    /// `feedTimeline`: what the feed's window shows, from the store, without
    /// asking the hub: the cached posts, then the outbox's, with each file's
    /// download state. A key this device has no row for answers an empty
    /// window with the reason (the mock's words).
    pub fn feed_timeline(&self, key: &str) -> Result<FeedTimeline> {
        let Some((hub_id, slug)) = crate::store::feed_of(key) else {
            return Err(Error::Invalid(format!("not a feed key: {key}")));
        };
        let load = self.feed_loads.lock().unwrap().get(key).cloned().unwrap_or_default();
        let me = self.me().address();
        let Some(w) = self.store().feed_window(hub_id, slug, &me)? else {
            return Ok(FeedTimeline { key: key.into(), error: Some(NOT_ON_HUBS.into()), ..Default::default() });
        };
        let error = if w.gone {
            Some(GONE_WORDS.into())
        } else if w.pending_create {
            None
        } else {
            match self.feed_row(hub_id, slug)?.and_then(|f| f.unavailable) {
                Some(why) => Some(why),
                None => load.error,
            }
        };
        let mut posts = self.store().feed_posts(hub_id, slug, &me)?;
        // the window's own posts not on the hub yet, after the cached ones (the write path's outbox)
        let mut outbox = self.store().feed_outbox_posts(hub_id, slug, &me)?;
        // an outbox reply quotes as a cached one, also a post below the floor
        self.store().fill_feed_quotes(hub_id, slug, &mut outbox)?;
        posts.extend(outbox);
        // each file's download state (the write path's `feed_download_jobs`)
        let downloads: std::collections::HashMap<String, crate::store::DownloadStatus> = self.store().feed_download_status(hub_id, slug)?.into_iter().collect();
        if !downloads.is_empty() {
            for file in posts.iter_mut().flat_map(|p| p.files.iter_mut()) {
                if let Some(d) = downloads.get(&file.local_id) {
                    file.download = Some(d.clone());
                }
            }
        }
        Ok(FeedTimeline {
            key: key.into(),
            posts,
            older: w.older,
            unread_behind: w.unread_behind,
            unread_skips: w.unread_skips,
            loading: load.loading,
            error,
        })
    }

    /// `feedOpen`: the reader is looking at this feed now (K35; the view
    /// calls it only while its window is read). Answers at once; then, in the
    /// background, reads the newest page when this device's copy isn't
    /// current (that marks what it returns) and records the visit with
    /// `mark_read {inspected}`, emitting `feed` and `feeds` events. A pending
    /// feed (not on the hub yet) and a gone one ask nothing.
    pub fn feed_open(self: &std::sync::Arc<Self>, key: &str) -> Result<FeedTimeline> {
        let Some((hub_id, slug)) = crate::store::feed_of(key) else {
            return Err(Error::Invalid(format!("not a feed key: {key}")));
        };
        let Some(w) = self.store().feed_window(hub_id, slug, &self.me().address())? else {
            return self.feed_timeline(key);
        };
        self.store().feed_visit(hub_id, slug)?;
        if w.gone || w.pending_create {
            return self.feed_timeline(key);
        }
        {
            let mut loads = self.feed_loads.lock().unwrap();
            let l = loads.entry(key.to_owned()).or_default();
            if l.loading {
                // one load per window at a time; the one running answers for this visit too
                drop(loads);
                return self.feed_timeline(key);
            }
            *l = FeedLoad { loading: true, error: None };
        }
        let me = self.clone();
        let (key2, hub_id, slug) = (key.to_owned(), hub_id.to_owned(), slug.to_owned());
        crate::rt::spawn(async move {
            // K66 V5.2: never together with a view fetch of the feed
            let lock = me.view_lock(&key2);
            let held = lock.lock().await;
            let error = me.feed_refresh(&hub_id, &slug).await.err().map(|e| e.to_string());
            drop(held);
            me.feed_loads.lock().unwrap().insert(key2.clone(), FeedLoad { loading: false, error });
            me.host.event(crate::engine::Event::Feed { key: key2, full: false, stale: false });
            // the position this load kept: the room names the feed from it (V5.3)
            me.wake_room();
        });
        self.feed_timeline(key)
    }

    /// `feedOpen`'s hub work: `resolve` (marks nothing); then, for an
    /// inspected feed, the newest page through `read` when resolve's change
    /// position isn't the one kept at the last newest read (K45), followed by
    /// one page for the window's posts below it; for a subscribed one, which
    /// delivery keeps current, its older edge from a limit 0 subscribe when
    /// none is known (K48) and, with an empty window, its first older page;
    /// then the visit. Each request's retry key is stored before it is sent (A1).
    pub(crate) async fn feed_refresh(&self, hub_id: &str, slug: &str) -> Result<()> {
        let key = crate::store::feed_key(hub_id, slug);
        let Some((url, client, _)) = self.feed_route(hub_id)? else {
            // the row's own reason shows; nothing more to say
            return match self.feed_row(hub_id, slug)?.and_then(|f| f.unavailable) {
                Some(_) => Ok(()),
                None => Err(Error::Refused(LINK_NOT_CONNECTED.into())),
            };
        };
        let me = self.me();
        let head = match client.resolve_feed(me, hub_id, slug).await? {
            Resolved::Missing => return Err(Error::Refused(MISSING_WORDS.into())),
            Resolved::Gone => {
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key });
                return Ok(());
            }
            Resolved::Found(h) => h,
        };
        let held = self.store().feed_window(hub_id, slug, &me.address())?.map(|w| w.rev);
        self.hear_feed_head(&url, hub_id, &head)?;
        let Some(w) = self.store().feed_window(hub_id, slug, &me.address())? else { return Ok(()) };
        if w.subscribed {
            let mut edge = w.edge_known;
            if !edge && still_subscribed(&head, held.as_deref()) && self.subscription_edge(&client, hub_id, slug).await? {
                edge = true;
                self.host.event(crate::engine::Event::Feed { key: key.clone(), full: false, stale: false });
            }
            if w.top.is_none() && edge {
                self.feed_load_older(&key).await?;
            }
        } else if w.read_changes.is_none() || w.read_changes != head.changes {
            let max = self.store().hub_feeds(&url)?.2;
            let (full, _) = self.read_newest(&client, hub_id, slug, head.changes.as_deref(), max).await?;
            self.host.event(crate::engine::Event::Feed { key: key.clone(), full, stale: false });
        }
        // the visit: a fresh key each time, so a retry never moves the row twice (K35)
        let at = crate::engine::now();
        let fresh = uuid::Uuid::new_v4().simple().to_string();
        let op = self.store().feed_op(hub_id, slug, "visit", &format!("inspected {at}"), &fresh, &at)?;
        match client.mark_feed_read(me, hub_id, slug, &op, &[], true).await? {
            MarkAnswer::Marked(m) => {
                self.store().feed_op_done(&op)?;
                self.store().heard_visit(hub_id, slug, &m)?;
            }
            // a visit names no post: a 404 has nothing to drop
            MarkAnswer::Invisible => self.store().feed_op_done(&op)?,
            MarkAnswer::Gone => {
                self.store().feed_op_done(&op)?;
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key });
                return Ok(());
            }
        }
        self.host.event(crate::engine::Event::Feeds);
        Ok(())
    }

    /// One `read` with its retry key stored first (A1), under `kind` and the
    /// canonical arguments. The caller stores the page, then ends the key
    /// (`feed_op_done`). A removed feed is kept read-only and refused; a
    /// missing one refused; a changed cursor scope (409) forgets the older
    /// edge and ends the skipped stretches with the posts below them
    /// (`feed_scope_changed`), so the next load reads from the newest page (A3).
    async fn read_page(&self, client: &crate::HubClient, hub_id: &str, slug: &str, cursor: Option<&str>, limit: Option<u32>, kind: &str) -> Result<(FeedReadPage, String)> {
        let fresh = uuid::Uuid::new_v4().simple().to_string();
        let args = format!("{kind} {} {}", cursor.unwrap_or(""), limit.map(|l| l.to_string()).unwrap_or_default());
        let op = self.store().feed_op(hub_id, slug, "read", &args, &fresh, &crate::engine::now())?;
        match client.read_feed(self.me(), hub_id, slug, cursor, limit, &op).await? {
            ReadAnswer::Page(p) => Ok((p, op)),
            ReadAnswer::Gone => {
                self.store().feed_op_done(&op)?;
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key: crate::store::feed_key(hub_id, slug) });
                Err(Error::Refused(GONE_WORDS.into()))
            }
            ReadAnswer::Missing => {
                self.store().feed_op_done(&op)?;
                Err(Error::Refused(MISSING_WORDS.into()))
            }
            ReadAnswer::ScopeChanged => {
                self.store().feed_op_done(&op)?;
                self.store().feed_scope_changed(hub_id, slug)?;
                self.host.event(crate::engine::Event::Feed { key: crate::store::feed_key(hub_id, slug), full: true, stale: false });
                Err(Error::Refused(SCOPE_WORDS.into()))
            }
        }
    }

    /// The newest page (K45): read, joined to the window or starting it
    /// again; when it joins, one more page for the window's posts below it
    /// (as many as it holds there, at most the hub's `max`), which marks
    /// nothing new. Then the change position is kept. Returns whether the
    /// window started again, and what both pages added.
    async fn read_newest(&self, client: &crate::HubClient, hub_id: &str, slug: &str, changes: Option<&str>, max: Option<u32>) -> Result<(bool, crate::store::PutPosts)> {
        let me = self.me().address();
        let (page, op) = self.read_page(client, hub_id, slug, None, None, "newest").await?;
        let did = self.store().put_newest_page(hub_id, slug, &page, &me)?;
        self.store().feed_op_done(&op)?;
        let mut put = did.put;
        let p = self.read_below(client, hub_id, slug, &page, did.below, max).await?;
        put.added += p.added;
        put.were_unread += p.were_unread;
        self.store().set_read_changes(hub_id, slug, changes)?;
        Ok((did.restarted, put))
    }

    /// K45: a newest page that joined the window is followed by one page for
    /// the `below` posts the window holds under it (at most the hub's `max`).
    async fn read_below(&self, client: &crate::HubClient, hub_id: &str, slug: &str, page: &FeedReadPage, below: u64, max: Option<u32>) -> Result<crate::store::PutPosts> {
        let (Some(cursor), true) = (page.before_cursor.as_deref(), below > 0) else {
            return Ok(crate::store::PutPosts::default());
        };
        let above = page.posts.iter().filter(|p| p.feed_id == slug).map(|p| p.seq as i64).min().unwrap_or(0);
        let limit = below.min(max.unwrap_or(PAGE as u32) as u64) as u32;
        let (again, op) = self.read_page(client, hub_id, slug, Some(cursor), Some(limit), "again").await?;
        let put = self.store().put_reread_page(hub_id, slug, &again, above, &self.me().address())?;
        self.store().feed_op_done(&op)?;
        Ok(put)
    }

    /// K48: a subscribed feed's older edge, from `subscribe` with `limit: 0`
    /// (on an account already subscribed it changes nothing and marks
    /// nothing). Sent only right after `resolve` said the account is still
    /// subscribed at the `rev` this device holds (`still_subscribed`): on one
    /// that isn't, subscribe would subscribe it again. An unsubscribe on
    /// another device landing between the two calls is undone: one round
    /// trip, the window K48 accepts for this release. Returns whether an edge
    /// was stored.
    async fn subscription_edge(&self, client: &crate::HubClient, hub_id: &str, slug: &str) -> Result<bool> {
        let fresh = uuid::Uuid::new_v4().simple().to_string();
        let op = self.store().feed_op(hub_id, slug, "subscribe", "edge 0", &fresh, &crate::engine::now())?;
        match client.subscribe_feed(self.me(), hub_id, slug, None, Some(0), &op).await? {
            ReadAnswer::Page(p) => {
                self.store().put_feed_edge(hub_id, slug, &p)?;
                self.store().feed_op_done(&op)?;
                Ok(true)
            }
            ReadAnswer::Gone => {
                self.store().feed_op_done(&op)?;
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key: crate::store::feed_key(hub_id, slug) });
                Err(Error::Refused(GONE_WORDS.into()))
            }
            ReadAnswer::Missing | ReadAnswer::ScopeChanged => {
                self.store().feed_op_done(&op)?;
                Err(Error::Refused(MISSING_WORDS.into()))
            }
        }
    }

    /// A feed key's parts and its window; a key this device has no row for
    /// is refused with the mock's words.
    fn feed_parts<'k>(&self, key: &'k str) -> Result<(&'k str, &'k str, crate::store::FeedWindow)> {
        let Some((hub_id, slug)) = crate::store::feed_of(key) else {
            return Err(Error::Invalid(format!("not a feed key: {key}")));
        };
        match self.store().feed_window(hub_id, slug, &self.me().address())? {
            Some(w) if w.gone => Err(Error::Refused(GONE_WORDS.into())),
            Some(w) => Ok((hub_id, slug, w)),
            None => Err(Error::Refused(NOT_ON_HUBS.into())),
        }
    }

    /// The client a feed call goes through now and the hub's
    /// `max_feed_history` (None: unknown, A1), or why there is none.
    fn feed_client_max(&self, hub_id: &str, slug: &str) -> Result<(String, crate::HubClient, Option<u32>)> {
        match self.feed_route(hub_id)? {
            Some((url, client, _)) => {
                let max = self.store().hub_feeds(&url)?.2;
                Ok((url, client, max))
            }
            None => Err(Error::Refused(self.feed_row(hub_id, slug)?.and_then(|f| f.unavailable).unwrap_or_else(|| LINK_NOT_CONNECTED.into()))),
        }
    }

    /// The client a feed call goes through now, or why there is none (the
    /// row's own reason, else not connected).
    fn feed_client(&self, hub_id: &str, slug: &str) -> Result<crate::HubClient> {
        match self.feed_route(hub_id)? {
            Some((_, client, _)) => Ok(client),
            None => Err(Error::Refused(self.feed_row(hub_id, slug)?.and_then(|f| f.unavailable).unwrap_or_else(|| LINK_NOT_CONNECTED.into()))),
        }
    }

    /// `feedShown`: these posts are on screen while the window is in use.
    /// Delivered posts not read yet are read here at once and their marks go
    /// to the hub by id, 100 at a time, with the visit (K35, A4); the core
    /// dedupes. A mark the hub didn't take stays owed for the next call.
    pub async fn feed_shown(&self, key: &str, ids: &[String]) -> Result<()> {
        let (hub_id, slug, w) = self.feed_parts(key)?;
        if self.store().feed_shown(hub_id, slug, ids, &self.me().address())? > 0 {
            self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
            self.host.event(crate::engine::Event::Feeds);
        }
        if w.pending_create {
            return Ok(());
        }
        self.send_feed_marks(hub_id, slug).await
    }

    /// Send the read marks owed for a feed, 100 ids a request, each with its
    /// retry key stored first (A1). A 404 (a post the hub doesn't show this
    /// reader any more) drops that batch: it can never be marked.
    pub(crate) async fn send_feed_marks(&self, hub_id: &str, slug: &str) -> Result<()> {
        let key = crate::store::feed_key(hub_id, slug);
        loop {
            let ids = self.store().owed_feed_marks(hub_id, slug, 100)?;
            if ids.is_empty() {
                return Ok(());
            }
            let client = self.feed_client(hub_id, slug)?;
            let fresh = uuid::Uuid::new_v4().simple().to_string();
            let op = self.store().feed_op(hub_id, slug, "marks", &ids.join(" "), &fresh, &crate::engine::now())?;
            match client.mark_feed_read(self.me(), hub_id, slug, &op, &ids, true).await? {
                MarkAnswer::Marked(m) => {
                    self.store().feed_marks_sent(hub_id, slug, &ids)?;
                    self.store().feed_op_done(&op)?;
                    if self.store().heard_visit(hub_id, slug, &m)? {
                        self.host.event(crate::engine::Event::Feeds);
                    }
                }
                MarkAnswer::Invisible => {
                    self.store().feed_marks_sent(hub_id, slug, &ids)?;
                    self.store().feed_op_done(&op)?;
                }
                MarkAnswer::Gone => {
                    self.store().feed_op_done(&op)?;
                    self.gone(hub_id, slug)?;
                    self.host.event(crate::engine::Event::FeedGone { key });
                    return Ok(());
                }
            }
        }
    }

    /// `feedTrim` (docs/long-chat.md, K20): keep the newest `keep` loaded
    /// posts; the rest stay cached and come back first on `feedLoadOlder`.
    pub fn feed_trim(&self, key: &str, keep: usize) -> Result<()> {
        let (hub_id, slug, _) = self.feed_parts(key)?;
        if self.store().feed_trim(hub_id, slug, keep)? {
            self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        }
        Ok(())
    }

    /// `feedLoadOlder`: one page back from the oldest loaded post. Trimmed
    /// posts come back first, from the store; then one page from the older
    /// edge (marking what it returns). With no edge known: a subscribed feed
    /// takes it from a limit 0 subscribe once `resolve` says it is still
    /// subscribed (K48); an inspected one (a 409 forgot it) reads the newest
    /// page as feedOpen does. One load per feed at a time.
    pub async fn feed_load_older(&self, key: &str) -> Result<FeedLoaded> {
        let lock = self.paging.lock().unwrap().entry(format!("feed {key}")).or_default().clone();
        let _held = lock.lock().await;
        let (hub_id, slug, w) = self.feed_parts(key)?;
        let back = self.store().feed_older_cached(hub_id, slug, PAGE)?;
        if back > 0 {
            self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
            return Ok(FeedLoaded { added: back, were_unread: 0, land: None });
        }
        if w.pending_create || (w.edge_known && w.edge_cursor.is_none()) {
            return Ok(FeedLoaded::default());
        }
        let (url, client, max) = self.feed_client_max(hub_id, slug)?;
        let me = self.me();
        let mut cursor = w.edge_cursor.clone();
        if !w.edge_known {
            if !w.subscribed {
                let (full, put) = self.read_newest(&client, hub_id, slug, None, max).await?;
                self.host.event(crate::engine::Event::Feed { key: key.into(), full, stale: false });
                return Ok(FeedLoaded { added: put.added, were_unread: put.were_unread, land: None });
            }
            if !self.edge_first(&url, &client, hub_id, slug, &w.rev).await? {
                return Ok(FeedLoaded::default());
            }
            cursor = self.store().feed_window(hub_id, slug, &me.address())?.and_then(|w| w.edge_cursor);
            if cursor.is_none() {
                self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
                return Ok(FeedLoaded::default());
            }
        }
        let (page, op) = self.read_page(&client, hub_id, slug, cursor.as_deref(), None, "older").await?;
        let put = self.store().put_older_page(hub_id, slug, &page, &me.address())?;
        self.store().feed_op_done(&op)?;
        self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        Ok(FeedLoaded { added: put.added, were_unread: put.were_unread, land: None })
    }

    /// K48 for a subscribed window with no edge known (delivery built it):
    /// `resolve`, and when it says still subscribed at the `rev` this device
    /// held, the limit 0 subscribe. Whether an edge is stored now; when not,
    /// the list hears the state `resolve` brought.
    async fn edge_first(&self, url: &str, client: &crate::HubClient, hub_id: &str, slug: &str, held_rev: &str) -> Result<bool> {
        let still = match client.resolve_feed(self.me(), hub_id, slug).await? {
            Resolved::Found(h) => {
                self.hear_feed_head(url, hub_id, &h)?;
                still_subscribed(&h, Some(held_rev))
            }
            Resolved::Gone => {
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key: crate::store::feed_key(hub_id, slug) });
                return Err(Error::Refused(GONE_WORDS.into()));
            }
            Resolved::Missing => return Err(Error::Refused(MISSING_WORDS.into())),
        };
        if !still || !self.subscription_edge(client, hub_id, slug).await? {
            self.host.event(crate::engine::Event::Feeds);
            return Ok(false);
        }
        Ok(true)
    }

    /// `feedLoadUnread`: the divider. The next page of unread posts under it:
    /// cached unread posts below the floor first; then one ordinary read
    /// through the older edge's `unread_cursor` (read posts between stay
    /// behind a dashed line) or its `before_cursor`. Marks what it loads.
    pub async fn feed_load_unread(&self, key: &str) -> Result<FeedLoaded> {
        self.load_unread(key, false).await
    }

    /// `feedJump`: the jump button. The next unread block, a page at a time,
    /// at most `JUMP` posts a press; `land` is its oldest unread post loaded.
    /// Everything it loads is read (A8 3).
    pub async fn feed_jump(&self, key: &str) -> Result<FeedLoaded> {
        self.load_unread(key, true).await
    }

    async fn load_unread(&self, key: &str, jump: bool) -> Result<FeedLoaded> {
        let lock = self.paging.lock().unwrap().entry(format!("feed {key}")).or_default().clone();
        let _held = lock.lock().await;
        let (hub_id, slug, w) = self.feed_parts(key)?;
        let me = self.me().address();
        let cap = if jump { JUMP } else { PAGE };
        if let Some((added, land)) = self.store().feed_restore_unread(hub_id, slug, &me, cap)? {
            self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
            return Ok(FeedLoaded { added, were_unread: 0, land: jump.then_some(land) });
        }
        if w.pending_create || w.edge_cursor.is_none() || w.unread_behind == 0 {
            return Ok(FeedLoaded::default());
        }
        let client = self.feed_client(hub_id, slug)?;
        let restored = self.store().feed_restore_all(hub_id, slug)?;
        let mut skipped = w.unread_cursor.as_ref().and(w.edge_cursor.clone());
        let mut cursor = w.unread_cursor.clone().or_else(|| w.edge_cursor.clone());
        let mut did = FeedLoaded { added: restored, ..Default::default() };
        let mut loaded: Vec<(u64, String, Option<bool>, bool)> = Vec::new();
        for _ in 0..if jump { JUMP_PAGES } else { 1 } {
            let (page, op) = self.read_page(&client, hub_id, slug, cursor.as_deref(), None, if jump { "jump" } else { "unread" }).await?;
            let put = self.store().put_unread_page(hub_id, slug, &page, &me, skipped.take().as_deref())?;
            self.store().feed_op_done(&op)?;
            did.added += put.added;
            did.were_unread += put.were_unread;
            loaded.extend(page.posts.iter().filter(|p| p.feed_id == slug).map(|p| (p.seq, p.id.clone(), p.read, p.from == me)));
            if !jump || block_top(&mut loaded).1 || loaded.len() >= JUMP || page.more_unread == 0 || page.before_cursor.is_none() {
                break;
            }
            cursor = page.before_cursor;
        }
        if jump {
            did.land = block_top(&mut loaded).0;
        }
        self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        Ok(did)
    }

    /// `feedShowSkipped`: "Earlier posts you've read · Show" above post
    /// `above`: ordinary pages from the kept cursor until they reach the
    /// stretch below (contract A3), at most `FILL_PAGES` a press; the line
    /// moves down with what is left. Marks what it loads (all read before).
    pub async fn feed_show_skipped(&self, key: &str, above: &str) -> Result<FeedLoaded> {
        let lock = self.paging.lock().unwrap().entry(format!("feed {key}")).or_default().clone();
        let _held = lock.lock().await;
        let (hub_id, slug, _) = self.feed_parts(key)?;
        let Some((mut at, _, mut cursor)) = self.store().feed_gap_of(hub_id, slug, above)? else {
            return Ok(FeedLoaded::default());
        };
        let client = self.feed_client(hub_id, slug)?;
        let me = self.me().address();
        let mut did = FeedLoaded::default();
        for _ in 0..FILL_PAGES {
            let (page, op) = self.read_page(&client, hub_id, slug, Some(&cursor), None, "skipped").await?;
            let (put, next) = self.store().put_gap_page(hub_id, slug, at, &page, &me)?;
            self.store().feed_op_done(&op)?;
            did.added += put.added;
            did.were_unread += put.were_unread;
            match next {
                Some((a, c)) => (at, cursor) = (a, c),
                None => break,
            }
        }
        self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        Ok(did)
    }

    /// `feedReveal`: a quote's target that isn't loaded. Loaded: land on it.
    /// Trimmed: the window comes down to it. Otherwise the skipped stretches,
    /// newest first, then older pages from the edge, at most `REVEAL_PAGES`
    /// reads in all; `land` is the post once loaded, else null. Marks what
    /// it loads. A subscribed window with no edge known (delivery built it)
    /// takes the edge first (K48, `edge_first`).
    pub async fn feed_reveal(&self, key: &str, id: &str) -> Result<FeedLoaded> {
        let lock = self.paging.lock().unwrap().entry(format!("feed {key}")).or_default().clone();
        let _held = lock.lock().await;
        let (hub_id, slug, w) = self.feed_parts(key)?;
        let here = |e: &Self| -> Result<bool> { Ok(e.store().feed_post_place(hub_id, slug, id)?.is_some_and(|(_, shown)| shown)) };
        match self.store().feed_post_place(hub_id, slug, id)? {
            Some((_, true)) => return Ok(FeedLoaded { land: Some(id.into()), ..Default::default() }),
            Some((seq, false)) => {
                let added = self.store().feed_lower_floor(hub_id, slug, seq)?;
                self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
                return Ok(FeedLoaded { added, were_unread: 0, land: Some(id.into()) });
            }
            None => {}
        }
        if w.pending_create {
            return Ok(FeedLoaded::default());
        }
        let (url, client, _) = self.feed_client_max(hub_id, slug)?;
        let me = self.me().address();
        // a reply's parent on a window delivery built: the edge first (K48);
        // when resolve says the state moved, only the gaps are read
        if !w.edge_known && w.subscribed {
            self.edge_first(&url, &client, hub_id, slug, &w.rev).await?;
        }
        let mut did = FeedLoaded::default();
        let mut budget = REVEAL_PAGES;
        'gaps: for (above, _, cursor) in self.store().feed_gaps(hub_id, slug)? {
            let (mut at, mut cursor) = (above, cursor);
            while budget > 0 {
                budget -= 1;
                let (page, op) = self.read_page(&client, hub_id, slug, Some(&cursor), None, "reveal").await?;
                let (put, next) = self.store().put_gap_page(hub_id, slug, at, &page, &me)?;
                self.store().feed_op_done(&op)?;
                did.added += put.added;
                did.were_unread += put.were_unread;
                if here(self)? {
                    break 'gaps;
                }
                match next {
                    Some((a, c)) => (at, cursor) = (a, c),
                    None => break,
                }
            }
        }
        let mut cursor = self.store().feed_window(hub_id, slug, &me)?.and_then(|w| w.edge_cursor);
        while budget > 0 && !here(self)? {
            let Some(c) = cursor.take() else { break };
            budget -= 1;
            let (page, op) = self.read_page(&client, hub_id, slug, Some(&c), None, "reveal").await?;
            let put = self.store().put_older_page(hub_id, slug, &page, &me)?;
            self.store().feed_op_done(&op)?;
            did.added += put.added;
            did.were_unread += put.were_unread;
            cursor = page.before_cursor;
        }
        if here(self)? {
            did.land = Some(id.into());
        }
        self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        Ok(did)
    }

    /// `feedSubscribe` (K47): `subscribe` with `unread_only: false`, `limit`
    /// 32: the newest page up to H, so nothing falls between the window and
    /// the first delivered post; the window's `unread_cursor` stays when the
    /// page ended at its older edge. Then `resolve` for the state and the
    /// start (A4), and, with unread posts behind, the divider's load once: the
    /// newest unread block comes in behind its dashed line. If that second
    /// step fails the subscription stands and the divider is there to tap.
    /// `land` is null: the reader's place stays. A feed that isn't created
    /// yet answers at once and asks the hub nothing (K61).
    pub async fn feed_subscribe(&self, key: &str) -> Result<FeedLoaded> {
        let (hub_id, slug, w) = self.feed_parts(key)?;
        if w.pending_create {
            return Err(Error::Invalid(SUBSCRIBE_FIRST_POST.into()));
        }
        let (url, client, max) = self.feed_client_max(hub_id, slug)?;
        let me = self.me();
        let mut did = FeedLoaded::default();
        {
            let lock = self.paging.lock().unwrap().entry(format!("feed {key}")).or_default().clone();
            let _held = lock.lock().await;
            let fresh = uuid::Uuid::new_v4().simple().to_string();
            let op = self.store().feed_op(hub_id, slug, "subscribe", &format!("newest {PAGE}"), &fresh, &crate::engine::now())?;
            let page = match client.subscribe_feed(me, hub_id, slug, Some(false), Some(PAGE as u32), &op).await? {
                ReadAnswer::Page(p) => p,
                ReadAnswer::Gone => {
                    self.store().feed_op_done(&op)?;
                    self.gone(hub_id, slug)?;
                    self.host.event(crate::engine::Event::FeedGone { key: key.into() });
                    return Err(Error::Refused(GONE_WORDS.into()));
                }
                ReadAnswer::Missing | ReadAnswer::ScopeChanged => {
                    self.store().feed_op_done(&op)?;
                    return Err(Error::Refused(MISSING_WORDS.into()));
                }
            };
            let newest = self.store().put_newest_page(hub_id, slug, &page, &me.address())?;
            if let (Some(c), Some(lo)) = (w.unread_cursor.as_deref(), w.edge_lo) {
                if !newest.restarted {
                    self.store().keep_edge_unread_cursor(hub_id, slug, c, lo)?;
                }
            }
            self.store().feed_op_done(&op)?;
            did.added += newest.put.added;
            did.were_unread += newest.put.were_unread;
            let put = self.read_below(&client, hub_id, slug, &page, newest.below, max).await?;
            did.added += put.added;
            did.were_unread += put.were_unread;
            match client.resolve_feed(me, hub_id, slug).await? {
                Resolved::Found(h) => self.hear_feed_head(&url, hub_id, &h)?,
                Resolved::Gone => {
                    self.gone(hub_id, slug)?;
                    self.host.event(crate::engine::Event::FeedGone { key: key.into() });
                    return Err(Error::Refused(GONE_WORDS.into()));
                }
                Resolved::Missing => return Err(Error::Refused(MISSING_WORDS.into())),
            }
            self.host.event(crate::engine::Event::Feeds);
            self.host.event(crate::engine::Event::Feed { key: key.into(), full: newest.restarted, stale: false });
        }
        let behind = self.store().feed_window(hub_id, slug, &me.address())?.is_some_and(|w| w.unread_behind > 0);
        if behind {
            if let Ok(more) = self.feed_load_unread(key).await {
                did.added += more.added;
                did.were_unread += more.were_unread;
            }
        }
        Ok(did)
    }

    /// `feedRefs`: mention chips resolved in one batch (K18, K19, K23; the
    /// shared fixture's `resolve` rows): `mention_hubs` says which hub is
    /// meant, that hub whether it has the feed. Answers are kept for the
    /// window's life, each with the hubs it was decided for; one that changes
    /// later (a hub connects, the feed goes, the writer joins the hub) emits
    /// `feed_refs`. Never creates a feed or connects to a hub.
    pub async fn feed_refs(&self, refs: &[RefAsk]) -> Result<Vec<FeedRef>> {
        let mut out = Vec::with_capacity(refs.len());
        for ask in refs {
            let hubs = self.ref_hubs(ask, &self.reach()?)?;
            let kept = self.feed_refs.lock().unwrap().get(ask).filter(|(h, _)| *h == hubs).map(|(_, r)| r.clone());
            let mut r = match kept {
                Some(r) => r,
                None => {
                    let r = self.resolve_ref(ask, &hubs).await?;
                    self.feed_refs.lock().unwrap().insert(ask.clone(), (hubs, r.clone()));
                    // decided anew while the hub was asked: the window asks again
                    self.recheck_feed_refs();
                    r
                }
            };
            // my own words for it, never kept: they change with my hubs
            if let Some((hub_id, slug)) = r.key.as_deref().and_then(crate::store::feed_of) {
                r.own_mention = Some(crate::store::feed_mention(hub_id, slug, &names_of(&self.reach()?)));
            }
            out.push(r);
        }
        Ok(out)
    }

    /// The hubs `ask` can mean now, from what this device knows.
    fn ref_hubs(&self, ask: &RefAsk, saved: &[Reach]) -> Result<RefHubs> {
        let Some((part, _)) = parse_feed_mention(&ask.mention) else { return Ok(Err(RefMiss::NoHub)) };
        let mut on = Vec::new();
        let writer = match ask.writer.as_deref() {
            Some(w) if w != self.me().address() => {
                for h in saved {
                    if self.store().hub_lists_contact(&h.url, w)? {
                        on.push(h.url.as_str());
                    }
                }
                Some(&on[..])
            }
            _ => None,
        };
        Ok(mention_hubs(part.as_ref(), ask.via.as_deref(), writer, saved))
    }

    async fn resolve_ref(&self, ask: &RefAsk, hubs: &RefHubs) -> Result<FeedRef> {
        let mention = ask.mention.as_str();
        let none = |status: &str, reason: String| FeedRef { mention: mention.into(), status: status.into(), reason: Some(reason), ..Default::default() };
        let Some((part, slug)) = parse_feed_mention(mention) else {
            return Ok(none("missing", "That isn't a feed mention.".into()));
        };
        let saved = self.reach()?;
        let ids: Vec<&Reach> = match hubs {
            Ok(urls) => urls.iter().filter_map(|u| saved.iter().find(|h| h.url == *u)).collect(),
            Err(RefMiss::NoHub) => return Ok(none("unreachable", "That feed's hub isn't one of yours.".into())),
            Err(RefMiss::Off(hub)) => return Ok(none("unreachable", format!("{hub} is turned off on this device."))),
            Err(RefMiss::Unsure(hub)) => return Ok(none("unsure", format!("{hub} hasn't told Hubchat its short name yet, and it may be the one that is meant."))),
            Err(RefMiss::Ambiguous) => return Ok(none("ambiguous", "More than one of your hubs could be meant.".into())),
            Err(RefMiss::Unproven) => {
                let name = match &part {
                    Some(HubPart::Name(n)) => n.as_str(),
                    _ => "that",
                };
                return Ok(none("unproven", format!("You're on a hub called {name}, but the writer isn't, so this may be a different one.")));
            }
        };
        let (mut found, mut why) = (Vec::new(), None);
        for h in &ids {
            let hub_id = h.hub_id.clone().unwrap_or_default();
            if !h.feeds {
                why.get_or_insert_with(|| format!("{} {NEEDS_FEEDS}.", hub_name(h)));
                continue;
            }
            let Some((url, client, _)) = self.feed_route(&hub_id)? else {
                why.get_or_insert_with(|| format!("{} isn't connected.", hub_name(h)));
                continue;
            };
            let key = crate::store::feed_key(&hub_id, &slug);
            let row = self.feed_row(&hub_id, &slug)?;
            match client.resolve_feed(self.me(), &hub_id, &slug).await {
                Ok(Resolved::Found(head)) => found.push(FeedRef {
                    mention: mention.into(),
                    status: "found".into(),
                    key: Some(key),
                    hub: Some(url),
                    name: head.feed.name.clone(),
                    picture: row.and_then(|r| r.picture),
                    picture_at: head.feed.picture_at.clone(),
                    ..Default::default()
                }),
                Ok(Resolved::Gone) => found.push(FeedRef {
                    mention: mention.into(),
                    status: "gone".into(),
                    key: Some(key),
                    hub: Some(url),
                    name: row.and_then(|r| r.name),
                    reason: Some(GONE_WORDS.into()),
                    ..Default::default()
                }),
                Ok(Resolved::Missing) => {
                    if ids.len() == 1 {
                        return Ok(none("missing", format!("There is no #{slug} on {}.", hub_name(h))));
                    }
                }
                Err(e) => {
                    why.get_or_insert_with(|| e.to_string());
                }
            }
        }
        Ok(match (found.len(), why) {
            (1, _) => found.remove(0),
            (0, Some(why)) => none("unreachable", why),
            (0, None) => none("missing", format!("There is no #{slug} on your hubs.")),
            _ => none("ambiguous", "More than one of your hubs could be meant.".into()),
        })
    }

    /// A hub connected or a feed's state changed: the kept mention answers
    /// that could change are dropped and the window re-asks (`feed_refs`).
    pub(crate) fn forget_feed_refs(&self, gone_key: Option<&str>) {
        let mut refs = self.feed_refs.lock().unwrap();
        let before = refs.len();
        refs.retain(|_, (_, r)| match gone_key {
            Some(k) => r.key.as_deref() != Some(k),
            None => r.status == "found" || r.status == "gone",
        });
        if refs.len() != before {
            drop(refs);
            self.host.event(crate::engine::Event::FeedRefs);
        }
    }

    /// My hubs, their names or who is on them changed: the kept answers that
    /// would name another hub now are dropped and the window re-asks.
    pub(crate) fn recheck_feed_refs(&self) {
        let kept: Vec<(RefAsk, RefHubs)> = self.feed_refs.lock().unwrap().iter().map(|(k, (h, _))| (k.clone(), h.clone())).collect();
        if kept.is_empty() {
            return;
        }
        let Ok(saved) = self.reach() else { return };
        let stale: Vec<RefAsk> = kept.into_iter().filter(|(k, h)| self.ref_hubs(k, &saved).is_ok_and(|now| now != *h)).map(|(k, _)| k).collect();
        if !stale.is_empty() {
            let mut refs = self.feed_refs.lock().unwrap();
            stale.iter().for_each(|k| drop(refs.remove(k)));
            drop(refs);
            self.host.event(crate::engine::Event::FeedRefs);
        }
    }

    /// `findFeeds` (`@feed:` and `#`, K36): the feeds of the list whose slug
    /// or display name starts with `q` first, then the other feeds on the
    /// hubs (the hub's `list` with `q`, K12, one page each), each hub's in slug
    /// order. A hub counts once however many saved URLs reach it. Hits come
    /// only from hubs that answered now; the others are in `unavailable` with
    /// why. Nothing is listed or stored.
    pub async fn find_feeds(&self, q: &str) -> Result<FeedSearch> {
        let q = q.trim().trim_start_matches('#').to_lowercase();
        let me = self.me();
        let rows = self.feeds()?;
        let saved = self.reach()?;
        let ids = names_of(&saved);
        let mut done = std::collections::BTreeSet::new();
        let (mut yours, mut others, mut unavailable) = (Vec::new(), Vec::new(), Vec::new());
        for h in &saved {
            let Some(hub_id) = h.hub_id.clone().filter(|_| h.enabled) else { continue };
            if !done.insert(hub_id.clone()) {
                continue;
            }
            if !h.feeds {
                unavailable.push(FeedUnavailable { hub: h.url.clone(), reason: format!("{} {NEEDS_FEEDS}.", hub_name(h)) });
                continue;
            }
            let Some((url, client, _)) = self.feed_route(&hub_id)? else {
                unavailable.push(FeedUnavailable { hub: h.url.clone(), reason: format!("{} isn't connected.", hub_name(h)) });
                continue;
            };
            let page = match client.list_feeds(me, &hub_id, &q, false, None, Some(SEARCH_PAGE)).await {
                Ok(p) => p,
                Err(e) => {
                    unavailable.push(FeedUnavailable { hub: url, reason: e.to_string() });
                    continue;
                }
            };
            for f in page.items {
                let key = crate::store::feed_key(&hub_id, &f.id);
                let row = rows.iter().find(|r| r.key == key);
                let state = match (row, &f.state) {
                    (Some(r), _) => r.state.clone(),
                    (None, Some(s)) if s.mode == "subscribe" => "subscribed".into(),
                    _ => "inspecting".into(),
                };
                let hit = FeedHit {
                    mention: row.map(|r| r.mention.clone()).unwrap_or_else(|| crate::store::feed_mention(&hub_id, &f.id, &ids)),
                    picture: row.and_then(|r| r.picture.clone()),
                    picture_at: f.picture_at.clone(),
                    hub: url.clone(),
                    hub_id: hub_id.clone(),
                    slug: f.id,
                    name: f.name,
                    listed: row.is_some(),
                    state,
                    key,
                };
                if hit.listed { yours.push(hit) } else { others.push(hit) }
            }
        }
        yours.extend(others);
        Ok(FeedSearch { hits: yours, unavailable })
    }

    /// `feedSubscribers`: the info panel's subscribers, a page at a time
    /// (`after`: the last page's `next`), as the hub shows them to this
    /// reader. A changed roster (409) is refused with the window's words, so
    /// the panel starts again from the first page.
    pub async fn feed_subscribers(&self, key: &str, after: Option<&str>) -> Result<FeedSubscribers> {
        let (hub_id, slug, w) = self.feed_parts(key)?;
        if w.pending_create {
            return Ok(FeedSubscribers::default());
        }
        let client = self.feed_client(hub_id, slug)?;
        match client.feed_subscribers(self.me(), hub_id, slug, after, None).await? {
            SubscribersAnswer::Page(p) => Ok(FeedSubscribers {
                rows: p.items.into_iter().map(|s| FeedSubscriberRow { address: s.from, author_ref: s.author_ref }).collect(),
                count: p.count,
                next: p.next,
            }),
            SubscribersAnswer::Restart => Err(Error::Refused(SCOPE_WORDS.into())),
            SubscribersAnswer::Missing => Err(Error::Refused(MISSING_WORDS.into())),
            SubscribersAnswer::Gone => {
                self.gone(hub_id, slug)?;
                self.host.event(crate::engine::Event::FeedGone { key: key.into() });
                Err(Error::Refused(GONE_WORDS.into()))
            }
        }
    }

    /// `feedFiles`: this device's stored posts with files, newest first; no
    /// hub call, marks nothing (`before`: the last page's `next`).
    pub fn feed_files(&self, key: &str, before: Option<&str>) -> Result<FeedFilesPage> {
        let Some((hub_id, slug)) = crate::store::feed_of(key) else {
            return Err(Error::Invalid(format!("not a feed key: {key}")));
        };
        let before = match before {
            Some(b) => Some(b.parse::<i64>().map_err(|_| Error::Invalid(format!("hc_feed_files: `before` is not a page cursor: {b}")))?),
            None => None,
        };
        let (posts, next) = self.store().feed_files_page(hub_id, slug, &self.me().address(), before)?;
        Ok(FeedFilesPage { posts, next })
    }

    /// `feedUnsubscribe`: the feed stays in the list, inspected (`state`
    /// `mode: off`, K28). Delivery's cursor goes with the subscription (K4).
    pub async fn feed_unsubscribe(&self, key: &str) -> Result<()> {
        let (hub_id, slug, w) = self.feed_parts(key)?;
        if !w.subscribed {
            return Ok(());
        }
        let client = self.feed_client(hub_id, slug)?;
        let end = self.put_feed_state(&client, hub_id, slug, "unsubscribe", true, None, None, w.rev).await?;
        self.state_end(hub_id, slug, end)?;
        self.host.event(crate::engine::Event::Feeds);
        self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        Ok(())
    }

    /// `feedSetReferencesOnly` (5b, data model rev 7): only mentions and
    /// replies notify, or every post again.
    /// Never sent to a hub without `feed_references` (the row's reason); a
    /// choice that is already the row's sends nothing (K49). A 422 because
    /// the account went off meanwhile: the head is kept first (the row turns
    /// inspected, K54 closes what showed), then the sentence.
    pub async fn feed_set_references_only(&self, key: &str, on: bool) -> Result<()> {
        let (hub_id, slug, w) = self.feed_parts(key)?;
        let Some(row) = self.feed_row(hub_id, slug)? else {
            return Err(Error::Refused(NOT_ON_HUBS.into()));
        };
        if let Some(why) = row.references_unavailable {
            return Err(Error::Refused(why));
        }
        if !w.subscribed {
            return Err(Error::Refused(SUBSCRIBE_FIRST_WORDS.into()));
        }
        if row.references_only == on {
            return Ok(());
        }
        let client = self.feed_client(hub_id, slug)?;
        let end = self.put_feed_state(&client, hub_id, slug, "references", false, None, Some(on), w.rev).await?;
        if end == StateEnd::NotSubscribed {
            if let (Resolved::Found(h), Some((url, _, _))) = (client.resolve_feed(self.me(), hub_id, slug).await?, self.feed_route(hub_id)?) {
                self.hear_feed_head(&url, hub_id, &h)?;
                self.host.event(crate::engine::Event::Feeds);
            }
        }
        self.state_end(hub_id, slug, end)?;
        self.host.event(crate::engine::Event::Feeds);
        self.host.event(crate::engine::Event::Feed { key: key.into(), full: false, stale: false });
        Ok(())
    }

    /// `feedRemoveFromList`: out of the list on all the account's devices
    /// (`listed: false`, K28; with `mode: off` while subscribed, which the
    /// window asked about first). The cache stays for the row's next open.
    /// A feed the operator removed, or that its hub doesn't have (404), has
    /// no list entry to change there: its row and cache go here (lead review
    /// me62d37abb86f), a removed one without asking the hub.
    pub async fn feed_remove_from_list(&self, key: &str) -> Result<()> {
        let Some((hub_id, slug)) = crate::store::feed_of(key) else {
            return Err(Error::Invalid(format!("not a feed key: {key}")));
        };
        let Some(w) = self.store().feed_window(hub_id, slug, &self.me().address())? else {
            return Ok(());
        };
        if w.pending_create && !w.gone {
            return Ok(());
        }
        // an owed `list` would put it back on connect
        self.store().drop_owed_list(hub_id, slug)?;
        let end = if w.gone {
            StateEnd::Gone
        } else {
            let client = self.feed_client(hub_id, slug)?;
            self.put_feed_state(&client, hub_id, slug, "unlist", w.subscribed, Some(false), None, w.rev).await?
        };
        if end != StateEnd::Changed {
            self.store().forget_feed(hub_id, slug)?;
            // a receipt's own change said it in put_feed_state
            self.subscription_ended(hub_id, slug, w.subscribed);
        }
        self.host.event(crate::engine::Event::Feeds);
        Ok(())
    }
}

/// K48: resolve says the account is subscribed at the `rev` this device
/// held before hearing it (lead m6a5af2162917); anything else means the state
/// moved, and no edge subscribe goes until the next open.
fn still_subscribed(h: &crate::hub_feeds::FeedHead, held: Option<&str>) -> bool {
    h.feed.state.as_ref().is_some_and(|s| s.mode == "subscribe" && Some(s.rev.as_str()) == held)
}

/// The stored arguments of a `state` request (its retry key is reused only
/// for the same ones): `[off ]listed|unlisted|[ references| everything] <if_rev>`
/// (the choice of 5b only when the call gives it, so earlier keys read the same).
fn state_args(off: bool, listed: Option<bool>, refs: Option<bool>, rev: &str) -> String {
    let choice = match refs { Some(true) => " references", Some(false) => " everything", None => "" };
    format!("{}{}{choice} {rev}", if off { "off " } else { "" }, match listed { Some(true) => "listed", Some(false) => "unlisted", None => "" })
}

/// How a `state` change ended: applied, or there is no feed to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateEnd {
    Changed,
    Missing,
    Gone,
    /// 5b: the hub took no choice because the account isn't subscribed (422).
    NotSubscribed,
}

/// A page the window loads (design 5.3: 32 posts).
const PAGE: usize = 32;
/// The most a jump loads in one press (design 5.3: 256 posts).
const JUMP: usize = 256;
/// The most reads one jump makes (a page can be short: the hub's size bound).
const JUMP_PAGES: usize = 16;
/// The most reads one "Show" of a skipped stretch makes; the line moves down with the rest.
const FILL_PAGES: usize = 8;
/// The most reads one `feedReveal` makes looking for a quoted post.
const REVEAL_PAGES: usize = 8;

/// The top of the unread block a jump is loading, walking down from the
/// newest post it loaded: the oldest unread post reached before a read one
/// (own posts don't break a block), and whether a read one was reached.
fn block_top(loaded: &mut [(u64, String, Option<bool>, bool)]) -> (Option<String>, bool) {
    loaded.sort_by(|a, b| b.0.cmp(&a.0));
    let mut land = None;
    for (_, id, read, own) in loaded.iter() {
        if *own {
            continue;
        }
        if *read == Some(false) {
            land = Some(id.clone());
        } else {
            return (land, true);
        }
    }
    (land, false)
}

/// A mention resolved for a chip (api.ts `FeedRef`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedRef {
    pub mention: String,
    /// found | missing | gone | unreachable | ambiguous | unproven (its writer isn't on my hub of that name)
    /// | unsure (a hub of mine never told its name)
    pub status: String,
    pub key: Option<String>,
    pub hub: Option<String>,
    pub name: Option<String>,
    pub picture: Option<crate::pictures::PictureMeta>,
    /// K68: when the feed's picture last changed, the resolved head's word
    /// (null when the hub names none; for a found feed only). `picture` stays
    /// the list's row's.
    pub picture_at: Option<String>,
    pub reason: Option<String>,
    /// The same feed as I would write it (K18): what Copy mention copies. Set when found or gone.
    pub own_mention: Option<String>,
}

/// A mention to resolve (api.ts `feedRefs`): the hub URL that carried the
/// text, and who wrote it (none: me).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Deserialize)]
pub struct RefAsk {
    pub mention: String,
    #[serde(default)]
    pub via: Option<String>,
    #[serde(default)]
    pub writer: Option<String>,
}

/// Why a mention names none of my hubs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RefMiss {
    NoHub,
    /// Mine, but turned off on this device (its name).
    Off(String),
    Ambiguous,
    /// I have a hub with this name, but the writer isn't known there: it may be another one.
    Unproven,
    /// A hub of mine (its name for people) never told its short name, and may be the one meant.
    Unsure(String),
}

/// The saved URLs of the hubs a mention can mean, one per hub (more than one only for a bare mention).
pub(crate) type RefHubs = std::result::Result<Vec<String>, RefMiss>;

fn names_of(saved: &[Reach]) -> Vec<(String, crate::hub_names::HubNames)> {
    saved.iter().map(|h| (h.hub_id.clone().unwrap_or_default(), h.names.clone())).collect()
}

/// `@feed:` then an optional hub part (hub_names.rs) and `/`, then a slug
/// (K18; the shared fixture's `parse` rows): the hub part and the slug, or
/// None when the whole string isn't one mention.
pub(crate) fn parse_feed_mention(s: &str) -> Option<(Option<HubPart>, String)> {
    let rest = s.strip_prefix("@feed:")?;
    let (part, slug) = match rest.split_once('/') {
        Some((p, slug)) => (Some(HubPart::parse(p)?), slug),
        None => (None, rest),
    };
    crate::chat::valid_thread(slug).then(|| (part, slug.to_owned()))
}

/// The reader's hubs a mention may name (K18; the shared fixture's `resolve`
/// rows), each hub once whatever number of saved URLs it has.
/// - With id digits, my enabled hub whose id starts with them.
/// - A bare one: the hub that carried the text (`via`, a saved URL), else
///   every enabled hub (whichever has the feed is meant).
/// - A short name alone: my hub that has or once had it, as long as every
///   hub of mine has told its names (they are kept while it is away). In someone else's
///   text (`writer`: the saved URLs whose hub lists the writer) only a hub
///   the writer is on counts, and the one that carried the text: another hub
///   may have the same name; there a hub that never told its names matters
///   only if the writer is on no hub known to have this one (on both, they
///   would have added digits). Hubs turned off here count too, so that no
///   other hub is taken for one of them.
pub(crate) fn mention_hubs(part: Option<&HubPart>, via: Option<&str>, writer: Option<&[&str]>, saved: &[Reach]) -> RefHubs {
    let id = |h: &Reach| h.hub_id.as_deref().map(crate::hub_names::id_digits);
    let once = |fits: &dyn Fn(&Reach) -> bool| {
        let (mut ids, mut out) = (Vec::new(), Vec::new());
        for h in saved.iter().filter(|h| fits(h)) {
            if let Some(i) = id(h).filter(|i| !ids.contains(i)) {
                ids.push(i);
                out.push(h);
            }
        }
        out
    };
    let urls = |hubs: Vec<&Reach>| hubs.into_iter().map(|h| h.url.clone()).collect::<Vec<_>>();
    match part {
        None => match urls(once(&|h| h.enabled && via.is_none_or(|v| h.url == v))) {
            none if none.is_empty() => Err(RefMiss::NoHub),
            some => Ok(some),
        },
        Some(HubPart::Id(digits)) => match &once(&|h| h.enabled && id(h).is_some_and(|i| i.starts_with(digits.as_str())))[..] {
            [] => Err(RefMiss::NoHub),
            [one] => Ok(vec![one.url.clone()]),
            _ => Err(RefMiss::Ambiguous),
        },
        Some(HubPart::Name(name)) => {
            let named = once(&|h| h.names.has(name));
            // one hub saved under two addresses and told through one has told
            let untold = |h: &Reach| h.names.unknown && !saved.iter().any(|o| !o.names.unknown && o.hub_id.is_some() && id(o) == id(h));
            // one that never answered has no name for people either
            let told_by = |h: &Reach| if h.name.is_empty() { h.url.trim_end_matches('/').to_owned() } else { h.name.clone() };
            let there: Vec<&Reach> = match writer {
                None if named.len() < 2 => match saved.iter().find(|h| untold(h)) {
                    Some(h) => return Err(RefMiss::Unsure(told_by(h))),
                    None => named,
                },
                None => named,
                Some(on) => {
                    let is_on = |h: &Reach| via == Some(h.url.as_str()) || on.contains(&h.url.as_str());
                    let there: Vec<&Reach> = named.iter().copied().filter(|n| saved.iter().any(|h| id(h) == id(n) && is_on(h))).collect();
                    if there.is_empty() {
                        return Err(match saved.iter().find(|h| untold(h) && is_on(h)) {
                            Some(h) => RefMiss::Unsure(told_by(h)),
                            None if named.is_empty() => RefMiss::NoHub,
                            None => RefMiss::Unproven,
                        });
                    }
                    there
                }
            };
            match there[..] {
                [] => Err(RefMiss::NoHub),
                [one] => match saved.iter().find(|h| h.enabled && id(h) == id(one)) {
                    Some(h) => Ok(vec![h.url.clone()]),
                    None => Err(RefMiss::Off(hub_name(one))),
                },
                _ => Err(RefMiss::Ambiguous),
            }
        }
    }
}

/// A feed `findFeeds` found (api.ts `FeedHit`): always usable, since it
/// comes from a hub that answered just now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedHit {
    pub key: String,
    pub hub: String,
    pub hub_id: String,
    pub slug: String,
    pub name: Option<String>,
    pub picture: Option<crate::pictures::PictureMeta>,
    /// K68: when the feed's picture last changed, the hub's list answer's
    /// word (null when it names none), listed or not.
    pub picture_at: Option<String>,
    pub listed: bool,
    pub state: String,
    pub mention: String,
}

/// A hub `findFeeds` couldn't ask, and why (api.ts `FeedSearch.unavailable`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedUnavailable {
    pub hub: String,
    pub reason: String,
}

/// What `findFeeds` answers (api.ts `FeedSearch`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedSearch {
    pub hits: Vec<FeedHit>,
    pub unavailable: Vec<FeedUnavailable>,
}

/// How many feeds one hub's search answers with.
const SEARCH_PAGE: u32 = 50;

/// One row of the info panel's subscribers (api.ts `FeedSubscriber`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedSubscriberRow {
    pub address: String,
    pub author_ref: String,
}

/// A page of subscribers (api.ts `FeedSubscribers`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedSubscribers {
    pub rows: Vec<FeedSubscriberRow>,
    pub count: u64,
    pub next: Option<String>,
}

/// A page of the info panel's files (api.ts `FeedFilesPage`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedFilesPage {
    pub posts: Vec<crate::store::FeedPost>,
    pub next: Option<String>,
}

/// What one load did (api.ts `FeedLoaded`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedLoaded {
    pub added: u64,
    pub were_unread: u64,
    pub land: Option<String>,
}

/// What a feed's window shows (api.ts `FeedTimeline`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedTimeline {
    pub key: String,
    pub posts: Vec<crate::store::FeedPost>,
    pub older: u64,
    pub unread_behind: u64,
    pub unread_skips: bool,
    pub loading: bool,
    pub error: Option<String>,
}

/// A feed window's load in flight and its last failure (memory only).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedLoad {
    pub loading: bool,
    pub error: Option<String>,
}

/// The window's words (the mock's, src/lib/mockFeeds.ts).
const NOT_ON_HUBS: &str = "This feed isn't on any of your hubs.";
/// 5b (data model rev 7): the choice on a feed this device holds as not subscribed.
const SUBSCRIBE_FIRST_WORDS: &str = "Subscribe to this feed first.";
/// 5b (data model rev 7): the hub took no choice because the account went off meanwhile.
const NOT_SUBSCRIBED_WORDS: &str = "You're not subscribed to this feed any more.";
const GONE_WORDS: &str = "This feed was removed by the hub's operator.";
/// K61: Subscribe on a feed that isn't created yet (the view's button says the same).
const SUBSCRIBE_FIRST_POST: &str = "Send the first post to create this feed, then subscribe.";
/// A feed this device has a row for that its hub doesn't have (404).
pub(crate) const MISSING_WORDS: &str = "This feed isn't on its hub.";
/// A read cursor whose scope changed (409, A3): the next load starts from the newest page.
const SCOPE_WORDS: &str = "What you can see in this feed changed. Try again.";

/// What `openFeed` and `resolveFeed` found (api.ts `FeedOpened`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum FeedOpened {
    Opened { feed: Box<Feed> },
    Missing,
    /// Removed by the hub's operator; the slug stays reserved.
    Gone,
    Unavailable { reason: String },
}

/// Where a feed call goes.
enum Target {
    Route { url: String, client: crate::HubClient, hub_id: String },
    Unavailable(String),
}

const NOT_YOURS: &str = "That hub isn't one of yours.";
const LINK_NOT_CONNECTED: &str = "That feed's hub isn't connected on this device.";
/// `create` with a hub id (model rev 5).
pub const LINK_CANT_CREATE: &str = "A feed link can't create a feed.";
/// What the core says of a slug that isn't one (A1).
pub const SLUG_WORDS: &str = "A feed's name is lowercase letters and digits in groups joined by single hyphens, up to 64.";
/// What the core says of a create step's Name the hub would refuse (design
/// 4.1; the words of the write path's `feedSetName`).
pub const NAME_WORDS: &str = "A feed's name is one line of up to 48 characters.";

fn check_slug(slug: &str) -> Result<()> {
    if crate::chat::valid_thread(slug) {
        Ok(())
    } else {
        Err(Error::Refused(SLUG_WORDS.into()))
    }
}

/// The create step's Name as it goes with the first post: trimmed; empty or
/// the slug itself is no name (model rev 4); over 48 characters or more than
/// one line is refused, so a name the hub would reject never waits in a
/// pending feed (lead m08be39f6a18d).
fn create_name<'a>(name: Option<&'a str>, slug: &str) -> Result<Option<&'a str>> {
    let Some(n) = name.map(str::trim).filter(|n| !n.is_empty() && *n != slug) else {
        return Ok(None);
    };
    if n.chars().count() > 48 || n.chars().any(char::is_control) {
        return Err(Error::Refused(NAME_WORDS.into()));
    }
    Ok(Some(n))
}

fn hub_name(h: &Reach) -> String {
    if h.name.is_empty() { "This hub".to_owned() } else { h.name.clone() }
}

/// `Feed.hub` is the URL the row routes through now (the stored `feeds.hub`
/// stays the URL it was last heard through), and why its controls are off.
fn reached(f: &mut Feed, saved: &[Reach]) {
    let (url, why) = row_reach(&f.hub_id, &f.hub, saved);
    f.hub = url;
    if !f.gone {
        f.unavailable = why;
    }
    // 5b: the choice needs `feed_references` on the URL the row goes through;
    // while the controls are off, that reason shows instead
    f.references_unavailable = match &f.unavailable {
        Some(why) => Some(why.clone()),
        None => saved.iter().find(|h| h.url == f.hub).filter(|h| !h.references).map(|h| format!("{} {NEEDS_REFERENCES}.", hub_name(h))),
    };
}

/// One saved URL as the feed list sees it: its name, whether it is turned on
/// here, the hub id its last /healthz reported and whether that had `feeds`.
#[derive(Debug, Clone)]
pub(crate) struct Reach {
    pub url: String,
    pub name: String,
    pub enabled: bool,
    pub hub_id: Option<String>,
    /// The short names it announced.
    pub names: crate::hub_names::HubNames,
    pub feeds: bool,
    /// Its last /healthz listed `feed_references` (5b).
    pub references: bool,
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
        Reach { url: url.into(), name: format!("hub {url}"), enabled, hub_id: hub_id.map(Into::into), names: Default::default(), feeds, references: false }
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

/// `openFeed` and `resolveFeed` against a mock hub (model rev 4 and 5; K19,
/// K20, K28; lead m08be39f6a18d).
#[cfg(test)]
mod open_tests {
    use super::*;
    use crate::engine::{Event, HubState};
    use crate::HubClient;
    use serde_json::json;

    const ID: &str = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";

    struct StubHost;
    impl crate::engine::Host for StubHost {
        fn event(&self, _: Event) {}
        fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
            Err(std::io::ErrorKind::NotFound.into())
        }
        fn download_dir(&self) -> std::path::PathBuf {
            std::path::PathBuf::new()
        }
    }

    fn test_engine() -> std::sync::Arc<Engine> {
        let s = std::sync::Arc::new(crate::store::Store::open_in_memory().unwrap());
        let me = crate::Identity::generate("feeds-open-test").unwrap();
        s.set_meta("identity.address", &me.address()).unwrap();
        Engine::new(s, me, crate::hub::Profile { kind: "person".into(), ..Default::default() }, std::sync::Arc::new(StubHost))
    }

    /// A saved hub with `feeds` that reported `ID`, connected when `connected`.
    fn attach_hub(e: &Engine, url: &str, connected: bool) {
        let stop = crate::hub::CancelFlag::default();
        let client = HubClient::new(crate::HubAddress::parse(url).unwrap()).bind_stop(stop.clone());
        e.store.add_hub(url, "Office").unwrap();
        e.store.set_hub_feeds(url, Some(ID), true, Some(256)).unwrap();
        e.hubs.lock().unwrap().insert(
            url.to_string(),
            crate::engine::HubRuntime {
                client,
                stop,
                read_grant: None,
                retry_now: std::sync::Arc::new(tokio::sync::Notify::new()),
                kick: std::sync::Arc::new(tokio::sync::Notify::new()),
                fill: std::sync::Arc::new(tokio::sync::Notify::new()),
                status: crate::engine::HubStatus { hub_id: None, slug: None, max_feed_history: None,
                    url: url.to_string(),
                    name: "Office".into(),
                    state: if connected { HubState::Connected } else { HubState::Connecting },
                    error: None,
                    retry_at_ms: None,
                    max_attachment_bytes: 1_000_000,
                    features: vec!["feeds".into()],
                    version: None,
                    answered_ms: None,
                    waiting_since_ms: None,
                    translation: None,
                    clock_offset_ms: None,
                    supports_reactions_cached: false,
                    secure: false,
                    has_token: false,
                    token_hint: None,
                    token_error: None,
                },
            },
        );
    }

    /// One request as the mock hub saw it: its request line, its headers (lower case) and its JSON body.
    #[derive(Debug)]
    struct Seen {
        line: String,
        headers: String,
        body: serde_json::Value,
    }

    /// A hub that answers each connection with the next (status, JSON).
    async fn mock_hub(answers: Vec<(u16, serde_json::Value)>) -> (String, tokio::task::JoinHandle<Vec<Seen>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let mut seen = Vec::new();
            for (status, ans) in answers {
                let (mut sock, _) = tokio::time::timeout(std::time::Duration::from_secs(5), l.accept()).await.unwrap().unwrap();
                let mut bytes = Vec::new();
                let mut buf = [0u8; 8192];
                let split = loop {
                    let n = sock.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&bytes[..split]).to_ascii_lowercase();
                let len = headers.lines().find_map(|l| l.strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                while bytes.len() < split + len {
                    let n = sock.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                }
                let body = if len > 0 { serde_json::from_slice(&bytes[split..split + len]).unwrap() } else { serde_json::Value::Null };
                let line = String::from_utf8_lossy(&bytes[..split]).lines().next().unwrap().to_owned();
                seen.push(Seen { line, headers, body });
                let data = ans.to_string();
                sock.write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", data.len(), data).as_bytes())
                    .await
                    .unwrap();
            }
            seen
        });
        (url, handle)
    }

    fn head(listed: bool, mode: &str, rev: &str, head: &str) -> serde_json::Value {
        json!({ "feed": { "id": "build", "name": "Build updates", "name_at": "2026-12-17T11:00:00Z", "name_by": "team.123abc", "picture_at": null,
                          "state": { "mode": mode, "listed": listed, "rev": rev, "read_rev": "0", "last_inspected_at": null, "last_seen_post": null } },
                "head": head, "changes": "M1", "now": "2026-12-17T11:15:00Z" })
    }

    fn opened(o: FeedOpened) -> Feed {
        match o {
            FeedOpened::Opened { feed } => *feed,
            other => panic!("not opened: {other:?}"),
        }
    }

    #[tokio::test]
    async fn opening_a_feed_lists_it_inspected_through_state_with_its_rev_and_a_stored_key() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(false, "off", "0", "10")),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let f = opened(e.open_feed(&url, "build", false, None).await.unwrap());
        assert_eq!((f.key.as_str(), f.state.as_str(), f.listed, f.name.as_deref(), f.empty), (format!("#{ID}/build").as_str(), "inspecting", true, Some("Build updates"), false));
        assert_eq!(e.feeds().unwrap().len(), 1, "it joins the list");
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with(&format!("GET /api/feeds/resolve?hub_id={ID}&feed_id=build ")), "{}", seen[0].line);
        assert!(seen[0].headers.contains("x-org-auth:"));
        assert!(seen[1].line.starts_with("POST /api/feeds/state "), "{}", seen[1].line);
        let b = &seen[1].body;
        assert_eq!((b["hub_id"].as_str(), b["feed_id"].as_str(), b["if_rev"].as_str(), b["listed"].as_bool(), b.get("mode")), (Some(ID), Some("build"), Some("0"), Some(true), None));
        assert!(b["op"].as_str().is_some_and(|op| !op.is_empty() && op.len() <= 64));
        assert_eq!(e.store.feed_ops_held().unwrap(), 0, "the answer came: its key goes");
        e.shutdown();
    }

    #[tokio::test]
    async fn an_already_listed_feed_opens_without_a_state_call_and_a_head_of_0_is_empty() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(200, head(true, "off", "3", "0"))]).await;
        attach_hub(&e, &url, true);
        let f = opened(e.open_feed(&url, "build", false, None).await.unwrap());
        assert!(f.empty && f.last.is_none());
        assert_eq!(hub.await.unwrap().len(), 1);
        e.shutdown();
    }

    #[tokio::test]
    async fn a_stale_rev_is_tried_once_more_at_the_hubs_rev() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(false, "off", "2", "10")),
            (409, json!({ "code": "feed_conflict", "reason": "revision", "rev": "3", "detail": "the feed state changed" })),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "4", "duplicate": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        assert!(opened(e.open_feed(&url, "build", false, None).await.unwrap()).listed);
        let seen = hub.await.unwrap();
        assert_eq!((seen[1].body["if_rev"].as_str(), seen[2].body["if_rev"].as_str()), (Some("2"), Some("3")));
        assert_ne!(seen[1].body["op"], seen[2].body["op"], "another revision is another request");
        e.shutdown();
    }

    #[tokio::test]
    async fn a_lost_state_answer_keeps_its_key_and_the_next_open_sends_the_same_one() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(false, "off", "0", "10")),
            (503, json!({ "code": "hub_busy", "detail": "busy" })),
            (200, head(false, "off", "0", "10")),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": true })),
        ])
        .await;
        attach_hub(&e, &url, true);
        assert!(e.open_feed(&url, "build", false, None).await.is_err());
        assert!(opened(e.open_feed(&url, "build", false, None).await.unwrap()).listed);
        let seen = hub.await.unwrap();
        assert_eq!(seen[1].body["op"], seen[3].body["op"], "the retry is the same request (A1)");
        e.shutdown();
    }

    #[tokio::test]
    async fn a_missing_slug_opens_pending_only_with_create_and_keeps_the_name() {
        let e = test_engine();
        let missing = || (404, json!({ "code": "feed_missing", "detail": "no such feed" }));
        let (url, hub) = mock_hub(vec![missing(), missing(), missing()]).await;
        attach_hub(&e, &url, true);
        assert_eq!(e.open_feed(&url, "shop-app", false, None).await.unwrap(), FeedOpened::Missing);
        let f = opened(e.open_feed(&url, "shop-app", true, Some("  Shop app  ")).await.unwrap());
        assert_eq!((f.pending_create, f.name.as_deref(), f.listed), (true, Some("Shop app"), false));
        let f = opened(e.open_feed(&url, "shop-app", true, Some("shop-app")).await.unwrap());
        assert_eq!(f.name, None, "the slug itself is no name");
        assert!(e.feeds().unwrap().is_empty(), "a pending feed has a row only while its window is open (K20)");
        assert_eq!(hub.await.unwrap().iter().filter(|s| s.line.starts_with("POST")).count(), 0, "nothing goes to the hub before the first post");
        e.shutdown();
    }

    #[tokio::test]
    async fn a_name_the_hub_would_refuse_and_a_link_that_would_create_are_refused_before_asking() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![]).await;
        attach_hub(&e, &url, true);
        let long = "x".repeat(49);
        for bad in [long.as_str(), "two\nlines"] {
            let err = e.open_feed(&url, "shop-app", true, Some(bad)).await.unwrap_err();
            assert_eq!(err.to_string(), NAME_WORDS, "{bad:?}");
        }
        assert_eq!(e.open_feed(ID, "shop-app", true, None).await.unwrap_err().to_string(), LINK_CANT_CREATE);
        assert_eq!(e.open_feed(&url, "Shop", false, None).await.unwrap_err().to_string(), SLUG_WORDS);
        assert!(hub.await.unwrap().is_empty());
        e.shutdown();
    }

    #[tokio::test]
    async fn a_link_by_hub_id_goes_through_the_route_and_never_connects() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(410, json!({ "code": "feed_gone", "detail": "removed" }))]).await;
        attach_hub(&e, "http://127.0.0.1:9", false);
        attach_hub(&e, &url, true);
        assert_eq!(e.open_feed(ID, "build", false, None).await.unwrap(), FeedOpened::Gone);
        assert_eq!(hub.await.unwrap().len(), 1, "through the connected URL of that hub");
        let e = test_engine();
        attach_hub(&e, "http://127.0.0.1:9", false);
        assert_eq!(e.open_feed(ID, "build", false, None).await.unwrap(), FeedOpened::Unavailable { reason: LINK_NOT_CONNECTED.into() });
        assert_eq!(
            e.open_feed("96f6f426-0000-4d5e-9f00-7a1b2c3d4e5f", "build", false, None).await.unwrap(),
            FeedOpened::Unavailable { reason: LINK_NOT_CONNECTED.into() }
        );
        assert_eq!(e.open_feed("http://unknown.invalid:7370", "build", false, None).await.unwrap(), FeedOpened::Unavailable { reason: NOT_YOURS.into() });
        e.shutdown();
    }

    #[tokio::test]
    async fn resolving_shows_a_feed_without_listing_it() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(200, head(false, "off", "0", "4"))]).await;
        attach_hub(&e, &url, true);
        let f = opened(e.resolve_feed(&url, "build").await.unwrap());
        assert!(!f.listed && !f.pending_create);
        assert!(e.feeds().unwrap().is_empty());
        assert_eq!(hub.await.unwrap().len(), 1, "no state call");
        e.shutdown();
    }

    #[tokio::test]
    async fn the_bridge_answers_open_and_resolve_in_the_windows_shape() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(404, json!({ "code": "feed_missing", "detail": "x" }))]).await;
        attach_hub(&e, &url, true);
        assert_eq!(e.feed_call("hc_resolve_feed", &json!({ "hub": url, "slug": "build" })).await.unwrap(), json!({ "result": "missing" }));
        hub.await.unwrap();
        let v = e.feed_call("hc_open_feed", &json!({ "hub": ID, "slug": "build", "create": false, "name": null })).await;
        assert!(v.is_err(), "the mock hub is gone; an id routes to it and fails as a hub error");
        e.shutdown();
    }

    // ---- feedTimeline and feedOpen (K35: the reader is looking now; design 4.2: a read only for a page shown)

    fn page_post(seq: u64, read: bool) -> serde_json::Value {
        json!({ "id": format!("p{seq}"), "feed_id": "build", "seq": seq.to_string(), "from": "team.123abc", "author_ref": "u2",
                "at": format!("2026-12-17T11:{:02}:00Z", seq % 60), "body": format!("post {seq}"), "reply_to": null, "files": [], "reactions": [], "read": read })
    }

    fn visit(last_seen: &str) -> serde_json::Value {
        json!({ "feed_id": "build", "read_rev": "10", "last_inspected_at": "2026-12-17T11:20:00Z", "last_seen_post": last_seen, "duplicate": false })
    }

    /// The feed in this device's list, inspected, with nothing cached.
    fn listed(e: &Engine, url: &str) -> String {
        let f: crate::hub_feeds::HubFeed = serde_json::from_value(head(true, "off", "1", "0")["feed"].clone()).unwrap();
        e.store.hear_feed(url, ID, &f).unwrap();
        format!("#{ID}/build")
    }

    fn cache(e: &Engine, posts: &[serde_json::Value]) {
        let posts: Vec<crate::hub_feeds::HubFeedPost> = posts.iter().map(|p| serde_json::from_value(p.clone()).unwrap()).collect();
        e.store.put_posts(ID, "build", &posts, crate::store::Came::Read, &e.me().address()).unwrap();
    }

    #[tokio::test]
    async fn opening_an_inspected_feed_reads_the_newest_page_then_records_the_visit() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(true, "off", "1", "3")),
            (200, json!({ "posts": [page_post(1, true), page_post(2, false), page_post(3, false)], "more": 0, "more_unread": 0 })),
            (200, visit("p3")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.feed_refresh(ID, "build").await.unwrap();
        let seen = hub.await.unwrap();
        assert!(seen[1].line.starts_with("POST /api/feeds/read "), "{}", seen[1].line);
        assert_eq!(seen[1].body, json!({ "hub_id": ID, "feed_id": "build" }), "the newest page: no cursor, the hub's own limit");
        assert!(seen[1].headers.contains("idempotency-key:"), "read takes its retry key in the header (A1)");
        assert!(seen[2].line.starts_with("POST /api/feeds/mark_read "), "{}", seen[2].line);
        let b = &seen[2].body;
        assert_eq!((b["inspected"].as_bool(), b.get("ids"), b.get("through")), (Some(true), None, None), "the visit alone (K35)");
        assert!(b["op"].as_str().is_some_and(|op| !op.is_empty() && op.len() <= 64));
        let t = e.feed_timeline(&key).unwrap();
        let shown: Vec<(&str, bool, bool)> = t.posts.iter().map(|p| (p.seq.as_str(), p.unread, p.was_unread)).collect();
        assert_eq!(shown, [("1", false, false), ("2", false, true), ("3", false, true)], "a read marks what it returns; its pre-read flags are kept");
        assert_eq!((t.older, t.unread_behind, t.unread_skips, t.loading, t.error), (0, 0, false, false, None));
        let row = e.feeds().unwrap().into_iter().next().unwrap();
        assert_eq!(row.last.as_ref().map(|l| l.post_id.as_str()), Some("p3"), "the row shows the high-water post");
        assert_eq!(e.store.feed_ops_held().unwrap(), 0, "both answers came: their keys go");
        e.shutdown();
    }

    #[tokio::test]
    async fn a_current_copy_reads_nothing_and_the_visit_still_goes() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(true, "off", "1", "2")),
            (200, json!({ "posts": [page_post(1, true), page_post(2, false)], "more": 0, "more_unread": 0 })),
            (200, visit("p2")),
            (200, head(true, "off", "1", "2")),
            (200, visit("p2")),
        ])
        .await;
        attach_hub(&e, &url, true);
        listed(&e, &url);
        e.feed_refresh(ID, "build").await.unwrap();
        e.feed_refresh(ID, "build").await.unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen.len(), 5, "the second open: resolve and the visit, no read (the change position is the one kept, K45)");
        assert!(seen[3].line.starts_with("GET /api/feeds/resolve?"), "{}", seen[3].line);
        assert!(seen[4].line.starts_with("POST /api/feeds/mark_read "));
        e.shutdown();
    }

    #[tokio::test]
    async fn a_page_that_does_not_reach_the_cached_posts_starts_the_window_again() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(true, "off", "1", "40")),
            (200, json!({ "posts": [page_post(38, false), page_post(39, false), page_post(40, true)], "more": 35, "more_unread": 5, "before_cursor": "B38" })),
            (200, visit("p40")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        cache(&e, &[page_post(1, true), page_post(2, true)]);
        e.feed_refresh(ID, "build").await.unwrap();
        hub.await.unwrap();
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!(t.posts.iter().map(|p| p.seq.as_str()).collect::<Vec<_>>(), ["38", "39", "40"]);
        assert_eq!((t.older, t.unread_behind), (35, 5), "the hub's numbers at the new older edge");
        e.shutdown();
    }

    #[tokio::test]
    async fn feed_open_answers_at_once_clears_the_last_visits_marks_and_reads_behind() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(true, "off", "1", "2")),
            (200, json!({ "posts": [page_post(1, true), page_post(2, true)], "more": 0, "more_unread": 0 })),
            (200, visit("p2")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        cache(&e, &[page_post(1, true), page_post(2, false)]);
        assert!(e.feed_timeline(&key).unwrap().posts[1].was_unread);
        let t = e.feed_open(&key).unwrap();
        assert!(t.loading, "the hub is asked in the background");
        assert!(t.posts.iter().all(|p| !p.was_unread), "\"N unread since you last looked\" is kept until the feed is opened again");
        assert_eq!(hub.await.unwrap().len(), 3, "no change position kept yet: the newest page is read (K45)");
        for _ in 0..200 {
            if !e.feed_timeline(&key).unwrap().loading {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.loading, t.error), (false, None));
        e.shutdown();
    }

    #[tokio::test]
    async fn a_feed_the_operator_removed_is_kept_read_only_and_a_pending_one_asks_nothing() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(410, json!({ "code": "feed_gone", "detail": "removed" }))]).await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.feed_refresh(ID, "build").await.unwrap();
        assert_eq!(hub.await.unwrap().len(), 1);
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!(t.error.as_deref(), Some(GONE_WORDS));
        assert!(!e.feed_open(&key).unwrap().loading, "a gone feed asks nothing");
        e.store.pending_feed(&url, ID, "shop-app", None).unwrap();
        let t = e.feed_open(&format!("#{ID}/shop-app")).unwrap();
        assert_eq!((t.loading, t.error), (false, None), "a pending feed isn't on the hub yet");
        assert_eq!(e.feed_timeline(&format!("#{ID}/nothing")).unwrap().error.as_deref(), Some(NOT_ON_HUBS));
        e.shutdown();
    }

    #[tokio::test]
    async fn the_bridge_answers_timeline_and_open_in_the_windows_shape() {
        let e = test_engine();
        let key = format!("#{ID}/build");
        let v = e.feed_call("hc_feed_timeline", &json!({ "key": key })).await.unwrap();
        assert_eq!(v, json!({ "key": key, "posts": [], "older": 0, "unread_behind": 0, "unread_skips": false, "loading": false, "error": NOT_ON_HUBS }));
        assert!(e.feed_call("hc_feed_open", &json!({ "key": key })).await.is_ok());
        e.shutdown();
    }

    // ---- feedShown, feedTrim, feedLoadOlder, feedUnsubscribe, feedRemoveFromList

    /// The feed in this device's list, subscribed (rev 2), with these posts delivered.
    fn subscribed(e: &Engine, url: &str, delivered: &[serde_json::Value]) -> String {
        let f: crate::hub_feeds::HubFeed = serde_json::from_value(head(true, "subscribe", "2", "0")["feed"].clone()).unwrap();
        e.store.hear_feed(url, ID, &f).unwrap();
        let posts: Vec<crate::hub_feeds::HubFeedPost> = delivered.iter().map(|p| serde_json::from_value(p.clone()).unwrap()).collect();
        e.store.put_posts(ID, "build", &posts, crate::store::Came::Delivery, &e.me().address()).unwrap();
        format!("#{ID}/build")
    }

    fn delivered(seq: u64) -> serde_json::Value {
        let mut p = page_post(seq, false);
        p.as_object_mut().unwrap().remove("read");
        p
    }

    #[tokio::test]
    async fn shown_posts_are_read_at_once_and_their_marks_go_by_id_with_the_visit() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(200, visit("p2"))]).await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[delivered(1), delivered(2), delivered(3)]);
        assert_eq!(e.feeds().unwrap()[0].unread, 3);
        e.feed_shown(&key, &["p1".into(), "p2".into(), "nope".into()]).await.unwrap();
        // shown again: nothing is owed, nothing is asked (the core dedupes)
        e.feed_shown(&key, &["p1".into(), "p2".into()]).await.unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].line.starts_with("POST /api/feeds/mark_read "));
        assert_eq!((seen[0].body["ids"].clone(), seen[0].body["inspected"].as_bool()), (json!(["p1", "p2"]), Some(true)));
        let t = e.feed_timeline(&key).unwrap();
        let shown: Vec<(&str, bool, bool)> = t.posts.iter().map(|p| (p.id.as_str(), p.unread, p.was_unread)).collect();
        assert_eq!(shown, [("p1", false, true), ("p2", false, true), ("p3", true, false)]);
        assert_eq!(e.feeds().unwrap()[0].unread, 1);
        assert_eq!(e.store.feed_ops_held().unwrap(), 0);
        e.shutdown();
    }

    #[tokio::test]
    async fn a_mark_the_hub_did_not_answer_stays_owed_and_goes_again_with_its_key() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(503, json!({ "code": "hub_busy", "detail": "busy" })), (200, visit("p1"))]).await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[delivered(1)]);
        assert!(e.feed_shown(&key, &["p1".into()]).await.is_err());
        assert_eq!(e.feeds().unwrap()[0].unread, 0, "read here at once all the same");
        e.feed_shown(&key, &[]).await.unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen[0].body["op"], seen[1].body["op"], "the retry is the same request (A1)");
        assert_eq!(seen[1].body["ids"], json!(["p1"]));
        e.shutdown();
    }

    #[tokio::test]
    async fn loading_older_brings_trimmed_posts_back_first_then_pages_from_the_older_edge() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "posts": [page_post(1, true), page_post(2, false)], "more": 0, "more_unread": 0 })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let page = |posts: Vec<serde_json::Value>, more: u64, cursor: Option<&str>| -> crate::hub_feeds::FeedReadPage {
            serde_json::from_value(json!({ "posts": posts, "more": more, "more_unread": 1, "before_cursor": cursor })).unwrap()
        };
        e.store.put_newest_page(ID, "build", &page(vec![page_post(3, true), page_post(4, true), page_post(5, true), page_post(6, true)], 2, Some("B3")), &e.me().address()).unwrap();
        e.feed_trim(&key, 2).unwrap();
        let seqs = |e: &Engine| e.feed_timeline(&key).unwrap().posts.iter().map(|p| p.seq.clone()).collect::<Vec<_>>();
        assert_eq!(seqs(&e), ["5", "6"]);
        assert_eq!(e.feed_timeline(&key).unwrap().older, 4, "two trimmed, two more on the hub");
        assert_eq!(e.feed_load_older(&key).await.unwrap(), FeedLoaded { added: 2, were_unread: 0, land: None }, "from the store");
        assert_eq!(seqs(&e), ["3", "4", "5", "6"]);
        assert_eq!(e.feed_load_older(&key).await.unwrap(), FeedLoaded { added: 2, were_unread: 1, land: None }, "from the hub");
        assert_eq!(seqs(&e), ["1", "2", "3", "4", "5", "6"]);
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.older, t.unread_behind), (0, 0));
        assert_eq!(e.feed_load_older(&key).await.unwrap(), FeedLoaded::default(), "the start is loaded: nothing is asked");
        let seen = hub.await.unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].body, json!({ "hub_id": ID, "feed_id": "build", "cursor": "B3" }));
        e.shutdown();
    }

    #[tokio::test]
    async fn unsubscribing_keeps_the_feed_listed_and_removing_a_subscribed_one_unsubscribes_too() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "3", "duplicate": false })),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": false, "rev": "4", "duplicate": false })),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": false, "rev": "6", "duplicate": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.feed_unsubscribe(&key).await.unwrap();
        assert_eq!(e.feeds().unwrap()[0].state, "inspecting");
        e.feed_remove_from_list(&key).await.unwrap();
        assert!(e.feeds().unwrap().is_empty(), "out of the list");
        let key = subscribed(&e, &url, &[]);
        e.feed_remove_from_list(&key).await.unwrap();
        let seen = hub.await.unwrap();
        let b: Vec<_> = seen.iter().map(|s| (s.body["if_rev"].clone(), s.body.get("mode").cloned(), s.body.get("listed").cloned())).collect();
        assert_eq!(b, [
            (json!("2"), Some(json!("off")), None),
            (json!("3"), None, Some(json!(false))),
            (json!("2"), Some(json!("off")), Some(json!(false))),
        ]);
        e.shutdown();
    }

    // ---- lead review of 0e24d55 (me62d37abb86f)

    /// Finding 1: "Remove from list" works on a gone feed, and on one its hub
    /// answers 404 for: the row and its cache go here, with no hub call for a gone one.
    #[tokio::test]
    async fn removing_a_gone_or_missing_feed_from_the_list_is_done_here() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(404, json!({ "code": "feed_not_found", "detail": "no such feed" }))]).await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        cache(&e, &[page_post(1, true)]);
        e.store.feed_gone(ID, "build").unwrap();
        e.feed_remove_from_list(&key).await.unwrap();
        assert!(e.feeds().unwrap().is_empty());
        assert!(e.store.feed_row(ID, "build", &e.me().address()).unwrap().is_none(), "the row and its cache went");
        let key = listed(&e, &url);
        e.feed_remove_from_list(&key).await.unwrap();
        assert!(e.store.feed_row(ID, "build", &e.me().address()).unwrap().is_none(), "the hub doesn't have it: gone here too");
        let seen = hub.await.unwrap();
        assert_eq!(seen.len(), 1, "the gone feed asked nothing");
        assert!(seen[0].line.starts_with("POST /api/feeds/state "));
        e.shutdown();
    }

    // ---- lead m002448dbbe7e (hand-in 2b)

    /// Item 2: a feed a first post created goes in the list through `state`;
    /// when that call fails, its owed key keeps the feed listed, and the
    /// request goes again on connect with the same key and arguments (A1).
    #[tokio::test]
    async fn a_created_feed_stays_listed_when_its_state_call_fails_and_the_owed_key_goes_again_on_connect() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (500, json!({ "code": "internal", "detail": "boom" })),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        e.store.pending_feed(&url, ID, "build", Some("Build updates")).unwrap();
        e.store.feed_created_for_test(ID, "build");
        e.list_created_feed(ID, "build").await;
        assert_eq!(e.feeds().unwrap().len(), 1, "its owed key keeps it listed");
        assert_eq!(e.store.feed_ops_held().unwrap(), 1);
        e.feeds_on_connect(&url).await;
        let seen = hub.await.unwrap();
        assert_eq!(seen.len(), 2, "one failed try, one on connect");
        for s in &seen {
            assert!(s.line.starts_with("POST /api/feeds/state "), "{}", s.line);
        }
        assert_eq!(seen[0].body["op"], seen[1].body["op"], "the same request (A1)");
        assert_eq!((seen[1].body["if_rev"].as_str(), seen[1].body["listed"].as_bool(), seen[1].body.get("mode")), (Some("0"), Some(true), None));
        assert_eq!(e.store.feed_ops_held().unwrap(), 0, "the answer came: its key goes");
        let f = e.feeds().unwrap();
        assert_eq!((f.len(), f[0].listed), (1, true));
        e.shutdown();
    }

    /// K52: the key `feed_post_sent` owed in its transaction is the one
    /// `list_created_feed` sends with.
    #[tokio::test]
    async fn list_created_feed_sends_with_the_key_the_receipt_owed() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false }))]).await;
        attach_hub(&e, &url, true);
        e.store.pending_feed(&url, ID, "build", Some("Build updates")).unwrap();
        e.store.feed_created_for_test(ID, "build");
        let op = e.store.owe_list_for_test(ID, "build", "receipt-key");
        e.list_created_feed(ID, "build").await;
        let seen = hub.await.unwrap();
        assert_eq!(seen[0].body["op"].as_str(), Some(op.as_str()));
        assert_eq!(e.store.feed_ops_held().unwrap(), 0);
        e.shutdown();
    }

    /// Item 2: Remove from list ends an owed `list`: the feed leaves the
    /// list, and nothing lists it again on connect.
    #[tokio::test]
    async fn removing_a_created_feed_from_the_list_ends_its_owed_list_request() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (500, json!({ "code": "internal", "detail": "boom" })),
            (200, json!({ "feed_id": "build", "mode": "off", "listed": false, "rev": "1", "duplicate": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        e.store.pending_feed(&url, ID, "build", Some("Build updates")).unwrap();
        e.store.feed_created_for_test(ID, "build");
        e.list_created_feed(ID, "build").await;
        e.feed_remove_from_list(&format!("#{ID}/build")).await.unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen[1].body["listed"].as_bool(), Some(false), "{}", seen[1].line);
        assert_eq!(e.store.feed_ops_held().unwrap(), 0, "no list request is owed any more");
        assert!(e.store.owed_lists(ID).unwrap().is_empty());
        e.feeds_on_connect(&url).await;
        assert!(e.feeds().unwrap().is_empty(), "out of the list");
        e.shutdown();
    }

    // ---- K45 (what the window shows from cached posts) and K48 (a subscribed feed's edge)

    fn head_at(mode: &str, at: &str, changes: &str) -> serde_json::Value {
        let mut h = head(true, mode, "2", at);
        h["changes"] = json!(changes);
        h
    }

    fn seqs_of(e: &Engine, key: &str) -> Vec<String> {
        e.feed_timeline(key).unwrap().posts.iter().map(|p| p.seq.clone()).collect()
    }

    /// K45: the change position decides whether the copy is current, not the
    /// head: a withdrawal moves it and leaves the head alone.
    #[tokio::test]
    async fn a_post_withdrawn_inside_the_newest_page_is_gone_at_the_next_open_though_the_head_did_not_move() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head_at("off", "3", "M1")),
            (200, json!({ "posts": [page_post(1, true), page_post(2, true), page_post(3, true)], "more": 0, "more_unread": 0 })),
            (200, visit("p3")),
            (200, head_at("off", "3", "M2")),
            (200, json!({ "posts": [page_post(1, true), page_post(3, true)], "more": 0, "more_unread": 0 })),
            (200, visit("p3")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.feed_refresh(ID, "build").await.unwrap();
        assert_eq!(seqs_of(&e, &key), ["1", "2", "3"]);
        e.feed_refresh(ID, "build").await.unwrap();
        assert_eq!(seqs_of(&e, &key), ["1", "3"], "2 was withdrawn: the page is the hub's word for its range");
        assert_eq!(hub.await.unwrap().len(), 6);
        e.shutdown();
    }

    /// K45: when the newest page joins the cached posts, one more page reads
    /// the window's posts below it (as many as it holds there); a post
    /// withdrawn there leaves, and the window keeps its other posts.
    #[tokio::test]
    async fn a_post_withdrawn_below_the_newest_page_is_gone_at_the_next_open_after_a_change() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head_at("off", "6", "M4")),
            (200, json!({ "posts": [page_post(5, true), page_post(6, false)], "more": 3, "more_unread": 0, "before_cursor": "B5" })),
            (200, json!({ "posts": [page_post(1, true), page_post(3, true), page_post(4, true)], "more": 0, "more_unread": 0, "newer": 2, "newer_unread": 0 })),
            (200, visit("p6")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        cache(&e, &[page_post(1, true), page_post(2, true), page_post(3, true), page_post(4, true), page_post(5, true)]);
        e.feed_refresh(ID, "build").await.unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen[2].body, json!({ "hub_id": ID, "feed_id": "build", "cursor": "B5", "limit": 4 }), "the window held 1 to 4 below the page");
        assert_eq!(seqs_of(&e, &key), ["1", "3", "4", "5", "6"], "2 was withdrawn; the rest stay where they were");
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.older, t.unread_behind), (0, 0), "the second page is the older edge");
        e.shutdown();
    }

    /// K45: a kept change position that the hub still has reads nothing; a
    /// change of this account's blocks on that hub forgets it.
    #[tokio::test]
    async fn the_same_change_position_reads_nothing_and_a_change_of_blocks_forgets_it() {
        let e = test_engine();
        let page = json!({ "posts": [page_post(1, true), page_post(2, true)], "more": 0, "more_unread": 0 });
        let (url, hub) = mock_hub(vec![
            (200, head_at("off", "2", "M1")),
            (200, page.clone()),
            (200, visit("p2")),
            (200, head_at("off", "2", "M1")),
            (200, visit("p2")),
            (200, head_at("off", "2", "M1")),
            (200, page),
            (200, visit("p2")),
        ])
        .await;
        attach_hub(&e, &url, true);
        listed(&e, &url);
        e.feed_refresh(ID, "build").await.unwrap();
        e.feed_refresh(ID, "build").await.unwrap();
        e.hub_said_blocks(&url, Some(&["blocked.000001".to_string()]), None).unwrap();
        e.feed_refresh(ID, "build").await.unwrap();
        let lines: Vec<String> = hub.await.unwrap().iter().map(|s| s.line.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("").to_owned()).collect();
        assert_eq!(lines, [
            "/api/feeds/resolve", "/api/feeds/read", "/api/feeds/mark_read",
            "/api/feeds/resolve", "/api/feeds/mark_read",
            "/api/feeds/resolve", "/api/feeds/read", "/api/feeds/mark_read",
        ].map(|l| l.to_owned()));
        e.shutdown();
    }

    /// K45: the window starts again when it holds a skipped stretch below the newest page.
    #[tokio::test]
    async fn a_window_with_a_skipped_stretch_below_the_newest_page_starts_again() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head_at("off", "20", "M9")),
            (200, json!({ "posts": [page_post(19, true), page_post(20, true)], "more": 18, "more_unread": 0, "before_cursor": "B19" })),
            (200, visit("p20")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let page = |posts: Vec<serde_json::Value>, cursor: &str, unread_cursor: Option<&str>| -> crate::hub_feeds::FeedReadPage {
            serde_json::from_value(json!({ "posts": posts, "more": 10, "more_unread": 0, "before_cursor": cursor, "unread_cursor": unread_cursor })).unwrap()
        };
        let me = e.me().address();
        e.store.put_newest_page(ID, "build", &page(vec![page_post(18, true), page_post(19, true)], "B18", Some("U5")), &me).unwrap();
        e.store.put_older_page(ID, "build", &page(vec![page_post(4, false), page_post(5, false)], "B4", None), &me).unwrap();
        e.store.with_gap_for_test(ID, "build", 18, 5, "B18");
        e.feed_refresh(ID, "build").await.unwrap();
        hub.await.unwrap();
        assert_eq!(seqs_of(&e, &key), ["19", "20"], "the older stretches left the cache");
        e.shutdown();
    }

    /// K48: a subscribed feed with no older edge takes it from `subscribe`
    /// with `limit: 0` (it changes nothing, marks nothing), after `resolve`
    /// says it is still subscribed; it isn't read from the newest page, and an
    /// empty window loads its first older page.
    #[tokio::test]
    async fn a_subscribed_feed_without_an_edge_takes_it_from_a_limit_0_subscribe_and_an_empty_window_loads_a_page() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head_at("subscribe", "5", "M3")),
            (200, json!({ "posts": [], "more": 5, "more_unread": 2, "before_cursor": "B6" })),
            (200, json!({ "posts": [page_post(4, false), page_post(5, false)], "more": 3, "more_unread": 0, "before_cursor": "B4" })),
            (200, visit("p5")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.feed_refresh(ID, "build").await.unwrap();
        let seen = hub.await.unwrap();
        assert!(seen[1].line.starts_with("POST /api/feeds/subscribe "), "{}", seen[1].line);
        assert_eq!(seen[1].body, json!({ "hub_id": ID, "feed_id": "build", "limit": 0 }));
        assert!(seen[1].headers.contains("idempotency-key:"), "subscribe takes its retry key in the header (K16)");
        assert_eq!(seen[2].body, json!({ "hub_id": ID, "feed_id": "build", "cursor": "B6" }));
        assert_eq!(seqs_of(&e, &key), ["4", "5"]);
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.older, t.unread_behind), (3, 0));
        assert_eq!(e.store.feed_ops_held().unwrap(), 0);
        e.shutdown();
    }

    /// K48: loading older on a subscribed feed that delivery built: the edge
    /// from a limit 0 subscribe, then one ordinary page from it; nothing is
    /// read from the newest page.
    #[tokio::test]
    async fn loading_older_on_a_delivered_window_takes_the_edge_from_subscribe_then_reads_from_it() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head_at("subscribe", "7", "M3")),
            (200, json!({ "posts": [], "more": 4, "more_unread": 1, "before_cursor": "B5" })),
            (200, json!({ "posts": [page_post(1, true), page_post(2, true), page_post(3, true), page_post(4, false)], "more": 0, "more_unread": 0 })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[delivered(5), delivered(6), delivered(7)]);
        let did = e.feed_load_older(&key).await.unwrap();
        assert_eq!((did.added, did.were_unread), (4, 1));
        let lines: Vec<String> = hub.await.unwrap().iter().map(|s| s.line.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("").to_owned()).collect();
        assert_eq!(lines, ["/api/feeds/resolve", "/api/feeds/subscribe", "/api/feeds/read"].map(|l| l.to_owned()));
        assert_eq!(seqs_of(&e, &key), ["1", "2", "3", "4", "5", "6", "7"]);
        e.shutdown();
    }

    /// Lead m002448dbbe7e item 3: Reveal (a reply's parent) on a subscribed
    /// feed that delivery built, with no edge known: the edge from a limit 0
    /// subscribe first (K48), then pages back from it to the post.
    #[tokio::test]
    async fn revealing_a_post_below_a_delivered_window_takes_the_edge_from_subscribe_first() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head_at("subscribe", "7", "M3")),
            (200, json!({ "posts": [], "more": 4, "more_unread": 1, "before_cursor": "B5" })),
            (200, json!({ "posts": [page_post(1, true), page_post(2, true), page_post(3, true), page_post(4, false)], "more": 0, "more_unread": 0 })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[delivered(5), delivered(6), delivered(7)]);
        let did = e.feed_reveal(&key, "p3").await.unwrap();
        assert_eq!(did.land.as_deref(), Some("p3"), "{did:?}");
        let seen = hub.await.unwrap();
        let lines: Vec<String> = seen.iter().map(|s| s.line.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("").to_owned()).collect();
        assert_eq!(lines, ["/api/feeds/resolve", "/api/feeds/subscribe", "/api/feeds/read"].map(|l| l.to_owned()));
        assert_eq!(seen[2].body["cursor"].as_str(), Some("B5"), "read back from the edge");
        assert_eq!(seqs_of(&e, &key), ["1", "2", "3", "4", "5", "6", "7"]);
        e.shutdown();
    }

    /// K48 (lead m6a5af2162917): the limit 0 subscribe goes only when resolve
    /// says subscribed at the `rev` this device holds. On one that isn't,
    /// subscribe would subscribe the account again; a moved `rev` is applied
    /// first and nothing more is asked until the next open.
    #[tokio::test]
    async fn a_moved_rev_sends_no_edge_subscribe() {
        let e = test_engine();
        let mut moved = head(true, "subscribe", "3", "5");
        moved["changes"] = json!("M3");
        let (url, hub) = mock_hub(vec![(200, moved), (200, visit("p5"))]).await;
        attach_hub(&e, &url, true);
        let _key = subscribed(&e, &url, &[]);
        e.feed_refresh(ID, "build").await.unwrap();
        let lines: Vec<String> = hub.await.unwrap().iter().map(|s| s.line.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("").to_owned()).collect();
        assert_eq!(lines, ["/api/feeds/resolve", "/api/feeds/mark_read"].map(|l| l.to_owned()));
        assert_eq!(e.store.feed_window(ID, "build", &e.me().address()).unwrap().unwrap().rev, "3", "the hub's state was applied");
        e.shutdown();
    }

    // ---- feedLoadUnread, feedJump, feedShowSkipped, feedReveal and feedSubscribe (design 5.3; contract A3; K47)

    fn rp(posts: Vec<serde_json::Value>, more: u64, more_unread: u64, before: Option<&str>, unread: Option<&str>) -> crate::hub_feeds::FeedReadPage {
        serde_json::from_value(json!({ "posts": posts, "more": more, "more_unread": more_unread, "before_cursor": before, "unread_cursor": unread })).unwrap()
    }

    fn pages(posts: impl IntoIterator<Item = (u64, bool)>) -> Vec<serde_json::Value> {
        posts.into_iter().map(|(n, read)| page_post(n, read)).collect()
    }

    fn skipped_above(e: &Engine, key: &str) -> Vec<String> {
        e.feed_timeline(key).unwrap().posts.iter().filter(|p| p.skipped_above).map(|p| p.seq.clone()).collect()
    }

    /// The divider: one ordinary read through `unread_cursor` (the next
    /// unread posts aren't right behind); the read posts between stay behind
    /// the dashed line, which `feedShowSkipped` fills from the kept cursor.
    #[tokio::test]
    async fn the_divider_skips_read_posts_behind_a_dashed_line_and_show_fills_them() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "posts": pages([(8, false), (9, false), (10, false)]), "more": 7, "more_unread": 2, "before_cursor": "B8" })),
            (200, json!({ "posts": pages((11..=19).map(|n| (n, true))), "more": 10, "more_unread": 2, "before_cursor": "B11" })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let me = e.me().address();
        e.store.put_newest_page(ID, "build", &rp(pages([(20, true), (21, true)]), 19, 5, Some("B20"), Some("U10")), &me).unwrap();
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.unread_behind, t.unread_skips), (5, true));
        assert_eq!(e.feed_load_unread(&key).await.unwrap(), FeedLoaded { added: 3, were_unread: 3, land: None });
        assert_eq!(seqs_of(&e, &key), ["8", "9", "10", "20", "21"]);
        assert_eq!(skipped_above(&e, &key), ["20"], "the dashed line stands above 20");
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.unread_behind, t.unread_skips), (2, false), "the divider moves up with what is left");
        assert_eq!(e.feed_show_skipped(&key, "p20").await.unwrap().added, 9);
        assert_eq!(seqs_of(&e, &key), (8..=21).map(|n| n.to_string()).collect::<Vec<_>>());
        assert!(skipped_above(&e, &key).is_empty(), "the stretch is filled: 11 follows 10");
        let seen = hub.await.unwrap();
        let cursors: Vec<_> = seen.iter().map(|s| s.body["cursor"].clone()).collect();
        assert_eq!(cursors, [json!("U10"), json!("B20")]);
        assert_eq!(e.store.feed_ops_held().unwrap(), 0);
        e.shutdown();
    }

    /// Lead m002448dbbe7e item 4: a 409 (the cursor's scope changed) kills
    /// every cursor of the feed, the skipped stretches' too. No dead Show line
    /// stays: the stretches end on that path, and the posts below them leave
    /// the window and the cache, so they can't rejoin it as if they were next
    /// to the posts above. The next load starts from the newest page (A3).
    #[tokio::test]
    async fn a_409_on_show_ends_the_skipped_stretches_and_the_posts_below_them_leave() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "posts": pages([(8, false), (9, false), (10, false)]), "more": 7, "more_unread": 2, "before_cursor": "B8" })),
            (409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "the cursor's scope changed" })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let me = e.me().address();
        e.store.put_newest_page(ID, "build", &rp(pages([(20, true), (21, true)]), 19, 5, Some("B20"), Some("U10")), &me).unwrap();
        e.feed_load_unread(&key).await.unwrap();
        assert_eq!(skipped_above(&e, &key), ["20"]);
        let err = e.feed_show_skipped(&key, "p20").await.unwrap_err();
        assert!(matches!(err, Error::Refused(_)), "{err:?}");
        hub.await.unwrap();
        assert!(skipped_above(&e, &key).is_empty(), "no dead Show line");
        assert!(e.store.feed_gaps(ID, "build").unwrap().is_empty(), "the stretches ended");
        assert_eq!(seqs_of(&e, &key), ["20", "21"], "8 to 10 left: they were below the stretch");
        assert!(e.store.feed_post_place(ID, "build", "p9").unwrap().is_none(), "out of the cache too");
        let w = e.store.feed_window(ID, "build", &me).unwrap().unwrap();
        assert!(!w.edge_known && w.edge_cursor.is_none(), "the next load starts from the newest page");
        e.shutdown();
    }

    /// The jump button: the next unread block a page at a time (at most 256
    /// posts a press), landing on its oldest unread post; everything loaded
    /// is read.
    #[tokio::test]
    async fn a_jump_loads_the_unread_block_page_by_page_and_lands_on_its_top() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "posts": pages((8..=39).map(|n| (n, false))), "more": 7, "more_unread": 6, "before_cursor": "B8" })),
            (200, json!({ "posts": pages([(1, false), (2, false), (3, false), (4, true), (5, false), (6, false), (7, false)]), "more": 0, "more_unread": 0 })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.store.put_newest_page(ID, "build", &rp(pages([(40, true), (41, true)]), 39, 38, Some("B40"), None), &e.me().address()).unwrap();
        let did = e.feed_jump(&key).await.unwrap();
        assert_eq!(did, FeedLoaded { added: 39, were_unread: 38, land: Some("p5".into()) }, "the block runs from 39 down to 5; 4 was read");
        let seen = hub.await.unwrap();
        assert_eq!(seen.iter().map(|s| s.body["cursor"].clone()).collect::<Vec<_>>(), [json!("B40"), json!("B8")]);
        assert_eq!(e.feed_timeline(&key).unwrap().unread_behind, 0);
        e.shutdown();
    }

    /// A quote's target that isn't loaded: a trimmed post comes back from
    /// the store; another is paged in from the older edge until it is there.
    #[tokio::test]
    async fn revealing_a_quoted_post_pages_back_until_it_is_loaded_and_a_trimmed_one_comes_from_the_store() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(200, json!({ "posts": pages((12..=19).map(|n| (n, true))), "more": 11, "more_unread": 0, "before_cursor": "B12" }))]).await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.store.put_newest_page(ID, "build", &rp(pages([(20, true), (21, true)]), 19, 0, Some("B20"), None), &e.me().address()).unwrap();
        assert_eq!(e.feed_reveal(&key, "p15").await.unwrap(), FeedLoaded { added: 8, were_unread: 0, land: Some("p15".into()) });
        e.feed_trim(&key, 2).unwrap();
        assert_eq!(e.feed_reveal(&key, "p13").await.unwrap(), FeedLoaded { added: 7, were_unread: 0, land: Some("p13".into()) }, "from the store");
        assert_eq!(seqs_of(&e, &key), (13..=21).map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!(e.feed_reveal(&key, "p21").await.unwrap().land.as_deref(), Some("p21"), "loaded already");
        assert_eq!(hub.await.unwrap().len(), 1);
        e.shutdown();
    }

    /// K47: subscribe with `unread_only: false` (the newest page up to H, so
    /// nothing falls between the window and delivery), then the divider's
    /// load once: the newest unread block comes in behind one dashed line.
    /// The window's `unread_cursor` is kept though the subscribe answer has none.
    #[tokio::test]
    async fn subscribing_brings_the_newest_page_then_the_first_unread_block_behind_a_dashed_line() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "posts": pages([(20, true), (21, true), (22, false)]), "more": 19, "more_unread": 3, "before_cursor": "B20" })),
            (200, head(true, "subscribe", "3", "22")),
            (200, json!({ "posts": pages([(10, false), (11, false), (12, false)]), "more": 9, "more_unread": 0, "before_cursor": "B10" })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.store.put_newest_page(ID, "build", &rp(pages([(20, true), (21, true)]), 19, 3, Some("B20"), Some("U12")), &e.me().address()).unwrap();
        let did = e.feed_subscribe(&key).await.unwrap();
        assert_eq!(did, FeedLoaded { added: 4, were_unread: 4, land: None }, "22 arrived since the last read; 10 to 12 behind the window");
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with("POST /api/feeds/subscribe "), "{}", seen[0].line);
        assert_eq!(seen[0].body, json!({ "hub_id": ID, "feed_id": "build", "unread_only": false, "limit": 32 }));
        assert!(seen[0].headers.contains("idempotency-key:"));
        assert!(seen[1].line.starts_with("GET /api/feeds/resolve?"), "the state and the start come from resolve (A4)");
        assert_eq!(seen[2].body["cursor"], json!("U12"));
        assert_eq!(seqs_of(&e, &key), ["10", "11", "12", "20", "21", "22"]);
        assert_eq!(skipped_above(&e, &key), ["20"]);
        assert_eq!(e.feeds().unwrap()[0].state, "subscribed");
        e.shutdown();
    }

    /// K47: when the divider's load fails, the subscription stands and the
    /// divider is there to tap.
    #[tokio::test]
    async fn a_failed_second_step_leaves_the_feed_subscribed_with_its_divider() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "posts": pages([(20, true), (21, true)]), "more": 19, "more_unread": 3, "before_cursor": "B20" })),
            (200, head(true, "subscribe", "3", "21")),
            (503, json!({ "code": "hub_busy", "detail": "busy" })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        e.store.put_newest_page(ID, "build", &rp(pages([(20, true), (21, true)]), 19, 3, Some("B20"), Some("U12")), &e.me().address()).unwrap();
        assert_eq!(e.feed_subscribe(&key).await.unwrap(), FeedLoaded::default());
        assert_eq!(hub.await.unwrap().len(), 3);
        assert_eq!(e.feeds().unwrap()[0].state, "subscribed");
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!((t.unread_behind, t.unread_skips), (3, true));
        e.shutdown();
    }

    // ---- delivery (A4, K4, K40, K33)

    #[derive(Default)]
    struct RecHost(std::sync::Mutex<Vec<Event>>);
    impl crate::engine::Host for RecHost {
        fn event(&self, e: Event) {
            self.0.lock().unwrap().push(e);
        }
        fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
            Err(std::io::ErrorKind::NotFound.into())
        }
        fn download_dir(&self) -> std::path::PathBuf {
            std::path::PathBuf::new()
        }
    }

    fn rec_engine() -> (std::sync::Arc<Engine>, std::sync::Arc<RecHost>) {
        let s = std::sync::Arc::new(crate::store::Store::open_in_memory().unwrap());
        let me = crate::Identity::generate("feeds-drain-test").unwrap();
        s.set_meta("identity.address", &me.address()).unwrap();
        let host = std::sync::Arc::new(RecHost::default());
        (Engine::new(s, me, crate::hub::Profile { kind: "person".into(), ..Default::default() }, host.clone()), host)
    }

    fn delivered_change(seq: u64) -> serde_json::Value {
        json!({ "type": "post", "post": delivered(seq) })
    }

    fn incoming(host: &RecHost) -> Vec<(String, u64, bool)> {
        host.0.lock().unwrap().iter().filter_map(|e| match e {
            Event::FeedIncoming { post_id, count, catch_up, .. } => Some((post_id.clone(), *count, *catch_up)),
            _ => None,
        }).collect()
    }

    /// Delivery is drained page by page from the subscription's boundary,
    /// with the subscription's `rev`; it marks nothing, and a burst is one
    /// summary (K33).
    #[tokio::test]
    async fn delivery_drains_page_by_page_and_a_burst_is_one_summary() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "changes": [delivered_change(5)], "cursor": "M1", "more": true, "reset": false, "truncated": false })),
            (200, json!({ "changes": [delivered_change(6), delivered_change(7)], "cursor": "M2", "more": false, "reset": false, "truncated": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", true).await.unwrap();
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with("POST /api/feeds/delivery "), "{}", seen[0].line);
        let asked: Vec<_> = seen.iter().map(|s| (s.body["rev"].clone(), s.body["cursor"].clone())).collect();
        assert_eq!(asked, [(json!("2"), json!("")), (json!("2"), json!("M1"))]);
        assert_eq!(seqs_of(&e, &key), ["5", "6", "7"]);
        assert_eq!(e.feeds().unwrap()[0].unread, 3, "delivery marks nothing");
        assert_eq!(incoming(&host), [("p7".to_string(), 3, true)]);
        e.shutdown();
    }

    /// K40: the reset page starts again at once with the empty cursor (its
    /// `more` is true); at the rebuild's end a cached post it didn't show
    /// again leaves, and nothing it replays notifies again.
    #[tokio::test]
    async fn a_reset_starts_again_at_once_and_the_rebuild_reconciles_the_cache() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "changes": [delivered_change(5), delivered_change(6), delivered_change(7)], "cursor": "M3", "more": false, "reset": false, "truncated": false })),
            (200, json!({ "changes": [], "cursor": "", "more": true, "reset": true, "truncated": false })),
            (200, json!({ "changes": [delivered_change(5), delivered_change(7)], "cursor": "M9", "more": false, "reset": false, "truncated": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", false).await.unwrap();
        e.drain_feed(ID, "build", false).await.unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen.iter().map(|s| s.body["cursor"].clone()).collect::<Vec<_>>(), [json!(""), json!("M3"), json!("")]);
        assert_eq!(seqs_of(&e, &key), ["5", "7"], "6 wasn't shown again");
        assert_eq!(incoming(&host).len(), 1, "the rebuild notified nothing again");
        e.shutdown();
    }

    /// K4: a 409 resolves the state; still subscribed (subscribed anew),
    /// delivery starts again at the new boundary with the new `rev`.
    #[tokio::test]
    async fn a_stale_delivery_cursor_resolves_and_starts_again_at_the_new_subscription() {
        let (e, _host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "changes": [delivered_change(5)], "cursor": "M3", "more": false, "reset": false, "truncated": false })),
            (409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "old subscription" })),
            (200, head(true, "subscribe", "4", "8")),
            (200, json!({ "changes": [delivered_change(8)], "cursor": "M1", "more": false, "reset": false, "truncated": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", false).await.unwrap();
        e.drain_feed(ID, "build", false).await.unwrap();
        let seen = hub.await.unwrap();
        assert!(seen[2].line.starts_with("GET /api/feeds/resolve?"), "{}", seen[2].line);
        assert_eq!((seen[3].body["rev"].clone(), seen[3].body["cursor"].clone()), (json!("4"), json!("")));
        assert_eq!(seqs_of(&e, &key), ["5", "8"]);
        e.shutdown();
    }

    /// K4: a 409 after the account unsubscribed elsewhere: delivery stops and
    /// the feed is inspected here too.
    #[tokio::test]
    async fn a_stale_delivery_cursor_after_an_unsubscribe_stops_delivery() {
        let (e, _host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "not subscribed" })),
            (200, head(true, "off", "5", "8")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", false).await.unwrap();
        assert_eq!(hub.await.unwrap().len(), 2);
        let w = e.store.feed_window(ID, "build", &e.me().address()).unwrap().unwrap();
        assert_eq!((w.subscribed, w.delivery_cursor), (false, None));
        assert_eq!(e.feed_timeline(&key).unwrap().error, None);
        e.shutdown();
    }

    /// A page that doesn't parse (a `post` without its sequence) is an error
    /// for the whole answer: nothing of it is stored and the cursor stays.
    #[tokio::test]
    async fn a_delivery_page_that_does_not_parse_stores_nothing_and_keeps_the_cursor() {
        let (e, _host) = rec_engine();
        let mut bad = delivered(6);
        bad.as_object_mut().unwrap().remove("seq");
        let (url, hub) = mock_hub(vec![
            (200, json!({ "changes": [delivered_change(5)], "cursor": "M3", "more": false, "reset": false, "truncated": false })),
            (200, json!({ "changes": [delivered_change(7), { "type": "post", "post": bad }], "cursor": "M5", "more": false, "reset": false, "truncated": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", false).await.unwrap();
        assert!(e.drain_feed(ID, "build", false).await.is_err());
        hub.await.unwrap();
        assert_eq!(seqs_of(&e, &key), ["5"]);
        let w = e.store.feed_window(ID, "build", &e.me().address()).unwrap().unwrap();
        assert_eq!(w.delivery_cursor.as_deref(), Some("M3"));
        e.shutdown();
    }

    // ---- feed news on sync (A6)

    fn news(changes: serde_json::Value, reset: bool) -> crate::hub_feeds::FeedNews {
        serde_json::from_value(json!({ "cursor": "N2", "changes": changes, "more": false, "reset": reset })).unwrap()
    }

    /// A6: `dirty` drains the subscribed feed's delivery; a hint never
    /// alerts by itself, the posts it fetches may; duplicates in one answer
    /// are one drain.
    #[tokio::test]
    async fn a_dirty_hint_drains_the_feed_once_and_its_new_posts_notify() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![(200, json!({ "changes": [delivered_change(5)], "cursor": "M1", "more": false, "reset": false, "truncated": false }))]).await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "dirty" }, { "feed_id": "build", "type": "dirty" }]), false)).await;
        assert_eq!(hub.await.unwrap().len(), 1);
        assert_eq!(seqs_of(&e, &key), ["5"]);
        assert_eq!(incoming(&host), [("p5".to_string(), 1, false)]);
        e.shutdown();
    }

    /// A6 ("persist hints and outstanding fetch work together before
    /// advancing the cursor"): a hint whose fetch fails while the hub stays
    /// connected keeps the feed due; a later sync answer tries it again once
    /// its time on the ladder comes, and a success ends it.
    #[tokio::test]
    async fn a_failed_drain_stays_due_and_a_later_sync_answer_tries_it_again() {
        let (e, _host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (500, json!({ "code": "internal", "detail": "boom" })),
            (200, json!({ "changes": [delivered_change(5)], "cursor": "M1", "more": false, "reset": false, "truncated": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "dirty" }]), false)).await;
        assert_eq!(e.store.feed_work_due(ID, i64::MAX).unwrap(), [("build".to_string(), "dirty".to_string())], "kept before the cursor moves");
        e.retry_feed_news(&url).await;
        assert!(seqs_of(&e, &key).is_empty(), "not before its time");
        e.store.feed_work_due_now_for_test();
        e.retry_feed_news(&url).await;
        assert_eq!(hub.await.unwrap().len(), 2);
        assert_eq!(seqs_of(&e, &key), ["5"]);
        assert!(e.store.feed_work_due(ID, i64::MAX).unwrap().is_empty(), "done: no longer due");
        e.shutdown();
    }

    /// A6: the private `state` hint resolves the feed: a feed listed on
    /// another device joins the list here; `gone` keeps it read-only.
    #[tokio::test]
    async fn a_state_hint_resolves_the_feed_and_gone_keeps_it_read_only() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![(200, head(true, "off", "3", "4"))]).await;
        attach_hub(&e, &url, true);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        assert_eq!(hub.await.unwrap().len(), 1);
        let rows = e.feeds().unwrap();
        assert_eq!((rows.len(), rows[0].state.as_str()), (1, "inspecting"), "listed on another device");
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "gone" }]), false)).await;
        assert!(e.feeds().unwrap()[0].gone);
        assert!(host.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::FeedGone { .. })));
        e.shutdown();
    }

    // ---- a feed's picture heard from the hub (alpha.1 end-to-end step 8)

    /// A hub that answers by path: each request takes the next answer queued
    /// for the first matching path prefix (500 once they run out), and every
    /// request line is recorded, so a test counts what each route was asked.
    async fn route_hub(routes: Vec<(&'static str, Vec<serde_json::Value>)>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let log = seen.clone();
        let mut routes: Vec<(&'static str, std::collections::VecDeque<serde_json::Value>)> = routes.into_iter().map(|(p, a)| (p, a.into())).collect();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = l.accept().await else { return };
                let mut bytes = Vec::new();
                let mut buf = [0u8; 8192];
                let split = loop {
                    let Ok(n) = sock.read(&mut buf).await else { break None };
                    if n == 0 {
                        break None;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(at + 4);
                    }
                };
                let Some(split) = split else { continue };
                let head = String::from_utf8_lossy(&bytes[..split]).to_string();
                let len = head.to_ascii_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                while bytes.len() < split + len {
                    let Ok(n) = sock.read(&mut buf).await else { break };
                    if n == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                }
                let line = head.lines().next().unwrap_or_default().to_owned();
                let path = line.split(' ').nth(1).unwrap_or_default().split('?').next().unwrap_or_default().to_owned();
                log.lock().unwrap().push(line);
                let answer = routes.iter_mut().find(|(p, _)| path == *p).and_then(|(_, q)| q.pop_front());
                let (status, data) = match answer {
                    Some(a) => (200, a.to_string()),
                    None => (500, json!({ "code": "internal", "detail": "no answer queued" }).to_string()),
                };
                let _ = sock
                    .write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", data.len(), data).as_bytes())
                    .await;
            }
        });
        (url, seen, handle)
    }

    fn asked(seen: &std::sync::Mutex<Vec<String>>, prefix: &str) -> usize {
        seen.lock().unwrap().iter().filter(|l| l.starts_with(prefix)).count()
    }

    fn one_px_png() -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut bytes, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[42, 128, 220, 255]).unwrap();
        bytes
    }

    fn sha_hex(b: &[u8]) -> String {
        use sha2::Digest as _;
        hex::encode(sha2::Sha256::digest(b))
    }

    /// The hub's `GET /api/feeds/picture` answer (A2 FeedPicture; K29): a
    /// set picture with its bytes, or a clear (`sha256` and `data` null).
    fn picture_route(revision: &str, at: &str, by: &str, png: Option<&[u8]>) -> serde_json::Value {
        use base64::Engine as _;
        json!({
            "revision": revision, "at": at, "by": by,
            "sha256": png.map(sha_hex), "width": if png.is_some() { 1 } else { 0 }, "height": if png.is_some() { 1 } else { 0 },
            "bytes": png.map_or("0".to_string(), |p| p.len().to_string()),
            "data": png.map(|p| base64::engine::general_purpose::STANDARD.encode(p)),
        })
    }

    fn delivery_page(changes: serde_json::Value, cursor: &str) -> serde_json::Value {
        json!({ "changes": changes, "cursor": cursor, "more": false, "reset": false, "truncated": false })
    }

    /// The row's picture facts: (revision, sha256 is set, by).
    fn picture_facts(e: &Engine) -> (Option<String>, Option<bool>, Option<String>) {
        let row = e.feeds().unwrap().into_iter().next().expect("the feed's row");
        (row.picture.as_ref().map(|p| p.revision.clone()), row.picture.as_ref().map(|p| p.sha256.is_some()), row.picture_by)
    }

    async fn wait_until(label: &str, mut cond: impl FnMut() -> bool, last: impl Fn() -> String) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while !cond() {
            assert!(tokio::time::Instant::now() < deadline, "timed out after 3 s waiting for: {label}; last seen: {}", last());
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }

    /// End-to-end step 8 of 1.9.0-alpha.1: A set a feed's picture and B,
    /// subscribed, never showed it. The delivery change carries only the
    /// picture's revision and time; its digest, its setter and its bytes are
    /// on the picture route alone. After a drain whose page moved the picture,
    /// this device fetches it by itself (in the background, no window asking):
    /// the row gets the picture's record and setter, the route is asked once,
    /// a drain with nothing new asks it no more, and a later clear ends with
    /// the clear's record (sha256 null, K29).
    #[tokio::test]
    async fn a_picture_heard_by_delivery_is_fetched_and_its_record_kept_on_the_row() {
        let (e, _host) = rec_engine();
        let png = one_px_png();
        let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
        let rev2 = "00000000000000000002-1234567890abcdef1234567890abcdef";
        let (url, seen, server) = route_hub(vec![
            ("/api/feeds/delivery", vec![
                delivery_page(json!([{ "type": "picture", "revision": rev1, "at": "2026-12-17T11:30:00.000Z" }]), "M1"),
                delivery_page(json!([]), "M1"),
                delivery_page(json!([{ "type": "picture", "revision": rev2, "at": "2026-12-17T11:40:00.000Z" }]), "M2"),
            ]),
            ("/api/feeds/picture", vec![
                picture_route(rev1, "2026-12-17T11:30:00.000Z", "team.123abc", Some(&png)),
                picture_route(rev2, "2026-12-17T11:40:00.000Z", "team.123abc", None),
            ]),
        ])
        .await;
        attach_hub(&e, &url, true);
        subscribed(&e, &url, &[]);
        assert_eq!(picture_facts(&e), (None, None, None), "no picture before the drain");

        e.drain_feed(ID, "build", false).await.unwrap();
        assert_eq!(e.feeds().unwrap()[0].picture_at.as_deref(), Some("2026-12-17T11:30:00.000Z"), "the page moved the picture's time");
        let set = (Some(rev1.to_string()), Some(true), Some("team.123abc".to_string()));
        wait_until("the row's picture facts after the drain", || picture_facts(&e) == set, || format!("{:?}, requests {:?}", picture_facts(&e), seen.lock().unwrap())).await;
        assert_eq!(asked(&seen, "GET /api/feeds/picture?"), 1, "asked once");

        e.drain_feed(ID, "build", false).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(asked(&seen, "POST /api/feeds/delivery "), 2);
        assert_eq!(asked(&seen, "GET /api/feeds/picture?"), 1, "nothing new: the picture route is asked no more");
        assert_eq!(picture_facts(&e), set);

        e.drain_feed(ID, "build", false).await.unwrap();
        let cleared = (Some(rev2.to_string()), Some(false), Some("team.123abc".to_string()));
        wait_until("the clear's record on the row", || picture_facts(&e) == cleared, || format!("{:?}, requests {:?}", picture_facts(&e), seen.lock().unwrap())).await;
        assert_eq!(asked(&seen, "GET /api/feeds/picture?"), 2);
        server.abort();
        e.shutdown();
    }

    /// How a new device learns its feeds: a `state` hint resolves the feed,
    /// and a head whose record has a `picture_at` gives the row its picture
    /// too, fetched in the background without the window asking.
    #[tokio::test]
    async fn a_picture_heard_through_a_state_hint_is_fetched_for_the_row() {
        let (e, _host) = rec_engine();
        let png = one_px_png();
        let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
        let mut found = head(true, "off", "3", "4");
        found["feed"]["picture_at"] = json!("2026-12-17T11:30:00.000Z");
        let (url, seen, server) = route_hub(vec![
            ("/api/feeds/resolve", vec![found]),
            ("/api/feeds/picture", vec![picture_route(rev1, "2026-12-17T11:30:00.000Z", "team.123abc", Some(&png))]),
        ])
        .await;
        attach_hub(&e, &url, true);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        assert_eq!(asked(&seen, "GET /api/feeds/resolve?"), 1);
        assert_eq!(e.feeds().unwrap()[0].picture_at.as_deref(), Some("2026-12-17T11:30:00.000Z"), "the head's picture time");
        let set = (Some(rev1.to_string()), Some(true), Some("team.123abc".to_string()));
        wait_until("the row's picture facts after the state hint", || picture_facts(&e) == set, || format!("{:?}, requests {:?}", picture_facts(&e), seen.lock().unwrap())).await;
        assert_eq!(asked(&seen, "GET /api/feeds/picture?"), 1, "asked once");
        server.abort();
        e.shutdown();
    }

    // ---- K54: no subscription, no alert, also just after an unsubscribe

    /// A hub that answers each connection in its own task, so a held answer
    /// doesn't stop the next request. Each request takes the next answer
    /// queued for its path (500 once they run out); an answer marked held
    /// waits for `release`. Every request line is recorded.
    #[allow(clippy::type_complexity)]
    async fn held_hub(
        routes: Vec<(&'static str, Vec<(serde_json::Value, bool)>)>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>, std::sync::Arc<tokio::sync::Notify>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let release = std::sync::Arc::new(tokio::sync::Notify::new());
        type Queue = Vec<(&'static str, std::collections::VecDeque<(serde_json::Value, bool)>)>;
        let routes: std::sync::Arc<std::sync::Mutex<Queue>> = std::sync::Arc::new(std::sync::Mutex::new(routes.into_iter().map(|(p, a)| (p, a.into())).collect()));
        let (log, gate) = (seen.clone(), release.clone());
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = l.accept().await else { return };
                let (log, gate, routes) = (log.clone(), gate.clone(), routes.clone());
                tokio::spawn(async move {
                    let mut bytes = Vec::new();
                    let mut buf = [0u8; 8192];
                    let split = loop {
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        if n == 0 {
                            return;
                        }
                        bytes.extend_from_slice(&buf[..n]);
                        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&bytes[..split]).to_string();
                    let len = head.to_ascii_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    while bytes.len() < split + len {
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        if n == 0 {
                            return;
                        }
                        bytes.extend_from_slice(&buf[..n]);
                    }
                    let line = head.lines().next().unwrap_or_default().to_owned();
                    let path = line.split(' ').nth(1).unwrap_or_default().split('?').next().unwrap_or_default().to_owned();
                    let answer = routes.lock().unwrap().iter_mut().find(|(p, _)| path == *p).and_then(|(_, q)| q.pop_front());
                    log.lock().unwrap().push(line);
                    let (status, data) = match answer {
                        Some((a, held)) => {
                            if held {
                                gate.notified().await;
                            }
                            (200, a.to_string())
                        }
                        None => (500, json!({ "code": "internal", "detail": "no answer queued" }).to_string()),
                    };
                    let _ = sock
                        .write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", data.len(), data).as_bytes())
                        .await;
                });
            }
        });
        (url, seen, release, handle)
    }

    fn unsubscribed_answer() -> serde_json::Value {
        json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "3", "duplicate": false })
    }

    /// K54 ("what was queued before must not alert after"): a delivery page
    /// asked for while subscribed, whose answer comes after the unsubscribe's
    /// answer was kept, alerts nothing and writes no cursor of the gone
    /// subscription back onto the row.
    #[tokio::test]
    async fn a_delivery_page_heard_after_the_unsubscribes_answer_alerts_nothing_and_keeps_no_cursor() {
        let (e, host) = rec_engine();
        let (url, seen, release, server) = held_hub(vec![
            ("/api/feeds/delivery", vec![(delivery_page(json!([delivered_change(5)]), "M1"), true)]),
            ("/api/feeds/state", vec![(unsubscribed_answer(), false)]),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        let meanwhile = async {
            wait_until("the delivery request in flight", || asked(&seen, "POST /api/feeds/delivery ") == 1, || format!("{:?}", seen.lock().unwrap())).await;
            e.feed_unsubscribe(&key).await.unwrap();
            assert_eq!(e.feeds().unwrap()[0].state, "inspecting", "the unsubscribe's answer is kept");
            release.notify_one();
        };
        let (drained, ()) = tokio::join!(e.drain_feed(ID, "build", false), meanwhile);
        drained.unwrap();
        assert!(incoming(&host).is_empty(), "K54: the page of a gone subscription alerts nothing: {:?}", incoming(&host));
        let w = e.store.feed_window(ID, "build", &e.me().address()).unwrap().unwrap();
        assert_eq!((w.subscribed, w.delivery_cursor.as_deref()), (false, None), "no cursor of the gone subscription is written back");
        server.abort();
        e.shutdown();
    }

    /// K54: a page heard while subscribed whose alert is still owed when the
    /// unsubscribe's answer is kept (here the drain waits on its resolve for
    /// a name change) alerts nothing: the alert goes only to a feed that is
    /// subscribed when it is said.
    #[tokio::test]
    async fn an_alert_owed_when_the_unsubscribes_answer_is_kept_is_not_said() {
        let (e, host) = rec_engine();
        let (url, seen, release, server) = held_hub(vec![
            ("/api/feeds/delivery", vec![(delivery_page(json!([delivered_change(5), { "type": "name", "at": "2026-12-17T11:20:00Z" }]), "M1"), false)]),
            ("/api/feeds/resolve", vec![(head(true, "off", "3", "5"), true)]),
            ("/api/feeds/state", vec![(unsubscribed_answer(), false)]),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        let meanwhile = async {
            wait_until("the drain's resolve in flight", || asked(&seen, "GET /api/feeds/resolve?") == 1, || format!("{:?}", seen.lock().unwrap())).await;
            e.feed_unsubscribe(&key).await.unwrap();
            release.notify_one();
        };
        let (drained, ()) = tokio::join!(e.drain_feed(ID, "build", false), meanwhile);
        drained.unwrap();
        let ids: Vec<String> = e.store.feed_posts(ID, "build", &e.me().address()).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["p5"], "the page came while subscribed: its post is kept");
        assert!(incoming(&host).is_empty(), "K54: no alert for a feed that isn't subscribed when it is said: {:?}", incoming(&host));
        server.abort();
        e.shutdown();
    }

    // ---- K54, lead m0bf119bafb3d: wherever this device learns that a
    // subscription ended, `Feed{key}` fires once the row says so (the shells
    // close a feed's notification on `Feed` when it counts nothing unread)

    fn feed_said(host: &RecHost, key: &str) -> bool {
        host.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Feed { key: k, .. } if k == key))
    }

    fn not_subscribed(e: &Engine) -> bool {
        e.store.feed_window(ID, "build", &e.me().address()).unwrap().is_none_or(|w| !w.subscribed)
    }

    /// Another device's unsubscribe, heard through the `state` hint.
    #[tokio::test]
    async fn an_unsubscribe_heard_through_a_state_hint_fires_the_feeds_event() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![(200, head(true, "off", "3", "4"))]).await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        assert_eq!(hub.await.unwrap().len(), 1);
        assert!(not_subscribed(&e));
        assert!(feed_said(&host, &key), "K54: Feed{{key}} after the subscription ended: {:?}", host.0.lock().unwrap());
        e.shutdown();
    }

    /// The drain's 409 whose resolve says `off`.
    #[tokio::test]
    async fn a_stale_delivery_cursor_whose_resolve_says_off_fires_the_feeds_event() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "not subscribed" })),
            (200, head(true, "off", "5", "8")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", false).await.unwrap();
        assert_eq!(hub.await.unwrap().len(), 2);
        assert!(not_subscribed(&e));
        assert!(feed_said(&host, &key), "K54: Feed{{key}} after the subscription ended: {:?}", host.0.lock().unwrap());
        e.shutdown();
    }

    /// "Remove from list" on a subscribed feed (it unsubscribes too).
    #[tokio::test]
    async fn removing_a_subscribed_feed_from_the_list_fires_the_feeds_event() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![(200, json!({ "feed_id": "build", "mode": "off", "listed": false, "rev": "3", "duplicate": false }))]).await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.feed_remove_from_list(&key).await.unwrap();
        assert_eq!(hub.await.unwrap().len(), 1);
        assert!(not_subscribed(&e));
        assert!(feed_said(&host, &key), "K54: Feed{{key}} after the subscription ended: {:?}", host.0.lock().unwrap());
        e.shutdown();
    }

    /// "Remove from list" on a subscribed feed its hub doesn't have (404):
    /// the row goes here, and with it the subscription.
    #[tokio::test]
    async fn removing_a_subscribed_feed_its_hub_does_not_have_fires_the_feeds_event() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![(404, json!({ "code": "feed_not_found", "detail": "no such feed" }))]).await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.feed_remove_from_list(&key).await.unwrap();
        assert_eq!(hub.await.unwrap().len(), 1);
        assert!(e.store.feed_window(ID, "build", &e.me().address()).unwrap().is_none(), "the row went");
        assert!(feed_said(&host, &key), "K54: Feed{{key}} after the subscription ended: {:?}", host.0.lock().unwrap());
        e.shutdown();
    }

    // ---- 5b: "only mentions and replies notify me" (K56, addendum 6, data model rev 7)

    fn refs_head(mode: &str, refs: bool, rev: &str, head_seq: &str) -> serde_json::Value {
        let mut h = head(true, mode, rev, head_seq);
        if refs {
            h["feed"]["state"]["references_only"] = true.into();
        }
        h
    }

    /// A subscribed row under the choice, at `rev` "2".
    fn subscribed_refs(e: &Engine, url: &str) -> String {
        let f: crate::hub_feeds::HubFeed = serde_json::from_value(refs_head("subscribe", true, "2", "0")["feed"].clone()).unwrap();
        e.store.hear_feed(url, ID, &f).unwrap();
        format!("#{ID}/build")
    }

    fn unmarked_page(seqs: &[u64]) -> serde_json::Value {
        json!({ "changes": seqs.iter().map(|s| delivered_change(*s)).collect::<Vec<_>>(), "cursor": "M1", "more": false, "reset": false, "truncated": false })
    }

    /// Another device changes only the choice: the `state` hint's resolve
    /// carries it with an unmoved `rev`, and the row takes it.
    #[tokio::test]
    async fn a_state_hint_that_moves_only_the_choice_updates_the_row() {
        let (e, _host) = rec_engine();
        let (url, hub) = mock_hub(vec![(200, refs_head("subscribe", true, "2", "0")), (200, unmarked_page(&[]))]).await;
        attach_hub(&e, &url, true);
        subscribed(&e, &url, &[]);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        assert_eq!(hub.await.unwrap().len(), 2);
        assert!(e.feeds().unwrap()[0].references_only, "the choice came with the same rev");
        e.shutdown();
    }

    /// Addendum 6: turned off on another device, the choice alerts nothing
    /// that came before the change: the floor rises to the head the hint's
    /// resolve states (9), so 7 stays quiet and 10 alerts.
    #[tokio::test]
    async fn the_choice_turned_off_elsewhere_alerts_nothing_that_came_before_it() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![(200, refs_head("subscribe", false, "2", "9")), (200, unmarked_page(&[7, 10]))]).await;
        attach_hub(&e, &url, true);
        subscribed_refs(&e, &url);
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        assert_eq!(hub.await.unwrap().len(), 2);
        assert!(!e.feeds().unwrap()[0].references_only);
        assert_eq!(incoming(&host), [("p10".to_string(), 1, false)], "7 came before the change");
        e.shutdown();
    }

    /// Turned off here: `state` with only `references_only` (no mode, no
    /// listed) at the held rev, then one more resolve whose head is the floor.
    #[tokio::test]
    async fn turning_the_choice_off_here_raises_the_alert_floor_to_the_head_the_hub_states_then() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "feed_id": "build", "mode": "subscribe", "listed": true, "rev": "2", "references_only": false, "duplicate": false })),
            (200, refs_head("subscribe", false, "2", "9")),
            (200, unmarked_page(&[8, 11])),
        ])
        .await;
        attach_hub(&e, &url, true);
        e.store.set_hub_feed_references(&url, true).unwrap();
        let key = subscribed_refs(&e, &url);
        e.feed_set_references_only(&key, false).await.unwrap();
        assert!(!e.feeds().unwrap()[0].references_only);
        e.drain_feed(ID, "build", false).await.unwrap();
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with("POST /api/feeds/state "), "{}", seen[0].line);
        assert_eq!((seen[0].body["if_rev"].clone(), seen[0].body["references_only"].clone()), (json!("2"), json!(false)));
        assert!(seen[0].body.get("mode").is_none() && seen[0].body.get("listed").is_none(), "{}", seen[0].body);
        assert!(seen[1].line.starts_with("GET /api/feeds/resolve?"), "{}", seen[1].line);
        assert_eq!(incoming(&host), [("p11".to_string(), 1, false)], "8 came before the change");
        e.shutdown();
    }

    /// A hub without `feed_references` is never sent the choice; the row says why.
    #[tokio::test]
    async fn the_choice_is_never_sent_to_a_hub_without_the_capability() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![]).await;
        attach_hub(&e, &url, true);
        // the hub's name as its /healthz gave it (add_hub's second argument is when it was added)
        e.store.hub_ok(&url, "Office", None, "2026-12-17T10:00:00Z").unwrap();
        let key = subscribed(&e, &url, &[]);
        let words = "Office can't do this yet (it needs a newer Mail hub).";
        assert_eq!(e.feeds().unwrap()[0].references_unavailable.as_deref(), Some(words));
        assert_eq!(e.feed_set_references_only(&key, true).await.unwrap_err().to_string(), words);
        assert!(hub.await.unwrap().is_empty(), "nothing was sent");
        e.store.set_hub_feed_references(&url, true).unwrap();
        assert_eq!(e.feeds().unwrap()[0].references_unavailable, None);
        e.shutdown();
    }

    /// A feed this device holds as not subscribed: refused, nothing sent.
    #[tokio::test]
    async fn the_choice_on_a_feed_not_subscribed_here_is_refused() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![]).await;
        attach_hub(&e, &url, true);
        e.store.set_hub_feed_references(&url, true).unwrap();
        let key = listed(&e, &url);
        assert_eq!(e.feed_set_references_only(&key, true).await.unwrap_err().to_string(), "Subscribe to this feed first.");
        assert!(hub.await.unwrap().is_empty());
        e.shutdown();
    }

    /// The hub refuses (422) because the account went off meanwhile: the
    /// head comes first (the row turns inspected, K54 closes what showed),
    /// then the sentence.
    #[tokio::test]
    async fn the_choice_refused_because_the_account_went_off_resolves_then_says_so() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (422, json!({ "code": "invalid", "detail": "references_only needs a subscription" })),
            (200, head(true, "off", "3", "4")),
        ])
        .await;
        attach_hub(&e, &url, true);
        e.store.set_hub_feed_references(&url, true).unwrap();
        let key = subscribed(&e, &url, &[]);
        assert_eq!(e.feed_set_references_only(&key, true).await.unwrap_err().to_string(), "You're not subscribed to this feed any more.");
        assert_eq!(hub.await.unwrap().len(), 2);
        assert_eq!(e.feeds().unwrap()[0].state, "inspecting");
        assert!(feed_said(&host, &key), "K54: Feed{{key}} closes what showed");
        e.shutdown();
    }

    /// A6 and K45: `refresh` (what this reader sees changed) starts delivery
    /// again as a rebuild, reconciled at its end.
    #[tokio::test]
    async fn a_refresh_hint_rebuilds_delivery_and_reconciles() {
        let (e, _host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "changes": [delivered_change(5), delivered_change(6)], "cursor": "M3", "more": false, "reset": false, "truncated": false })),
            (200, json!({ "changes": [delivered_change(6)], "cursor": "M4", "more": false, "reset": false, "truncated": false })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[]);
        e.drain_feed(ID, "build", false).await.unwrap();
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "refresh" }]), false)).await;
        let seen = hub.await.unwrap();
        assert_eq!(seen[1].body["cursor"], json!(""), "from the boundary again");
        assert_eq!(seqs_of(&e, &key), ["6"], "5 is hidden from this reader now");
        e.shutdown();
    }

    /// On connect: every subscribed feed of that hub is drained ("while
    /// Hubchat was off": one summary per feed), and the read marks owed there
    /// go. No `read_state`: the marks of other devices come with a `state`
    /// hint whose `read_rev` moved (the news cursor is kept across sessions).
    #[tokio::test]
    async fn on_connect_subscribed_feeds_are_drained_as_catch_up_and_owed_marks_go() {
        let (e, host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "changes": [delivered_change(5), delivered_change(6)], "cursor": "M1", "more": false, "reset": false, "truncated": false })),
            (200, visit("p6")),
            (200, head(true, "subscribe", "1", "6")),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[delivered(4)]);
        e.store.feed_shown(ID, "build", &["p4".into()], &e.me().address()).unwrap();
        e.feeds_on_connect(&url).await;
        assert_eq!(e.feeds().unwrap()[0].unread, 2, "5 and 6 are unread");
        // the next request the hub sees is ours, not a read_state
        let _ = e.resolve_feed(&url, "build").await;
        let seen = hub.await.unwrap();
        assert!(seen[1].line.starts_with("POST /api/feeds/mark_read "));
        assert!(seen[2].line.starts_with("GET /api/feeds/resolve?"), "no read_state on connect: {}", seen[2].line);
        assert_eq!(seen[1].body["ids"], json!(["p4"]));
        assert_eq!(seqs_of(&e, &key), ["4", "5", "6"]);
        assert_eq!(incoming(&host), [("p6".to_string(), 2, true)]);
        e.shutdown();
    }

    // ---- read_state (P7: the read marks of the account's other devices)

    /// P7's own case: prefix 4, runs 9 to 10 and 13 to 14, a page at a time;
    /// another device marks 5 to 8 between the pages, so the second page is
    /// 409 `revision`: start again. The marks are kept only after the last
    /// page: 11 and 12 stay unread.
    #[tokio::test]
    async fn read_state_pages_restart_on_a_changed_revision_and_apply_only_after_the_last_page() {
        let (e, _host) = rec_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "read_rev": "3", "read_through": "4", "runs": [["9", "10"]], "next": "R1" })),
            (409, json!({ "code": "feed_conflict", "reason": "revision", "rev": "4", "detail": "marks changed" })),
            (200, json!({ "read_rev": "4", "read_through": "10", "runs": [["13", "14"]], "next": null })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let delivered: Vec<serde_json::Value> = (1..=14).map(delivered).collect();
        let key = subscribed(&e, &url, &delivered);
        e.sync_read_state(ID, "build").await.unwrap();
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with("GET /api/feeds/read_state?"), "{}", seen[0].line);
        assert!(seen[1].line.contains("after=R1"), "{}", seen[1].line);
        assert!(!seen[2].line.contains("after="), "started again: {}", seen[2].line);
        let unread: Vec<String> = e.feed_timeline(&key).unwrap().posts.into_iter().filter(|p| p.unread).map(|p| p.seq).collect();
        assert_eq!(unread, ["11", "12"]);
        assert_eq!(e.feeds().unwrap()[0].unread, 2);
        e.shutdown();
    }

    /// P7: a `state` hint whose `read_rev` moved fetches the marks; one that
    /// didn't asks nothing more.
    #[tokio::test]
    async fn a_state_hint_with_a_moved_read_rev_fetches_the_marks() {
        let (e, _host) = rec_engine();
        let mut moved = head(true, "subscribe", "2", "3");
        moved["feed"]["state"]["read_rev"] = json!("7");
        let (url, hub) = mock_hub(vec![
            (200, moved.clone()),
            (200, json!({ "read_rev": "7", "read_through": "2", "runs": [], "next": null })),
            (200, moved),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = subscribed(&e, &url, &[delivered(1), delivered(2), delivered(3)]);
        e.store.restart_delivery(ID, "build", false).unwrap();
        e.store.hear_delivery_page(ID, "build", &serde_json::from_value(json!({ "changes": [], "cursor": "M1" })).unwrap(), &e.me().address()).unwrap();
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        e.hear_feed_news(&url, &news(json!([{ "feed_id": "build", "type": "state" }]), false)).await;
        assert_eq!(hub.await.unwrap().len(), 3, "the second hint: resolve only");
        let unread: Vec<String> = e.feed_timeline(&key).unwrap().posts.into_iter().filter(|p| p.unread).map(|p| p.seq).collect();
        assert_eq!(unread, ["3"]);
        e.shutdown();
    }

    // ---- feedSubscribers (A3) and feedFiles (store only)

    /// The info panel's subscribers, a page at a time, as the hub shows them;
    /// a changed roster (409) is refused so the panel starts again.
    #[tokio::test]
    async fn subscribers_come_a_page_at_a_time_and_a_changed_roster_starts_again() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, json!({ "items": [{ "from": "dev.11abcd", "author_ref": "u5" }, { "from": "team.123abc", "author_ref": "u2" }], "count": 3, "next": "F1" })),
            (409, json!({ "code": "feed_conflict", "reason": "scope", "detail": "roster changed" })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let page = e.feed_subscribers(&key, None).await.unwrap();
        assert_eq!(page.rows.iter().map(|r| (r.address.as_str(), r.author_ref.as_str())).collect::<Vec<_>>(), [("dev.11abcd", "u5"), ("team.123abc", "u2")]);
        assert_eq!((page.count, page.next.as_deref()), (3, Some("F1")));
        assert_eq!(e.feed_subscribers(&key, Some("F1")).await.unwrap_err().to_string(), SCOPE_WORDS);
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with("GET /api/feeds/subscribers?"), "{}", seen[0].line);
        assert!(seen[1].line.contains("cursor=F1"), "{}", seen[1].line);
        e.shutdown();
    }

    /// The info panel's files: stored posts with files, newest first, no hub
    /// call; a post without files or removed is left out.
    #[tokio::test]
    async fn the_files_panel_lists_stored_posts_with_files_newest_first() {
        let e = test_engine();
        let (url, _hub) = mock_hub(vec![]).await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let with_file = |seq: u64| {
            let mut p = page_post(seq, true);
            p["files"] = json!([{ "id": format!("a{seq}"), "name": format!("f{seq}.txt"), "bytes": "10", "mime": "text/plain", "sha256": "0".repeat(64) }]);
            p
        };
        cache(&e, &[with_file(1), page_post(2, true), with_file(3), with_file(4)]);
        e.store.remove_feed_post(ID, "build", "p4").unwrap();
        let page = e.feed_files(&key, None).unwrap();
        assert_eq!(page.posts.iter().map(|p| (p.id.as_str(), p.files.len())).collect::<Vec<_>>(), [("p3", 1), ("p1", 1)]);
        assert_eq!(page.next, None);
        e.shutdown();
    }

    /// 2b item 1 (the write path's seam, lead mf011c05fb4a2): the window shows its own posts not on the hub
    /// yet after the cached ones (`feed_outbox_posts`), and each file's download state (`feed_download_status`).
    #[tokio::test]
    async fn the_window_shows_the_outbox_after_the_cache_and_each_files_download() {
        let e = test_engine();
        let (url, _hub) = mock_hub(vec![]).await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        let mut with_file = page_post(1, true);
        with_file["files"] = json!([{ "id": "a1", "name": "f1.txt", "bytes": "10", "mime": "text/plain", "sha256": "0".repeat(64) }]);
        cache(&e, &[with_file, page_post(2, true)]);
        e.store.queue_feed_post(ID, "build", "o1", "not on the hub yet", None, &crate::engine::now()).unwrap();
        let local = e.store.feed_posts(ID, "build", &e.me().address()).unwrap()[0].files[0].local_id.clone();
        assert!(e.store.queue_feed_download(ID, "build", "p1", &local, "part", "dest", true).unwrap());
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!(t.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p1", "p2", "o1"], "the outbox after the cache");
        let status = e.store.feed_download_status(ID, "build").unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(t.posts[0].files[0].download.as_ref(), Some(&status[0].1), "the file's download state");
        assert_eq!(e.feed_open(&key).unwrap().posts.len(), 3, "feedOpen answers the same window");
        e.shutdown();
    }

    /// An outbox reply quotes as a cached one does, from the table, also a
    /// post below the window's floor (lead's 2b addition to hand-in 3): shown,
    /// removed, not on this device.
    #[tokio::test]
    async fn an_outbox_reply_quotes_from_the_cache_also_below_the_floor() {
        let e = test_engine();
        let (url, _hub) = mock_hub(vec![]).await;
        attach_hub(&e, &url, true);
        let key = listed(&e, &url);
        cache(&e, &[page_post(1, true), page_post(2, true), page_post(3, true), page_post(4, true)]);
        assert!(e.store.remove_feed_post(ID, "build", "p2").unwrap());
        assert!(e.store.feed_trim(ID, "build", 2).unwrap(), "p1 and p2 below the floor");
        let now = crate::engine::now();
        e.store.queue_feed_post(ID, "build", "o1", "to p1", Some("p1"), &now).unwrap();
        e.store.queue_feed_post(ID, "build", "o2", "to p2", Some("p2"), &now).unwrap();
        e.store.queue_feed_post(ID, "build", "o3", "to p9", Some("p9"), &now).unwrap();
        let t = e.feed_timeline(&key).unwrap();
        assert_eq!(t.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p3", "p4", "o1", "o2", "o3"]);
        let quote = |id: &str| t.posts.iter().find(|p| p.id == id).unwrap().quote.clone();
        let q = |id: &str, seq: Option<&str>, from: Option<&str>, preview: Option<&str>| {
            Some(crate::store::FeedQuote { id: id.into(), seq: seq.map(Into::into), from: from.map(Into::into), preview: preview.map(Into::into) })
        };
        assert_eq!(quote("o1"), q("p1", Some("1"), Some("team.123abc"), Some("post 1")), "shown, from below the floor");
        assert_eq!(quote("o2"), q("p2", Some("2"), None, None), "removed");
        assert_eq!(quote("o3"), q("p9", None, None, None), "not on this device");
        e.shutdown();
    }

    // ---- findFeeds (K12, K36)

    /// `#` and `@feed:`: the hub's `list` with `q`; the feeds of your list
    /// first, then the others, each in slug order; a hub that can't be asked
    /// is named with why, and nothing is listed.
    #[tokio::test]
    async fn finding_feeds_puts_yours_first_and_names_the_hubs_it_could_not_ask() {
        let e = test_engine();
        let feed = |id: &str, mode: &str, listed: bool| json!({ "id": id, "name": null, "state": { "mode": mode, "listed": listed, "rev": "1" } });
        let (url, hub) = mock_hub(vec![(200, json!({ "items": [feed("bugs", "off", false), feed("build", "off", true), feed("bumps", "subscribe", true)], "next": null }))]).await;
        attach_hub(&e, &url, true);
        listed(&e, &url);
        e.store.add_hub("http://127.0.0.1:9/", "2026-12-17T10:00:00Z").unwrap();
        e.store.hub_ok("http://127.0.0.1:9/", "Lab", None, "2026-12-17T10:00:00Z").unwrap();
        e.store.set_hub_feeds("http://127.0.0.1:9/", Some("3e7a9b10-55aa-4c1d-8b2e-fedcba987654"), false, None).unwrap();
        let found = e.find_feeds("#Bu").await.unwrap();
        let hits: Vec<(&str, bool, &str)> = found.hits.iter().map(|h| (h.slug.as_str(), h.listed, h.state.as_str())).collect();
        assert_eq!(hits, [("build", true, "inspecting"), ("bugs", false, "inspecting"), ("bumps", false, "subscribed")]);
        assert_eq!(found.unavailable.iter().map(|u| u.reason.as_str()).collect::<Vec<_>>(), ["Lab has no feeds (it needs Mail hub 2.11.0 or later)."]);
        let seen = hub.await.unwrap();
        assert!(seen[0].line.starts_with("GET /api/feeds?"), "{}", seen[0].line);
        assert!(seen[0].line.contains("q=bu"), "{}", seen[0].line);
        assert_eq!(e.feeds().unwrap().len(), 1, "a search lists nothing");
        e.shutdown();
    }

    /// The Directory's Feeds filter (the user's request 2026-12-19): a visit
    /// with nothing typed browses each hub's list once (`list` without `q`),
    /// and one search asks it once more with `q`. Nothing else goes to the
    /// hub: no resolve or picture per feed, and nothing is listed.
    #[tokio::test]
    async fn the_directory_asks_each_hub_once_per_visit_and_once_per_search() {
        let e = test_engine();
        let feed = |id: &str, name: Option<&str>| json!({ "id": id, "name": name, "picture_at": "2026-12-19T10:00:00Z", "state": null });
        let (url, hub) = mock_hub(vec![
            (200, json!({ "items": [feed("design", Some("Design")), feed("design-review", None), feed("zines", None)], "next": null })),
            (200, json!({ "items": [feed("design", Some("Design")), feed("design-review", None)], "next": null })),
        ])
        .await;
        attach_hub(&e, &url, true);
        let visit = e.find_feeds("").await.unwrap();
        assert_eq!(visit.hits.iter().map(|h| h.slug.as_str()).collect::<Vec<_>>(), ["design", "design-review", "zines"]);
        assert!(visit.unavailable.is_empty(), "{:?}", visit.unavailable);
        let search = e.find_feeds("Des").await.unwrap();
        assert_eq!(search.hits.iter().map(|h| h.slug.as_str()).collect::<Vec<_>>(), ["design", "design-review"]);
        assert!(search.hits.iter().all(|h| h.picture.is_none() && !h.listed), "no picture without a row, nothing listed");
        let seen = hub.await.unwrap();
        assert_eq!(seen.len(), 2, "{:?}", seen.iter().map(|s| s.line.as_str()).collect::<Vec<_>>());
        assert!(seen[0].line.starts_with("GET /api/feeds") && !seen[0].line.contains("q="), "{}", seen[0].line);
        assert!(seen[1].line.starts_with("GET /api/feeds?") && seen[1].line.contains("q=des"), "{}", seen[1].line);
        assert!(e.feeds().unwrap().is_empty(), "browsing lists nothing");
        e.shutdown();
    }

    // ---- feedRefs (K18, K19, K23; the shared fixture)

    /// Every `parse` row of the shared fixture: a feed mention or not one.
    #[test]
    fn the_mention_parser_follows_every_parse_row_of_the_shared_fixture() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../tools/feed-mention-fixture.json")).unwrap();
        let rows = fx["parse"].as_object().unwrap();
        assert!(rows.len() >= 60);
        for (text, want) in rows {
            let got = parse_feed_mention(text);
            match want.get("kind").and_then(|k| k.as_str()) {
                Some("feed") => {
                    let (hub, slug) = got.unwrap_or_else(|| panic!("{text} is a feed mention"));
                    let want_hub = want["hub"].as_str().map(|h| match h.split_once('_') {
                        Some((_, id)) => HubPart::Id(id.into()),
                        None if h.len() >= 8 && u128::from_str_radix(h, 16).is_ok() => HubPart::Id(h.into()),
                        None => HubPart::Name(h.into()),
                    });
                    assert_eq!(hub, want_hub, "{text}");
                    assert_eq!(slug, want["id"].as_str().unwrap(), "{text}");
                }
                _ => assert!(got.is_none(), "{text} is not one"),
            }
        }
    }

    /// Every `resolve` row that the reader's hubs decide (a hub part, or the
    /// hub that carried the message); the bare rows that need the hubs'
    /// answers are the next test's.
    #[test]
    fn the_hub_a_mention_names_follows_the_shared_fixtures_resolve_rows() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../tools/feed-mention-fixture.json")).unwrap();
        let id = |h: &str| fx["_hubs"][h].as_str().unwrap().to_owned();
        let mut ran = 0;
        for row in fx["resolve"].as_array().unwrap() {
            if row.get("feeds").is_some() {
                continue;
            }
            let saved: Vec<Reach> = row["hubs"].as_array().unwrap().iter().enumerate()
                .map(|(i, h)| Reach { url: format!("http://{}-{i}/", h.as_str().unwrap()), name: String::new(), enabled: true, hub_id: Some(id(h.as_str().unwrap())),
                    names: match row["unknown"].as_array().is_some_and(|u| u.contains(h)) {
                        true => crate::hub_names::HubNames::unknown(),
                        false => serde_json::from_value(fx["_names"][h.as_str().unwrap()].clone()).unwrap_or_default(),
                    },
                    feeds: true, references: false })
                .collect();
            let via = row["via"].as_str().map(|v| saved.iter().find(|r| r.hub_id.as_deref() == Some(id(v).as_str())).unwrap().url.clone());
            let (part, _) = parse_feed_mention(row["mention"].as_str().unwrap()).unwrap();
            let on = row["writer"].as_array().map(|w| w.iter().map(|h| id(h.as_str().unwrap())).collect::<Vec<_>>());
            let on = on.map(|on| saved.iter().filter(|h| on.contains(h.hub_id.as_ref().unwrap())).map(|h| h.url.as_str()).collect::<Vec<_>>());
            let got = match mention_hubs(part.as_ref(), via.as_deref(), on.as_deref(), &saved) {
                Ok(urls) if urls.len() == 1 => saved.iter().find(|h| h.url == urls[0]).unwrap().hub_id.clone().unwrap(),
                Ok(_) => "ask".to_owned(),
                Err(RefMiss::NoHub) => "no_hub".to_owned(),
                Err(RefMiss::Ambiguous) => "ambiguous".to_owned(),
                Err(RefMiss::Unproven) => "unproven".to_owned(),
                Err(RefMiss::Unsure(_)) => "unsure".to_owned(),
                Err(RefMiss::Off(h)) => panic!("{h} is on"),
            };
            let want = match row["result"].get("hub").and_then(|h| h.as_str()) {
                Some(h) => id(h),
                None => row["result"]["error"].as_str().unwrap().to_owned(),
            };
            assert_eq!(got, want, "{row}");
            ran += 1;
        }
        assert!(ran >= 48, "{ran}");
    }

    /// A hub turned off on this device still holds its name: no other hub is taken for it.
    #[test]
    fn a_name_that_only_a_hub_turned_off_can_mean_is_never_another_hubs() {
        let hub = |url: &str, enabled: bool, id: &str, name: &str| Reach {
            url: url.into(), name: format!("Hub {url}"), enabled, hub_id: Some(id.into()),
            names: crate::hub_names::HubNames { slug: Some(name.into()), former: vec![], unknown: false }, feeds: true, references: false,
        };
        let part = HubPart::Name("star-hub".into());
        let saved = [hub("a", false, "aa", "star-hub"), hub("b", true, "bb", "star-hub")];
        assert_eq!(mention_hubs(Some(&part), Some("a"), Some(&[]), &saved), Err(RefMiss::Off("Hub a".into())), "carried by the hub that is off");
        assert_eq!(mention_hubs(Some(&part), None, None, &saved), Err(RefMiss::Ambiguous));
        // one hub under two saved URLs: the one that is on
        let saved = [hub("a", false, "aa", "star-hub"), hub("b", true, "aa", "star-hub")];
        assert_eq!(mention_hubs(Some(&part), Some("a"), Some(&[]), &saved), Ok(vec!["b".into()]));
    }

    /// A short name in someone else's text opens only where its writer is, follows that hub's list of people, and is
    /// kept per writer; my own text needs no proof. Copy mention's text is mine: digits once two of my hubs share it.
    #[tokio::test]
    async fn a_mention_by_short_name_opens_only_where_its_writer_is() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![(200, head(true, "off", "1", "3")), (200, head(true, "off", "1", "3")), (200, head(true, "off", "1", "3"))]).await;
        attach_hub(&e, &url, true);
        let names = |s: &str| crate::hub_names::HubNames { slug: Some(s.into()), former: vec!["old-name".into()], unknown: false };
        e.store.set_hub_names(&url, &names("star-hub")).unwrap();
        let asks = |m: &str, w: Option<&str>| RefAsk { mention: m.into(), via: None, writer: w.map(Into::into) };
        let status = |r: &[FeedRef]| r.iter().map(|r| r.status.clone()).collect::<Vec<_>>();
        let all = [asks("@feed:star-hub/build", Some("pat.4d5e6f")), asks("@feed:star-hub/build", None), asks("@feed:old-name/build", Some(&e.me().address()))];
        let got = e.feed_refs(&all).await.unwrap();
        assert_eq!(status(&got), ["unproven", "found", "found"]);
        assert_eq!(got[0].reason.as_deref(), Some("You're on a hub called star-hub, but the writer isn't, so this may be a different one."));
        assert_eq!(got[2].own_mention.as_deref(), Some("@feed:star-hub/build"), "the present name");
        // the writer joins
        let pat: crate::hub::RosterEntry = serde_json::from_value(json!({ "slug": "pat.4d5e6f", "kind": "person", "org_name": "Pat" })).unwrap();
        e.store.set_roster(&url, &[pat]).unwrap();
        e.recheck_feed_refs();
        assert_eq!(e.feed_refs.lock().unwrap().len(), 2, "only the answer that changed is dropped");
        assert_eq!(status(&e.feed_refs(&all).await.unwrap()), ["found", "found", "found"]);
        // a second hub with this name
        e.store.add_hub("http://other.invalid:7370/", "Other").unwrap();
        e.store.set_hub_feeds("http://other.invalid:7370/", Some("0b7e11aa-0000-4000-8000-000000000001"), true, None).unwrap();
        // until it tells its names it may have this one: my own text opens nothing, and I write digits
        let got = e.feed_refs(&all[..2]).await.unwrap();
        assert_eq!(status(&got), ["found", "unsure"]);
        assert_eq!(got[1].reason.as_deref(), Some("http://other.invalid:7370 hasn't told Hubchat its short name yet, and it may be the one that is meant."));
        assert_eq!(got[0].own_mention.as_deref(), Some("@feed:star-hub_96f6f4/build"));
        e.store.set_hub_names("http://other.invalid:7370/", &names("star-hub")).unwrap();
        let got = e.feed_refs(&all[..2]).await.unwrap();
        assert_eq!(status(&got), ["found", "ambiguous"]);
        assert_eq!(got[0].own_mention.as_deref(), Some("@feed:star-hub_96f6f4/build"));
        assert_eq!(hub.await.unwrap().len(), 3);
        e.shutdown();
    }

    /// A chip's answer comes from its hub's `resolve`, is kept for the
    /// window's life (asked once), and a feed the operator removed answers gone.
    #[tokio::test]
    async fn mention_chips_resolve_once_and_say_missing_or_gone_with_the_windows_words() {
        let e = test_engine();
        let (url, hub) = mock_hub(vec![
            (200, head(true, "off", "1", "3")),
            (404, json!({ "code": "feed_not_found", "detail": "no such feed" })),
            (410, json!({ "code": "feed_gone", "detail": "removed" })),
        ])
        .await;
        attach_hub(&e, &url, true);
        e.store.hub_ok(&url, "Office", None, "2026-12-17T10:00:00Z").unwrap();
        let asks = |m: &str| RefAsk { mention: m.into(), via: Some(url.clone()), writer: Some("pat.4d5e6f".into()) };
        let refs = e.feed_refs(&[asks("@feed:build"), asks("@feed:build"), asks("@feed:nope"), asks("@feed:old"), RefAsk { mention: "@feed:Bad".into(), ..Default::default() }]).await.unwrap();
        let got: Vec<(&str, Option<&str>, Option<&str>)> = refs.iter().map(|r| (r.status.as_str(), r.name.as_deref(), r.reason.as_deref())).collect();
        assert_eq!(got, [
            ("found", Some("Build updates"), None),
            ("found", Some("Build updates"), None),
            ("missing", None, Some("There is no #nope on Office.")),
            ("gone", None, Some(GONE_WORDS)),
            ("missing", None, Some("That isn't a feed mention.")),
        ]);
        assert_eq!(refs[0].key.as_deref(), Some(format!("#{ID}/build").as_str()));
        assert_eq!(hub.await.unwrap().len(), 3, "the second chip came from the kept answer");
        e.shutdown();
    }
}

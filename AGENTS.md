# Hubchat development invariants

- Rules for changes: threads docs/threads.md, rich messages docs/rich-messages.md, sketches docs/sketches.md, reactions docs/reactions.md, client kinds docs/client-kinds.md, take a photo docs/take-a-photo.md, Android 17 LAN docs/android-local-network.md, secure hubs docs/secure-hubs.md.
- 2026-12-18: A feed has a row the list doesn't hold while a window is open on it (K20; the user's alpha.3 bug: creating
  a feed opened a blank view, no name, no composer). A feed confirmed in the create step (`openFeed` with `create`) is
  `pending_create` and stays out of `feeds()` until a post is queued, so the window can't take its row from the list
  alone. `feedRow(key)` (`hc_feed_row`, `Engine::feed_row_of`) answers the row `openFeed` answers with (the same
  `unavailable`, `pending_create`, `name` from the create step) for any feed this device holds, listed or not; `null`
  for a key with no row, an error for one that isn't a feed key; it asks the hub nothing. Every call the view makes on
  mount (`feedRow`, `feedTimeline`, `feedOpen`, the composer's `draft` and `draftAnswers`) answers for such a feed
  without an error and without a hub request. The mock answers it as the core (a known feed's row, else a create
  step's `pendingRow`, else `null`). [decided: lead m6f9250c0ffa8 (the seam); feeds-data-model.md rev 8; verified:
  engine_feeds_write test a_feed_confirmed_in_the_create_step_has_its_row_before_the_list_holds_it]
- 2026-12-18: K60: a `pending_create` feed's row is `empty` and sorts by its newest waiting post (null with none); a post
  queued in it sends `feeds`; it stays out of `recent_feeds` (tray, Jump List, shortcuts: their link can't open it).
  Details: feeds-data-model.md rev 9. [verified: k60_a_pending_feed_*, feeds-mock-write.test.ts]
- 2026-12-18: "Only mentions and replies notify me" (feeds 5b, K56; Mail hub feature `feed_references`; data model
  rev 7). The hub marks each post that references the reader (a `@net:` mention of their address or a reply to their
  post, K57) and keeps the account's choice `references_only` per feed; delivery stays COMPLETE, so the window, its
  counts and its paging don't change (K45, K47, K48). The core keeps the choice on `feeds.references_only` and the
  mark on `feed_posts.reference` (migration 34; posts cached before it have no mark and never count). The choice rides
  every head and every `state` receipt (`hear_feed`, `heard_feed_state`, part of the row signature, so a head that
  changes only it is a change); a row that goes off never holds it. Under the choice only a post marked as a reference
  alerts (the delivery alert rule in store_feeds.rs); the shell's numbers come from ONE rule, "unread that would
  alert" (`Store::feed_alerting_unread`, TS `alertingUnread` in lib/feednotify.ts): it closes a shown notification
  (core.rs), decides the tray and taskbar dot (store_tray.rs, `RecentFeed.alerting`) and Web's badge; the row keeps
  `unread` and adds `unread_references` (the badge turns normal while above 0, K56 point 2). When the choice goes from
  on to off (a head, a receipt, or this device's call) nothing at or below the head the hub states then may alert,
  so posts not drained yet stay quiet (addendum 6, 5c option a). A head lifts `alerted_seq` to the head it states IN
  THE SAME STORE TRANSACTION as the flag (`Store::hear_feed_head`; a delivery page waiting on the store's mutex must
  not run between the two); after this device's own call or a receipt, `raise_alert_floor` lifts it to the head a
  resolve states (if that fails, the head this device knows). `feedSetReferencesOnly` (hc_feed_set_references_only)
  sends `state` kind `references` and is never sent to a hub whose last /healthz lacked `feed_references`
  (`references_unavailable`: "<hub name> can't do this yet (it needs a newer Mail hub)." or the row's `unavailable`;
  kept per saved URL beside `feeds` and forgotten with it); not subscribed here: "Subscribe to this feed first."; the
  hub's 422 not-subscribed: resolve, then "You're not subscribed to this feed any more.". The browser mock answers it
  (default unchanged; `?feedchoice=1` puts shop-app, with one unread reference, and build, with none, under the choice; `?feedrefs=0` drops the feature). [decided: user via
  feeds-design rev 17, 5b-contract-addendum rev 1, K56, K57; lead m557932274f68 (rev 7 and sentence 1); verified:
  store_feeds tests going_off_clears_the_references_choice, a_head_that_turns_the_choice_off_raises_the_floor_*, under_the_choice_a_delivery_page_alerts_only_*,
  every_cached_post_keeps_its_mark_*, the_references_capability_*; engine_feeds 5b tests; tools/feed-web-push.test.ts]
- 2026-12-18: "Only mentions and replies notify me" in the view (5b, Hubchat 1.9.0). The choice lives ONLY in the menu of
  the feed header's Subscribed button (desktop and Android share `subBtn`): All posts, Only mentions and replies, a
  separator, Unsubscribe; the current mode carries the `check` icon and is a checked `menuitemradio` (`MenuItem.checked`).
  The rules are pure in `lib/feedview.ts` (`subscribedMenu`, `subscribedPick`, `FEED_QUIET_LINE`); the other mode calls
  `feedSetReferencesOnly`, the current one calls nothing. A hub without `feed_references` (`Feed.references_unavailable`)
  shows both choices disabled with that reason; nothing is emulated. The mode's words are the header's line and every
  feed badge's tooltip (`FeedAvatar quiet`); the badge stays the subscribed bell. The row (`feedRowView` `quiet`) keeps its
  number in a grey `.badge.quiet`, the row not bold, while `unread_references` is 0; the normal badge once a reference is
  unread. No info-panel section, no row-menu entry. Absent fields (a Feed from before rev 7) mean false. [decided: user
  via K56 points 2 to 4; data model rev 7; verified: tools/feed-view.test.ts, feeds-list.test.ts]
- 2026-12-18: The core fetches the feed pictures a device owes itself (E2E fault 2: a picture set on one device
  never reached another). The hub's feed record and its delivery carry only `picture_at`, and the window asks
  `feedPicture` only for a row that already names a revision and a sha256, so the window can't do it.
  `Engine::fetch_owed_feed_pictures` (engine_feeds_write.rs) calls `feed_picture` for each owed feed, one at a time
  in the background, never twice at once for one key (`feed_pictures_fetching`), stopping with the engine; a failure
  is logged and left for the next trigger. The pass holding a key checks the rule again after its own fetch and
  asks again while still owed (a change heard mid-request); an ask that leaves the kept record's time where it was
  (no progress), a failure, or `OWED_PICTURE_ASKS` (3) asks end the rounds. Owed (`feed_picture_owed`) is state, not an edge: the row has a
  `picture_at` and either no `picture_meta` or a kept record whose `at` is earlier (the hub writes the three times
  from one column through one formatter, so they compare as text). Three triggers, and nothing else starts a pass:
  a delivery page that moved the picture (end of `drain_feed`), every head heard, and `feeds_on_connect` for the
  hub's feeds on this device. No event starts it, and a fetch that changes nothing fires none, so it can't loop.
  EVERY head goes through `Engine::hear_feed_head`, never the store's directly: a new site that calls
  `Store::hear_feed_head` skips the picture (the `state` hint is how a new device learns the account's feeds).
  `Engine.this` is a `Weak<Engine>` (`Arc::new_cyclic`) so `&self` paths like the sync loop can spawn. [decided:
  lead m30c06907758b, m574df7c1489d; verified: tests/feeds_real_hub.rs steps 8, 9, 11; engine_feeds open_tests
  a_picture_heard_*; engine_feeds_write tests a_resolve_that_hears_a_pictured_head_*, the_owed_pictures_pass_*]
- 2026-12-18: Feeds against the REAL Mail hub (alpha finding #1: Create said "<hub> isn't connected." on a
  connected hub with feeds; no feed test had met a real hub). `crates/hubchat-core/tests/feeds_real_hub.rs` starts
  the `orgtree-mailhub` binary (Mail hub 2.11.0 or later; step 12 of the whole scenario, 5b, needs a hub with `feed_references` and fails on one without) as a loopback child over a private PostgreSQL, two engines
  on their own store files connect through `add_hub`, and every feed step goes through `Engine::feed_call` with the
  shells' argument objects (the api.ts line cited at each call); nothing seeds the store (no `set_hub_feeds`). It
  needs `HUBCHAT_TEST_MAILHUB` (the hub executable) and `HUBCHAT_TEST_PG` (a folder in the Mail hub's `HUB_TEST_PG`
  form: PostgreSQL `bin/` and an initdb'ed `template/data`, superuser `hubtest`, password in `template/password.txt`;
  the feeds team's `tools/make-hub-test-pg.sh <new folder>` makes one). Either unset FAILS with that message, never
  skips, so `cargo test -p hubchat-core --test '*'` (or a bare `cargo test -p hubchat-core`) fails without them. CI
  runs only `--lib` and `--test tls_trust` (build-linux.yml, device-trust.yml), so CI isn't affected. Run it inside a
  kill-on-close Job: the hub and PostgreSQL children are stopped by `Drop` on every way out of a test, but a killed
  test process can't run it. The old `tests/common` helper (a Python hub that no longer exists) skips silently: don't
  copy it. [verified: tests/feeds_real_hub.rs]
- 2026-12-18: A window can be open on a feed your list doesn't hold (alpha.3 user bug: Create opened a blank view).
  A feed confirmed in the create step is `pending_create` and out of `snap.feeds` until a post is queued (K20), so
  a window that looks its feed up in the list finds nothing and draws only the "?" and the Feed chip. Take the open
  window's row from `useFeedRow(key)` (lib/store.ts), never from `snap.feeds`: the list's row, else the core's
  (`api.feedRow`) while it is `pending_create`, else null. It keeps the core's row and reads it again also while
  the list holds the feed (the key, a `feed` event for it, `feeds`, `feed_gone`, `hub`, `attached`; only the newest
  read counts), so it never answers null between the list dropping a pending feed and the core's answer: a
  discarded first post leaves the pending window open, and a feed that exists and leaves the list reads null at
  once and is left (FeedView's onLeave, FeedInfo's onClose). FeedView, FeedInfo and
  Android's FeedMenu use it. [decided: lead m04f57d7f000a; verified: tools/feed-view-entry.tsx create-pending,
  pending-discard, left-the-list]
- 2026-12-17: The open feed (Hubchat 1.9.0, Mail hub feeds; B3). `FeedView.tsx` is a SIBLING of
  `Conversation.tsx`, not a mode of it: both take `Timeline.tsx` (the fit, the jump button, the day and divider
  rows), MessageView (a post drawn as a message through `lib/feedpost.ts`; a `feed` prop adds the sender line
  and "Post removed", K24) and Composer (a `feed` prop). A keystroke renders no row: FeedView's rows are a `useMemo` (as Conversation's msgRows,
  user 2026-11-23) and SenderLine reads only `useContact`/`useHubs`, never `useSnap`. The timeline's scrollTop stays the follow-bottom
  module's alone. The rules are pure in `lib/feedview.ts` (runs, the divider's load under itself, the up jump,
  the texts). `api.feedOpen` means "the reader is looking now" and marks what it reads: call it only while the
  window is read (the layouts' `reading`), once per return, never at a restore behind other windows (K35),
  and once more when the hub takes an own post (queued or sending, then out of the outbox) while the window is
  read, in a feed you don't subscribe to (K52: the receipt itself reads nothing). A failed own post's Delete is
  `feedDiscardPost`; its sentence goes to a toast. A message without a string key is a chat's in attops.
  The chat's file components call through `lib/attops.ts` by the message's key, so a feed's files use the
  same components (a chat's key makes exactly the calls it made before). FeedInfo reads the subscribers (a hub
  call) on open and on your own state's changes only, never per feed event; its files are local. Feed and
  thread pictures share one editor, `PictureModal`. A feed link, Web's `#/feed/<hub_id>/<slug>` and a tapped
  notification open through `lib/feedopen.ts` (the core's openFeed by hub id; K19's words when it can't); a feed link naming
  another identity's `owner` (tray, Jump List, Android shortcuts) opens nothing, as such a chat link (K53). A
  feed that leaves the list closes its info panel and Android's feed screen. Layouts show a feed handed to
  them by B2's `onOpenFeed`; Alt+Up/Down walks feeds too. [decided: user via feeds design rev 14 5.3,
  clarifications K19, K24, K29, K33, K35, K52, K53, P3, K26; verified: tools/feed-view.test.ts, feed-post.test.ts,
  feed-web-push.test.ts, feed-links.test.ts, tools/proof-feed-view.mjs]
- 2026-12-17: Feeds outside the feed's own view (Hubchat 1.9.0, Mail hub feeds; B2). ONE hexagon
  geometry, `lib/hexagon.ts` (the mockup's polygon plus its 10-unit round-joined stroke, lying flat), drawn
  by every shape site: `.av.k-feed` (an SVG mask on its own `::after` layer and on the picture, never on
  the box, so the state badge `.fst` stays whole outside the shape), `.recent-avatar.k-feed` (tray),
  `avatarPng` (`traceHex`; the Jump List keeps its alpha) and the Android launcher (recipe generated from
  hexagon.ts). A feed is asked for by an explicit flag (`avatarFallback(.., feed)`, `FeedAvatar`), never by
  a client kind string ("feed" can be a custom kind). Badge: crossed bell `bell_off` in a hollow ring while
  inspecting, bell on an `--ink` disc once subscribed; neutral greys only. Mentions: `@feed:<8-32
  hex>/<slug>` or bare `@feed:<slug>` is one more kind of orgtreeRefs' grammar (one scanner, one boundary
  rule); `lib/feedRefs.ts` splits it, finds the `#` trigger, ranks the composer's feed list (a plain `@` lists only the feeds of your list and asks no hub, K36; `@feed:` and `#` search the hubs too) and writes the
  plain-text fallback, which every plain-text view of a message uses through `peers.ts` `preview(m, feeds)` /
  `plainText` (quotes, reply banner, forward summary, message info, list rows). md() writes a feed token as `a.oref.fref` (the sanitizer is unchanged);
  FeedMention.tsx draws the chip after render from the core's `feedRefs` (no UI cache; only a message with
  feed tokens listens for its events): pointed ends at
  120 degrees, the outline with NO fill when it can't open (K23). The cases are the feeds team's shared
  fixture, `tools/feed-mention-fixture.json`, pinned byte for byte by Orgtree and the hubtool too: change it
  only through the feeds lead. List: `chatList` takes `feeds` and sorts them by the core's `Feed.sort_at`;
  an inspected feed's row never carries a count. K60: an open `pending_create` feed's row is the window's (`useFeedRow`), added by `withPendingFeed`
  only when `feeds` lacks its key, first (no `sort_at`); its menu (`feedMenuShape`, Android too) is Open and Copy mention. [decided: user via feeds design rev 14 5.1/5.2/5.4/5.5,
  clarifications K18, K23, K24, K34, K36; verified: tools/feed-shape.test.ts, feed-mentions.test.ts,
  feed-chip.test.ts, feeds-list.test.ts, feeds-newchat.test.ts, feeds-composer.test.ts,
  tools/proof-feeds-b2.mjs]
- 2026-12-17: Feeds core (Hubchat 1.9.0, Mail hub feeds; B1). One migration (`feeds.sql`, migration 33),
  `store_feeds.rs`, Hubchat's own hub client `hub_feeds.rs`, `engine_feeds.rs` (window calls) and
  `engine_feeds_drain.rs` (delivery, news, catch-up). Every hub retry key (`op`, the Idempotency-Key of
  read and subscribe) is stored in `feed_ops` BEFORE the request and ended only after its answer is
  stored (A1). A `read` marks what it returns: read only pages shown or about to be shown; delivered
  posts are marked by `feedShown` (owed in `feed_marks_owed`, 100 ids a request, sent on connect too;
  a removed or uncached post owes none, by trigger). What the window shows (`feed_timeline`, `feedOpen` too) is the cached
  posts, then the outbox's (`feed_outbox_posts`), each file with its download (`feed_download_status`); every
  reply, an outbox one too, quotes from the table (`quote_replies`), also a post below the floor. The window (K45): the newest page is read when
  resolve's change position isn't the one kept (`read_changes`), never by the head; every ordinary page
  is the hub's word for its range (`drop_unreturned`); a newest page that joins is followed by one page
  for the window's posts below it, and the window starts again when it doesn't reach them or holds a
  skipped stretch (`feed_gaps`) below. A read's 409 kills every cursor: the edge is forgotten and the
  stretches end with the posts below them (`feed_scope_changed`). Posts leave the cache only through `drop_cached_posts` (B4's
  rule: a running download, a finished local copy, an owed failed-file notice and pending reactions
  stay). A subscribed feed is never read from the newest page: its edge comes from `subscribe` limit 0,
  sent only when resolve says subscribed at the held `rev` (K48). Delivery: one transaction per page
  with its cursor; a reset starts again at once and the rebuild's end reconciles (K40); a 409 resolves
  and restarts or stops (K4); a page that doesn't parse stores nothing and keeps the cursor; one
  `FeedIncoming` per drain, above max(start, alerted_seq), never own posts. K54 (no subscription, no
  alert, also just after an unsubscribe): `hear_delivery_page` keeps nothing of a page for a row that
  is no longer subscribed (no alert, cursor, post or rebuild), and `drain_feed` says its alert only to a
  feed subscribed at that moment, then fires `Feed` if an unsubscribe landed in between, so the shells
  close what showed. Wherever this device learns that a subscription ended (a head, a `state` receipt,
  a row forgotten), `Engine::subscription_ended` fires `Feed` once the row says so, with the row's
  word from before the write: a new site that writes `mode` keeps that pair. Feed news rides the sync's
  `feeds` cursor and is acted on before the cursor moves; work that fails stays due
  (`feed_news_due`, by feed and kind) and is tried again at later sync answers on the
  reactions' ladder. A connect asks no `read_state` (a `state` hint whose `read_rev` moved does). A `list` request
  whose answer never came keeps its feed in the list and goes again on connect with its key (a created
  feed: `list_created_feed`); Remove from list ends it. The recent lists (K20, K53): the tray, the Jump List and Android's shortcuts take the list's
  feeds among the chats by time (`merge_recent`; `recent_feeds`, `shortcut_rows`), kind `feed`, named as the
  window names them; only subscribed feeds' unread lights the dots and joins the taskbar's count; a feed row
  launches `owned_feed_link` (the feed link with the owner), never a chat link; a row's picture is
  `recent_picture` / `recent_picture_fetch` (a feed's the one `feedPicture` keeps per identity). A new table joins `WIPE_FEEDS` and
  `forget_hub`. [decided: user via feeds design rev 14 5.1-5.3, contract A1-A4/A6, clarifications K4,
  K5, K13, K16, K28, K35, K40, K45-K48, K54, P4, P5, P7; verified: store_feeds.rs and engine_feeds.rs tests]
- 2026-12-17: Feeds' write path (Mail hub 2.11.0 `feeds`; docs/feeds-write-path.md).
  Every feed write stores its retry key BEFORE the request (`feed_outbox.op`,
  `feed_files.upload_op`, `body_op`, `feed_pending_reactions.op_key`,
  `feed_ops.op`); a retry resends the same key and arguments; 409 `operation`
  is a refusal, never a new key; no answer for 7 days fails the post (A1).
  A receipt reads nothing, in any feed (K52); a first post's receipt lists
  the feed (`list_created_feed`; its key is owed in the receipt's own
  transaction, `owe_list_in`), then resolves it.
  Feed posts go through the chat's sender loop (`launch_feed_sends`, one per
  feed in order). A feed file is uploaded for one feed only and never shares
  an id or a table with mail (`feed_download_jobs`, not `download_jobs`); the
  staging and download sweepers must see the feed tables
  (`staging_store.rs`, `download_gc_store.rs`). Feed files are fetched only
  for a post on screen or on open, never in the background; previews, open and
  the hcmedia `feed/` path serve only a file of a stored post of that feed.
  Downloads and long bodies have an idle limit (`FEED_IDLE`), never a fixed
  total. Push registrations say `feeds: true`. [decided: feeds lead
  @threads-fable 2026-12-17 (design rev 14, K20, K24, K25, K26, K29, K30, K52);
  verified: engine_feeds_write_tests.rs]
- 2026-12-18: The browser mock's feed write calls (B4b): `lib/mockFeeds.ts` answers them as the core does, in the
  model's shapes, with the core's words (an own post queued, sending, then under the hub's id; reactions pending,
  then the hub's word; downloads through `transfer` with `feed`). Its pauses go through the context's `wait`, so
  `tools/feeds-mock-write.test.ts` runs it without waiting. The seeded world stays exactly as it is (proofs count
  it); anything new hides behind a URL parameter named in the file's header (`?feedfailed=1`). [decided: feeds lead
  @threads-fable 2026-12-17; verified: tools/feeds-mock-write.test.ts]
- 2026-11-29: A person's profile, newest per field, on every device
  (`engine_profile.rs`; hub 2.6.1 `profile_at`). Fields keep set times
  (`profile.name_at`/`about_at`, `language.at`), stamped only when an edit
  here changes them; a newer own roster entry is adopted (`heard_own_entry`);
  edits are owed per hub (`tell_profile`). Empty wins only with a newer time
  (a clear); a register leaves a clear owed. [user 2026-11-29 16:05-16:10Z;
  tests: engine_profile_tests.rs, tests/profile_v2.rs]
- 2026-11-25: Lockdown (Mail hub 2.6.0 feature `lockdown`). An address in
  lockdown takes mail only from its list; the HUB enforces it. Each sync's
  `locked` ({address: open|closed}, with the presence sets) and our own
  `lockdown` are kept per hub (`Store::hear_locked`: an answer with presence
  but no map clears it) and merged as `Contact.locked`, closed on any hub
  winning (review I9). `presence()` shows a closed contact as a lock
  everywhere; an open one keeps its dot with a corner lock (`lockBadge`).
  The DM's composer gives way to `LockBar` (a block wins) and question
  cards get no answer buttons; a refused send fails with Retry. Settings
  shows our own lockdown (1.4.0 has no switch). [decided: user 2026-11-25
  13:26Z m0388b64a9372 via Orgtree docket
  org-mailbox-lockdown-allow-list-mode-that-denies; verified:
  lib/lockdown.ts, store.rs; store_lockdown_tests.rs, tools/lockdown.test.ts]
- 2026-11-24: Blocking (Mail hub 2.6.0 feature `blocking`). The HUB keeps
  and enforces blocks, two-way; the app only asks and shows. A pick is owed
  to every saved hub (`blocks.owed.<url>`, engine_blocks.rs `tell_blocks`
  before each sync, woken by `status_wake`); each sync's `blocks` and
  `blocked_by` are kept per hub (`blocks.mine.<url>`, `blocks.by.<url>`) and
  merged in `Store::directory` as `Contact.blocked`/`blocked_by`, owed
  changes applied at once. A block shows as the red cancel sign
  (`dmPresence`) in the DM header, Contact info and the chat list row's
  picture (user "their status appears as a red cancel sign in their dm";
  2026-11-25 m2d43462b28f6: the list row too); other lists keep presence,
  and the chat list adds a "Blocked" label (coordinator Q6). The composer gives way to `BlockBar`;
  the blocked side reads the user's words "You have been blocked by @<name>
  and cannot message them" (user 19:06Z: shown at once, not only after a
  failed send). Every contact menu offers `blockEntry` (Block asks first via
  the root `BlockConfirm`). [decided: user 2026-11-24 18:56Z m020bbd1926c3,
  19:06Z m61f5367a61e7 via Orgtree docket
  blocking-contacts-on-the-hub-hubchat-1-4-0-orgtr; verified:
  engine_blocks.rs, store.rs, Block.tsx; store_block_tests.rs]

- 2026-11-21: Linux desktop & SteamOS (`linux_scheme.rs`, `linux_gamescope.rs`,
  `secrets.rs`, `core.rs`): guarded `dev.orgtree.hubchat{.link,}.desktop` + icon
  writes (`X-Hubchat-Version=`, extract mode, foreign-HOME guards); Gamescope
  single re-exec before GTK + env restore for external openers; Linux-only 2s
  D-Bus probe selects Secret Service or `identity-store/identity.key` (absent
  only), lost-key choice (`hc_use_found_identity`), mismatch adopt guard, held
  setup links, zero cross-store moves. See `docs/linux-scheme-handler.md`,
  `docs/steamos-steam-frame.md`. [user 2026-11-21/22]

- 2026-11-16: Hub TLS trusts the built-in public roots AND the device's own
  (a LAN hub's CA), always on: every hub connection takes its TLS from
  hubchat-core `tls.rs`. Updates keep the public list. [decided: user
  2026-11-16 mfe6836037810; verified: tests/tls_trust.rs]

- 2026-11-16: Hubchat Web and its hub are HTTPS only, on a LAN too; no
  reduced plain-http mode. Reason (user): "i would highly prefer we have
  notifications and camera linking, those make the app's usage much
  cleaner"; browsers give both only to a secure page, which can't call an
  http hub. `unsupported()` and `page_can_reach` keep refusing; apps on http
  hubs stay fine. docs/hubchat-web-server.md "Why HTTPS". [decided: user
  2026-11-16 mc5e266a0e125; recorded on request madc5827c6d47]

- 2026-11-11: Hubchat Web (`crates/hubchat-web`, `src/web`, `web/`) runs the
  SAME core as WebAssembly in a page's worker. In `hubchat-core`, tasks,
  timers, clocks and `fs` go through `crate::rt` (native: tokio/std), never
  `tokio::spawn`, `tokio::time`, `Instant::now()` or `SystemTime::now()`:
  they panic in a browser. Native-only code (`stream.rs`) is cfg-gated with a
  web twin (`stream_web.rs`: long poll). The web build has its own entry and
  Vite config; nothing outside `src/web` imports from it. UI differences hang
  on `useWeb()`/`isWeb`; `platform` stays the layout. A web command keeps the
  Tauri name and arguments (`shell.rs`). See docs/hubchat-web.md. [decided:
  user 2026-11-11 m5f4979db6af9; verified: rt.rs, shell.rs, web-e2e.mjs]

- 2026-11-08: Orgtree mentions are md() chips (`oref`/`onode`, grammar pinned
  to Orgtree's fixture). The allow-list gains only `data-oref` on `a.oref`; a
  chip opens Orgtree only on desktop, for an org this PC runs (by address).
  See docs/orgtree-mention-chips.md. [decided: user 2026-11-08 m601d7df721da;
  verified: orgtreeRefs.ts, md.ts, local_orgtree.rs]

- 2026-11-06: Send cost is flat in history (user 2026-11-06 12:09Z-12:10Z "close to a full second from hubchat"). A chat change re-reads only the newest `WINDOW` (200) rows once more than that are loaded, merged by id (`src/lib/chatwindow.ts` `mergeWindow`, `readPlan`); a send (`refresh()`) does the same; opening the chat, a focus gain (once per gain), a delete (`reload()`) and a page change re-read the whole loaded range. Accepted: a late receipt on a row older than 200 shows on reopen. `Store::messages_where` reads attachments in one statement per 500 rows (`attach_queries` counts them; `store_send_scale_tests.rs`, `tools/chat-window.test.ts`). `chats()` stays O(history) in SQL (7 ms at 20k rows on a PC) and is already coalesced in `schedule`. [decided: coordinator-opus 2026-11-06 12:39Z; verified: store.ts useMessages, store.rs]
- 2026-11-23: Long chats: rows re-render only when they change; back at the newest, >300 loaded rows trim to 100. docs/long-chat.md.
- 2026-12-09: Only lib/followbottom.ts writes the timeline's scrollTop (use feed.reveal/open/follow/step); it and its vectors are Orgtree's too, byte for byte (pins: tools/followbottom.test.ts). Both layouts size the timeline from .tl-wrap before paint (2026-12-15). docs/follow-bottom.md. [user 2026-12-08 mf364dac5fa5f]

- 2026-11-01: Mention kind filters: `@org:` / `@person:` / `@chat:` in the
  composer narrow the `@` hint list to addresses of that kind (by `kindOf`).
  Filter words only: a pick still inserts `@net:<address>`. Hubchat only.
  Rules and proof: docs/mention-kind-filters.md. [decided: user 2026-11-01
  20:19Z, 20:22Z; verified: mentions.ts, Composer.tsx;
  tools/proof-mention-kind-filters.mjs]
- 2026-11-01: Translation between people (Mail hub 2.4.0, feature
  `translate`): the language we read in is kept like our status
  (`engine_translation.rs`: `language.mine`, `language.owed/said.<url>`, in
  `forget_hub_sync`; told by `POST /api/profile {language}` only to a hub
  with the feature). A message's `translation` is untrusted
  (`hub_v2::Translation::checked`), stored as shown (store migration 23,
  its own UPDATE only when told, so an older-schema writer and an answer
  without it are untouched) and never shown on our own messages. New mail
  with a pending translation is notified when it comes or 4 s after the hub
  received it. The bubble's `tr-line` sits outside md()'s HTML; Copy copies
  `shownText`. A person's `language` on a roster entry (Mail hub 2.4.0, user
  16:13Z) is kept per hub (store migration 24) and shown in Contact info's
  Language row (`languageName`, own name; symmetric with Orgtree's network
  hover). [decided: user 2026-11-01 12:15Z answers, 12:16Z "Build it";
  verified: engine_translation.rs, store.rs, MessageView.tsx, Settings.tsx;
  docs/translation.md]
- 2026-10-31: Invisible (hub feature `invisible`, schema 12) is a fifth
  status: offline to everyone else (the hub's job), the offline dot on your
  own avatar (`myPresence`), and it mutes nothing (the shell mutes on `dnd`
  only). `tell_status` asks only a hub with the feature; the picker names a
  connected hub without it. [decided: user 2026-10-31 14:13Z, people only
  14:14Z; coordinator 2026-10-31 (actions still show); verified:
  engine_status.rs, StatusPicker.tsx, peers.ts]
- 2026-10-31: Your status (Mail hub 2.3.0 feature `status`) is the person's,
  not the device's: `engine_status.rs` keeps it (`status.mine`), owes a pick
  to every saved hub (`status.owed.<url>`, told by that hub's sync before its
  next request; a pick wakes a parked sync through `status_wake`) and keeps
  each hub's word (`status.said.<url>`): a changed word is a pick on another
  device and is taken; a first word is taken when it is a choice; while a hub
  is owed our pick only its own word ends the wait. On Do not disturb the
  shell's `notify_now` turns notifications and sound off for messages and
  failed files, desktop and Android alike; mail, unread counts and badges go
  on. The picker is the own avatar (desktop list head and rail, Android
  Chats app bar), built from the hub picker's `ChoiceRow`; the avatar's dot
  is `myPresence()` (offline while no hub is connected). [decided: user
  2026-10-31 m6b28c323a7cd, m65f544179c74; coordinator mec85dfe5bb13;
  verified: engine_status.rs, engine.rs, src-tauri core.rs,
  StatusPicker.tsx; docs/busy-presence.md]

- 2026-10-31: Busy presence (Mail hub 2.3.0) is a part of online: `presence()`
  (`src/lib/peers.ts`) says `busy` only when online and `Contact.busy`, after
  the disconnected check. The core keeps it per hub like online
  (`roster.busy`, store migration 21; `Store::set_busy` whenever a sync answer
  carries `online`, so `online` without `busy` clears it: a hub before busy).
  `Store::directory` merges: busy only if busy on every hub where online (one
  online, not busy hub wins; offline never busy). One `--busy` token
  (`var(--warn)`, on every theme scope in `tokens.css`) colours every busy dot;
  the Directory's Busy now follows Online now, and its "N online" counts only
  Online now. Routing ignores busy. [decided: user 2026-10-30 ma662ce2d2385,
  mac1516a71553, mfb051a00d947; coordinator m85f032bb0b12; verified:
  store.rs, engine_pictures.rs, peers.ts; docs/busy-presence.md]

- 2026-10-31: Do not disturb presence (Mail hub 2.3.0) is a part of busy:
  `presence()` says `dnd` when online and `Contact.dnd`, before busy; offline
  outranks it ("Offline for both"). The core keeps it per hub like busy
  (`roster.dnd`, store migration 22; `Store::set_dnd` whenever a sync answer
  carries `online`), and `Store::directory` merges it as busy (DND only if DND
  on every hub where online). One `--dnd` token (`var(--bad)`, every theme
  scope) colours every DND dot; the Directory's Do not disturb follows Busy
  now. [decided: user 2026-10-31 md63cf5e0960f, m65f544179c74; coordinator
  mec85dfe5bb13; verified: store.rs, engine_pictures.rs, peers.ts;
  docs/busy-presence.md]

- 2026-10-30: Inline video and audio (`src/components/AttMedia.tsx`,
  `src/lib/media.ts`) follow Orgtree's media card (formats, 256 MiB, notes,
  on-screen first frame, Play audio, release offscreen/hidden/unmounted, no
  auto-resume). Players read only through the hcmedia scheme (main window
  only): `Engine::media_range` answers 1 MiB 206 pieces from the sent
  original, a finished download, then the hub (`HubClient::get_range`); never
  save or change download state there. Escape on a fullscreen player is
  stopped by a window listener registered at module load. Android fullscreen
  is `FullscreenChromeClient` (VideoFullscreen.kt): forward every wry override
  by delegation and re-run `tools/check-fullscreen-client.mjs` when wry
  changes. [decided: user 2026-10-30 m7c1593eecfb1, m11fb29e6c6ae;
  coordinator me8701e974d99; verified: hubchat-core media.rs,
  engine_media.rs, AttMedia.tsx; docs/inline-media.md]

- 2026-10-30: The composer `@` mention menu (`src/components/Composer.tsx`,
  `src/lib/mentions.ts`, `src/styles/base.css`) mirrors Orgtree's bottom-up
  mention menu: Bucket 1 is contacts mentioned in the open chat (newest first,
  ignoring Markdown code spans/fences), Bucket 2 is the rest by
  `max(lastChatted, lastMentionedByThisAccount)` (up to `MENTION_SCAN_LIMIT = 200`
  outgoing messages per chat) then display name, kind and address, rendered
  bottom-up with the best match at the bottom next to the input. It draws
  `MENU_STEP = 20` rows at a time, opens scrolled to the bottom and resets to
  the bottom when the filter changes, scrolls to keep the highlighted row fully
  in view on `ArrowUp`/`ArrowDown`, lazy-loads 20 more rows upward on scroll or
  `ArrowUp` at the top loaded row while preserving `scrollTop` (`scrollTop +=
  newScrollHeight - prevScrollHeight`) without jumping, and never wraps
  (`ArrowDown` on the bottom row and `ArrowUp` at the very top do nothing).
  [decided: user 2026-10-30 m866ba2a5777c, m21f1fd661676, m3e70256cdcbc,
  m95ee007ff363; verified: Composer.tsx, mentions.ts, base.css;
  tools/proof-mentions-renderer.mjs]

- 2026-10-29: Inline mentions carry a mark (`src/components/MentionMark.tsx`):
  the chat-list avatar at text size when one of my non-disabled hubs lists the
  address or it is mine (`mentionReach` in `src/lib/mentions.ts`, the
  composer's test; its tooltip then reads as Orgtree's: presence and type, name,
  description, address, "Open chat"; Orgtree's chip shares the letters and
  colours), else a grey dot, muted text, the composer's "<name> isn't
  on any of the mail hubs you're connected to." as tooltip, no chat on click
  (Android: that sentence as a toast) and no Open chat in its menu. Marks are
  portals that `useMentionMarks` places after each render: never add markup to
  md()'s sanitized HTML or widen its allow-list for them. Letters come from CSS
  (`data-initials`), so selections copy none. A named reachable mention shows
  the roster name like Orgtree's chip (`.mname` from `data-name`), the mention
  as written kept as the link's visually hidden text (`.mtok`), which copies.
  [decided: user 2026-10-29 via the
  Orgtree coordinator; verified: MentionMark.tsx, MessageView.tsx, mentions.ts;
  tools/proof-inline-mentions.mjs; docs/inline-mentions.md]

- 2026-10-29: UX symmetry S3 (audit #5, 8, 16-18, 22, 29, 30, 36, 42, 44, 47,
  50): symmetry wins unless a signed user ruling overrides it, and a conflict is
  reported, not resolved. Active transfer rows, quotes and the Android profile
  card are tab stops that open on Enter/Space through the shared pressKeys (Cancel
  and Copy address stay separate). Android theme choices are native radios in one
  radiogroup; the system option is "Match system" on both. The expanded chat row's
  name has the rail's hover and its unread badge says "N unread" (unreadLabel);
  directory address/about and composer chips (fileTitle) have full-text hovers;
  the header picture says Contact info; the collapsed hub button's name carries
  the hub summary; a message clock is a time element with the full local
  date-time (fullWhen). Offline stays the grey --faint ring everywhere.
  [decided: user 2026-10-29 12:50Z mb6da9f3ee862, 13:25Z m72500eeca0c0; verified:
  ChatList.tsx, Directory.tsx, Composer.tsx, Settings.tsx, MessageView.tsx,
  Transfers.tsx, format.ts; docs/symmetry-s3.md; tools/proof-symmetry-s3.mjs]

- 2026-10-29: Desktop (Windows) Contact info shows the "Orgtree org" badge of an
  org the Orgtree install on this PC hosts as a button that starts the
  registered Orgtree.exe with exactly `--orgtree-taskbar=org:<slug>`
  (Orgtree's taskbar entry point; no shell, network or Orgtree token). Local =
  the address is listed in `local-orgs.json` in Orgtree's data root (a moved
  root via `data-location.json`, docs/orgtree-org-link.md) AND an
  Orgtree Uninstall entry names an existing Orgtree.exe; the program comes from
  the registry, never the listing, and open takes only a slug listed now.
  Android, other orgs and the conversation header keep the plain chip. A failed
  start: one toast, plain until the next check. No env/config override for the
  Orgtree path in shipped code. [decided: user 2026-10-29 via the Orgtree
  coordinator; verified: local_orgtree.rs, commands.rs, localOrgtree.ts,
  ContactInfo.tsx; docs/orgtree-org-link.md]

- 2026-10-29: Symmetry S4 (USER via the Orgtree coordinator: "symmetry wins unless my
  ruling overrides it", and every conflict with a ruling is reported, none was
  found): a contact is one row and one menu everywhere (`ContactRow` in
  Directory.tsx, used by New chat too; `contactEntries` = Open/Message, Contact
  info, Copy address, also for an address in a message); a finished transfer reads
  "Sent to / Received from <name>" with the name opening the chat; transfer history
  loads its next page when `.xhistory-end` is within 240 px (`Load more` stays) and
  Retry repeats only the failed request; Contact info Files says Loading / why a
  read failed with Retry / "No files yet" only after a read that answered
  (`useMessages` reports `error`); the desktop Settings section list is a tab list
  (aria-selected, roving tabindex, arrows/Home/End) and holds an unsaved Profile
  edit across sections until Save or close; boolean rows are `ToggleRow` (label
  toggles the switch, says on/off; the hub enable switch keeps its own row);
  desktop Settings > General > Enter key (localStorage `hubchat.enter-key`: Enter
  sends, or Ctrl/Command+Enter sends and Enter makes a new line; Android keeps
  Send); any pasted clipboard file is staged under its own name (text on the
  clipboard still wins, over `MAX_PASTED_BYTES` 64 MiB is refused) and
  `hc_save_pasted` keeps a safe own name. [decided: user 2026-10-29 via the
  coordinator; verified: tools/proof-symmetry-s4-*.mjs, cargo test -p hubchat
  --lib media; docs/symmetry-s4.md]
  Linux desktop: WebKitGTK's paste event holds no picture, so a Ctrl+V event
  with neither text nor files is read natively like right-click Paste
  (`needsNativePaste`; tools/proof-linux-keypaste.mjs; 2026-11-28).

- 2026-10-25: Desktop/Android/lost-key recovery share Onboarding's local file
  input. Parse at most 64 KiB of the saved numbered export or plain 24 words;
  selecting fills the existing input, and Continue still calls restoreWords.
  Never log/store/upload the file, name or contents. Invalidate late reads on
  typing, replacement, Back and unmount; clear words on leave/success. Android
  uses Wry's system picker without new permissions. Native export formatting
  lives in recovery::to_file and is reused by the synthetic fixture.
  [decided: user via coordinator 2026-10-25; verified: Onboarding.tsx,
  recoveryFile.ts, recovery.rs, commands.rs; docs/recovery-file.md]

- 2026-10-19: Transfers is a Settings section on desktop and Android, available
  even when idle. Neither desktop chat-list/rail header nor the Android chat
  header mounts a Transfers chip/strip. The section reuses active controls and
  paged history; opening an active row routes through the owning layout's chat
  navigation. In-chat progress and native transfers are unchanged.
  [decided: user via coordinator 2026-10-19 23:13Z; verified: Desktop.tsx,
  Android.tsx, Settings.tsx, Transfers.tsx; docs/transfers-settings.md]

- 2026-10-19: Windows tray recent chats includes all open chats, newest message
  first (receipt changes do not reorder). Its viewport shows at most ten 28px
  rows, shrinks to the work area, and scrolls to older chats with mouse or
  keyboard. Each popup generation opens at the top; live updates retain its
  scroll position. Reserve a 28px activity column so the 99+ unread badge fits
  inside its row. Preserve the existing single/double-click timing.
  [decided: user 2026-10-19; verified: store_tray.rs, trayrecent-view.ts;
  docs/tray-recent.md]
- 2026-10-19: Contact info Files uses the chat's shared attachment menu and
  native message/attachment-bound opener. Both layouts support image viewing,
  download/open, transfer state and Show in chat (older pages plus highlight).
  Menu Download saves only; a remote file click opens after completion only
  while that panel and identity remain current. Android uses a bottom sheet
  dismissed before route Back; desktop offers Show in folder for retained
  downloads/sources. No new native command or eager file preview fetch.
  [decided: user via coordinator 2026-10-19; verified: ContactFile.tsx,
  attachmentActions.ts, ContactInfo.tsx, Conversation.tsx;
  docs/contact-info-files.md]

- 2026-10-19: Release versions include Cargo/package/lock/config/browser-mock
  values plus Android's explicit bundle.android.versionCode and Gradle's
  versionName/versionCode fallbacks. Android code follows Tauri's semver math
  (1.2.5 =1002005); its ignored tauri.properties is regenerated by the build,
  never committed as release source. [verified: tauri.conf.json, build.gradle.kts,
  pinned tauri-utils2.10.1 AndroidConfig; checklist: docs/ci-release.md]

- 2026-10-19: Windows taskbar attention is a native overlay on main, separate
  from executable/window and tray icons. Reuse the tray's coalesced native
  events and identity guard, including cold/hidden startup, sign-out and show.
  Unread (including closed/history-only chats) or an incoming question without
  an explicit answer/skip or later outgoing message in that chat lights it.
  Reading alone does not settle attention. Migration20 backfills the later-message
  rule for existing data (replacing1.2.3's explicit-reply-only attention rule).
  Message/reply-link inserts, deletes and chronological retiming maintain the
  indexed projection in their transactions; structured card answers stay unchanged. No polling or Android
  launcher change. [decided: user 2026-10-19, ships1.2.3; verified: store_taskbar.rs,
  taskbar_attention.sql, taskbar.rs, tray_recent.rs; docs/taskbar-attention.md]

- 2026-11-25: Message Info's Delivery ladder is Written, Sent, Delivered,
  Read, each with its own recorded time; there is no Fetched step (user
  2026-11-25 me83c70c1c128 "it's redundant", replacing 2026-10-18's
  Fetched-with-implied-completion rule; the core still keeps fetched_at).
  Ladder markers use .ladder-marker, not the hub-link screen's .lk class
  (its icon margins displaced checkmarks). [verified: MessageInfo.tsx,
  desktop.css, mobile.css; focused fixture: tools/proof-message-info.mjs]

- 2026-10-30: Typing `@` in the composer (`Composer.tsx`, desktop and Android)
  opens a bottom-up completion hint list of known Hubchat contacts
  (`mentionContacts` and `filterMentionContacts` in `src/lib/mentions.ts`:
  directory + active chats, excluding self and link-waiting placeholders),
  mirroring Orgtree's mentions menu: Bucket 1 is contacts mentioned in the open
  chat (newest first, ignoring Markdown code spans/fences); Bucket 2 is the
  rest by `max(lastChatted, lastMentionedByThisAccount)` descending (at most
  `MENTION_SCAN_LIMIT = 200` outgoing messages per chat, cached; no `api.chat`
  per keystroke), then lowercased name, kind and address (the word-substring
  filter on `/[-_./\s]+/` narrows without reordering; no score or presence
  keys). Up to `MENU_STEP = 60` rows render bottom-up (`+60` near the top),
  the highlight starts on the bottom row (rank #1), `ArrowUp` moves away from
  the input (flipped when `.below`).
  `Tab`/`Enter` or click (desktop) and tap (Android) complete the active `@`
  token as `@net:<address> ` so older clients and Orgtree read it as plain text;
  `Escape` dismisses the hint list before cancelling an active reply. In message
  Markdown (`src/lib/md.ts`), `@net:<address>`, `@org:<slug>`, and
  `@<known-contact>` mentions render as clickable `a.addr.mention` links
  (`data-slug`) that open the chat via `onOpenAddr` (since 2026-10-29 only when
  a hub of mine lists the address: see that entry). [decided: user 2026-10-17,
  2026-10-30 via the Orgtree coordinator; verified: `src/lib/mentions.ts`,
  `src/lib/md.ts`, `src/components/Composer.tsx`, `src/components/Conversation.tsx`,
  `tools/proof-mentions-renderer.mjs`]

- 2026-10-18: Transfers stays accessible when idle and reads bounded finished
  metadata pages on demand. View resolves a bound retained source/download and
  checks platform readability (including Android content URIs). Explicit
  incoming Redownload resets a done job into a fresh copy, preserving old saved
  files; repeated queued admissions reuse the job. Migration18 copy_key keeps
  fresh Android exports distinct while preserving legacy receipt keys; export,
  cleanup and abandonment must share it. HTTP404/410 are terminal unavailable
  downloads. See docs/transfer-history.md and the focused transfer-history
  renderer/core tests. [verified: transfer_view.rs, engine_download.rs,
  download_store.rs, download_gc_store.rs, commands.rs, Transfers.tsx]

- 2026-10-17: Android inline replies check their own admitted UUID/owner/peer
  send state, never all hubs or the whole outbox (the alpha.4 global predicate
  could retain a sent reply or dismiss a failed one). Success/deletion acknowledges
  RemoteInput with the sent history before dismissing the version captured at Send
  under the shared post/status/clear monitor, reusing per-chat and final-summary
  cleanup. Retry/rejection keep visible error status and also end sending feedback;
  a post-Send version survives with its content intact. Queue feedback precedes worker
  enqueue so a fast worker's result cannot be overwritten. No read-state change.
  Incoming updates preserve the same owner/episode Reply PendingIntent, so
  Android can retain active typing. Capture the latest message-version token
  at Send; a later incoming version remains protected from dismissal.
  [verified: engine_notification_reply.rs, store_notification_reply.rs,
  android.rs, NotificationReply.kt, NotificationReplyPolicy.kt;
  details: docs/notification-inline-replies.md]

- 2026-10-17: Directory rows open their contact by click/tap and focused
  Enter/Space. Keep those handlers and focusability; there is no redundant
  per-row Message/Open chat button or button-only CSS. Synthetic desktop and
  Android mounted proof is in tools/proof-shortcut-avatars.mjs.
  [decided: user 2026-10-17; verified: Directory.tsx, desktop.css]

- 2026-10-16: Windows Jump List tasks and Android launcher shortcuts open
  recent contacts with profile pictures or the client's own initials avatar,
  rendered from shared client CSS/tokens and refreshed from native events
  (not renderer visibility). Groups are excluded and activations bound to
  their originating identity. Full invariants (icons, compositing, caches,
  Android quota and parity fixture): docs/launcher-shortcuts.md, section
  "Invariants (from AGENTS.md)". [verified: store_shortcuts.rs, jumplist.rs,
  core.rs, jumplist_icons.rs, LauncherShortcuts.kt, chatlink.ts]

- 2026-10-16: A hook must hand out the SAME empty array/object for data that
  hasn't loaded yet (a module constant), never a fresh `[]` per render.
  Memos and effects keyed on it re-run every render, and an effect that then
  sets state loops. After a tap or a popstate React runs that loop as SyncLane
  microtasks, so the load that would end it never arrives and the page
  freezes. This was the Android "can't go back from Contact info" trap of
  1.2.0: `useMessages` returned `[]` before load, and Conversation's
  card-answers effect stored a new state each time. On the phone the renderer
  ran at 100% CPU and every tap and native Back was lost. An effect that
  stores async results should also keep its state when nothing changed.
  [verified: store.ts useMessages, Conversation.tsx card answers; measured
  on the user's phone over the WebView debugger; proof
  tools/proof-mobile-back-loading.mjs; docs/android-back-defense.md]

- 2026-10-16: Android completed downloads use a typed ACTION_VIEW with URI
  read permission. Keep MediaStore content URIs unchanged; only filesystem
  downloads use FileProvider with runtime applicationId authority. APK MIME
  selects the system installer; errors flow to the existing card toast. No
  duplicate export and no desktop routing change. TEST instrumentation passed
  seven cases; completed cards opened a text viewer and Android's installer
  permission sheet, cancelled without changing security settings. Real identity
  was checked by merged manifest only. [source-verified: commands.rs,
  android.rs, DownloadOpener.kt; docs/android-download-open.md]

- 2026-10-15: Android secondary-screen arrows navigate to their stack parent
  immediately; history is a best-effort mirror. Native Back asks the page
  first, preserving menu/overlay priority; no history or a stalled route after
  one animation frame uses the same parent. Real pop/new intent/unmount
  cancels the fallback. This was defensive and did not fix the user's
  Contact-info trap; its real cause was a render loop (entry above, measured
  2026-10-16). Whether to keep it is decided at review. See
  docs/android-back-defense.md.

- 2026-10-15: NSIS setup and uninstaller icons explicitly reuse
  `icons/icon.ico`; bundle app icons do not set these automatically. Keep
  stock header/sidebar BMP artwork. Add/Remove Programs uses the installed
  main executable's DisplayIcon. Contained proof uses a stand-in payload,
  real Tauri bundling, and native PE/shell extraction; no install.
  Measured resources6/6 and actual Welcome class small-icon match, with
  old-config red controls. Session0 PrintWindow stays black: capture check
  explicitly fails; full wizard/Explorer/installed ARP UI is unmeasured.
  [decided: coordinator 2026-10-15; verified: tauri.conf.json,
  windows/installer.nsi; docs/windows-installer-icon.md]

- 2026-10-15: Desktop Refresh/F5 mirrors Orgtree's location.reload, retaining
  active composer text/files, current chat/filter/search and timeline count/
  reading offset in per-window session storage scoped by identity. Consume
  snapshots after commit, never in a render initializer (StrictMode). Do not
  reload during an in-memory message preparation. F1 Settings, F2 Directory,
  F3 New chat, F4 Hubs; Alt+Left/Right wraps All/Agents/People. These shortcuts
  work from the composer, consume defaults/repeats, and do no action under
  modals. Keep ordinary editor keys and earlier shortcuts unchanged.
  Refresh is its own no-drag island outside native window-control indices.
  Contract and verification limits: docs/desktop-shortcuts.md.

- 2026-10-15: The desktop title bar is a native caption: `app-region: drag`
  on `.titlebar`, `no-drag` on its window buttons and on the version label
  (so its tooltip shows; a press on the label takes Tauri's drag path).
  WebView2's non-client regions (wry turns them on) let Windows move, snap
  and maximise the window. Right-clicking the bar opens the system menu, as
  Orgtree's title bar does: the user wants it (2026-10-15 11:30Z, reversing
  11:04Z), so don't suppress it. Anything clickable added to the bar needs
  `app-region: no-drag`. `data-tauri-drag-region` stays as the path for a
  WebView2 without non-client regions. Agents cannot test a window drag
  (non-interactive window station): `tools/e2e-drag-region.mjs` checks the
  computed style, Windows' hit test and posted clicks; the drag and the
  right-click's menu are the user's checks. Hit-test only the windows under
  the point, below the top few pixels (they answer HTTOP), and count
  `app-region` declarations in the bundle, not rules (the minifier merges
  them). [verified: app-desktop.css, TitleBar.tsx, wry webview2/mod.rs;
  measured runs (rig rounds 446-450) and limits: docs/title-bar.md]

- 2026-10-15: Message bubbles show a kind tag only for Question, on desktop
  and Android. Other and unknown kinds have no tag or spoken kind prefix.
  All non-question kinds group as plain messages; Message Info omits Kind.
  Keep stored/wire kind and question interactions. Remove unused non-question
  tag colors. [decided: user 2026-10-15 00:25/00:27Z; verified from source:
  MessageView.tsx, Conversation.tsx, MessageInfo.tsx, base.css;
  scope and measured round445 proof: docs/question-kind-tags.md]

- 2026-10-15: A tray right-click's cursor is on the taskbar, outside the work
  area. Place the right-click menu in the whole monitor when the anchor is
  outside the work area but on the monitor (Chromium's rule, so Orgtree's
  tray). Work-area clamping kept the menu above the taskbar, off the cursor.
  Tray placement tests must put the cursor IN a taskbar on every edge.
  [verified: tray_popup.rs menu_bounds; docs/tray-cursor.md]

- 2026-10-15: Round443 tray flip verification: DOM21/21, controlled old-source
  red19/2; native89 passed/2 ignored; typecheck passes. Exact anchoring outside
  shadow margins and extreme-edge clamping have separate controls. CDP DSF
  and synthetic native origins do not establish real DPI or click latency.
  [verified: round443 receipts at fb96c3a; docs/tray-cursor.md]

- 2026-10-14: A tray context menu that cannot fit right of the cursor must
  flip left before work-area clamping, matching the vertical flip above it.
  Clamping alone fixes its right edge at the work-area edge and misses the
  cursor. Test exact root corners at several edge offsets; bounds-only tests
  missed alpha.5's regression. Scaling proofs use synthetic native geometry
  and browser DSF emulation; real monitor DPI remains user acceptance.
  [verified: traymenu-view.ts; docs/tray-cursor.md]

- 2026-10-14: Attach the UI to the core before anything in setup can pump the
  UI thread; creating a window or WebView does (the tray popup warm-up). An
  event the core sends before the attach is dropped, and a steady state never
  reports again. Alpha.5 showed connected hubs as "Connecting… · hub version
  unknown", and their contacts with the status-unknown badge. Desktop attaches
  right after `core::init`. Attaching emits `{"type":"attached"}`, and the page
  re-reads state, chats, directory and transfers. `startStore` awaits its `hc`
  listener before the first read. The status-unknown badge shows only when no
  enabled, connected hub lists the contact; `presence()` is shared by desktop
  and Android. [decided: user 2026-10-14 22:30Z (badge); verified: lib.rs,
  core.rs, store.ts, peers.ts; docs/startup-attach.md; rig round 441: renderer
  proof 28/28 (base 19/28), desktop e2e 27/27; the base's race did not
  reproduce on the rig]

- 2026-10-14: A desktop build's debug port lists two pages since alpha.5: the
  main window and the tray popup (`tray-menu.html`, prepared at start).
  `tools/cdp.mjs` `attach()` skips the popup's page; an e2e tool that lists
  targets itself must too. A page is `about:blank` until its first navigation
  commits, so the popup's page can be listed under no name of its own:
  `attach()` waits for a page whose URL has settled. The popup's page has
  `__TAURI_INTERNALS__` but may call only event listen/unlisten
  (`capabilities/tray-menu.json`): a refused `plugin:app|identifier` means
  the wrong page (rig round 441). [verified: cdp.mjs, tray_popup.rs,
  capabilities]

- 2026-10-14: Ordinary Reply appends/dedupes targets; selection Reply merges
  into the same draft. Individual remove and Cancel All stay. Sending picks
  and text are exclusive per question, not per send: Reply unpicks that card,
  picking removes its text target. One send can carry picks, text and files
  for different targets in one conversation, regardless of author. USER23:11Z
  corrected the same-sender interpretation: one contact, no cross-chat targets
  or multiple recipients. Empty text targets visibly skip known
  questions; unknown empty targets wait. This replaces alpha.4 separation.
  Generic wire references reuse first `reply_to` plus bounded `meta.replies`.
  [decided: user/coordinator 2026-10-14; verified: Conversation.tsx, answers.ts;
  docs/question-cards.md]

- 2026-10-14: Prepare the hidden Windows tray WebView at startup. Right-menu
  layout clamps its visible root to the event's actual cursor before placing
  the larger submenu envelope; offsets are relative to that monitor's work
  area and converted with its scale. Recent-chat positioning and double-click
  discrimination keep their existing path. Native click-to-visible latency
  remains a separate measurement from DOM paint samples.
  Rig round439: native library 88 passed/2 ignored, DOM19/19 and typecheck
  passed; controlled predecessor gives exactly three cursor failures. Three
  synthetic placement captures inspected; native Session1 acceptance remains
  with the user on the next alpha. [verified: round439 receipts at 112e5dd;
  docs/tray-cursor.md]
  [verified: tray_popup.rs, traymenu-view.ts; docs/tray-cursor.md]

- 2026-10-14: Hide/show the main window only via `desktop::hide()`/`show()`,
  which hide/show the webview with it. Tauri's `WebviewWindow::hide()` leaves
  WebView2's IsVisible on: the page in the tray stayed "visible" (and focused
  after a sign-in start), read its reopened chat, and read-anywhere took the
  phone's notification away. On desktop, reading also needs "in use" (touched
  within 150 s) while `IDLE_STOPS_READING` is on. [decided: user 2026-10-14
  (idle rule, via coordinator); verified from pinned source: tauri 2.12.1,
  tauri-runtime-wry 2.12.1, wry 0.57.0; verified: rig round 435 re-run,
  tools/e2e-hidden-read.mjs 21/21, without the fix the 5 hidden/read checks
  fail; docs/tray-menu.md]

- 2026-10-14: Tauri event snapshots must derive `Clone` as well as `Serialize`.
  A stored `generate_handler!` closure needs an explicit `Invoke` input type
  before wrapping it with the popup command guard. Windows double-click time
  uses windows-sys `UI::Input::KeyboardAndMouse` and its enabled feature.
  [verified from pinned source: Tauri2.12.1, tauri-macros2.7.1,
  windows-sys0.60.2; native verification pending rig round434]

- 2026-10-14: Windows tray single click toggles six recent open chats of all
  kinds, ordered by last message either direction; double click shows main.
  Open on the first release, as Orgtree does; a double click closes the list
  and suppresses its second release. Waiting out Windows' double-click interval
  was removed for the user's delay report (2026-10-16). Fresh-data sync still
  precedes open, with click/identity invalidation checked after sync.
  Recent metadata, actions and late pictures bind to the current identity and
  popup generation. Native monotonic typing leases expire at 3 s;
  the icon dot counts unread everywhere, including closed/history-only chats.
  Do not mark a chat read from the popup. [verified: store_tray.rs,
  tray_recent.rs, trayrecent-view.ts; contract/limits: docs/tray-recent.md]

- 2026-10-14: Windows tray presentation uses the separate `tray-menu.html`
  surface; native menu handles remain the sole state/action authority.
  Custom check actions establish the requested tick before the unchanged
  dispatcher, and re-resolve live membership/enabled parents. Popup requests
  bind to an open generation; main commands and plugin capabilities stay out
  of that WebView. Never send an auxiliary Close through main Exit on close.
  Keep native macOS/Linux menus. Light styling follows supplied Orgtree pixels;
  dark is inferred and follows Windows app theme. [verified: tray.rs,
  tray_popup.rs, traymenu-view.ts; contract/verification limits: docs/tray-style.md]

- 2026-10-19: Settings > Transfers supersedes the 2026-10-14 header-chip/strip
  placement and collapse rule. Legacy standalone collapse proofs still cover
  those unmounted controls; they do not establish current app navigation.
  [decided: user via coordinator 2026-10-19 23:13Z; docs/transfers-settings.md]

- 2026-10-14: Keep pick+Send confirmation, multi-select and bundles across
  cards. Preparation/generation/slot guards still apply after awaits, including
  choices made while files prepare. [verified: Composer.tsx, store.ts;
  docs/question-cards.md]

- 2026-10-13: Typing is heartbeats, never start and stop (user 2026-10-13
  22:34Z): a writer sends one about every 500 ms and the window shows the
  row while the last one ARRIVED under 3 s ago by its own clock
  (`typing.ts`), so nothing can leave it standing; an `incoming` message from
  that peer ends it at once. Never a notification. A hub's typing-only answer
  is taken on a fast path that stores nothing and waits `PACE` before the
  next sync. Our user's heartbeats (user 22:33Z) go per draft every `BEAT`
  until the last edit is `IDLE` old or the composer, a send, the device
  going out of use or Android suspending stops them; only `{"to": [peer]}`,
  never the draft, through the chat's next hub, and only to hubs listing
  `typing`. [decided: user 2026-10-13, docket
  show-agent-typing-in-hubchat-using-ordered-messa; verified:
  engine_typing.rs, engine.rs sync_session, hub_v2.rs, src/lib/store.ts,
  Composer.tsx; docs/typing.md]

- 2026-10-13: Account-avatar proof runs inside the caller's shared lock/Job
  with `--inside`; standalone callers supply Orgtree's rig helper through
  `HUBCHAT_RIG_LIB`. Never commit a static import into an author's worktree.
  [verified: `tools/proof-avatar-editor.mjs`; docs/account-avatar-editor.md]

- 2026-10-13: Help uses one tab per level-two heading from bundled
  `docs/setup.md`; intro and screenshot-block stripping are preserved. All
  guide entry points share `GuideBody`. Local guide anchors select their tab;
  message markdown still accepts only http(s) links. Tabs support roving focus
  and arrow/Home/End keys, with a scrollable strip on narrow screens.
  [decided: user 2026-10-13; verified: Guide.tsx, guide-sections.ts;
  docs/help-tabs.md]

- 2026-10-13: Windows NSIS uses the vendored Upgrade flow and exact-installed-
  executable close ladder. A successful upgrade alone does not prove graceful
  quit: the direct five-second quit remains a recorded red. Alpha policy asks
  quit first for2s, then exact-process WM_CLOSE6s, then reported force last;
  require the real `.test` fallback/timing receipt. The speculative thread was
  reverted after a trace reached ExitRequested but no Exit. Tray Quit shares
  app.exit(0); a tray hang is not measured. Retain data location,
  fresh/Advanced/silent behavior and signing. Never exercise the production
  install in this proof. [verified: src-tauri/src/lib.rs, windows/installer.nsi,
  tools/windows-installer-upgrade-proof.ps1; docs/windows-installer-upgrade.md;
  decided: coordinator 2026-10-14 alpha fallback]

- 2026-10-13: Local Windows `frontendDist` must resolve as Tauri Directory,
  not URL: `C:/...` matches the URL-first untagged parser and omits embedded
  assets. Use `scripts/local-tauri-config.mjs` for out-of-tree builds, then
  check the pinned parser, actual assets and isolated rendered startup;
  native version/hash checks alone are insufficient. CI retains `../dist`.
  [verified: Tauri2.10.1 config parser; docs/local-alpha-packaging.md]

- 2026-10-12: Question cards and multi-reply travel in additive, bounded
  message `meta` (feature `meta`, at most 4096 bytes) with a plain-text body
  for older hubs; never repurpose `reply_to` or `thread_id`. Received `meta`
  is untrusted; a card has 2-10 options, settles once on the first answer or
  skip in hub order, and its settlement comes from `Store::card_answers`,
  never the loaded page. Full invariants (fallback ranges, composer waits,
  sent-draft clearing, migration 16, test rule): docs/question-cards.md,
  section "Invariants (from AGENTS.md)". [decided: user 2026-10-11, 2026-10-12;
  verified: questions.rs, store_questions.rs, Conversation.tsx, Composer.tsx]

- 2026-10-13: A send's preparation (`store.ts` `prepareSend`) goes on after
  every wait (draft save, send command, draft clear) and in its failure path
  only while the identity that started it is still here (a generation that
  `reloadAfterSwitch` moves on) and the chat's slot still holds its message.
  Otherwise it stops, starting no send command and publishing no queued or
  failed state: a send ending after an identity switch must never empty the
  next identity's composer or take over a send that identity started in the
  chat (review R4; it used to check the slot only once, after the send
  command). [verified: store.ts; proof and limits: docs/question-cards.md]

- 2026-10-12: Poll, sync snapshot/upsert/remove/online, and setup roster refresh
  admit complete roster/provenance plus picture metadata under the originating
  session_commit guard. An early cancellation check alone is insufficient.
  Keep that closure synchronous without runtime-map acquisition or nested
  generation guards. [verified: engine.rs, engine_pictures.rs;
  measured admission-boundary controls: docs/profile-pictures.md]

- 2026-10-12: Peer picture bytes/high-water marks bind to hub-reported opaque
  identity provenance, not reusable addresses. Per-hub roster ownership updates
  atomically; absent/conflicting owners use fallback. Retain same-owner removal
  history across departure and reject old-owner native/renderer completions.
  [verified: store_pictures.rs, store.rs, hub_pictures.rs, lib/pictures.ts;
  contract/tests: docs/profile-pictures.md]

- 2026-10-12: Picture HTTP and response-body reads use the bound hub session;
  picture/ack/roster admission uses its short generation commit guard. Disabled
  clients stay cancelled after re-enable. [verified: hub_pictures.rs,
  engine_pictures.rs; tests and limits: docs/profile-pictures.md]

- 2026-10-12: Picture preview/save share one native decoder slot, retained
  inside blocking decoding even if its async caller is cancelled. Image bytes
  must not appear in diagnostics. Native command compilation passes; permit
  lifetime under forced cancellation remains a source-inspected property.
  [verified from source: `src-tauri/src/commands.rs`; limits:
  `docs/profile-pictures.md`]

- 2026-10-12: Locally accepted outgoing messages establish visible history in
  their queue transaction, lowering (never raising) the lazy-history boundary.
  Historical hub imports must not establish this boundary; preserve `all`,
  paging, actual delivery state and closed DM visibility. Notification reply
  admission and history readers share a short atomic monotone merge; readers
  compute candidates outside the connection lock and filter using the returned
  winning value, preserving `all` despite concurrent admissions.
  Sync retiming also lowers the floor atomically for an existing row that was
  already visible; hidden historical rows cannot establish visibility. Loaded
  range reads resolve their same-peer anchor UUID's current timestamp within
  the query, retaining the earlier supplied range if the anchor moved forward.
  This keeps the first sent row visible and removes the empty-chat intro before
  any reply, on desktop and Android. [verified 2026-10-19: store.rs;
  focused proof: tools/proof-first-send-retime.mjs]
  [verified: engine.rs, store.rs, store_notification_reply.rs,
  engine_first_send_tests.rs; proof and limits: docs/first-send-visibility.md]

- 2026-10-12: Recommend each developer installs Orgtree and Hubchat and connects both to a shared standalone mailhub on a company-accessible private server. Built-in Orgtree mailhub is for individuals and small teams; no numeric cutoff, migration or runtime default change. Keep person/organization identities distinct and hubtool optional. [decided: user 2026-10-12 10:11–10:13Z; guidance: `docs/setup.md`]

- 2026-10-11: Close DM is persistent device-local visibility. Preserve every
  message, attachment, draft, unread state and paging cursor; never call delete
  paths. Fresh live incoming reopens atomically, including messages already read
  on another device. Duplicate/receipt updates, historical paging and synced
  outgoing messages keep it closed. Explicit UI opens unhide before navigation;
  identity wipe clears closures. Groups are outside this feature's scope.
  [decided: user via coordinator 2026-10-11; verified: `store.rs`, `close_dm.rs`,
  `engine.rs`; details and proof limits: `docs/close-dm.md`]

- Append SQLite migrations only after the real predecessor; don't invent empty
  migration entries to reserve numbers. Close DM migration 15 depends on
  notification reply receipt migration 14.

- 2026-10-11: Async DM navigation must check both the mounted layout and latest
  navigation intent before selecting a chat, resetting history or showing errors.
  Newer opens/closes, overlays/info panels, Back/native Back and unmount invalidate
  old completions. Core operations and list refreshes still finish.
  [verified: `navigationIntent.ts`, `Desktop.tsx`, `Android.tsx`, `dm.ts`;
  measured deferred-response predecessor controls: `docs/close-dm.md`]

- 2026-10-13: Escape cancels a prepared reply exactly as the reply bar's x
  (disabled while sending), from the composer or anywhere in the desktop
  conversation after the highlight and a selection. Window-capture overlays,
  an open `.modal`/`.dialog` and IME composition keep the key; with no reply
  Escape keeps its old meaning. [user 2026-10-13; verified: `Composer.tsx`,
  `Conversation.tsx`; proof `tools/verify-escape-reply-renderer.ps1`]

- 2026-10-11: Inline Android notification replies use the existing durable outbox and sender. Bind admission to the captured notification identity and verify identity.address in the same transaction. Migration14 consumed worker receipts contain no body, survive message/chat deletion, and clear on identity wipe. [verified: engine_notification_reply.rs, store_notification_reply.rs; docs/notification-inline-replies.md]

- 2026-10-12: Incoming notification reply owners originate in the immutable Engine identity (both hub paths), never current store metadata during posting. Unavailable core/engine, stopped engine, unreadable key and initialization failures retry sealed handoffs. Serialize identity establishment and latch genuine engine readiness from cold initialization, explicit key recovery and adoption; missing/unreadable/error results never establish it. Busy/nested attachments retry, avoiding mode-callback deadlocks. A completion latch suppresses background reload of a departing key, never an intentional adoption. UUID/outbox admission remains atomic. [verified: engine_notification_reply.rs, notification_reply.rs, core.rs, android.rs, NotificationReplyPolicy.kt; docs/notification-inline-replies.md]

- 2026-10-12: Saved-hub enable state is device-local and defaults enabled.
  Disable cancels the runtime and keeps everything saved; only intentional
  removal unregisters. Every hub request, link and probe included, resolves
  the saved hub's policy first (`link::start_client`, a `Discovery`
  context) and carries its originating runtime's cancellation token: no
  diagnostic bypass, nothing late into a replaced runtime. No migration16.
  All rules, the lost-key ruling (2026-10-14) and limits:
  docs/hub-enable-disable.md. [decided: user via coordinator 2026-10-12;
  source: store_hub_enabled.rs, engine_hub_enabled.rs, hub.rs]
- 2026-10-13: Removing a saved hub forgets everything its sync kept under its
  URL (`forget_hub_sync`: cursor, lazy-history start, owed chat list, clock
  offset, picture acknowledgement, roster picture owners, enabled state), and
  adding a URL that isn't saved forgets leftovers first. Before, removal kept
  the cursor while the directory rows went, so the same address added again
  resumed an incremental sync and every contact unchanged since stayed out of
  the directory (user 2026-10-13: Orgtree's own org lost after the hub was
  re-added under the PC's name). A new per-URL meta key belongs in
  `forget_hub_sync`; the key builders live in store.rs. Migration 17 schedules
  one GET /api/roster snapshot per saved hub (`Engine::refresh_directory_once`)
  so stores already hit heal on their own; a hub that refuses it keeps its
  sync deltas. Hubs are still keyed by URL: the same hub under two names is
  two entries (a stable hub ID is a separate, undecided item).
  [decided: coordinator 2026-10-13, pure fix + one-time repair; verified:
  store.rs, engine.rs; tests: hub_removal.rs, readdress_v2.rs; details and
  limits: docs/hub-removal.md]
- 2026-10-12: Picture revisions are logical counter plus operation ID. Only explicit
  edits mint revisions; metadata and byte cache updates compare them atomically.
  Removals keep metadata after cache eviction. Native decoding accepts bounded
  static PNG/JPEG/WebP and emits stripped square PNG; no renderer remote URL.
  Existing meta storage preserves question-card migration16 reservation.
  Picture HTTP is authenticated, bounded, nonredirecting and concurrent with
  mail inside the active session. Own Profile uses the shared native decoder;
  shared avatars never fetch chat-identity pictures. See docs/profile-pictures.md
  for exact protocol, migration reservation and measured checkpoint limits.
  [verified: pictures.rs, picture_image.rs, store_pictures.rs, engine_pictures.rs,
  hub_pictures.rs, PictureEditor.tsx, ui.tsx]

- 2026-10-11: Crash reports are local only. A Rust panic writes
  `diagnostics/crash-reports/panic-*.txt` (version, time, OS, thread, location,
  message, backtrace); Hubchat never uploads one, and the tray's "Crash
  reports…" is the only way to them. `crash.rs` installs the ONLY panic hook:
  logging gets a pointer line via `note_panics_in`, never the message. The hook
  never unwraps, a report stops at 64 KB and only the newest 50 stay. The
  dialog counts the WebView2 runtime's own dumps but must not imply Hubchat
  controls whether WebView2 sends them. Non-panic native crashes, panics before
  setup and release backtrace names are not covered.
  [decided: user via lead-astra 2026-10-11; verified: `crash.rs`; details and
  limits: `docs/tray-menu.md`]

- 2026-10-11: The desktop tray shows saved values and operation states, never
  guesses. Its menu is built once and changed in place, never rebuilt. Anything
  that writes a value the tray shows must update it: `hc_set_notifications`,
  `hc_set_autostart` (Settings uses it, not the plugin directly),
  `hc_set_exit_on_close`, and the updater's `hc_tray_updates`. Tray writes reach
  the UI as `hc-settings`. Settings › About and the tray share one updater state
  in `updates.ts`, and every desktop install goes through its `tracked()`:
  never while a check runs, one at a time (a second request joins it). Exit
  on close is a device file, off by default. Restart frees the single-instance
  lock and passes only `--hidden`, never the old start link.
  [decided: user 2026-10-11, mappings approved by lead-astra; verified:
  `tray.rs`, `updates.ts`; details: `docs/tray-menu.md`]

- 2026-10-14: Start with Windows is on by default (Windows only).
  `autostart::settle` decides once per device, before the tray is built and
  before `first_start_of_version` notes the start. A Run entry stays as it is.
  No Run entry but a StartupApproved record stays off on an update (it was on
  and was turned off). Otherwise it is turned on with the plugin's own
  `enable()`: the same entry, `--hidden`. A new install (no `last-run-version`)
  is turned on whenever there is no Run entry. `start-with-windows` in the app
  data folder records the decision (`default`/`kept`) and every use of the
  switch (`on`/`off`, from `tray::set_autostart`). While it exists Hubchat
  never turns Start with Windows on by itself, so an explicit off survives
  restarts and updates. Test (`*.test`) and debug builds never touch the
  entry; macOS/Linux and Android are unchanged. Never re-add a Run entry
  removed from outside. [decided: user 2026-10-14 (on by default, existing
  installs too, explicit off stays off); rule for earlier installs proposed by
  hubchat-opus, approved by coordinator-opus 2026-10-14; verified:
  `autostart.rs`, `tray.rs`, `lib.rs`; details and limits: `docs/tray-menu.md`]

- 2026-10-11: Normal logging is `hubchat_core::diag` (events only) plus
  `src-tauri/src/trace.rs`. Logs carry tags and error kinds, never bodies,
  names, addresses, hosts, URLs, keys, error text or a hub's own words, in
  verbose mode too; new logging goes through the `diag` helpers. Full
  invariants (key-file facts, fallback folder, size account, panic hook,
  rotation 8 MiB / 64 MiB / 30 days): docs/logging.md, section "Invariants
  (from AGENTS.md)". [decided: coordinator 2026-10-11; verified: `trace.rs`,
  `diag.rs`]

- 2026-10-14: Desktop and Android Profile share SquareCrop: drag/resize corner handles over the native preview, arrow movement and Shift-arrow resize; no crop sliders. Native PictureCrop coordinates and original-byte saves stay unchanged. Pointer cancellation ends the gesture. Contract and unrun batch checks: docs/crop-square.md. [decided: user 2026-10-14; verified from source: PictureEditor.tsx, SquareCrop.tsx, cropmath.ts]

- 2026-10-31: The image viewer zooms only the picture: it takes the touches (`touch-action: none`), pinch/pan/double tap (desktop Ctrl+wheel, double click) move a CSS transform, and `resetPageZoom` pins the viewport meta to scale 1 on open and close, so closing a zoomed image never leaves the app zoomed. A gesture's end is not a closing tap. Gotcha: nested `resetPageZoom` calls must restore the ORIGINAL meta once. Contract, proof and limits (jsdom only; the Android-viewport check is the integrator's): `docs/image-viewer.md`. [decided: user 2026-10-31; verified from source: AttImage.tsx, pinchmath.ts, images.css]

- 2026-11-11: `sync` rides the hub stream when /healthz lists `stream`, else long poll; same cursor; native only. docs/hub-stream.md

- 2026-11-16: Desktop diagnostics use only fixed update-failure classes and
  window-watch phrases/seconds (hubchat.update/window). Web and Android are
  excluded; Android still has no file log. [decided: coordinator mc2088b1e930f;
  verified: window_watch.rs, tools/desktop-diagnostics.test.mjs; docs/logging.md]

- 2026-11-27: LaTeX math in messages: Orgtree's delimiter rules (src/lib/math.ts) + KaTeX 0.16.47, attributes only under .katex, fonts never data: URLs. docs/math.md

- 2026-11-28: A hub connected later fills in each chat the device already has back to what it shows (take_chat_list -> fill_in, at most 10 pages of 200), then `chat_filled` makes the open chat re-read in full. docs/hub-added-later.md

- 2026-11-29: Linux AppImage bundles GStreamer plugins (bundleMediaFramework + gst-libav); linux_gstreamer.rs keeps the bundled GStreamer on its own plugins and registry, and strips that env for external openers. docs/inline-media.md

- 2026-11-29: Forwarding (1.5.0): an ordinary message whose body starts with the plain line `Forwarded message:` and whose `meta.forward` is `{v, salt, who, at, head}`. The author's address NEVER travels or is stored: `who` is a salted SHA-256 of it (the same in Orgtree's engine, one vector pinned in both), matched on every load against the device's own address, the chat's peer and the roster. The core builds the message from its own row; the UI passes no text or path. A file only on a hub NEVER becomes a download of the user's: its hub copies it (`attachment-copy`, a `ReadyFile`; that message goes through that hub only, `Engine::route_of`; a failed copy fails the forward), or for another or an older hub it passes through a folder under `Host::staging_dir` that is removed. docs/forwarding.md [decided: user 2026-11-29; verified: forward.rs, engine_forward.rs, store.rs, tests/forward_v2.rs]

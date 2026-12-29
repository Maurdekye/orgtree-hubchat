# Feeds (Hubchat 1.9.0, Mail hub 2.11.0)

Feeds are the Mail hub's named streams of posts (hub feature `feeds`). Hubchat lists them beside the chats, opens
them in their own view, subscribes to them and posts to them. This file holds the rules for changing that code: one
dated entry per piece, with its `[decided: ...; verified: ...]` tags, as in AGENTS.md. The write path also has its
own guide, [feeds-write-path.md](feeds-write-path.md).

## Invariants (from AGENTS.md)

Moved verbatim from AGENTS.md on 2026-12-19 to keep it under the 60,000-byte integration cap; AGENTS.md points here
from its "Rules for changes" line. New feed entries go here, in the same form, not into AGENTS.md.

- 2026-12-23: What can be done with a post is what can be done with a chat's message (Hubchat 1.10.1, user m71649c570f90).
  `src/components/messageActions.tsx` holds it once for `Conversation.tsx` and `FeedView.tsx`: selecting (long press,
  Ctrl+click), swiping to reply, the bar over a selection, forwarding, the full emoji picker and the keyboard's walk. MessageView has
  the bubble's own menu and hover bar. `tools/message-actions.test.mjs` compares what both offer. Apart on purpose
  (coordinator mea37c1bfccfa): no translation and no read receipts (a hub has neither for posts), Reply only for one
  selected post (a post answers one other), no question options, and "Remove for everyone" in place of Unsend. Copying a
  long post fetches all of it. Forwarding (`engine_forward.rs`): a post is named `<feed key>/<post id>`, a message's id
  never starts with `#`. A post's whole text and files go; a file that is only on the hub passes through a hidden folder
  (a feed's files are apart from mail's, so no hub copy). To a chat it carries the forward mark with the post's author;
  a post can't carry one, so a forward INTO a feed starts with the plain "Forwarded message:" line. Message info
  (`PostInfo`) says who, when, which feed and hub, and who reacted. On a phone, Subscribe is an icon button, coloured while subscribed (m85a7625e2ed0).
- 2026-12-19: A feed that isn't in your list shows its picture (K68; lib/feedPictureAsk.ts, `useFeedPicture` and
  `useOnScreen` in lib/pictures.ts). In the four places that draw one: the Directory's Feeds rows, New chat's found feeds (both
  `FeedHitRow`), the composer's mention list (a found row, `FeedMentionAvatar`) and a mention chip of a feed the list
  doesn't hold, the window asks `feedPicture(key, picture_at)` with the hub's
  `picture_at` (`FeedHit`/`FeedRef`) only once the row or chip is on screen: any pixel of it inside the window after
  every scrolling container above it clips it, no margin, for 250 ms without a break (`ON_SCREEN_MS`; an
  IntersectionObserver on the row or the chip's anchor), latched per mount, so a list flung past and a chip far up
  the timeline (passed over while the chat settles at its newest message) ask nothing. Cached per identity, feed and `picture_at` (the same
  one is never asked twice, a later one once; a picture already held shows at once, on screen or not); `picture_at`
  null asks nothing. Initials while loading, without a
  picture and after a failure; a failed ask isn't repeated while that avatar stays mounted (a hub coming or going
  included) and is tried again when it is mounted anew. A feed of the list is drawn as before (its metadata's
  revision and digest; K29). The core keeps, paces and caps these requests (the K68 entry of the core).
  [decided: coordinator 2026-12-19 14:50:57Z m9a1e0fcc7433; K68; verified: tools/feed-picture-ask.test.ts,
  tools/feeds-b2-entry.tsx views dir-pic, dir-pic-long, dir-pic-fail, newchat-pic, chip-unlisted]
- 2026-12-19: The Directory's Feeds filter (Directory.tsx, lib/directoryFeeds.ts). A Feeds chip after the kinds lists
  the feeds on your hubs instead of contacts; All ends with a "Feeds" section. It asks only `findFeeds`: once per
  visit with nothing typed (each hub's `list` without `q`, its first page of 50, `SEARCH_PAGE`), then once per typed
  pause (180 ms) for a text not asked yet; never per row and no resolve (pictures: the K68 entry above). Typing narrows what the visit
  has at once by any part of the name or slug; the hub's search (a prefix, K12) adds by key what lies past a first
  page. The hub chip filters by hub id (a hub counts once however many saved addresses reach it). The header under
  Feeds is the browse's total, whatever is typed or chosen ("1 feed on your hub", "5 feeds on your hubs"). A hub
  without the `feeds` feature adds nothing and says nothing; a connected hub with it that didn't answer gets New
  chat's line (name: reason), and "No feeds on your hubs yet" shows only when none is in that state. Rows are New
  chat's `FeedHitRow` with the hub as a chip and open through `openFeedHit` (inspected). A feed not in your list shows
  its picture by `picture_at` (the K68 entry above), and the hub's list reports no subscriber
  count or last post time, so a row shows neither. Feeds past a hub's first page appear only through a search.
  [decided: user 2026-12-19 14:15:55Z (request) with the coordinator's rulings; lead mae773b875807 (round 2);
  verified: tools/directory-feeds.test.ts, tools/feeds-b2-entry.tsx dir-* views, engine_feeds
  the_directory_asks_each_hub_once_per_visit_and_once_per_search]
- 2026-12-19: The Feed info is laid out and edited with existing parts (UX symmetry). Desktop: the actions follow the
  contact info panel's (Copy link and Copy mention as ghost buttons, one per row; Remove from list alone in a last
  section, `btn danger`, as Block). The picture and the name are edited as your own profile's: the hero holds the
  profile's picture button (its pencil, a corner Remove) and `PictureEditor` opens under it; the Display name field
  (48 characters) has its Save. `PictureEditor` takes `store`, `help`, `noun` and `off` for this (left out: the
  profile's own behaviour, unchanged); `off` is what a feed can't take now (not created yet, removed, unavailable),
  said when the picture is pressed, with no file asked. Android: the Feed info screen is built from the contact info
  screen's parts (hero, the quick row for the three actions with Remove from list in `--bad`, `sec-h`, `li`), with the
  same editing; none of the desktop panel's classes. [decided: user 2026-12-19 14:00:57Z me355d013edd8 "these
  buttons are styled poorly", 14:19:23Z mb7950aefde4f "pic and name change should work the same way as ... your own
  profile"; coordinator mbf2cbc25fa98; verified: FeedInfo.tsx, PictureEditor.tsx; tests: feed-view-entry.tsx
  info-look*, info-picture*, info-name]
- 2026-12-19: K66, the viewing room in the view (V7, V5.3). FeedView tells the core which feed's window is on screen:
  `feedViewing(key)` while it is mounted and the document is visible, focused or not (`useDocumentVisible` in
  lib/visibility.ts: weaker than reading, which stays the rule for `feedOpen` and marks), and `null` when the
  document is hidden, the window closes, another feed takes its place (the old FeedView unmounts first) or the page
  goes (`pagehide`). The calls go through `tellFeedViewing`, one app-wide chain: each is sent when the one before has
  answered, so a shell that runs two async commands side by side can't land the old window's `null` after the new
  key. The core's hole signal, `stale` on the feed's own event (`onFeedChange(key, (full, stale) => …)`), asks
  `feedOpen` once at once while the window is read (`feedOpenOnStale`); otherwise the next return to reading asks
  (K35). The core keeps the one-signal-per-10-s limit and resumes following on its own. [decided: the user
  2026-12-19 08:37:32Z via K66, feed-view-addendum.md V5.3 and V7; lead 09:44Z (calls in order); `stale` agreed
  with the core seat; verified: tools/feed-view.test.ts, proof-feed-view viewing and stale (events delivered as the
  core sends them)]
- 2026-12-19: K66, the viewing room in the core (`engine_feeds_view.rs`). While an inspected feed's window is on
  screen (`feedViewing(key | null)`, the view's call; memory only), the hub's `sync` names it in `feeds_view` with the
  change position kept at the last newest read (K45 `read_changes`), on the connection its calls go through
  (`feed_route`), only to a hub that lists `feed_view`, never for a subscribed, gone or not yet created feed, nor while
  its fetch runs or waits out a failure (`feeds_view_for`). A `dirty` hint fetches `delivery` with `view: true` from
  that position (`feed_view_delivery`); each page is applied as a delivery in one transaction with the position
  (`Store::hear_view_page`): posts with their `read` flag, removals, reactions, name and picture; no `read`, no
  alert, no row change (K54); marks stay with `feedShown`. A view fetch and an opening's load of one feed never run
  together (the `view {key}` lock in `paging`; a load already running answers the hint, and wakes the room after).
  A hole (a 5th page, `reset`, a 409 or a `scope` hint) forgets the position and tells the view with
  `Event::Feed { stale: true }`, at most once per feed in 10 s; the view's next `feedOpen` reads the newest page and
  viewing goes on from there. A failed fetch, and one that moves nothing (`more: false` at the cursor it started
  from, addendum revision 3), backs off 2 s doubling to 60 s. The feed isn't named while an opening's load of it
  runs, nor for 2 s after a hint of any type, by any request (revision 4); a timer wakes the room after. A parked sync is asked again early only to name a feed
  it didn't (joining, or after a fetch), at least 2 s after the connection's last early one (`view_restart`);
  leaving restarts nothing. A 422 to a request with `feeds_view` is asked again without it and the hub left out
  until the app restarts. Don't name a feed from anywhere else, and don't let a view page move a subscribed feed's
  delivery cursor or its alerts. The mock: `?feedview=1` (a viewed inspected feed gets another sender's post 3 s
  later), `?feedstale=1` (the hole's signal instead). [decided: user 2026-12-19 08:37:32Z m40c0a6ead21c,
  feed-view-addendum.md revision 4, K66; lead mbda12769ae7b, m497902ac683b, m1542fc769e4f; the `stale` name agreed with the view
  seat; verified: engine_feeds_view_tests.rs (scripted hub counting requests), tests/feeds_real_hub.rs
  `k66_an_open_inspected_feed_follows_the_real_hub`, tools/feeds-mock-write.test.ts]
- 2026-12-19: K61 and K62 in the view. Subscribe is off while a feed is `pending_create`: the header's button (the only
  caller of `feedSubscribe`, one `subBtn` on both layouts) is `disabled` with `FEED_SUBSCRIBE_PENDING` ("Send the first
  post to create this feed, then subscribe.") as its `title`; `feedSubscribeWhy` (lib/feedview.ts) gives the hub's
  reason, then gone, then that one. It is the button's own rule: `canAct` and the box's `why` stay, so reactions and a
  pending feed's composer are unchanged. After a restart the feed that was open comes back (`useLastChat`, its decision
  pure in `lastChatVerdict`, lib/lastchat.ts): the chat's rule on `Snap.feeds`, decided only once `feedsReady` (a
  chat's restore never waits for it); while it waits, opening anything else ends the restore. A feed not created yet
  comes back only while the list holds it (a post waits, K60). The restore reads nothing (K35). [decided: user
  2026-12-19 07:40:09Z via K61, K62; verified: tools/feed-view.test.ts, tools/last-chat.test.ts, proof-feed-view
  create-pending and restart-restore]
- 2026-12-19: K65, the feed header has the chat header's buttons. After Subscribe the desktop header has `history`
  "Re-fetch posts", `copy` "Copy mention", `info` and `close` "Remove from list", with the chat header's `icon-btn`
  class, icons and order (`Conversation.tsx`). Which ones follows `feedHeaderShape` (lib/feedview.ts), built on the
  menu's one rule `feedMenuShape`: a feed not created yet has Copy mention and info only, a gone one no Re-fetch.
  Copy mention and Remove from list run the list menu's own entries (`feedCopyMentionEntry`, `feedRemoveEntry` in
  ChatList.tsx: a subscribed feed asks first). Re-fetch is offered only where the window is open: the desktop header
  and Android's ⋮ menu of the open feed (`FeedMenu`: Feed info, Copy mention, Re-fetch posts, Remove from list, the
  order of Android's chat menu), never the list row's menu (a read marks, K35). A feed whose controls are off
  (`Feed.unavailable`) says that reason on a press and asks nothing (`feedRefetchOff`: the core's load would answer
  without an error, as if a hub had been asked); a hub that is only not connected is asked. `refetchFeed`
  (lib/refetch.ts) calls `feedOpen`, whose load answers at once and runs on; only that load sets the timeline's
  `loading` and `error`, and its end sends a `feed` event. It counts only re-reads asked after `feedOpen` answered,
  waits for `loading` to end, and says "Found N new posts." (posts the window holds that it didn't before), "No
  missing posts found." or the error's own words; a second press while one runs says "Already re-fetching this feed's
  posts…". It doesn't fetch the whole history as a chat's Re-fetch does: that would mark posts read that nobody saw.
  [decided: the user 2026-12-19 08:38:13Z, lead and coordinator 08:44Z via K65, lead 09:21Z; verified: tools/feed-view.test.ts,
  proof-feed-view header-buttons, header-pending and feed-menu (loads, failures and removals shaped on the mock)]
- 2026-12-19: K62 (added at review) and K64 in the view. A read window whose last load failed (`FeedTimeline.error`,
  kept by the core until the next `feedOpen`) calls `feedOpen` again on every `hub` event, whichever hub's, and on
  `attached` (`onHubChange` in lib/store.ts, the rule `feedReopenOnHub` in lib/feedview.ts): a hub saved under two
  addresses loads through whichever one connects (`feed_route`), not necessarily the URL `Feed.hub` names
  (`row_reach`), and with no route the core answers on the device. Not read, or no error, nothing is asked (K35). "N unread since you last looked" counts by `countsSince`: unread when the reader came to it, not
  removed, and not a post that arrived in front of the reader (read and following the end as it came in, which
  FeedView keeps in `inFront` for the window's life and passes to `feedRows`); the window opens on the first post it
  counts. The core's `was_unread` and marks are unchanged. [decided: lead 2026-12-19 08:13Z via K62 (added), K64;
  verified: tools/feed-view.test.ts, proof-feed-view since-in-front and reopen-on-hub (both on a shaped timeline: the
  mock's loads never fail and it has no unread post left by then)]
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
- 2026-12-19: K61, the core's part: `feedSubscribe` on a `pending_create` feed answers at once "Send the first post to
  create this feed, then subscribe." and asks the hub nothing (the view's button is off with the same words). K63: an own
  post the hub takes in a feed this account only inspects counts as seen, window open or not. The receipt's own
  transaction (`Store::feed_post_sent`) makes it the row's `last_seen_post` (never one further back), its `at` the
  visit time (never an earlier one) and owes its mark, so the row has its post and a time at once; `send_feed_post`
  then sends that mark (`mark_read`, ids and `inspected`) after a first post's `list` and `resolve`; while the `list`
  is still owed the mark waits, and both go on the next connect, the list first (`feeds_on_connect`). A mark the hub
  didn't take stays owed. The hub's answer replaces both (`heard_visit`). A subscribed feed and a refused post owe no
  mark. Details: feeds-data-model.md rev 10. [decided: the user 2026-12-19 07:40:09Z via K61, K63; verified:
  engine_feeds_write tests k61_*, k63_*; feeds-mock-write.test.ts]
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
- 2026-12-19: A feed that isn't in your list has its picture (K68). `FeedHit` and `FeedRef` carry `picture_at` (the
  hub's list answer's and resolved head's word; `picture` stays the row's). `feedPicture(key, pictureAt)` (the window
  sends `pictureAt`, as `freshCopy`) for a feed this device holds NO row for serves the kept record while its `at` isn't
  earlier than `pictureAt`; else it asks the hub once and keeps the answer at the later of its time and `pictureAt`, a
  clear (or a hub that never had one) as a clear record, so it isn't asked again. One request per feed at a time
  (`unlisted_picture_gates`) and two at once on the device (`unlisted_picture_slots`, not `preview_slots`). It moves no
  row and fires no `feeds`/`feed` event. The 80 kept pictures (`trim_feed_pictures`): the oldest kept for rowless feeds
  go first; a listed feed's picture goes only when a listed one is kept. So while 80 listed feeds' pictures are
  kept, a rowless feed's picture is served and not kept, and is asked again when its row or chip is mounted anew. Without `pictureAt`, or for a feed with a row,
  as before (K29's owed fetch). The mock: #ops-handbook, `pictureRequests` / `window.__hcFeedPictures`. [decided: user
  via K68; coordinator m9a1e0fcc7433; verified: engine_feeds_write tests k68_*, tools/feeds-unlisted-pictures.test.ts]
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
  inspecting, bell on an `--ink` disc once subscribed; neutral greys only. Mentions: `@feed:<hub>/<slug>`
  (Hub names in mentions, below) or bare `@feed:<slug>` is one more kind of orgtreeRefs' grammar (one scanner, one boundary
  rule); `lib/feedRefs.ts` splits it, finds the `#` trigger, ranks the composer's feed list (a plain `@` lists only the feeds of your list and asks no hub, K36; `@feed:` and `#` search the hubs too) and writes the
  plain-text fallback, which every plain-text view of a message uses through `peers.ts` `preview(m, feeds)` /
  `plainText` (quotes, reply banner, forward summary, message info, list rows). md() writes a feed token as `a.oref.fref` (the sanitizer is unchanged);
  FeedMention.tsx draws the chip after render from the core's `feedRefs` (no UI cache; only a message with
  feed tokens listens for its events): pointed ends at
  120 degrees, the outline with NO fill when it can't open (K23). The cases are the feeds team's shared
  fixture, `tools/feed-mention-fixture.json`, pinned byte for byte by Orgtree and the hubtool too: change it
  only through the feeds lead. List: `chatList` takes `feeds` and sorts them by the core's `Feed.sort_at`, the time of the row's post
  (subscribed: the newest cached; inspecting: the last one shown), the last visit only while none is cached:
  an open, a visit or a name or picture refresh moves no row (user 2026-12-19 14:23:38Z; tools/feeds-row-order.test.ts);
  an inspected feed's row never carries a count. K60: an open `pending_create` feed's row is the window's (`useFeedRow`), added by `withPendingFeed`
  only when `feeds` lacks its key, first (no `sort_at`); its menu (`feedMenuShape`, Android too) is Open and Copy mention. [decided: user via feeds design rev 14 5.1/5.2/5.4/5.5,
  clarifications K18, K23, K24, K34, K36; verified: tools/feed-shape.test.ts, feed-mentions.test.ts,
  feed-chip.test.ts, feeds-list.test.ts, feeds-newchat.test.ts, feeds-composer.test.ts,
  tools/proof-feeds-b2.mjs]
- 2026-12-29: **Hub names in mentions** (user m401ae3d69933; clarification K18 as replaced that day). `<hub>` is the
  hub's short name (`@feed:star-hub/shop-app`); with `_` and 6 or more digits of its id when another of your hubs has
  or once had the name; digits alone (8 to 32) for a hub that announces none, and in every mention written before.
  All forms are read. The hub announces `slug` and `former_slugs` in `/healthz`; each session keeps them per URL
  (`hub.names.<url>`, `HubNames`), and `HubStatus.slug` tells the window. The app never makes a name up.
  Rules: `hub_names.rs` (writing) and `engine_feeds.rs` `mention_hubs` (reading), the window's twins in
  `lib/feedkey.ts`; both run every row of the shared fixture.
  - With digits, the id decides. **A name alone in someone else's text counts only on a hub its writer is on** (that
    hub's list of people), and on the hub that carried it: another hub may have the same name. Else the chip is
    `unproven`, opens nothing and says why. `feedRefAsks` sends the writer with each mention: a post's author, a
    chat's contact, for a forward the original author (none known: on no hub; the hub that carried the forward
    doesn't count). Your own text needs no proof.
  - **A hub that never told its names may have any** (`HubNames.unknown`; a hub that answered without `slug` is an older
    one and has none). Names are kept while a hub is away. While one is unknown, you write digits, and a name alone in
    your own text is `unsure`; in someone else's text only if they are on that hub and on none known to have the name.
  - The core keeps an answer with the hubs it was decided for (`RefHubs`), per mention, hub and writer.
    `recheck_feed_refs` drops those that would be decided differently when a hub, its names or its list of people
    changes. A hub turned off on this device still holds its name, so no other hub is taken for it.
  - **Copy mention** on a chip copies the feed's mention as YOU write it (`own_mention`), not the text: the name alone
    can be clear from its writer and unclear from you.
  - A feed's key, links and drafts keep the full id. Message info shows a hub's short name beside its name if you're
    on it, and digits only when two hubs would look the same; Compare signing key shows it above the full id.
  [verified: tools/feed-mentions.test.ts, feedkey.test.ts, message-info-routes.test.ts, the core's `hub_names`,
  `store_feeds` and `engine_feeds` tests]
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

# Feeds: the write path (Hubchat 1.9.0, Mail hub 2.11.0)

Everything Hubchat writes to a Mail hub feed, and the files it fetches from
one. The design is the team's feeds-design.md (revision 14, section 5), the
wire is feeds-client-contract.md (A1, A3, A5, A6), and
contract-clarifications.md wins over both. The read path, the list and the
feed view are documented with their own code (B1, B2, B3).

Hubchat does not use the hub's client crate (K14). It speaks the contract in
its own client: `crates/hubchat-core/src/hub_feeds_write.rs`.

## Files

| File | What it holds |
| --- | --- |
| `hub_feeds_write.rs` | The write calls on the wire: send, upload, remove, react, name, picture (read and write), download, the whole text of a long post. `FeedFail` tells a refusal from an answer that never came. |
| `store_feeds_write.rs` | The tables of migration 33 that the write path writes: `feed_outbox`, `feed_files` (own uploads), `feed_pending_reactions`, `feed_ops`, `feed_download_jobs`, `feed_transfer_failures`, `feed_posts.full_body`. |
| `engine_feeds_write.rs` | `feedSend`, `feedRetry`, `feedReact`, `feedRemovePost`, `feedDiscardPost`, `feedSetName`, `feedSetPicture`, `feedCancelTransfer`, and the sender loop's feed lanes. |
| `engine_feeds_files.rs` | `feedBody`, `feedDownload`, previews, opening, inline media, and the "failed file" notices (K30). |
| `src-tauri/src/media.rs`, `android_media.rs`, `commands.rs`, `core.rs` | The shells' twins of the chat's preview, open and hcmedia code, and the native notification for new posts. |
| `crates/hubchat-web/src/files.rs`, `wasm.rs`, `src/web/webApi.ts` | The same for Hubchat Web (no inline media there, as for chats). |

## Retry keys (A1)

Every write carries a retry key, made and stored before the request goes out:
the post's `op` when it is queued, each upload's `upload_op` when its file is
staged, a long text's `body_op`, a reaction's `op_key`, and the `op` of a
removal, a name or a picture in `feed_ops`. A retry, automatic or the user's,
sends the same key with the same arguments. Nothing here makes a second key
for the same request.

- No answer, a timeout, 401 (the hub doesn't know us yet), a hub token to
  fix, 408, 429 or 5xx: the request may have been applied. The post waits with
  the chat's backoff and goes again with the same key. After 7 days without an
  answer the post fails ("Retry to send it again"), because the hub keeps
  receipts for 30 days and automatic retries stop at 7.
- Any other refusal fails the post with the hub's words. A 409 with reason
  `operation` is one of them, and it never leads to a new key. Its words say
  the key was used and the post may already be in the feed: after uploads
  were redone the same key goes out with other file ids, and an earlier try
  may have been applied.
- `feedRetry` puts a failed post back with its key.
- A different request is a different key. That covers a reaction flipped
  after it may have gone out, a new name or picture, and a new upload after the
  hub dropped the old one.

## Sending

An upload has no total time limit either: it fails only when the hub took no
data and gave no answer for 120 s (`UPLOAD_IDLE`, as the client crate).

`feedSend` copies the post's files privately, as a chat does
(`crate::staging`). It stores the post with its key and its files with
theirs, and the window shows it at once as pending (`FeedPost.state`,
`Store::feed_outbox_posts`). A hub without `feeds` refuses it here and the
draft stays (A7).

The chat's sender loop (`engine_scheduler.rs`) also launches the feed posts
that are due, one per feed at a time and in order, through the feed's hub
(`Engine::feed_route`). A post with files takes a file lane. The files go up
first, each for this feed only (design 4.5: never a chat attachment). A text
over 64 KiB goes next, as `body_part` (P1). Then the post goes.

- A pending feed (`feeds.pending_create`, K20) is one confirmed in the create
  step and not on the hub yet. Its uploads and its posts carry
  `create_if_missing`, and its posts carry the create step's name.
- An upload the hub has dropped unattached (7 days, or a 410 or 409 `upload`
  at send) goes up again as a new upload. The post keeps its key, because the
  hub refused the send that named the old id and keeps no receipt for it.
- The receipt makes the post an ordinary cached post under the hub's id: our
  own, read, with its files moved to it. The private copies go to the staging
  sweeper. After the receipt of every post that carried `create_if_missing`
  (also when the hub answers `created: false`), the feed is listed as
  inspected (`feed_listed_after_create`, K52). The `list` key is owed in the
  receipt's own transaction (B1's `owe_list_in`), so a crash can't lose it
  (the row stays listed and the request goes again on connect); then B1's
  `list_created_feed` sends with that key, then B1's
  `open_feed` by hub id for the hub's name and state (`resolve` marks
  nothing; the hub's name wins and `pending_create` ends).
- A receipt reads nothing, in any feed (K52): no `read`, no `mark_read`. The
  post moves into the cache and the window hears of it (`Event::Feed`). The
  view calls `feedOpen` when an own post is taken while its window is read,
  in a feed this account isn't subscribed to; delivery brings a subscribed
  feed's post.
- Hubchat ignores the unread count a send returns (design 5.3).
- The staging sweeper keeps a queued feed post's copies (`staging_in_use`,
  `staging_directory_referenced`).

## Reactions, removal, name, picture

- **Reactions** wait in `feed_pending_reactions`, and the window draws them as
  pending (`FeedPost.pending_reactions`). Undoing one never sent cancels it. A
  reaction's receipt replaces the post's reactions. A refused one is dropped.
  Reactions never notify.
- **Remove for everyone** is for own posts only. A post still in the queue
  just leaves it. For a post on the hub the removal is stored with its key and
  tried at once. The post shows "Post removed" when the hub takes it, or when
  the hub has no such post (404, 410). Any other refusal keeps the post, and
  the window gets the hub's words. With no answer the post stays while the
  same key goes again in the background; a refusal there keeps the post too
  and is only logged.
- **Discard** (`feedDiscardPost`) drops a queued or failed own post from this
  device with its files, as a chat's failed message can be deleted. Nothing
  is told to the hub. A post being sent waits for its answer, and a post on
  the hub is removed for everyone instead. When a try went out and its answer
  never came (or the key was used), the call answers a sentence for the
  window: "It may already be on the hub; if it shows up, remove it for
  everyone."
- **Name and picture** answer the window directly. An answer that never came
  keeps the key for the next try of the same value. A clear is an explicit
  null (K10). The receipt's who and when (the hub's clock) are kept, and a
  newer change heard meanwhile wins. On a feed not on the hub yet, the name
  changes the create step's name, and there is no picture to set.
- **The picture's bytes** (`feedPicture`, `useFeedPicture` underneath) work
  for any feed on a connected hub with feeds, listed or not. They are kept
  per identity and feed in `meta` (`feed_picture.data.*`, at most 80, as a
  thread's) and served from there while the feed's row says nothing newer:
  its picture revision is not above the kept one and its `picture_at` (the
  list's, resolve's or open's word) is not later. Otherwise the hub is asked
  with the bounds every picture has (no redirect, 10 s, `MAX_WIRE_BYTES`),
  the answer is checked (size, digest, PNG) before it is kept, and the
  feed's row moves to it, so the window asks for the revision it shows. A
  picture set here is kept at once. No picture (never set, cleared, or
  masked for a filtered setter, K29) answers null; when the hub can't be
  asked the kept picture is served. A feed with no row here is always
  asked.

## Files coming in

A feed's files are fetched only when their post is on screen (previews,
inline media) or when the user opens or downloads them, never in the
background. Fetching marks nothing read (design 5.3, K24).

- **Download** is the chat's durable download in its own table
  (`feed_download_jobs`). A private partial is resumed with `Range`, and the
  size and digest headers come back on every answer. The digest is checked
  before the final rename; bytes that don't match fail the download with the
  chat's words ("The downloaded file was damaged. Download it again.") and are
  never fetched again by themselves. The file is then saved where downloads
  go, or published by the platform on Android, whose publish receipt the
  chat's export sweeper commits (`export_cleanup`). Nothing is published once
  the job or its file row is gone (a post withdrawn meanwhile). A transfer has
  no fixed total time limit, and each piece must come within 60 s
  (`FEED_IDLE`). A job left `running` by a worker that ended (the process
  ended, a panic) runs again, as the chat's do; a worker that panicked fails
  its download with the chat's words. The download sweepers
  (`download_gc_store.rs`) see feed jobs, so a live partial is never
  collected. Progress saved more than a day ago starts over in a new partial,
  as mail's does, and the old one goes to the sweeper.
- **Previews** (`feedFilePreview`) are the chat's: the chat's size bound, a
  kept copy, this device's file, or the hub once. Feed copies live apart
  (`feed-previews/<key hex>/<post hex>/<file>`), and the shell sweeps the
  copies of posts no longer kept (a removal, a feed that left the list) once
  per run.
- **Inline media** (`feedMediaUrl`) goes through the hcmedia scheme with the
  path `feed/<key>/<post>/<file>` (`media::feed_media_ids`). It serves only a
  file of a stored post of that feed: a made-up path fetches nothing.
- **Open** (`feedOpenFile`) opens our own post's file where it was picked, or
  the saved download.
- **The whole text of a long post** (`feedBody`, P1) is fetched once, checked
  against its digest, decoded after it is assembled, and kept
  (`feed_posts.full_body`).

## Notices and push

- **Failed files (K30).** A failed upload or download raises the chat's
  "failed file" notice, naming the feed. It is said once per episode, and a
  retry starts a new episode.
- **New posts (design 5.3).** B1's delivery drain decides which posts may
  notify (`Event::FeedIncoming`). The native shells show the notification:
  "<feed> · <sender>" and the text, or "New post" when "Show message text" is
  off. A burst is one summary (K33): the feed's name as the title, "12 new posts" as the body, no sender. The same settings, Do not
  disturb and on-screen rule as chats apply, and there is no reply action. A
  tap opens the feed: on Android `takePendingChat` returns its key, and a
  desktop toast launches `hubchat://feed?hub=<hub_id>&feed=<slug>` (a feed
  key in a chat link would leave `to` empty). Reading the feed on
  any device clears the notification. The window side (tap routing, Hubchat
  Web's service worker) is B3's.
- **Push registration.** UnifiedPush and Web Push registrations say
  `feeds: true` (K25, K26, P3). Android re-registers when Hubchat opens. Web
  Push is told again once, through the registration mark (`REGISTRATION` in
  engine_webpush.rs).

## Tests

`crates/hubchat-core/src/engine_feeds_write_tests.rs` runs against a loopback
fake hub, with no real hub, account or network. The sweepers' and staging's
checks of feed rows have store-level tests (`download_gc_feed_tests.rs`,
`staging_feed_tests.rs`). The wire's own unit tests are
in `hub_feeds_write.rs`, and the shell's notice wording tests are in
`src-tauri/src/core.rs`.

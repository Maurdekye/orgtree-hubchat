# One message through several hubs

Since 1.10.0-alpha.3. The hub side is the Mail hub's
`docs/multi-hub-v1.md`. There is no setting: a hub that advertises multi-hub
delivery on `/healthz` is used for it, any other hub gets the requests it
always got.

- **Announcing.** Where the hub offers `device_routes_v1` and its key is
  trusted, sync carries `receiver_dedup_v1` and `routes` (a random name for
  this installation, the same on all of the account's hubs, and a number that
  grows with each connection). A hub counts a device when a receive finishes,
  so the first announced one doesn't wait. A 422 drops the announcement and
  sync goes on from the same place.
- **The hub's key.** Remembered from the hub's own answer on the first
  signed-in connection, per hub id (`route_trust.rs`, `learn_route_key`), with
  how it was accepted (`route.pin_source.<id>`). Never from a message, a
  receipt or another hub. Only a change signed by the saved key replaces it.
- **A key that changed unsigned.** The old key stays. The hub isn't announced
  to and its copies lose their multi-hub fields as they arrive
  (`single_hub_view`), so everything after treats them as ordinary mail; held
  copies are released the same way. The saved key coming back ends it.
- **The read grant** (`mint_read_grant`). Taking in a hub's multi-hub mail needs a
  check of its key on this connection. The stream is opened first, because the grant
  holds for one connection. It lapses with the connection or the token; an answer
  that was on its way then isn't taken in, and the next session hears it again from
  the same cursor (`start_over`). After three in a row it long-polls instead of using
  the stream, and mail goes on without waiting for a grant (`cut_short`).
- **Without a grant.** A request for it that failed is made again after 1, 5, 15, 60,
  300 and then every 900 seconds; a refused key isn't asked again until `/healthz`
  changes. Ordinary mail goes on meanwhile. New multi-hub messages wait in
  `route_pending` (at most 256 per hub). A deletion, a read mark or a message past a
  full list is refused, and the place is noted (`sync.refused_from.<url>`). With a grant,
  sync goes back there, then takes in everything that waits. The hub sends the same
  changes again and each counts once.
- **An open hub with an old token.** What an open hub thinks of a token still saved for
  it doesn't matter.
- **Removing a hub.** When its last address goes, the next first connection may
  bring another key. Until then the old key still checks what old messages say.
- **Message info.** The missing-routes warning is for a multi-hub message whose
  hub list isn't final, never for an ordinary one.

## Sending

The shared `sender` module (`vendor/mailhub-routing`) keeps what each hub says
about who can be reached there (`Engine::book`, in memory only; asked and heard
in sync) and picks the hubs. `engine_legs.rs` does the rest.

- **Which hubs.** The fewest that reach every device we know of. One hub, or
  nothing known: an ordinary send. So is text over 16 MB, and a file that is only
  on a hub (a forward). A hub that takes less than the text and files together is
  left out; when a device is only there, Message info says so (`send_short`).
- **Priority hub** (the pin of earlier versions; user 2026-12-20). It reaches
  all of the person's devices: used alone. Only some: used with the fewest
  others. Down, or reaching none: the smallest set without it
  (`priority_route`). Nothing known about their devices, or an older app of
  theirs online there: it alone, and the message waits while it is away.
- **Our own devices** (user 2026-12-24 maf2c32124b93: "routed through star-hub instead,
  because that's where all my devices are connected"). After the contact's devices, our other
  ones count: the fewest hubs that reach both. The shared module has the rules
  (`Book::own_devices`; the hub's `docs/multi-hub-v1.md`, "The sender's own devices").
  - `engine_own_devices.rs` asks each hub for `GET /api/devices` when it connects and every 5
    minutes, beside the mail, and keeps the list (`own_devices`), so it counts after a restart
    too. A hub without that feature has an empty one. With no list from a connected hub in the
    last hour, ours are left out. A message never waits for a list.
  - What a hub that names no devices still tells (`Way::online`): an organization is one
    device, so it is reached where it is online. An answer to a person goes back through such a
    hub when *their* newest message came through it (`last_heard_hub`, never `last_send_hub`,
    which counts ours too).
  - They never add a hub to a priority hub, nor to those that stand in for it. `priority_route`
    asks about the contact alone.
  - When one of ours misses a message that another hub could have brought it, Message info says
    so (`send_own_short`, `own_short`), apart from the note about the contact's devices.
  - A new thread is made first on the hub a message would go to (`thread_first_on`), and "is
    typing" goes through the hubs one would take (`would_take`).
  - After a start, a message also goes to every hub the contact was on before, until that
    hub has answered and its devices had time to come back: 5 minutes, less the time the hub
    says it has listened already (`listening_ms`). A hub that ran for 5 minutes or more is
    believed at its first answer; one that doesn't say is waited for the whole 5 minutes.
- **A plan stays.** A message handed to one hub for somebody with a priority
  hub is noted first (`send_handed`). Until that hub says no, or was surely
  never reached, only it is asked again, so no second hub gets an ordinary
  copy. This holds when the hub was chosen by known devices, or another hub
  would stand in now; else a changed priority hub takes the message, as before.
- **Legs.** Every hub's exact request is written to `send_legs` before any is
  sent, and a retry repeats it. The first hub to take the message makes it
  sent; a hub that is away or silent gets it later (`legs_loop`, up to 7 days).
  A timeout is never a refusal. Refused by all of them: one ordinary send, whose
  answer the person sees.
- **A hub that is down** still counts for the devices it reached. `Engine::hub_lost`
  tells the shared `Book`, which remembers them for 30 days, in memory only, and
  for 5 minutes beyond the hub's first answer, less the hub's `listening_ms` (a hub
  that restarted shows nobody as open until they are back; one that ran on names
  its devices as closed, and those keep their copy). A device that only such a hub reached is owed a copy there
  (`send_legs.owed`), sent when it is back; Message info names it as waiting. A
  remembered device never makes another hub unnecessary.
- **After a restart** it is still known who had a device on which hub
  (`route_people`: the hub's id, the person's owner token, whether an old app was among
  their open devices, and when; never a device). It is replaced after each answer of the
  hub, counts for 30 days, and is given back to the `Book` before the first receive. A
  message waits up to 30 seconds after the start for a hub the person is on that is being
  connected to; a hub that is off is owed a copy.
- **A silent hub** holds up nobody else's mail. Once one hub has a message, the send
  worker gives the others one second and leaves them to `finish_hub`, which runs for
  each hub on its own and stops at the first message that hub doesn't answer. A text
  message under way for half a second gives up its lane in `sender_loop`.
- **A closed device** (Mail hub 2.12.0-alpha.4): a hub names, apart from the open ones,
  the devices that got mail there in the last 30 days and aren't shown as open. When no
  chosen hub reaches such a device, every hub that names it gets a copy too, last in line.
  A hub with a closed device it can't name (an old app, or one not seen since the hub's
  update) always gets one, so an old app on two hubs may show a message twice. Closed and
  Invisible look the same in that list: never show it.
- **A hub without a grant** that is connected and whose key is known counts as one that
  is down: its devices are owed a copy (`copies_as`), and a thread spreads to it. Left
  out, it lost messages for devices that are only there. Between two sessions a message
  waits (`hub_restarts`).
- **One read.** A plan reads the state of all hubs once, under one lock (`hubs_now`), and
  every step decides from that. Read twice, a hub that connected or got its grant in
  between was in no list, and the message went without it. Never ask `connected_hubs` or
  `takes_copies` again inside a plan.
- **A hub that has just come back** is connected before it is recognised. A message
  waits for that, 30 seconds at most (`Plan::Wait`): sent at once it would go as an
  ordinary one, through that hub alone.
- **One hub is enough, and goes silent** (user 2026-12-20: a hub that is down doesn't
  hold a message up). When another hub could take over, a text message goes as a
  copy even through one hub, saying two legs, so its plan stays open. Without a clear
  answer in 10 seconds, or when the request fails, `add_stand_in` asks the smallest
  set of other hubs too (`Book::stand_in`). `add_legs` does that only while no hub
  has accepted, and the list is closed only while no leg is open. The silent hub is
  asked again and gets its copy. Which browsers a hub alerts is worked out at every
  attempt; one that an earlier hub knows stays with that hub. A person with an older
  app, or a message with files, waits for its hub as before.
- **Closing.** When no leg is open, each hub that has the message is told the
  full list (`POST /api/messages/{id}/routes`). Nothing is sent for it again.
- **Unsend: one hub is enough** (user 2026-12-23 m45c0c25e3600; `store_unsend.rs`).
  Legs never tried are dropped, and every hub that may have the message and is
  connected is asked, one after the other, for 10 seconds at most. News of the unsend
  waits until all have been asked, since one may still say that it was read. When one
  confirms and none says so, the message is gone here. The hubs
  that were away or didn't answer are asked before their next sync (`pending_deletes.unsend`). If any
  hub says it was read, it is read: it stays on both sides and the sender sees "Already
  read" (m8adb7aaa0ad0), also when a hub says so only later and its news brings the
  message back. A delivery without read receipts doesn't stop an unsend that another
  hub confirmed. It works the same on the sender's other devices.
- **Hearing of an unsend** (`remove_synced_copy_tx`). A hub names the sender whose
  message was unsent, and only a checked hub counts. The message goes with all its
  copies, and later copies are dropped, without a time limit
  (`route_removed.sender`, `taken_back`), unless somebody has read it. A different
  sender's message under the same ID changes nothing, nor does one under the ID of a
  message of our own (`foreign`). "Delete for me" names no
  sender: for a message somebody sent us it stays that hub's copy only. For our own a
  hub says only that it is gone, so it goes here, unless it was read.
- **We don't delete our copy on the other hubs**: another of our devices may have read
  it there, and a delete would take it away. Known limit: a device that is only on such
  a hub shows the message until the sender's app has asked that hub. Another: if the
  sender's app closes in the seconds after the first hub confirmed and before the rest
  is saved, nobody asks the other hubs. The message then goes for the sender, but their
  copies stay. A third: if somebody reads a message on one device and it is then unsent
  through a hub that doesn't know that yet, it can go from another of their devices. The
  device that read it keeps it.

## Files

**Sending.** Every hub a message takes gets its own upload (`leg_files`), from the
private copy made when it was written, which stays while a hub still needs it. The
signed content has each file's name, size and hash. Up to 8 MB together go to all
the hubs at once. Bigger ones go first to the hub that reaches the most devices;
the message is sent when that one has it, and the others follow one file at a time
in a loop of their own. A big upload continues where that hub's copy ends. A full
disk (507) or a refused file ends that leg; no other hub takes its place. Only
sending the message itself makes a leg "tried", so taking it back during an upload
works at once.

A file this device can't read is not a hub's refusal. The leg stays open and is
tried again after 5, 10, 20 seconds and so on (`leg_unreadable`): 8 times, about 10
minutes, or 4 times, about half a minute, when the file isn't there at all or no hub
has the message yet. The count is `unreadable` in the leg's stored request, so it
survives a restart; `send_leg` takes it out before sending. After the last time the
leg ends and Message info says that a file couldn't be read (`MessageDelivery.unreadable`).
If no hub has the message, the ordinary send then fails it with "can't read". A read
that breaks off in the middle of an upload counts as one that didn't get through,
except in Hubchat Web, which reads a piece before it sends it.

**Receiving.** A message that came through several hubs has its file on each. `file_at` reads it
from the hub it was first seen on, and from another connected one when that hub is
down or says it is gone (404, 410). A download that has begun waits a minute for
its own hub, because on another one it starts again. The hash in the signed
content decides whether a download is right.

## Threads

A thread is the same one on two hubs when the contact, their verified owner and
the name are the same.

- **A new thread** is made on the usual hub, then on every other hub it can be
  on. What a hub still owes is in `thread_copies`; that hub's sync makes it
  (`tell_thread_copies`), with the same `op` each time, and the shared `need`
  decides. It ends when the hub has the thread, whoever made it, or clearly
  says no; a refusal holds for a day.
- **An old thread** (user 2026-12-22) spreads when somebody writes in it:
  `spread_thread` owes it to every hub with multi-hub delivery that knows the same
  person and doesn't have it, also one that dropped its copy (hubs clean up closed,
  empty threads). It is owed before the message is queued (`spread_for`): the send
  worker may take a message the moment it is there. A reply from a notification does
  the same. The message waits 3 seconds at most for the connected ones. Older
  messages stay where they are. A closed thread isn't copied until it is open again.
- **A hub that still owes the thread** counts as one that is down: when a device is
  only there, the message is owed to it (`thread_owing`), without the thread's id,
  which `send_leg` takes from the copy once it is made (`thread_there`). Refused for
  good, the copy is dropped, and Message info says a device may not get the message.
  `plan_send` reads who owes the thread BEFORE who has it: a hub that gets it in
  between is then in both. The other way round it was in neither, and the message
  never went there. A hub that gets the thread while a message is being queued counts
  for that message too (`ids_since`).
- **Close and reopen** go to every hub that has the thread and doesn't say so
  already. While the hubs say different things they go to all of them: a message may
  have reopened the thread on a hub whose news isn't here yet (`pick_thread_open`).
  A hub without multi-hub delivery then keeps its newer state. A hub that is down
  is told when it is back, unless something newer was heard from another one.
- **How old it is** (`age_ms`) goes with a copy of a thread, a close or reopen,
  and a message's copy, worked out again for each try: a hub orders them by
  when they were decided or written, not by when they arrive. The hub counts back
  from the request's arrival, so a slow request makes a message look younger. A
  message written before a close known here therefore gets 30 seconds more, the
  longest a request can take (`thread_closed_after`), and never reopens the thread.
  A close this device hasn't heard of can't be allowed for. The other way round, a
  message written right after a close can count as older and leave the thread closed:
  when the estimated clock difference is off by about that much, or the close's own
  request was as slow. The message arrives all the same.
- **Hubs without `message_copies_v1`** get no copies of a thread, and a
  reopen stays with the priority hub as before.

Tests: `store_legs.rs`, `route_first_key_tests.rs`, `route_unreadable_tests.rs`, and `tests/multihub_real_hub.rs` against two
real hubs (`--ignored`; needs a hub built with the `multihub` feature).

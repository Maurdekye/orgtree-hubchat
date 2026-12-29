//! The local message store (SQLite). Everything the UI shows comes from here;
//! the sync engine writes hub events into it. One connection behind a mutex:
//! a chat app's write rate is tiny and every statement is short.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::hub::{AttachmentMeta, Envelope, Receipt, RosterEntry};
use crate::hub_v2::SyncedMessage;
use crate::{Error, Result};

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS hubs (
  url                  TEXT PRIMARY KEY,
  name                 TEXT NOT NULL DEFAULT '',
  added_at             TEXT NOT NULL,
  max_attachment_bytes INTEGER,
  last_ok_at           TEXT
);
-- one row per (address, hub): the merged directory groups by address
CREATE TABLE IF NOT EXISTS roster (
  address   TEXT NOT NULL,
  hub       TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
  kind      TEXT NOT NULL DEFAULT '',
  org_name  TEXT NOT NULL DEFAULT '',
  username  TEXT NOT NULL DEFAULT '',
  blurb     TEXT NOT NULL DEFAULT '',
  online    INTEGER NOT NULL DEFAULT 0,
  last_seen TEXT,
  PRIMARY KEY (address, hub)
);
CREATE TABLE IF NOT EXISTS messages (
  id           TEXT PRIMARY KEY,           -- client-minted (ours) or the sender's id
  peer         TEXT NOT NULL,              -- the other side's address: the chat key
  outgoing     INTEGER NOT NULL,
  hub          TEXT,                       -- hub it travelled through (NULL = not yet routed)
  body         TEXT NOT NULL,
  kind         TEXT,
  reply_to     TEXT,
  sent_at      TEXT,                       -- sender's clock
  received_at  TEXT,                       -- hub's clock: ordering authority once known
  created_at   TEXT NOT NULL,              -- local clock: ordering before the hub has it
  -- outgoing: queued | sending | sent | fetched | delivered | read | failed
  -- incoming: received
  state        TEXT NOT NULL,
  fetched_at   TEXT,
  delivered_at TEXT,
  read_at      TEXT,
  error        TEXT,
  seen         INTEGER NOT NULL DEFAULT 0  -- incoming: shown to the user
);
CREATE INDEX IF NOT EXISTS messages_by_peer ON messages(peer, created_at);
-- the unread messages of a chat. `seen` is stored after the text, so a query without this index reads the text of every
-- message it looks at (docs/reads-per-event.md)
CREATE INDEX IF NOT EXISTS messages_unread ON messages(peer, created_at) WHERE outgoing=0 AND seen=0;
CREATE INDEX IF NOT EXISTS messages_queued ON messages(state) WHERE state IN ('queued','sending');
CREATE TABLE IF NOT EXISTS attachments (
  local_id     TEXT PRIMARY KEY,
  message_id   TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  position     INTEGER NOT NULL,
  hub_id       TEXT,                       -- the hub's attachment id once uploaded
  name         TEXT NOT NULL,
  bytes        INTEGER NOT NULL,
  source       TEXT,                       -- outgoing: path or content:// URI to upload
  local_path   TEXT,                       -- downloaded copy
  -- pending | uploading | uploaded | downloading | done | failed | cancelled | expired
  state        TEXT NOT NULL,
  error        TEXT
);
CREATE TABLE IF NOT EXISTS drafts (
  peer TEXT PRIMARY KEY,
  body TEXT NOT NULL
);
"#;

/// Schema changes after the first release, in order: `PRAGMA user_version`
/// says how many a store has had. Each runs once, in one transaction.
const MIGRATIONS: &[&str] = &[
    // 1 (B1-B3, the hub picker): every hub holding a message; deletes owed
    // by hubs that were down, one row per message (a chat's too: a hub
    // deletes a conversation as it stands when the request arrives, so a
    // late "delete chat" would take newer messages); the hub each
    // attachment id belongs to; a chat's pinned hub; indexes for the
    // per-send route lookup and relabelling
    r#"
CREATE TABLE IF NOT EXISTS message_hubs (
  id  TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  hub TEXT NOT NULL,
  PRIMARY KEY (id, hub)
);
CREATE INDEX IF NOT EXISTS message_hubs_by_hub ON message_hubs(hub);
INSERT OR IGNORE INTO message_hubs(id, hub) SELECT id, hub FROM messages WHERE hub IS NOT NULL;
DELETE FROM meta WHERE key='schema.message_hubs';
DROP TABLE IF EXISTS pending_deletes;
CREATE TABLE pending_deletes (
  hub         TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
  id          TEXT NOT NULL,              -- a message id
  queued_at   TEXT NOT NULL,              -- when the user deleted it
  attempts    INTEGER NOT NULL DEFAULT 0,
  next_try_at INTEGER NOT NULL DEFAULT 0, -- unix ms
  PRIMARY KEY (hub, id)
);
CREATE INDEX pending_deletes_due ON pending_deletes(hub, next_try_at);
CREATE INDEX pending_deletes_by_id ON pending_deletes(id);
-- per device, never synced (hubchat-opus 2026-10-09 09:36Z)
CREATE TABLE IF NOT EXISTS chat_hub (
  peer TEXT PRIMARY KEY,
  hub  TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE
);
ALTER TABLE attachments ADD COLUMN hub TEXT;
UPDATE attachments SET hub=(SELECT m.hub FROM messages m WHERE m.id=attachments.message_id)
  WHERE hub_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS attachments_by_message ON attachments(message_id);
CREATE INDEX IF NOT EXISTS messages_by_hub ON messages(hub);
CREATE INDEX IF NOT EXISTS messages_sent_by_peer ON messages(peer, created_at, id)
  WHERE outgoing=1 AND hub IS NOT NULL;
"#,
    // 2 (lazy history): how far back each hub has loaded each chat, for a
    // device that started from now on that hub
    r#"
CREATE TABLE IF NOT EXISTS history_marks (
  hub       TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
  peer      TEXT NOT NULL,
  before    TEXT,                       -- the hub's cursor for the next older page
  oldest_ms INTEGER,                    -- hub clock: the oldest message loaded so far
  done      INTEGER NOT NULL DEFAULT 0, -- the chat's start is reached
  -- unread on the hub (its chat list) and not loaded here yet
  old_unread INTEGER NOT NULL DEFAULT 0,
  listed_id  TEXT,                      -- the chat list's newest message (stored at once)
  PRIMARY KEY (hub, peer)
);
CREATE INDEX IF NOT EXISTS messages_by_reply_to ON messages(reply_to) WHERE reply_to IS NOT NULL;
-- a "Delete chat" a hub that was down still owes for messages this device
-- never loaded: on a hub with lazy history, its history before the delete
CREATE TABLE IF NOT EXISTS pending_chat_deletes (
  hub    TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
  peer   TEXT NOT NULL,
  before TEXT NOT NULL,                 -- unix ms on the hub's clock, then its cursor
  PRIMARY KEY (hub, peer)
);
"#,
    // 3: digest of the private immutable source admitted with this message.
    r#"
ALTER TABLE attachments ADD COLUMN source_sha256 TEXT;
ALTER TABLE attachments ADD COLUMN staged_path TEXT;
CREATE TABLE staging_gc (path TEXT PRIMARY KEY, retry_after INTEGER NOT NULL DEFAULT 0);
CREATE TRIGGER stage_deleted AFTER DELETE ON attachments WHEN OLD.staged_path IS NOT NULL BEGIN
  INSERT OR IGNORE INTO staging_gc(path) VALUES(OLD.staged_path);
END;
CREATE TRIGGER stage_sent AFTER UPDATE OF state ON messages
WHEN NEW.outgoing=1 AND NEW.state IN ('sent','fetched','delivered','read') BEGIN
  INSERT OR IGNORE INTO staging_gc(path) SELECT staged_path FROM attachments
    WHERE message_id=NEW.id AND staged_path IS NOT NULL;
END;
"#,
    // 4: requested downloads keep confirmed offsets and publication intent.
    r#"
CREATE TABLE transfer_send_state (
 message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 hub TEXT NOT NULL,
 failures INTEGER NOT NULL DEFAULT 0,
 retry_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE download_jobs (
 local_id TEXT PRIMARY KEY REFERENCES attachments(local_id) ON DELETE CASCADE,
 partial TEXT NOT NULL,
 destination TEXT NOT NULL,
 exported INTEGER NOT NULL DEFAULT 0,
 retry_at INTEGER NOT NULL DEFAULT 0,
 state TEXT NOT NULL DEFAULT 'queued',
 attempt INTEGER NOT NULL DEFAULT 0,
 confirmed INTEGER NOT NULL DEFAULT 0,
 validator TEXT,
 updated_ms INTEGER NOT NULL DEFAULT 0,
 digest TEXT,
 error TEXT
);
"#,
    // 5: only durable hub acknowledgements survive an upload restart.
    r#"ALTER TABLE attachments ADD COLUMN upload_confirmed INTEGER NOT NULL DEFAULT 0;"#,
    // 6: one local failure notice per message and explicit retry episode.
    r#"
CREATE TABLE transfer_failures (
 message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 episode INTEGER NOT NULL DEFAULT 0,
 pending INTEGER NOT NULL DEFAULT 0,
 delivered INTEGER NOT NULL DEFAULT 0,
 attempts INTEGER NOT NULL DEFAULT 0,
 retry_at INTEGER NOT NULL DEFAULT 0,
 error TEXT
);
CREATE INDEX transfer_failure_pending ON transfer_failures(pending,retry_at,message_id);
"#,
    // 7: wording follows the failed operation, including downloads of sent files.
    r#"ALTER TABLE transfer_failures ADD COLUMN download INTEGER NOT NULL DEFAULT 0;"#,
    // 8: removal intents survive message deletion and partial expiry.
    r#"
ALTER TABLE download_jobs ADD COLUMN cleanup_at INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER download_initial_age AFTER INSERT ON download_jobs WHEN NEW.updated_ms=0 BEGIN
 UPDATE download_jobs SET updated_ms=CAST(strftime('%s','now') AS INTEGER)*1000 WHERE local_id=NEW.local_id;
END;
CREATE TABLE download_gc(path TEXT PRIMARY KEY,local_id TEXT NOT NULL,retry_after INTEGER NOT NULL DEFAULT 0);
CREATE INDEX download_gc_due ON download_gc(retry_after,path);
CREATE TRIGGER download_partial_deleted AFTER DELETE ON download_jobs BEGIN
 INSERT OR IGNORE INTO download_gc(path,local_id) VALUES(OLD.partial,OLD.local_id);
END;
CREATE TRIGGER download_partial_replaced AFTER UPDATE OF partial ON download_jobs WHEN OLD.partial!=NEW.partial BEGIN
 INSERT OR IGNORE INTO download_gc(path,local_id) VALUES(OLD.partial,OLD.local_id);
END;
"#,
    // 9: explain a zero-offset restart until fresh bytes are confirmed.
    r#"ALTER TABLE download_jobs ADD COLUMN restarted INTEGER NOT NULL DEFAULT 0;"#,
    // 10: postcommit platform receipts/private copies survive cleanup crashes.
    r#"
CREATE TABLE export_cleanup (
 key TEXT NOT NULL,source TEXT NOT NULL,local_id TEXT NOT NULL,
 retry_at INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(key,source)
);
CREATE INDEX export_cleanup_due ON export_cleanup(retry_at,key,source);
"#,
    // 11: long bodies are admitted with sync/history, fetched off the poll loop.
    r#"
CREATE TABLE body_fetches (
 id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 done INTEGER NOT NULL DEFAULT 0, failures INTEGER NOT NULL DEFAULT 0,
 retry_at INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX body_fetches_due ON body_fetches(done,retry_at,id);
"#,
    // 12: retain why an unavailable body stopped, without losing its preview.
    r#"ALTER TABLE body_fetches ADD COLUMN unavailable TEXT;
CREATE TABLE body_missing (
 id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 hub TEXT NOT NULL,PRIMARY KEY(id,hub)
);"#,
    // 13: abandoning a platform publication must survive row deletion/crash.
    r#"
CREATE TABLE export_abandoned (
 key TEXT NOT NULL,source TEXT NOT NULL,local_id TEXT NOT NULL,
 retry_at INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(key,source)
);
CREATE INDEX export_abandoned_due ON export_abandoned(retry_at,key,source);
CREATE TRIGGER abandon_export_delete BEFORE DELETE ON download_jobs
WHEN OLD.digest IS NOT NULL AND OLD.state IN ('publishing','exporting') BEGIN
 INSERT OR IGNORE INTO export_abandoned(key,source,local_id)
 VALUES(OLD.local_id||'-'||OLD.digest,OLD.destination,OLD.local_id);
END;
CREATE TRIGGER abandon_export_digest AFTER UPDATE OF digest ON download_jobs
WHEN OLD.digest IS NOT NULL AND OLD.digest IS NOT NEW.digest AND OLD.state IN ('publishing','exporting') BEGIN
 INSERT OR IGNORE INTO export_abandoned(key,source,local_id)
 VALUES(OLD.local_id||'-'||OLD.digest,OLD.destination,OLD.local_id);
END;
"#,
    // 14: consumed worker ids survive deletion so replay cannot resurrect a send.
    r#"CREATE TABLE notification_replies (id TEXT PRIMARY KEY);"#,
    // 15: persistent device-local Close DM; custody and history are unchanged.
    r#"CREATE TABLE closed_dms (peer TEXT PRIMARY KEY);"#,
    // 16: question cards and multi-reply (docs/question-cards.md): what a
    // message's checked meta holds, each chat's unsent replies and picks, and
    // every message a multi-reply answers (reply_to has its own index), so
    // what settles a card is found however far back it is
    r#"ALTER TABLE messages ADD COLUMN meta TEXT;
CREATE TABLE draft_answers (peer TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE reply_links (target TEXT NOT NULL, message_id TEXT NOT NULL, PRIMARY KEY (target, message_id)) WITHOUT ROWID;
CREATE INDEX reply_links_by_message ON reply_links(message_id);
CREATE TRIGGER reply_links_gone AFTER DELETE ON messages BEGIN
  DELETE FROM reply_links WHERE message_id=OLD.id;
END;"#,
    // 17: every saved hub fetches its whole directory once more (user
    // 2026-10-13): a hub removed and added again at the same address resumed
    // its old sync position, and contacts unchanged since never came back to
    // the directory (forget_hub_sync; Engine::refresh_directory_once)
    r#"INSERT OR REPLACE INTO meta(key, value) SELECT 'sync.directory_refresh_due.' || url, 'yes' FROM hubs;"#,
    // 18: a fresh saved copy has its own durable platform export receipt.
    // Existing publications retain their original key across an upgrade.
    r#"
ALTER TABLE download_jobs ADD COLUMN copy_key TEXT NOT NULL DEFAULT '';
CREATE INDEX download_history ON download_jobs(local_id)
 WHERE state IN ('done','failed','expired','cancelled') OR (state IN ('publishing','exporting') AND error IS NOT NULL);
CREATE INDEX upload_history ON attachments(local_id)
 WHERE source IS NOT NULL AND state IN ('uploaded','failed','cancelled');
DROP TRIGGER abandon_export_delete;
DROP TRIGGER abandon_export_digest;
CREATE TRIGGER abandon_export_delete BEFORE DELETE ON download_jobs
WHEN OLD.digest IS NOT NULL AND OLD.state IN ('publishing','exporting') BEGIN
 INSERT OR IGNORE INTO export_abandoned(key,source,local_id)
 VALUES(OLD.local_id||'-'||OLD.digest||OLD.copy_key,OLD.destination,OLD.local_id);
END;
CREATE TRIGGER abandon_export_digest AFTER UPDATE OF digest ON download_jobs
WHEN OLD.digest IS NOT NULL AND OLD.digest IS NOT NEW.digest AND OLD.state IN ('publishing','exporting') BEGIN
 INSERT OR IGNORE INTO export_abandoned(key,source,local_id)
 VALUES(OLD.local_id||'-'||OLD.digest||OLD.copy_key,OLD.destination,OLD.local_id);
END;
"#,
    include_str!("taskbar_attention.sql"),
    include_str!("taskbar_later_reply.sql"),
    // 21: busy presence (Mail hub 2.3.0): the address is online on that hub,
    // but no one can answer it now
    r#"ALTER TABLE roster ADD COLUMN busy INTEGER NOT NULL DEFAULT 0;"#,
    // 22: Do not disturb (Mail hub 2.3.0): an org on that hub whose outside
    // mail is set to Do not disturb (a part of busy)
    r#"ALTER TABLE roster ADD COLUMN dnd INTEGER NOT NULL DEFAULT 0;"#,
    // 23: translation between people (Mail hub 2.4.0, feature `translate`):
    // a received message's translation for us, as the hub last told it (JSON,
    // hub_v2::Translation as shown)
    r#"ALTER TABLE messages ADD COLUMN translation TEXT;"#,
    // 24: the language a person reads in, as each hub's roster says it (Mail
    // hub 2.4.0; shown in Contact info)
    r#"ALTER TABLE roster ADD COLUMN language TEXT;"#,
    // 25: last active (Mail hub 2.6.0, feature `last_active`): active now on
    // that hub, and when they were last active as its roster says it. Every
    // saved hub fetches its whole directory once more, as migration 17 does
    // (Engine::refresh_directory_once), so a hub that already has the times
    // sends them for every row; its sync position stays. A hub upgraded later
    // sends them itself (its schema 15 marks the rows it fills).
    r#"ALTER TABLE roster ADD COLUMN active INTEGER NOT NULL DEFAULT 0;
       ALTER TABLE roster ADD COLUMN active_at TEXT;
       INSERT OR REPLACE INTO meta(key, value) SELECT 'sync.directory_refresh_due.' || url, 'yes' FROM hubs;"#,
    // 26: threads (Mail hub 2.7.0, feature `threads`; docs/threads.md). A
    // chat is the main conversation with a contact (`messages.peer` is the
    // contact's address, as it always was) or one of its threads (`peer` is
    // `<address>/<thread>`, crate::chat); `contact` is the address either
    // way, for what is about the contact and not one conversation (Close DM,
    // the tray's and the launcher's recent contacts). `threads` is each
    // hub's word on the threads we have there: its id (a name used again is
    // another thread), open or closed, what the other side reports for it
    // (none: NULL), and a close or reopen picked here that the hub is still
    // to be told (`owed`), and the one it is being told right now
    // (`telling`: its answer is not here yet, so a choice made meanwhile
    // is weighed against it); `stale` marks a row from before the hub's thread
    // news started over, until that hub names it again. Every saved hub
    // sorts the thread mail this device stored flat into its threads once
    // (engine_threads `refile`). `messages.thread_ids`: for a message
    // queued in a thread, the hubs that held the thread then, each with its
    // id of it (JSON `{"<hub>": "<id>"}`): it is sent only as that thread.
    r#"ALTER TABLE messages ADD COLUMN contact TEXT GENERATED ALWAYS AS
         (CASE WHEN instr(peer,'/')>0 THEN substr(peer,1,instr(peer,'/')-1) ELSE peer END) VIRTUAL;
       ALTER TABLE messages ADD COLUMN thread_ids TEXT;
       CREATE INDEX messages_by_contact ON messages(contact, created_at);
       CREATE TABLE threads (
         hub        TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
         contact    TEXT NOT NULL,
         thread     TEXT NOT NULL,
         id         TEXT NOT NULL,
         open       INTEGER NOT NULL,
         rev        INTEGER NOT NULL DEFAULT 0,
         created_by TEXT,
         created_at TEXT,
         state_by   TEXT,
         state_at   TEXT,
         listening  INTEGER,
         active_now INTEGER,
         owed       INTEGER,
         owed_rev   INTEGER,
         telling    INTEGER,
         stale      INTEGER NOT NULL DEFAULT 0,
         PRIMARY KEY (hub, contact, thread)
       );
       CREATE INDEX threads_by_contact ON threads(contact, thread);
       INSERT OR REPLACE INTO meta(key, value) SELECT 'threads.refile_due.' || url, 'yes' FROM hubs;"#,
    // 27: client kinds (Mail hub 2.8.0, feature `client_kinds`):
    // per-thread last-active time (`threads.active_at`), LWW kind timestamp
    // (`roster.kind_at`), clearing retired per-thread `listening`/old
    // `active_now`, and one directory refresh so existing hubs send `kind_at`.
    r#"ALTER TABLE threads ADD COLUMN active_at TEXT;
       ALTER TABLE roster ADD COLUMN kind_at INTEGER;
       UPDATE threads SET listening=NULL, active_now=0;
       INSERT OR REPLACE INTO meta(key, value) SELECT 'sync.directory_refresh_due.' || url, 'yes' FROM hubs;"#,
    // 28: unsend (Hubchat 1.7.0, Mail hub 2.9.0, feature `cancel_send`):
    // keep outgoing private staged attachment copies until the unsend window
    // closes (`read`, deletion, or explicit 409 refusal release) so unsending
    // restores the exact attachments into the composer even after the hub
    // deletes its blobs or the original file/URI moved.
    r#"DROP TRIGGER IF EXISTS stage_sent;
       CREATE TRIGGER stage_sent AFTER UPDATE OF state ON messages
       WHEN NEW.outgoing=1 AND NEW.state='read' BEGIN
         INSERT OR IGNORE INTO staging_gc(path) SELECT staged_path FROM attachments
           WHERE message_id=NEW.id AND staged_path IS NOT NULL;
       END;"#,
    // 29: thread pictures (Mail hub 2.9.0+, feature `thread_pictures`):
    // per-hub peer identity token (`peer_owner`) and verified picture metadata
    // (`picture_meta`, JSON PictureMeta including tombstones) on `threads`.
    r#"ALTER TABLE threads ADD COLUMN peer_owner TEXT;
       ALTER TABLE threads ADD COLUMN picture_meta TEXT;"#,
    // 30: message reactions (Hubchat 1.7.0, Mail hub 2.9.0, feature `reactions`):
    // canonical union (`message_reactions`), per-hub snapshots for lossless
    // multi-hub merge (`message_reaction_hubs`), and offline coalesced outbound
    // queue (`pending_reactions`).
    r#"CREATE TABLE message_reactions (
         message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
         actor_slug TEXT NOT NULL,
         emoji      TEXT NOT NULL,
         at         TEXT NOT NULL,
         PRIMARY KEY (message_id, actor_slug, emoji)
       );
       CREATE INDEX message_reactions_by_msg ON message_reactions(message_id, at);
       CREATE TABLE message_reaction_hubs (
         hub        TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
         message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
         actor_slug TEXT NOT NULL,
         emoji      TEXT NOT NULL,
         at         TEXT NOT NULL,
         PRIMARY KEY (hub, message_id, actor_slug, emoji)
       );
       CREATE INDEX message_reaction_hubs_by_msg ON message_reaction_hubs(message_id);
       CREATE TABLE pending_reactions (
         hub        TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
         message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
         emoji      TEXT NOT NULL,
         op         TEXT NOT NULL CHECK (op IN ('add', 'remove')),
         tries      INTEGER NOT NULL DEFAULT 0,
         last_err   TEXT,
         next_at    INTEGER NOT NULL DEFAULT 0,
         PRIMARY KEY (hub, message_id, emoji)
       );
       CREATE INDEX pending_reactions_due ON pending_reactions(hub, next_at);"#,
    // 31: contact-wide hub pinning (docket hub-pinning-covers-threads-a-contact-s-pinned-hu,
    // user 2026-12-07: "when i pin a particular hub, all thread communications should route
    // over that hub as well"; bounce ruling 2026-12-07): a hub pin belongs to the contact
    // (main chat + every thread). Legacy chat_hub rows have no timestamp and UPSERT keeps
    // rowid, so when the main chat has no pin of its own, promote a thread pin ONLY when
    // every pinned thread of that contact agrees on the same hub; if they disagree, leave
    // the contact unpinned (normal Automatic routing). Always drop per-thread rows.
    r#"INSERT OR IGNORE INTO chat_hub(peer, hub)
       SELECT substr(peer, 1, instr(peer, '/') - 1), MIN(hub)
       FROM chat_hub
       WHERE instr(peer, '/') > 1
       GROUP BY substr(peer, 1, instr(peer, '/') - 1)
       HAVING COUNT(DISTINCT hub) = 1;
       DELETE FROM chat_hub WHERE instr(peer, '/') > 0;"#,
    // 32: automatic thread moves on pinned-hub switch + multi-hub Close convergence
    // (docket threads-switching-a-thread-s-pinned-hub-moves-th, user 2026-12-08):
    // - `threads.owed_at` timestamps local close/reopen picks so multi-hub open merging
    //   uses one monotonic clock-offset-normalized timeline across local picks and remote state_at;
    // - `pending_thread_moves` durably tracks open threads being created/adopted on a newly
    //   pinned hub (and closed threads lazily reopened there) with persistent idempotency `op`.
    r#"ALTER TABLE threads ADD COLUMN owed_at TEXT;
       CREATE TABLE pending_thread_moves (
         contact      TEXT NOT NULL,
         thread       TEXT NOT NULL,
         target_hub   TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
         thread_of    TEXT NOT NULL,
         op           TEXT NOT NULL,
         priority     INTEGER NOT NULL DEFAULT 2,
         state        TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'moving', 'refused')),
         refusal_code TEXT,
         attempts     INTEGER NOT NULL DEFAULT 0,
         next_try_at  INTEGER NOT NULL DEFAULT 0,
         last_error   TEXT,
         PRIMARY KEY (contact, thread, target_hub)
       );
       CREATE INDEX pending_thread_moves_hub ON pending_thread_moves(target_hub, state, priority, next_try_at);"#,
    // 33: feeds (Hubchat 1.9.0, Mail hub 2.11.0 feature `feeds`; store_feeds.rs)
    include_str!("feeds.sql"),
    // 34: 5b, "only mentions and replies notify me" (K56; Mail hub feature
    // `feed_references`): the account's choice on a feed, and each cached
    // post's mark (a reference for this account). Posts cached before it have
    // no mark (accepted: addendum 6, release notes).
    "ALTER TABLE feeds ADD COLUMN references_only INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE feed_posts ADD COLUMN reference INTEGER NOT NULL DEFAULT 0;",
    // 35: independent direct message copies and replay fences.
    include_str!("routes.sql"),
    // 36: retain copy envelopes until the authenticated roster arrives.
    include_str!("route_pending.sql"),
    // 37: snapshot the thread's original local incarnation and per-hub IDs.
    "ALTER TABLE routed_mail ADD COLUMN thread_of TEXT NOT NULL DEFAULT '';
     ALTER TABLE routed_mail ADD COLUMN holder_refs TEXT NOT NULL DEFAULT '';
     ALTER TABLE route_pending ADD COLUMN long_body INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE route_pending ADD COLUMN thread_of TEXT;",
    // 38: compact collision fences are independent of the active queue.
    "CREATE TABLE route_retired(id TEXT PRIMARY KEY);",
    // 39: independent verification keys and route metadata cursor.
    include_str!("route_trust.sql"),
    // 40: scope route progress, endpoint continuity and promotion recovery.
    include_str!("route_continuity.sql"),
    // 41: authenticated lazy unread membership.
    include_str!("membership.sql"),
    // 42: distinguish logical reads, active snapshots and deferred previews.
    include_str!("membership_lifetime.sql"),
    // 43: bind pending list estimates independently of snapshot authority.
    include_str!("membership_preview.sql"),
    // 44: only one projection per holder after a completed snapshot.
    include_str!("membership_snapshot.sql"),
    // 45: protected positions and replayable direct holder proofs.
    include_str!("route_files.sql"),
    // 46: the hubs one of our messages goes to, when there are several (store_legs.rs).
    "CREATE TABLE send_legs(
       id       TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
       hub      TEXT NOT NULL,
       rank     INTEGER NOT NULL,
       request  TEXT NOT NULL,
       state    TEXT NOT NULL DEFAULT 'open',
       fact     TEXT,
       told     INTEGER NOT NULL DEFAULT 0,
       tries    INTEGER NOT NULL DEFAULT 0,
       retry_at INTEGER NOT NULL DEFAULT 0,
       made_ms  INTEGER NOT NULL,
       PRIMARY KEY(id,hub));
     CREATE INDEX send_legs_open ON send_legs(state,retry_at);",
    // 47: the one hub that may have a message for somebody with a priority hub (store_legs.rs).
    "CREATE TABLE send_handed(
       id    TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
       hub   TEXT NOT NULL,
       known INTEGER NOT NULL);",
    // 48: hubs that still need a thread made here (store_thread_copies.rs).
    "CREATE TABLE thread_copies(
       contact   TEXT NOT NULL,
       thread    TEXT NOT NULL,
       hub       TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
       thread_of TEXT NOT NULL,
       op        TEXT NOT NULL,
       tries     INTEGER NOT NULL DEFAULT 0,
       next_at   INTEGER NOT NULL DEFAULT 0,
       PRIMARY KEY(contact,thread,hub));",
    // 49: a copy written down for a hub that was down (store_legs.rs).
    "ALTER TABLE send_legs ADD COLUMN owed INTEGER NOT NULL DEFAULT 0;",
    // 50: one upload per file and hub, and messages that some device can't get (store_legs.rs).
    "CREATE TABLE leg_files(
       id       TEXT NOT NULL,
       hub      TEXT NOT NULL,
       local_id TEXT NOT NULL,
       hub_id   TEXT NOT NULL,
       done     INTEGER NOT NULL,
       PRIMARY KEY(id,hub,local_id),
       FOREIGN KEY(id,hub) REFERENCES send_legs(id,hub) ON DELETE CASCADE);
     CREATE TABLE send_short(id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE);",
    // 51: who had a device on a hub when it last answered, for after a restart (store_legs.rs).
    "CREATE TABLE route_people(
       hub_id   TEXT NOT NULL,
       owner    TEXT NOT NULL,
       old_app  INTEGER NOT NULL,
       heard_ms INTEGER NOT NULL,
       PRIMARY KEY(hub_id,owner));",
    // 52: whose message a hub said was unsent, which then counts for every hub (store_unsend.rs), and
    // an owed delete that is an unsend of our own message.
    "ALTER TABLE route_removed ADD COLUMN sender TEXT;
     ALTER TABLE pending_deletes ADD COLUMN unsend INTEGER NOT NULL DEFAULT 0;",
    // 53: this account's devices as each hub last listed them, and our messages that one of them
    // can't get though another hub would reach it (store_own_devices.rs).
    "CREATE TABLE own_devices(
       hub      TEXT PRIMARY KEY REFERENCES hubs(url) ON DELETE CASCADE,
       heard_ms INTEGER NOT NULL,
       list     TEXT NOT NULL);
     CREATE TABLE send_own_short(id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE);",
];

#[path = "store_own_devices.rs"]
mod store_own_devices;
pub(crate) use store_own_devices::OwnDeviceSeen;

#[path = "store_legs.rs"]
mod store_legs;
pub(crate) use store_legs::{LegTaken, SendLeg};

#[path = "store_unsend.rs"]
mod store_unsend;

#[path = "store_routes.rs"]
mod store_routes;
#[path = "store_thread_copies.rs"]
mod store_thread_copies;
pub(crate) use store_thread_copies::ThreadThere;
#[path = "store_route_files.rs"]
mod store_route_files;
#[path = "store_route_info.rs"]
mod store_route_info;
pub(crate) use store_route_files::RouteFile;
#[cfg(test)]
pub(crate) use store_route_files::FileBinding;
pub use store_route_info::{
    DeliveryOutcome, DeliveryRoute, DeliveryVerification, MessageDelivery,
};
#[path = "store_route_pending.rs"]
mod store_route_pending;
pub(crate) use store_route_pending::{PendingCopy, DUE_AT_ONCE, WAITING_FULL};
pub use store_routes::{RouteEvidence, SignedAcceptance};
pub use store_routes::trust::enrollment::Comparison;
pub(crate) use store_routes::trust::enrollment::{Offer,PinState};
pub(crate) use store_routes::{as_single_hub, is_wire_protected, RemoveCopyOutcome, RouteAnnouncement, RouteKeyObservation, RoutePage, RouteReadAuth};

pub struct Store {
    con: Mutex<Connection>,
    /// attachment statements run by `messages_where` (the send-scale tests count them)
    pub(crate) attach_queries: std::sync::atomic::AtomicUsize,
    /// what else happens just before each use of the store
    #[cfg(test)]
    pub(crate) before_each: Mutex<Option<Box<dyn FnMut() + Send>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hub {
    pub enabled: bool,
    pub url: String,
    pub name: String,
    pub max_attachment_bytes: Option<u64>,
    pub last_ok_at: Option<String>,
}

/// Durable public download state; no private paths or validators.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DownloadStatus {
    pub restarted: bool,
    pub state: String,
    pub confirmed: u64,
    pub retry_at: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Attachment {
    pub upload_confirmed: u64,
    pub download: Option<DownloadStatus>,
    pub local_id: String,
    pub hub_id: Option<String>,
    /// The hub `hub_id` belongs to (each hub has its own ids).
    pub hub: Option<String>,
    pub name: String,
    pub bytes: u64,
    pub source: Option<String>,
    #[serde(skip)]
    pub source_sha256: Option<String>,
    #[serde(skip)]
    pub staged_path: Option<String>,
    pub local_path: Option<String>,
    pub state: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Message {
    pub id: String,
    pub peer: String,
    pub outgoing: bool,
    pub hub: Option<String>,
    /// Every hub that currently holds this message (`message_hubs`, sorted by URL).
    /// Always serialized (including `[]` when no hub holds a retained message) so the
    /// frontend distinguishes authoritative empty holdings from legacy fixtures without `hubs`.
    #[serde(default)]
    pub hubs: Vec<String>,
    pub body: String,
    pub kind: Option<String>,
    pub reply_to: Option<String>,
    pub sent_at: Option<String>,
    pub received_at: Option<String>,
    pub created_at: String,
    pub state: String,
    pub fetched_at: Option<String>,
    pub delivered_at: Option<String>,
    pub read_at: Option<String>,
    pub error: Option<String>,
    pub seen: bool,
    pub attachments: Vec<Attachment>,
    /// Question cards and multi-reply: its replies, options and picks.
    #[serde(flatten)]
    pub qa: crate::questions::Meta,
    /// Its translation for us (Mail hub 2.4.0): what the hub last told.
    pub translation: Option<crate::hub_v2::Translation>,
    /// Active reactions on this message (Mail hub 2.9.0, feature `reactions`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<crate::reactions::Reaction>,
    /// Locally queued reaction changes waiting to send on this message
    /// (surfaces visible waiting state, including when the pinned hub does not hold it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_reactions: Vec<crate::reactions::PendingReactionView>,
    /// Retained delivery-hub facts and completeness for Message Info (`Store::message`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<MessageDelivery>,
}

#[derive(Clone, Copy)]
pub(crate) struct Delivery<'a> {
    pub at: &'a str,
    pub public_reads: bool,
    pub latch_unread: bool,
    pub notify: bool,
    pub quiet: bool,
}

/// How many messages are saved in one step: enough that waiting for the drive no longer counts, few enough that the
/// window never waits long for the database.
pub(crate) const STORED_AT_ONCE: usize = 50;

/// Result of inserting or updating a synced message (`upsert_*_outcome`).
pub(crate) struct UpsertOutcome {
    /// Original live (notify, quiet) when late evidence finished a pending copy.
    pub(crate) deferred_live: Option<(bool,bool)>,
    /// True when this inserted a brand-new unread incoming message.
    pub(crate) fresh_unread: bool,
    pub(crate) accepted: bool,
    /// Neither stored nor kept waiting (the waiting list is full): the hub
    /// has to send it again.
    pub(crate) withheld: bool,
    /// True when an existing message gained a new hub copy in `message_hubs`.
    pub(crate) hub_added_to_existing: bool,
    /// The chat key (`messages.peer`) where the message lives after the upsert.
    pub(crate) peer: String,
}

/// How far back one hub has loaded one chat (lazy history).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct HistoryMark {
    /// The hub's exact cursor for the next older page; None before the
    /// first page (start from the device's start time) or once done.
    pub before: Option<String>,
    /// Hub clock, unix ms: the oldest message loaded through this hub.
    pub oldest_ms: Option<i64>,
    /// The chat's start on this hub is reached.
    pub done: bool,
    /// Unread on the hub but not loaded here yet (they count as unread).
    pub old_unread: i64,
    /// The newest message from the hub's chat list, stored with it (so
    /// not among `old_unread`).
    pub listed_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChatSummary {
    pub peer: String,
    pub last: Message,
    pub unread: u64,
    pub unread_coverage: String,
    /// incoming question cards still unanswered, by the taskbar rule (`taskbar_questions`)
    pub needs_answer: u64,
    /// the oldest of them: where a click goes (scroll to it and highlight)
    pub first_question: Option<String>,
}

/// A directory row: one address, merged across hubs.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Contact {
    pub address: String,
    pub kind: String,
    pub org_name: String,
    pub username: String,
    pub blurb: String,
    pub online: bool,
    /// Online, and busy on every hub where they are online (Mail hub 2.3.0).
    pub busy: bool,
    /// Online, and on Do not disturb on every hub where they are online (Mail
    /// hub 2.3.0; a part of busy).
    pub dnd: bool,
    pub last_seen: Option<String>,
    /// Active now on any hub that lists them (Mail hub 2.6.0).
    pub active: bool,
    /// The latest last-active time any hub of theirs says (Mail hub 2.6.0).
    pub active_at: Option<String>,
    /// The hub that said `active_at`: the time is on its clock, so the UI
    /// words it against that hub's clock offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_hub: Option<String>,
    pub hubs: Vec<String>,
    pub picture: Option<crate::pictures::PictureMeta>,
    /// The language a person reads in, from the first hub that lists one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// We block them (Mail hub 2.6.0, feature `blocking`): on any saved hub,
    /// or a block we owe one (`engine_blocks`).
    pub blocked: bool,
    /// They block us: on any saved hub (its sync's `blocked_by`).
    pub blocked_by: bool,
    /// In lockdown (Mail hub 2.6.0): `open` when their list counts us, `closed` when it doesn't (closed on any hub
    /// wins); none when not.
    pub locked: Option<String>,
}

/// Whom we block on this hub, as its last sync answer said (Mail hub 2.6.0).
pub fn blocks_mine_key(url: &str) -> String {
    format!("blocks.mine.{url}")
}
/// Who blocks us on this hub, as its last sync answer said.
pub fn blocks_by_key(url: &str) -> String {
    format!("blocks.by.{url}")
}
/// Who is in lockdown on this hub as we see it, as its last sync answer said (Mail hub 2.6.0): `{address: open|closed}`.
pub fn locked_key(url: &str) -> String {
    format!("lockdown.locked.{url}")
}
/// Our own address is in lockdown on this hub (present) or not (absent).
pub fn own_lockdown_key(url: &str) -> String {
    format!("lockdown.own.{url}")
}
/// Blocks and unblocks picked here and not yet taken by this hub:
/// `{address: true|false}`.
pub fn blocks_owed_key(url: &str) -> String {
    format!("blocks.owed.{url}")
}

/// How `open_refusing_newer` starts what it says of a store written by a
/// newer build. Hubchat Web's page knows it by these words
/// (src/web/startError.ts).
pub const NEWER_STORE: &str = "this database was written by a newer Hubchat";

fn db(e: rusqlite::Error) -> Error {
    Error::Store(e.to_string())
}

/// The start of a query over `chats(peer, contact, last)`: every chat with messages and the time of its newest. Each
/// chat costs two steps into the index `messages_by_peer`, however many messages it holds; a GROUP BY over `messages`
/// walks the whole history (docs/reads-per-event.md).
pub(crate) const CHATS: &str = "WITH RECURSIVE peers(peer) AS (
      SELECT MIN(peer) FROM messages
      UNION ALL SELECT (SELECT MIN(m.peer) FROM messages m WHERE m.peer>peers.peer) FROM peers WHERE peers.peer IS NOT NULL),
    chats(peer, contact, last) AS MATERIALIZED (
      SELECT peer, substr(peer, 1, instr(peer||'/','/')-1),
             (SELECT MAX(m.created_at) FROM messages m WHERE m.peer=peers.peer)
        FROM peers WHERE peer IS NOT NULL)";

/// A query for `(peer, n)`: what is unread, by chat; a chat may have several rows. `only` is a condition on `peer`.
/// It reads only the index of the unread messages, and what the hubs count beyond those kept here.
pub(crate) fn unread_by_chat(only: &str) -> String {
    format!(
        "SELECT peer, COUNT(*) AS n FROM messages INDEXED BY messages_unread WHERE outgoing=0 AND seen=0 AND {only} GROUP BY peer
         UNION ALL SELECT peer, SUM(old_unread) FROM effective_unread WHERE {only} GROUP BY peer"
    )
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let con = Connection::open(path).map_err(db)?;
        Self::init(con)
    }

    /// Like `open`, but a store whose schema is newer than this build knows
    /// is refused and not touched. For Hubchat Web, where a server can go
    /// back to an older build than the one a browser last used: old code
    /// must not run on a schema it does not know. The apps keep `open`.
    pub fn open_refusing_newer(path: &Path) -> Result<Self> {
        let con = Connection::open(path).map_err(db)?;
        // before anything is written: the schema's own statements come after
        let have: usize = con.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(db)?;
        if have > MIGRATIONS.len() {
            return Err(Error::Store(format!("{NEWER_STORE} (its schema is {have}, this build knows {})", MIGRATIONS.len())));
        }
        Self::init(con)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(db)?)
    }

    fn init(mut con: Connection) -> Result<Self> {
        con.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(db)?;
        con.execute_batch(SCHEMA).map_err(db)?;
        migrate(&mut con).map_err(db)?;
        Ok(Self {
            con: Mutex::new(con),
            attach_queries: Default::default(),
            #[cfg(test)]
            before_each: Default::default(),
        })
    }

    fn with<T>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        #[cfg(test)]
        self.before_each_use();
        let mut con = self.con.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut con).map_err(db)
    }

    #[cfg(test)]
    fn before_each_use(&self) {
        // (its own uses of the store count for nothing)
        let taken = self.before_each.lock().unwrap().take();
        if let Some(mut f) = taken {
            f();
            self.before_each.lock().unwrap().get_or_insert(f);
        }
    }

    #[cfg(test)]
    pub(crate) fn with_for_test<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T> {
        self.with(f)
    }

    // ------------------------------------------------------------- meta

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row("SELECT value FROM meta WHERE key=?", [key], |r| r.get(0))
                .optional()
        })
    }

    /// The name a contact goes by on any of our hubs (None: no name known).
    pub fn display_name(&self, address: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT org_name FROM roster WHERE address=? AND org_name <> '' ORDER BY hub LIMIT 1",
                [address],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.with(|c| {
            c.execute("INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key, value])
                .map(|_| ())
        })
    }

    /// Merge a history reader's candidate against current committed visibility.
    /// `None` means every locally held row may show. Compute candidates before
    /// calling this; only the bounded meta read/write holds the connection.
    pub(crate) fn merge_history_floor(&self, peer: &str, candidate: Option<i64>) -> Result<Option<i64>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let winner = merge_history_floor(&tx, peer, candidate)?;
            tx.commit()?;
            Ok(winner)
        })
    }

    // ------------------------------------------------------------- hubs

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM meta WHERE key=?", [key]).map(|_| ()))
    }

    /// A URL that isn't saved starts clean: a removal before 1.2.0-alpha.2
    /// left its sync state behind (`forget_hub_sync`).
    pub fn add_hub(&self, url: &str, now: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            if tx.execute("INSERT OR IGNORE INTO hubs(url, added_at) VALUES(?,?)", [url, now])? == 1 {
                forget_hub_sync(&tx, url)?;
            }
            tx.commit()
        })
    }

    /// Returns the chats whose rows changed because a thread only this hub held went with it.
    pub fn remove_hub(&self, url: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM message_hubs WHERE hub=?", [url])?;
            // Re-fetch's places to go on from (`refetch.resume.<url> <peer>`)
            tx.execute("DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1", [format!("refetch.resume.{url} ")])?;
            relabel(&tx, url)?;
            // Read bound UUID(s) before clearing sync meta or deleting the
            // endpoint row so we remove exact `route.verified.<uuid>.<url>`
            // keys without URL LIKE wildcards. The hub's remembered signing
            // key goes with its last connection: adding the hub again is the
            // way out when it lost its key. `route_pending` cascades
            // automatically when `hubs` deletes `url` (`ON DELETE CASCADE`).
            let mut verified_uuids: Vec<String> = Vec::new();
            if let Some(bound) = tx
                .query_row(
                    "SELECT uuid FROM route_endpoints WHERE hub=?",
                    [url],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                verified_uuids.push(bound);
            }
            if let Some(local) = tx
                .query_row(
                    "SELECT value FROM meta WHERE key=?",
                    [store_feeds::hub_id_key(url)],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                if !verified_uuids.contains(&local) {
                    verified_uuids.push(local);
                }
            }
            tx.execute("DELETE FROM route_endpoints WHERE hub=?", [url])?;
            tx.execute("DELETE FROM route_cursors WHERE hub=?", [url])?;
            for uuid in &verified_uuids {
                tx.execute(
                    "DELETE FROM meta WHERE key=?",
                    [format!("route.verified.{uuid}.{url}")],
                )?;
            }
            forget_hub_sync(&tx, url)?;
            let mut touched = store_threads::forget_hub(&tx, url)?;
            for p in store_reactions::forget_hub(&tx, url)? {
                if !touched.contains(&p) {
                    touched.push(p);
                }
            }
            store_feeds::forget_hub(&tx, url)?;
            tx.execute("DELETE FROM hubs WHERE url=?", [url])?;
            tx.execute("DELETE FROM meta WHERE key=?", [format!("route.keys_required.{url}")])?;
            for uuid in &verified_uuids {
                store_routes::trust::forget_unbound(&tx, uuid)?;
            }
            tx.commit()?;
            Ok(touched)
        })
    }

    pub fn hub_ok(&self, url: &str, name: &str, max: Option<u64>, now: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE hubs SET name=?, max_attachment_bytes=COALESCE(?, max_attachment_bytes), last_ok_at=? WHERE url=?",
                params![name, max, now, url],
            )
            .map(|_| ())
        })
    }

    pub fn hubs(&self) -> Result<Vec<Hub>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT url, name, max_attachment_bytes, last_ok_at, NOT EXISTS(SELECT 1 FROM meta WHERE key='hub.disabled.'||hubs.url AND value='yes') FROM hubs ORDER BY added_at",
            )?;
            let rows = st.query_map([], |r| {
                Ok(Hub {
                    enabled: r.get(4)?,
                    url: r.get(0)?,
                    name: r.get(1)?,
                    max_attachment_bytes: r.get(2)?,
                    last_ok_at: r.get(3)?,
                })
            })?;
            rows.collect()
        })
    }

    /// Record whether `url` advertises Mail hub 2.8.0 `client_kinds`.
    /// Returns `true` when `url` transitions from not advertising it to
    /// advertising it, and atomically records `sync.directory_refresh_due.<url>`
    /// in the same SQLite transaction when `url` already has a saved sync cursor
    /// so a restart before the refresh cannot lose the canonical-kinds reload.
    pub fn set_hub_client_kinds(&self, url: &str, supported: bool) -> Result<bool> {
        let key = hub_client_kinds_key(url);
        let cur = cursor_key(url);
        let due = directory_refresh_key(url);
        self.with(|c| {
            let tx = c.transaction()?;
            if supported {
                let was: Option<String> = tx
                    .query_row("SELECT value FROM meta WHERE key=?", [&key], |r| r.get(0))
                    .optional()?;
                if was.as_deref() != Some("1") {
                    tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?, '1')", [&key])?;
                    let has_cursor = tx
                        .query_row("SELECT 1 FROM meta WHERE key=?", [&cur], |_| Ok(()))
                        .optional()?
                        .is_some();
                    if has_cursor {
                        tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?, 'yes')", [&due])?;
                    }
                    tx.commit()?;
                    return Ok(true);
                }
                tx.commit()?;
                Ok(false)
            } else {
                tx.execute("DELETE FROM meta WHERE key=?", [&key])?;
                tx.commit()?;
                Ok(false)
            }
        })
    }

    // ----------------------------------------------------------- roster

    /// Replace one hub's roster with what its poll just returned.
    pub fn set_roster(&self, hub: &str, entries: &[RosterEntry]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM roster WHERE hub=?", [hub])?;
            {
                let mut st = tx.prepare(
                    "INSERT INTO roster(address, hub, kind, kind_at, org_name, username, blurb, online, busy, dnd, last_seen, language, active, active_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                )?;
                for e in entries {
                    st.execute(params![e.slug, hub, e.kind, e.kind_at.flatten(), e.org_name, e.username, e.blurb, e.online, e.busy, e.dnd, e.last_seen, e.language, e.active, e.active_at])?;
                    store_pictures::roster_owner(&tx,hub,e)?;
                }
            }
            store_membership::check_roster(&tx,hub)?;
            tx.commit()
        })
    }

    /// The merged directory: one row per address, online if online on any hub,
    /// busy if busy on every hub where it is online (one hub where it is online
    /// and not busy wins; offline is never busy), and on Do not disturb
    /// likewise (Mail hub 2.3.0; a DND row is busy too, so the most available
    /// presence any hub lists wins, and offline wins over DND).
    pub fn directory(&self) -> Result<Vec<Contact>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT r.address, r.kind, r.kind_at,
                        EXISTS(SELECT 1 FROM meta m WHERE m.key='hub.client_kinds.' || r.hub AND m.value='1'),
                        r.org_name, r.username, r.blurb, r.online, r.busy, r.dnd, r.last_seen, r.hub, r.language, r.active, r.active_at,
                        COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key='hub.clock_offset_ms.' || r.hub), 0)
                 FROM roster r ORDER BY r.address, r.hub",
            )?;
            let mut out: Vec<Contact> = Vec::new();
            let mut best_kind: Option<(bool, Option<i64>)> = None;
            let mut best_active_adj: Option<i64> = None;
            let adjusted = |at: Option<&str>, offset_ms: i64| -> Option<i64> {
                at.and_then(history_ms).map(|ms| ms.saturating_sub(offset_ms))
            };
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, bool>(7)?,
                    r.get::<_, bool>(8)?,
                    r.get::<_, bool>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, bool>(13)?,
                    r.get::<_, Option<String>>(14)?,
                    r.get::<_, i64>(15)?,
                ))
            })?;
            for row in rows {
                let (address, kind, kind_at, hub_ck, org_name, username, blurb, online, busy, dnd, last_seen, hub, language, active, active_at, offset_ms) = row?;
                let language = language.filter(|l| !l.is_empty());
                let busy = online && busy;
                let dnd = online && dnd;
                // active only while online there (the hub never lists one offline)
                let active = online && active;
                let cand_adj = adjusted(active_at.as_deref(), offset_ms);
                match out.last_mut() {
                    Some(c) if c.address == address => {
                        let (prev_ck, prev_at) = best_kind.unwrap_or((false, None));
                        let prefer = !kind.is_empty()
                            && (c.kind.is_empty()
                                || (hub_ck && !prev_ck)
                                || (hub_ck == prev_ck && kind_at > prev_at));
                        if prefer {
                            c.kind = kind;
                            best_kind = Some((hub_ck, kind_at));
                        }
                        if online {
                            c.busy = if c.online { c.busy && busy } else { busy };
                            c.dnd = if c.online { c.dnd && dnd } else { dnd };
                        }
                        c.online |= online;
                        if last_seen > c.last_seen {
                            c.last_seen = last_seen;
                        }
                        // the most recent any hub says, normalized by each hub's clock offset
                        // (keeping the winning hub's raw active_at + active_hub for display)
                        c.active |= active;
                        let wins = match (cand_adj, best_active_adj) {
                            (Some(cand), Some(best)) => cand > best,
                            (Some(_), None) => true,
                            (None, Some(_)) => false,
                            (None, None) => active_at > c.active_at,
                        };
                        if wins {
                            c.active_at = active_at;
                            c.active_hub = Some(hub.clone());
                            best_active_adj = cand_adj;
                        }
                        c.hubs.push(hub);
                        if c.language.is_none() {
                            c.language = language;
                        }
                    }
                    _ => {
                        let picture = store_pictures::visible_meta(c, &address)?;
                        let active_hub = active_at.as_ref().map(|_| hub.clone());
                        best_kind = Some((hub_ck, kind_at));
                        best_active_adj = cand_adj;
                        out.push(Contact { address, kind, org_name, username, blurb, online, busy, dnd, last_seen, active, active_at, active_hub, hubs: vec![hub], picture, language, blocked: false, blocked_by: false, locked: None })
                    }
                }
            }
            Ok(out)
        })
        .and_then(|mut out| {
            let (mine, by) = self.block_sets()?;
            let locked = self.locked_map()?;
            for c in &mut out {
                c.blocked = mine.contains(&c.address);
                c.blocked_by = by.contains(&c.address);
                c.locked = locked.get(&c.address).cloned();
            }
            Ok(out)
        })
    }

    /// A hub's word on lockdowns (Mail hub 2.6.0; it comes with the presence sets): who is in lockdown there as we
    /// see it (`open`/`closed`) and our own lockdown there. None is an explicit "none" (a hub without the feature
    /// sends presence without it; review: an omitted map must not leave an old lock behind). True when it moved.
    pub fn hear_locked(&self, url: &str, locked: Option<&std::collections::BTreeMap<String, String>>, own: Option<&serde_json::Value>) -> Result<bool> {
        let kept: std::collections::BTreeMap<&String, &String> =
            locked.into_iter().flatten().filter(|(_, v)| matches!(v.as_str(), "open" | "closed")).collect();
        let text = serde_json::to_string(&kept).unwrap_or_default();
        let mut moved = false;
        if self.meta(&locked_key(url))?.unwrap_or_else(|| "{}".into()) != text {
            if kept.is_empty() { self.delete_meta(&locked_key(url))?; } else { self.set_meta(&locked_key(url), &text)?; }
            moved = true;
        }
        let on = own.is_some_and(|o| o["on"].as_bool().unwrap_or(false));
        if self.meta(&own_lockdown_key(url))?.is_some() != on {
            if on { self.set_meta(&own_lockdown_key(url), "1")?; } else { self.delete_meta(&own_lockdown_key(url))?; }
            // what this account sees in that hub's feeds changed (K45)
            self.forget_feed_changes(url)?;
            moved = true;
        }
        Ok(moved)
    }

    /// The saved hubs where our own address is in lockdown (set by another client: Hubchat 1.4.0 has no switch).
    pub fn own_lockdown(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for h in self.hubs()? {
            if self.meta(&own_lockdown_key(&h.url))?.is_some() {
                out.push(h.url);
            }
        }
        Ok(out)
    }

    /// Who is in lockdown, over every saved hub: closed on any hub wins (review I9).
    fn locked_map(&self) -> Result<std::collections::BTreeMap<String, String>> {
        let mut out: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        for h in self.hubs()? {
            let here: std::collections::BTreeMap<String, String> =
                self.meta(&locked_key(&h.url))?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            for (a, v) in here {
                if v == "closed" || !out.contains_key(&a) {
                    out.insert(a, v);
                }
            }
        }
        Ok(out)
    }

    /// Whom we block and who blocks us, over every saved hub (Mail hub
    /// 2.6.0): each hub's last word, with the changes it still owes applied
    /// (a block picked here shows at once). Sorted.
    pub fn block_sets(&self) -> Result<(std::collections::BTreeSet<String>, std::collections::BTreeSet<String>)> {
        let mut mine = std::collections::BTreeSet::new();
        let mut by = std::collections::BTreeSet::new();
        let list = |v: Option<String>| -> Vec<String> { v.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default() };
        for h in self.hubs()? {
            let mut here: std::collections::BTreeSet<String> = list(self.meta(&blocks_mine_key(&h.url))?).into_iter().collect();
            let owed: std::collections::BTreeMap<String, bool> =
                self.meta(&blocks_owed_key(&h.url))?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            for (a, on) in owed {
                if on {
                    here.insert(a);
                } else {
                    here.remove(&a);
                }
            }
            mine.extend(here);
            by.extend(list(self.meta(&blocks_by_key(&h.url))?));
        }
        Ok((mine, by))
    }

    /// The hubs where `address` is online but busy (the hub picker).
    pub fn busy_hubs(&self, address: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub FROM roster WHERE address=? AND online=1 AND busy=1 ORDER BY hub")?;
            let rows = st.query_map([address], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// The hubs where `address` is online but on Do not disturb (the hub
    /// picker).
    pub fn dnd_hubs(&self, address: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub FROM roster WHERE address=? AND online=1 AND dnd=1 ORDER BY hub")?;
            let rows = st.query_map([address], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// Hubs whose roster lists `address`, with whether it is online there:
    /// online ones first, then by URL.
    pub fn hubs_reaching(&self, address: &str) -> Result<Vec<(String, bool)>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT hub, online FROM roster WHERE address=? ORDER BY online DESC, hub",
            )?;
            let rows = st.query_map([address], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    /// Whether `hub`'s roster currently lists `address`.
    pub fn hub_lists_contact(&self, hub: &str, address: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row("SELECT EXISTS(SELECT 1 FROM roster WHERE hub=? AND address=?)", [hub, address], |r| r.get(0))
        })
    }

    /// Whether `hub` has not stored any roster entries yet.
    pub fn hub_roster_empty(&self, hub: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row("SELECT NOT EXISTS(SELECT 1 FROM roster WHERE hub=?)", [hub], |r| r.get(0))
        })
    }

    /// The hub the newest message in this chat (in either direction) went through:
    /// used as the Automatic tie-breaker so an Automatic client follows a peer that
    /// switched to another hub and wrote there.
    pub fn last_send_hub(&self, peer: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT hub FROM messages WHERE peer=? AND hub IS NOT NULL
                 ORDER BY created_at DESC, id DESC LIMIT 1",
                [peer],
                |r| r.get(0),
            )
            .optional()
        })
    }

    /// The hub this contact (its main chat and every thread) is pinned to (None: Automatic).
    pub fn send_hub(&self, peer: &str) -> Result<Option<String>> {
        let contact = crate::chat::contact(peer);
        self.with(|c| {
            c.query_row("SELECT hub FROM chat_hub WHERE peer=?", [contact], |r| r.get(0))
                .optional()
        })
    }

    /// Pin a contact (its main chat and all its threads) to a hub, or back to
    /// Automatic with None. Removing the hub drops the pin (back to Automatic).
    pub fn set_send_hub(&self, peer: &str, hub: Option<&str>) -> Result<()> {
        let contact = crate::chat::contact(peer);
        self.with(|c| {
            match hub {
                Some(h) => c.execute(
                    "INSERT INTO chat_hub(peer, hub) VALUES(?,?) ON CONFLICT(peer) DO UPDATE SET hub=excluded.hub",
                    [contact, h],
                ),
                None => c.execute("DELETE FROM chat_hub WHERE peer=?", [contact]),
            }
            .map(|_| ())
        })
    }

    // --------------------------------------------------------- messages

    /// Queue an outgoing message (and its attachments) for the sender task.
    pub fn queue_outgoing(&self, msg: &NewOutgoing, now: &str) -> Result<()> {
        self.queue_prepared(msg, now, &[], &[], None)
    }

    /// `meta`: a multi-reply's replies and the options it picks, kept with it.
    pub(crate) fn queue_prepared(&self, msg: &NewOutgoing, now: &str, digests: &[String], paths: &[String], meta: Option<&str>) -> Result<()> {
        self.queue_prepared_with(msg, now, digests, paths, meta, &[])
    }

    /// `queue_prepared`, with files that are on a hub already (`ready`, each
    /// at its place among the message's files): stored as uploaded, with no
    /// copy on this device. The message's own files take the other places
    /// in their order.
    pub(crate) fn queue_prepared_with(&self, msg: &NewOutgoing, now: &str, digests: &[String], paths: &[String], meta: Option<&str>, ready: &[ReadyFile]) -> Result<()> {
        self.queue_prepared_for(msg, now, digests, paths, meta, ready, None).map(|_| ())
    }

    /// `queue_prepared_with` for a message admitted for one conversation: `of` is the thread's word
    /// (`Thread.of`) when the send was taken, before its files were copied. In the queueing transaction the
    /// thread must still be that conversation; a thread that went meanwhile, with or without another under its
    /// name, queues nothing (false). Review 2026-12-04, second batch.
    pub(crate) fn queue_prepared_for(&self, msg: &NewOutgoing, now: &str, digests: &[String], paths: &[String], meta: Option<&str>, ready: &[ReadyFile], of: Option<&store_threads::Admitted>) -> Result<bool> {
        let mut free = (0..msg.attachments.len() + ready.len()).filter(|p| !ready.iter().any(|r| r.position == *p));
        self.with(|c| {
            let tx = c.transaction()?;
            if let (Some(of), (contact, Some(thread))) = (of, crate::chat::split(&msg.peer)) {
                if store_threads::of(&tx, contact, thread)?.as_deref() != Some(of.of.as_str()) {
                    return Ok(false);
                }
            }
            // a message in a thread keeps the thread it is written for: every hub that holds it now, with its
            // id of it (`thread_ids`; review 2026-12-04, second batch, finding 2). The worker sends it only as
            // that thread (`thread_send_ref`), whatever takes the name afterwards
            // (admitted for a conversation: the ids it had when the send was taken, before its files were
            // copied; a hub whose copy was replaced meanwhile is then not one the message goes to. A hub that
            // got the thread meanwhile is one)
            let thread_ids: Option<String> = match (of, crate::chat::split(&msg.peer)) {
                (of, (contact, Some(thread))) => Some(store_threads::ids_since(&tx, contact, thread, of)?),
                _ => None,
            };
            tx.execute(
                "INSERT INTO messages(id, peer, outgoing, body, kind, reply_to, sent_at, created_at, state, meta, thread_ids)
                 VALUES(?,?,1,?,?,?,?,?,'queued',?,?)",
                params![msg.id, msg.peer, msg.body, msg.kind, msg.reply_to, now, now, meta, thread_ids],
            )?;
            link_replies(&tx, &msg.id, &crate::questions::Meta::load(meta).replies)?;
            for (i, a) in msg.attachments.iter().enumerate() {
                let position = free.next().unwrap_or(i);
                tx.execute(
                    "INSERT INTO attachments(local_id, message_id, position, name, bytes, source, source_sha256, staged_path, state)
                     VALUES(?,?,?,?,?,?,?,?,'pending')",
                    params![uuid::Uuid::new_v4().simple().to_string(), msg.id, position as i64, a.name, a.bytes, a.source, digests.get(i), paths.get(i)],
                )?;
            }
            for r in ready {
                tx.execute(
                    "INSERT INTO attachments(local_id, message_id, position, name, bytes, hub_id, hub, upload_confirmed, state)
                     VALUES(?,?,?,?,?,?,?,?,'uploaded')",
                    params![uuid::Uuid::new_v4().simple().to_string(), msg.id, r.position as i64, r.name, r.bytes, r.hub_id, r.hub, r.bytes],
                )?;
            }
            show_local_outgoing(&tx, &msg.peer, now)?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// Store an incoming message. Returns false for a duplicate (the hub is
    /// at-least-once: a lost ack redelivers).
    pub fn insert_incoming(&self, hub: &str, env: &Envelope, now: &str) -> Result<bool> {
        Ok(self.insert_incoming_outcome(hub, env, now)?.is_some_and(|(inserted,_)| inserted))
    }

    /// Like `insert_incoming`, also reporting whether an existing message gained a
    /// new hub copy in `message_hubs` (so callers can emit `Event::ChatFilled`).
    pub(crate) fn insert_incoming_outcome(&self, hub: &str, env: &Envelope, now: &str) -> Result<Option<(bool, bool)>> {
        let (body, qa) = crate::questions::incoming(&env.body, env.kind.as_deref(), env.reply_to.as_deref(), env.meta.as_ref());
        self.with(|c| {
            let tx = c.transaction()?;
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1
                    UNION ALL SELECT 1 FROM route_pending WHERE id=?1
                    UNION ALL SELECT 1 FROM route_retired WHERE id=?1
                    UNION ALL SELECT 1 FROM route_removed WHERE id=?1)",
                [&env.id],
                |r| r.get::<_, bool>(0),
            )? {
                return Ok(None);
            }
            let n = tx.execute(
                "INSERT OR IGNORE INTO messages(id, peer, outgoing, hub, body, kind, reply_to, sent_at, received_at, created_at, state, meta)
                 VALUES(?,?,0,?,?,?,?,?,?,?,'received',?)",
                params![env.id, env.from, hub, body, env.kind, env.reply_to, env.sent_at, env.received_at, now, qa.stored()],
            )?;
            if n > 0 {
                close_dm::reopen(&tx, &env.from)?;
                link_replies(&tx, &env.id, &qa.replies)?;
                for (i, a) in env.attachments.iter().enumerate() {
                    insert_remote_attachment(&tx, hub, &env.id, i, a)?;
                }
            }
            let hub_added = held_by(&tx, &env.id, hub)? > 0;
            tx.commit()?;
            Ok(Some((n > 0, n == 0 && hub_added)))
        })
    }

    pub fn set_state(&self, id: &str, state: &str, error: Option<&str>) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE messages SET state=?, error=? WHERE id=?",
                params![state, error, id],
            )
            .map(|_| ())
        })
    }

    /// A send went through. False: the message was deleted meanwhile, so
    /// the hub's new copy is to be deleted too.
    pub fn mark_sent(&self, id: &str, hub: &str, received_at: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE messages SET state=CASE WHEN state IN ('queued','sending','failed') THEN 'sent' ELSE state END,
                 hub=?, received_at=?, error=NULL WHERE id=?",
                params![hub, received_at, id],
            )?;
            if n > 0 {
                held_by(&tx, id, hub)?;
                tx.execute("DELETE FROM transfer_send_state WHERE message_id=?", [id])?;
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// Apply a receipt from the hub. States only move forward.
    pub fn apply_receipt(&self, r: &Receipt) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE messages SET
                   fetched_at   = COALESCE(?, fetched_at),
                   delivered_at = COALESCE(?, delivered_at),
                   read_at      = COALESCE(?, read_at),
                   state = CASE
                     WHEN ? = 'read' OR read_at IS NOT NULL THEN 'read'
                     WHEN ? = 'delivered' AND state NOT IN ('read') THEN 'delivered'
                     WHEN ? = 'fetched' AND state IN ('queued','sending','sent') THEN 'fetched'
                     ELSE state END
                 WHERE id=? AND outgoing=1 AND NOT EXISTS
                    (SELECT 1 FROM routed_mail r WHERE r.id=messages.id)",
                params![
                    r.fetched_at,
                    r.delivered_at,
                    r.read_at,
                    r.state,
                    r.state,
                    r.state,
                    r.id
                ],
            )
            .map(|_| ())
        })
    }

    pub fn queued(&self) -> Result<Vec<Message>> {
        self.messages_where(
            "m.state IN ('queued','sending') AND m.outgoing=1 ORDER BY m.created_at",
            params![],
        )
    }

    /// When the oldest message this device holds of the chat with `peer`
    /// was made (our clock, the store's time form); None: none yet.
    pub fn oldest_at(&self, peer: &str) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT MIN(created_at) FROM messages WHERE peer=?", [peer], |r| r.get(0)))
    }

    pub fn message(&self, id: &str) -> Result<Option<Message>> {
        let Some(mut msg) = self.messages_where("m.id=?", params![id])?.into_iter().next() else {
            return Ok(None);
        };
        msg.delivery = Some(self.message_delivery(&msg)?);
        Ok(Some(msg))
    }

    /// The newest unread incoming message stored locally for `peer`
    /// (used to silently replace an OS notification after a newer unread
    /// message was cancelled while earlier unread messages remain).
    pub fn newest_unread_incoming(&self, peer: &str) -> Result<Option<Message>> {
        Ok(self
            .messages_where(
                "m.id=(SELECT id FROM messages INDEXED BY messages_unread WHERE peer=?1 AND outgoing=0 AND seen=0
                         ORDER BY created_at DESC, id DESC LIMIT 1)",
                params![peer],
            )?
            .into_iter()
            .next())
    }

    /// One chat, oldest first, at most `limit` messages before `before` (created_at).
    /// A page of a chat, oldest first: the newest `limit` messages before
    /// `before` (a message's created_at and id), and none older than `from`
    /// (inclusive; a chat re-read keeps the range already shown). Ties on the
    /// time go by id, so a page never skips one.
    pub fn chat(
        &self,
        peer: &str,
        before: Option<(&str, &str)>,
        from: Option<(&str, &str)>,
        limit: u32,
    ) -> Result<Vec<Message>> {
        let (bt, bid) = before.unzip();
        let (ft, fid) = from.unzip();
        // Sync may have moved this loaded UUID earlier. Resolve it in this
        // query's snapshot, restricted to this peer; a deleted anchor keeps
        // the supplied boundary. Never raise a range already shown.
        let mut v = self.messages_where(
            "m.peer=?1 AND (?2 IS NULL OR m.created_at < ?2 OR (m.created_at = ?2 AND m.id < ?3))
               AND (?4 IS NULL OR (m.created_at, m.id) >=
                 (MIN(?4, COALESCE((SELECT a.created_at FROM messages a WHERE a.id=?5 AND a.peer=?1), ?4)), ?5))
             ORDER BY m.created_at DESC, m.id DESC LIMIT ?6",
            params![peer, bt, bid, ft, fid, limit],
        )?;
        v.reverse();
        Ok(v)
    }

    /// Mark incoming messages in a chat as seen; returns the ids that changed
    /// (they owe the sender a read receipt).
    /// Mark a chat's incoming messages read, keeping when (Message info shows
    /// it; a v2 hub's read time replaces it when it syncs). Returns the
    /// newly read ones, for the receipts.
    pub fn mark_seen(&self, peer: &str, now: &str) -> Result<Vec<(String, Option<String>)>> {
        self.mark_seen_with_old(peer, now).map(|(ids, _)| ids)
    }

    /// Like `mark_seen`, also reporting whether any unloaded `history_marks.old_unread`
    /// rows were cleared so callers still emit `Event::Chat` when only `old_unread` was non-zero.
    pub fn mark_seen_with_old(&self, peer: &str, now: &str) -> Result<(Vec<(String, Option<String>)>, bool)> {
        self.mark_seen_for_routes(peer,now,false)
    }

    pub(crate) fn mark_seen_for_routes(&self,peer:&str,now:&str,public:bool)->Result<(Vec<(String,Option<String>)>,bool)> {
        self.with(|c| {
            let tx = c.transaction()?;
            let ids: Vec<(String, Option<String>)> = {
                let mut st = tx.prepare(
                    "SELECT id, hub FROM messages INDEXED BY messages_unread WHERE peer=? AND outgoing=0 AND seen=0",
                )?;
                let rows = st.query_map([peer], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            tx.execute("UPDATE routed_mail SET read_kind=?,read_time=? WHERE read_kind IS NULL
                AND id IN (SELECT id FROM messages INDEXED BY messages_unread WHERE peer=? AND outgoing=0 AND seen=0)",
                params![if public {"read"} else {"seen"},now,peer])?;
            tx.execute(
                "UPDATE messages SET seen=1, read_at=COALESCE(read_at, ?)
                  WHERE id IN (SELECT id FROM messages INDEXED BY messages_unread WHERE peer=? AND outgoing=0 AND seen=0)",
                [now, peer],
            )?;
            tx.execute("UPDATE unread_members SET cleared=1 WHERE peer=? AND cleared=0",[peer])?;
            store_membership::see_previews(&tx, peer)?;
            // what the hubs' chat lists counted but isn't loaded: seen too
            let cleared_old = tx.execute(
                "UPDATE history_marks SET old_unread=0,member_preview=NULL WHERE peer=? AND (old_unread<>0 OR member_preview IS NOT NULL)",
                [peer],
            )? > 0;
            store_read_sync::forget_uncounted(&tx, None, Some(peer))?;
            tx.commit()?;
            Ok((ids, cleared_old))
        })
    }

    /// These incoming messages were read here. How many weren't before.
    pub(crate) fn see_messages(&self, ids: &[String], now: &str) -> Result<usize> {
        self.with(|c| {
            let mut n = 0;
            for id in ids {
                n += c.execute("UPDATE messages SET seen=1, read_at=COALESCE(read_at, ?) WHERE id=? AND outgoing=0 AND seen=0", [now, id])?;
            }
            Ok(n)
        })
    }

    /// How many of a chat's incoming messages are not read yet (on any of
    /// our devices: a v2 hub's read time marks them read here too).
    pub fn unread(&self, peer: &str) -> Result<u64> {
        self.with(|c| {
            c.query_row(
                "SELECT (SELECT COUNT(*) FROM messages INDEXED BY messages_unread WHERE peer=?1 AND outgoing=0 AND seen=0)
                   + (SELECT COALESCE(SUM(old_unread), 0) FROM effective_unread WHERE peer=?1)",
                [peer],
                |r| r.get(0),
            )
        })
    }

    /// Read again after nearly every hub event, so it may not grow with the history kept here (`CHATS`).
    pub fn chats(&self) -> Result<Vec<ChatSummary>> {
        let peers: Vec<(String, String, u64)> = self.with(|c| {
            let mut st = c.prepare(
                &format!(
                    "{CHATS}, unread(peer, n) AS MATERIALIZED ({})
                     SELECT c.peer, c.last, COALESCE((SELECT SUM(n) FROM unread u WHERE u.peer=c.peer), 0)
                       FROM chats c WHERE NOT EXISTS(SELECT 1 FROM closed_dms d WHERE d.peer=c.contact)
                      ORDER BY c.last DESC",
                    unread_by_chat("1")
                ),
            )?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)))?;
            rows.collect()
        })?;
        // the taskbar's own projection: pending incoming questions per chat
        let asking: std::collections::HashMap<String, (u64, Option<String>)> = self.with(|c| {
            let mut st = c.prepare(
                "SELECT t.peer, COUNT(*),
                        (SELECT q.id FROM taskbar_questions t2 JOIN messages q ON q.id=t2.id
                          WHERE t2.peer=t.peer AND t2.pending=1 ORDER BY q.created_at, q.id LIMIT 1)
                   FROM taskbar_questions t WHERE t.pending=1 GROUP BY t.peer",
            )?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as u64, r.get::<_, Option<String>>(2)?))))?;
            rows.collect()
        })?;
        let mut out = Vec::with_capacity(peers.len());
        for (peer, _, unread) in peers {
            if let Some(last) = self.chat(&peer, None, None, 1)?.pop() {
                let (needs_answer, first_question) = asking.get(&peer).cloned().unwrap_or((0, None));
                let unread_coverage = self.unread_coverage(&peer)?;
                out.push(ChatSummary { peer, last, unread, unread_coverage, needs_answer, first_question });
            }
        }
        Ok(out)
    }

    pub fn delete_message(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM messages WHERE id=?", [id])
                .map(|_| ())
        })
    }

    /// Whether this device has shown any chat yet (a history floor is
    /// stored for it).
    pub fn any_chat_shown(&self) -> Result<bool> {
        self.with(|c| {
            c.query_row("SELECT EXISTS(SELECT 1 FROM meta WHERE key LIKE 'history.floor.%')", [], |r| r.get(0))
        })
    }

    /// Whether every message this device holds of the chat with `peer` came
    /// through `hub` only (false for a chat with no messages).
    pub fn chat_only_via(&self, peer: &str, hub: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE peer=?1)
                    AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.peer=?1 AND NOT EXISTS(
                        SELECT 1 FROM message_hubs h WHERE h.id=m.id AND h.hub=?2))
                    AND NOT EXISTS(SELECT 1 FROM messages m JOIN message_hubs h ON h.id=m.id
                        WHERE m.peer=?1 AND h.hub<>?2)",
                params![peer, hub],
                |r| r.get(0),
            )
        })
    }

    pub fn delete_chat(&self, peer: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM messages WHERE peer=?", [peer])
                .map(|_| ())
        })
    }

    /// Forget everything (switching to another identity): messages, files'
    /// records, hubs, directory, drafts and settings.
    pub fn wipe(&self) -> Result<()> {
        self.with(|c| {
            // one transaction: a crash part-way never leaves this identity's
            // threads, feeds or queued posts for the next one (lead m9cb2bf25144f)
            let tx = c.transaction()?;
            tx.execute_batch(
                "DELETE FROM membership_reads; DELETE FROM routed_mail; DELETE FROM route_removed; DELETE FROM route_retired;
                 DELETE FROM route_endpoints; DELETE FROM route_keys; DELETE FROM route_trust; DELETE FROM route_cursors; DELETE FROM route_people;
                 DELETE FROM pending_reactions; DELETE FROM message_reaction_hubs; DELETE FROM message_reactions;
                 DELETE FROM attachments; DELETE FROM messages; DELETE FROM roster; DELETE FROM hubs;
                 DELETE FROM drafts; DELETE FROM notification_replies; DELETE FROM meta; DELETE FROM closed_dms;
                 DELETE FROM draft_answers; DELETE FROM reply_links; DELETE FROM threads;",
            )?;
            tx.execute_batch(store_feeds::WIPE_FEEDS)?;
            tx.commit()
        })
    }

    // ------------------------------------------------------------- sync (v2)

    /// Store a message as a v2 hub's sync reports it: ours (sent from any of
    /// our devices) or theirs, with its receipts as they stand now. Returns
    /// whether this is a new incoming message nobody has read yet.
    /// Public entry is strictly `Unauthorized` for protected mail.
    pub fn upsert_synced(&self, hub: &str, me: &str, m: &SyncedMessage) -> Result<bool> {
        self.upsert_synced_at(hub, me, m, 0)
    }

    /// `upsert_synced` with the hub's clock offset (its clock minus ours,
    /// ms): a message sorts by when the hub received it, on our clock, and
    /// one held on several hubs by the earliest of those times.
    /// Public entry is strictly `Unauthorized` for protected mail.
    pub fn upsert_synced_at(&self, hub: &str, me: &str, m: &SyncedMessage, offset_ms: i64) -> Result<bool> {
        Ok(self
            .upsert_synced_at_outcome_with_auth(hub, me, m, offset_ms, RouteReadAuth::Unauthorized)?
            .fresh_unread)
    }

    /// Like `upsert_synced_at`, also reporting whether an existing message gained a new hub copy.
    pub(crate) fn upsert_synced_at_outcome_with_auth(
        &self,
        hub: &str,
        me: &str,
        m: &SyncedMessage,
        offset_ms: i64,
        auth: RouteReadAuth<'_>,
    ) -> Result<UpsertOutcome> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::upsert_synced_with_visibility_outcome_tx(
                &mut tx, hub, me, m, offset_ms, false, None, None, auth,
            )?;
            tx.commit()?;
            Ok(out)
        })
    }

    /// Forward sync admits new incoming mail, including mail already read on
    /// another device. Historical pages and duplicate/receipt updates stay closed.
    /// Public entry is strictly `Unauthorized` for protected mail.
    pub fn upsert_live_synced_at(&self, hub: &str, me: &str, m: &SyncedMessage, offset_ms: i64) -> Result<bool> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::upsert_synced_with_visibility_outcome_tx(
                &mut tx,
                hub,
                me,
                m,
                offset_ms,
                true,
                None,
                None,
                RouteReadAuth::Unauthorized,
            )?;
            tx.commit()?;
            Ok(out.fresh_unread)
        })
    }

    /// Several synced messages saved in one step, in their order (`STORED_AT_ONCE`): a step of its own for each made
    /// Hubchat Web wait for the drive ten times per message (docs/message-order.md, "Saved many at a time"). Each is as in
    /// `upsert_live_synced_at`. One that can't be stored ends the run: those before it are kept and answered, and it is
    /// the first of the next run, which then fails with its error.
    pub(crate) fn upsert_live_run_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        run: &[&SyncedMessage],
        offset_ms: i64,
        delivery: Delivery<'_>,
        auth: RouteReadAuth<'_>,
    ) -> rusqlite::Result<Vec<UpsertOutcome>> {
        let mut out = Vec::with_capacity(run.len());
        for m in run {
            match Self::upsert_synced_with_visibility_outcome_tx(tx, hub, me, m, offset_ms, true, Some(delivery), None, auth) {
                Ok(o) => out.push(o),
                Err(e) if out.is_empty() => return Err(e),
                Err(_) => break,
            }
        }
        Ok(out)
    }

    /// `upsert_live_run_tx` for older messages (a history page, a chat list): quiet. Each also with whether it was
    /// missing here before.
    pub(crate) fn upsert_history_run_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        run: &[&SyncedMessage],
        offset_ms: i64,
        auth: RouteReadAuth<'_>,
    ) -> rusqlite::Result<Vec<(bool, UpsertOutcome)>> {
        let mut out = Vec::with_capacity(run.len());
        for m in run {
            let missing = tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM messages WHERE id=?)", [&m.env.id], |r| r.get(0))?;
            match Self::upsert_synced_with_visibility_outcome_tx(tx, hub, me, m, offset_ms, false, None, None, auth) {
                Ok(o) => out.push((missing, o)),
                Err(e) if out.is_empty() => return Err(e),
                Err(_) => break,
            }
        }
        Ok(out)
    }

    /// `upsert_history_run_tx` without a read grant.
    pub(crate) fn upsert_history_run(&self, hub: &str, me: &str, run: &[&SyncedMessage], offset_ms: i64) -> Result<Vec<(bool, UpsertOutcome)>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::upsert_history_run_tx(&mut tx, hub, me, run, offset_ms, RouteReadAuth::Unauthorized)?;
            tx.commit()?;
            Ok(out)
        })
    }

    /// `upsert_live_run_tx` without a read grant.
    pub(crate) fn upsert_live_run(&self, hub: &str, me: &str, run: &[&SyncedMessage], offset_ms: i64, delivery: Delivery<'_>) -> Result<Vec<UpsertOutcome>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let out = Self::upsert_live_run_tx(&mut tx, hub, me, run, offset_ms, delivery, RouteReadAuth::Unauthorized)?;
            tx.commit()?;
            Ok(out)
        })
    }

    #[cfg(test)]
    pub(crate) fn upsert_live_synced_at_outcome(
        &self,
        hub: &str,
        me: &str,
        m: &SyncedMessage,
        offset_ms: i64,
        delivery: Delivery<'_>,
    ) -> Result<UpsertOutcome> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => RouteReadAuth::Authorized { uuid: u },
                None => RouteReadAuth::Unauthorized,
            };
            let out = Self::upsert_synced_with_visibility_outcome_tx(
                &mut tx,
                hub,
                me,
                m,
                offset_ms,
                true,
                Some(delivery),
                None,
                auth,
            )?;
            tx.commit()?;
            Ok(out)
        })
    }

    #[cfg(test)]
    pub(crate) fn upsert_synced_authorized_for_test(
        &self,
        hub: &str,
        me: &str,
        m: &SyncedMessage,
        offset_ms: i64,
        live: bool,
    ) -> Result<bool> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => RouteReadAuth::Authorized { uuid: u },
                None => RouteReadAuth::Unauthorized,
            };
            let out = Self::upsert_synced_with_visibility_outcome_tx(
                &mut tx, hub, me, m, offset_ms, live, None, None, auth,
            )?;
            tx.commit()?;
            Ok(out.fresh_unread)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upsert_synced_with_visibility_outcome_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        m: &SyncedMessage,
        offset_ms: i64,
        live: bool,
        delivery: Option<Delivery<'_>>,
        retry: Option<&str>,
        auth: RouteReadAuth<'_>,
    ) -> rusqlite::Result<UpsertOutcome> {
        let env = &m.env;
        let at = shift_ms(&env.received_at, -offset_ms).unwrap_or_else(|| env.received_at.clone());
        let outgoing = env.from == me;
        // the chat it is in: the other side's address, and its thread when
        // the hub names one (Mail hub 2.7.0)
        let key = m.chat_key(me);
        let peer = key.as_str();
        let contact = crate::chat::contact(peer);
        let (body, qa) = crate::questions::incoming(&env.body, env.kind.as_deref(), env.reply_to.as_deref(), env.meta.as_ref());
        // its translation for us, as shown beside it; none told: the last one kept
        let translation = m
            .translation
            .as_ref()
            .and_then(|t| t.as_shown(env.reply_to.as_deref(), qa.has_fallback(), crate::forward::head_of(qa.forward.as_ref(), &env.body).is_some()))
            .and_then(|t| serde_json::to_string(&t).ok());
        let hub_state = if !outgoing {
            "received"
        } else if m.read_at.is_some() {
            "read"
        } else if m.delivered_at.is_some() {
            "delivered"
        } else if m.fetched_at.is_some() {
            "fetched"
        } else {
            "sent"
        };
        let sp = tx.savepoint()?;
        let skipped = || UpsertOutcome {
            deferred_live: None,
            accepted: false,
            withheld: false,
            fresh_unread: false,
            hub_added_to_existing: false,
            peer: peer.to_owned(),
        };
        let waiting = if m.content_digest.is_some() {
            store_route_pending::waiting(&sp, hub, &env.id)?
        } else {
            None
        };
        if retry.is_some_and(|token| waiting.as_ref().is_none_or(|p| p.token != token)) {
            return Ok(skipped());
        }
        if let Some(p) = &waiting {
            if m.content_digest.as_deref() != Some(p.digest.as_str()) || p.thread_ref != m.thread_ref {
                return Ok(skipped());
            }
            if !p.uuid.is_empty()
                && !sp.query_row(
                    "SELECT EXISTS(SELECT 1 FROM meta WHERE key='hub.hub_id.'||? AND value=?)",
                    params![hub, p.uuid],
                    |r| r.get::<_, bool>(0),
                )?
            {
                return Ok(skipped());
            }
        }
        let existing: Option<(String, String, String)> = sp
            .query_row(
                "SELECT state, created_at, peer FROM messages WHERE id=?",
                [&env.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let routed_exists: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?)",
            [&env.id],
            |r| r.get(0),
        )?;
        // Never run terminal()/retire() when Unauthorized or when an existing
        // ordinary (non-routed) message already owns this ID.
        if let RouteReadAuth::Authorized { uuid } = auth {
            if !(existing.is_some() && !routed_exists)
                && m.content_digest.is_some()
                && orgtree_mailhub_routing::wire::valid_route_id(&env.id)
                && store_routes::local_uuid(&sp, hub)?.as_deref() == Some(uuid)
                && store_routes::trust::enrolled(&sp, hub, uuid)?
                && store_route_pending::terminal(&sp, hub, me, m)?
            {
                store_route_pending::retire(
                    &sp,
                    hub,
                    &env.id,
                    waiting.as_ref().map(|p| p.token.as_str()),
                )?;
                sp.commit()?;
                return Ok(skipped());
            }
        }
        let prior = waiting.as_ref().filter(|p| p.live && p.at.is_some());
        let live = live || prior.is_some();
        let delivery = prior
            .map(|p| Delivery {
                at: p.at.as_deref().unwrap(),
                public_reads: p.public_reads,
                latch_unread: p.latch,
                notify: p.notify,
                quiet: p.quiet,
            })
            .or(delivery);
        // deleted here, its delete still owed to some hub: not back
        let deleting: bool = sp.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_deletes WHERE id=?1 AND unsend=0)
               AND NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1 AND hidden=1)",
            [&env.id],
            |r| r.get(0),
        )?;
        if deleting {
            return Ok(skipped());
        }
        use store_routes::Admission;
        let (at, replay, already_seen) =
            match store_routes::admit(&sp, hub, me, m, &at, existing.is_some(), auth)? {
                Admission::Legacy => (at, false, false),
                Admission::Pending => {
                    if retry.is_none() {
                        if !store_route_pending::defer(&sp, hub, me, m, offset_ms, live, delivery.as_ref())? {
                            if !live {
                                return Err(store_route_pending::full());
                            }
                            return Ok(UpsertOutcome { withheld: true, ..skipped() });
                        }
                        sp.commit()?;
                    }
                    return Ok(skipped());
                }
                Admission::Ours => {
                    // a send that isn't over keeps its state; `leg_accepted` looks at the marks
                    sp.execute(
                        "UPDATE messages SET fetched_at=COALESCE(fetched_at,?2),delivered_at=COALESCE(delivered_at,?3),read_at=COALESCE(read_at,?4) WHERE id=?1",
                        params![env.id, m.fetched_at, m.delivered_at, m.read_at],
                    )?;
                    if existing.as_ref().is_some_and(|(state, _, _)| rank(state) >= rank("sent") && rank(hub_state) > rank(state)) {
                        sp.execute("UPDATE messages SET state=? WHERE id=?", params![hub_state, env.id])?;
                    }
                    sp.commit()?;
                    return Ok(UpsertOutcome { accepted: true, ..skipped() });
                }
                Admission::Hidden => {
                    sp.execute("DELETE FROM route_pending WHERE hub=? AND id=?", params![hub, env.id])?;
                    sp.commit()?;
                    return Ok(skipped());
                }
                Admission::Skip => {
                    // A bad GET must not consume the original long-body
                    // envelope. The worker already delayed this token 30s.
                    if matches!(auth, RouteReadAuth::Authorized { .. }) {
                        if let Some(p) = waiting.as_ref().filter(|p| retry.is_some() && !p.long) {
                            store_route_pending::retire(&sp, hub, &env.id, Some(&p.token))?;
                            sp.commit()?;
                        }
                    }
                    return Ok(skipped());
                }
                Admission::Copy {
                    anchor,
                    replay,
                    seen,
                } => {
                    // An update or reset may already have passed this ID while
                    // its preview was waiting. Reconcile the proven holder once
                    // even if no more metadata changes arrive.
                    if waiting.is_some() {
                        sp.execute(
                            "UPDATE route_copies SET refresh_due=0 WHERE id=? AND hub=?",
                            params![env.id, hub],
                        )?;
                    }
                    sp.execute("DELETE FROM route_pending WHERE hub=? AND id=?", params![hub, env.id])?;
                    (
                        anchor,
                        replay,
                        seen || waiting.as_ref().is_some_and(|p| p.preview_seen),
                    )
                }
            };
        if !outgoing && m.content_digest.is_some() {
            if let Some(d) = delivery {
                if m.delivered_at.is_none() || (d.latch_unread && !m.read_by_reader()) {
                    sp.execute(
                        "UPDATE route_copies SET ack_at=?,ack_rr=?
                        WHERE id=? AND hub=? AND ack_at IS NULL",
                        params![d.at, d.public_reads, env.id, hub],
                    )?;
                }
            }
        }
        let fresh = existing.is_none() && !replay;
        if live && fresh && !outgoing {
            // mail in a thread brings its contact back too
            close_dm::reopen(&sp, contact)?;
        }
        let mut retimed = existing.is_none();
        let final_peer = match existing {
            None => {
                sp.execute(
                    "INSERT INTO messages(id, peer, outgoing, hub, body, kind, reply_to, sent_at, received_at,
                       created_at, state, fetched_at, delivered_at, read_at, seen, meta)
                     VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                    params![
                        env.id,
                        peer,
                        outgoing,
                        hub,
                        body,
                        env.kind,
                        env.reply_to,
                        env.sent_at,
                        env.received_at,
                        // history sorts by the hub's clock, made ours
                        at,
                        hub_state,
                        m.fetched_at,
                        m.delivered_at,
                        m.read_at,
                        !outgoing && (already_seen || m.read_by_reader()),
                        qa.stored(),
                    ],
                )?;
                link_replies(&sp, &env.id, &qa.replies)?;
                for (i, a) in env.attachments.iter().enumerate() {
                    insert_remote_attachment(&sp, hub, &env.id, i, a)?;
                }
                peer.to_owned()
            }
            Some((state, created_at, mut existing_peer)) => {
                // kept flat by a build before threads, or before this
                // hub said where it is: into its thread (never back out
                // of one: only a thread's removal does that)
                if existing_peer != peer
                    && crate::chat::thread(peer).is_some()
                    && crate::chat::thread(&existing_peer).is_none()
                {
                    store_threads::refile_one(&sp, &env.id, &existing_peer, peer)?;
                    existing_peer = peer.to_owned();
                }
                // the same copy again (a receipt, a reaction): a clock estimate that moved a little doesn't move it
                let told: bool = sp.query_row("SELECT EXISTS(SELECT 1 FROM message_hubs WHERE id=? AND hub=?)", [&env.id, hub], |r| r.get(0))?;
                let at = if told && shift_ms(&at, HUB_ORDER_MS).is_some_and(|t| t > created_at) { created_at.clone() } else { at };
                // (put right by more: its neighbours may still wait for their turn, so they don't hold it)
                retimed = !told && at < created_at;
                preserve_visible_retime(&sp, &existing_peer, &created_at, &at)?;
                let state = if rank(hub_state) > rank(&state) {
                    hub_state.to_owned()
                } else {
                    state
                };
                // the label stays the hub it first came through;
                // message_hubs keeps every hub that holds it
                sp.execute(
                    "UPDATE messages SET hub=COALESCE(hub, ?), received_at=COALESCE(received_at, ?),
                       created_at=MIN(created_at, ?),
                       fetched_at=COALESCE(?, fetched_at), delivered_at=COALESCE(?, delivered_at),
                       read_at=COALESCE(?, read_at), state=?, error=CASE WHEN ?='failed' THEN error ELSE NULL END,
                       seen = seen OR ?
                     WHERE id=?",
                    params![
                        hub,
                        env.received_at,
                        at,
                        m.fetched_at,
                        m.delivered_at,
                        m.read_at,
                        state,
                        state,
                        !outgoing && (already_seen || m.read_by_reader()),
                        env.id
                    ],
                )?;
                existing_peer
            }
        };
        // its translation, when the hub told one (an answer without it keeps the last)
        if let Some(t) = &translation {
            sp.execute("UPDATE messages SET translation=? WHERE id=?", params![t, env.id])?;
        }
        if m.body_bytes.is_some() {
            // Keep a completion marker so receipt updates never redownload
            // an already expanded body. Admission and message custody commit together.
            sp.execute("INSERT OR IGNORE INTO body_fetches(id) VALUES(?)", [&env.id])?;
            // A newly discovered copy may still have a body whose other
            // copies expired. Oversized bodies remain terminal everywhere.
            sp.execute(
                "UPDATE body_fetches SET done=0,retry_at=0,unavailable=NULL WHERE id=?1 AND unavailable=?3 AND NOT EXISTS(SELECT 1 FROM body_missing WHERE id=?1 AND hub=?2)",
                params![env.id, hub, body_store::BODY_MISSING],
            )?;
        }
        let hub_added = held_by(&sp, &env.id, hub)? > 0;
        if m.content_digest.is_some() && !env.attachments.is_empty() {
            store_route_files::remember(&sp, hub, me, m)?;
        }
        if retimed {
            in_its_hubs_order(&sp, &env.id)?;
        }
        after_its_parent(&sp, &env.id)?;
        // attachment ids are per hub: ids of a hub that no longer holds
        // the message (it started over, or was removed) become this one's
        for (i, a) in env.attachments.iter().enumerate() {
            sp.execute(
                "UPDATE attachments SET hub_id=?, hub=? WHERE message_id=? AND position=?
                   AND state NOT IN ('pending','uploading')
                   AND (hub IS NULL OR hub NOT IN (SELECT o.hub FROM message_hubs o WHERE o.id=?))",
                params![a.id, hub, env.id, i as i64, env.id],
            )?;
        }
        sp.commit()?;
        Ok(UpsertOutcome {
            accepted: true,
            withheld: false,
            deferred_live: prior.map(|p| (p.notify, p.quiet)),
            fresh_unread: fresh && !outgoing && !already_seen && !m.read_by_reader(),
            hub_added_to_existing: !fresh && hub_added,
            peer: final_peer,
        })
    }

    /// Every chat key (`messages.peer`) that has at least one message currently held by `hub`.
    pub(crate) fn peers_with_messages_on_hub(&self, hub: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT DISTINCT m.peer FROM messages m JOIN message_hubs mh ON mh.id = m.id WHERE mh.hub = ?1 ORDER BY m.peer",
            )?;
            let rows = st.query_map([hub], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// The hubs known to hold a copy of a message, by address.
    pub fn message_hubs(&self, id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub FROM message_hubs WHERE id=? ORDER BY hub")?;
            let rows = st.query_map([id], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// Queue any private staged attachment copies of `id` for garbage
    /// collection once the hub closes its unsend window (e.g. 409 already
    /// delivered on a no-read-receipts recipient or org poll).
    pub fn queue_staging_gc_for_message(&self, id: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO staging_gc(path) SELECT staged_path FROM attachments WHERE message_id=? AND staged_path IS NOT NULL",
                [id],
            )
            .map(|_| ())
        })
    }

    /// "Delete for me", here: the message goes, and each of `hubs` owes
    /// its delete until it is sent (B2). Returns the message's attachments'
    /// local ids (a transfer still running for them is to stop).
    pub fn forget_message(&self, id: &str, hubs: &[String], now: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let lids = attachment_ids(&tx, "a.message_id=?", id)?;
            tx.execute("UPDATE routed_mail SET hidden=1 WHERE id=?", [id])?;
            owe(&tx, hubs, "SELECT ?2 AS id WHERE NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=?2)", id, now)?;
            tx.execute("INSERT OR IGNORE INTO pending_deletes(hub,id,queued_at)
                SELECT h.hub,h.id,? FROM message_hubs h JOIN routed_mail r USING(id)
                JOIN hubs ON hubs.url=h.hub WHERE h.id=?",params![now,id])?;
            tx.execute("DELETE FROM messages WHERE id=?", [id])?;
            tx.commit()?;
            Ok(lids)
        })
    }

    /// "Delete chat", here: its messages go, and each of `hubs` owes each
    /// message's delete (never the chat's: a hub deletes a conversation as
    /// it stands when the request arrives, newer messages too). Returns the
    /// chat's message ids and its attachments' local ids.
    pub fn forget_chat(&self, peer: &str, hubs: &[String], now: &str) -> Result<(Vec<String>, Vec<String>)> {
        self.with(|c| {
            let tx = c.transaction()?;
            let lids = attachment_ids(&tx, "m.peer=?", peer)?;
            let ids: Vec<String> = {
                let mut st = tx.prepare("SELECT id FROM messages WHERE peer=?")?;
                let rows = st.query_map([peer], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            store_membership::see_previews(&tx, peer)?;
            tx.execute("UPDATE history_marks SET old_unread=0,member_preview=NULL WHERE peer=?", [peer])?;
            tx.execute("UPDATE unread_members SET cleared=1 WHERE peer=? AND cleared=0", [peer])?;
            tx.execute("UPDATE routed_mail SET hidden=1 WHERE id IN (SELECT id FROM messages WHERE peer=?)", [peer])?;
            owe(&tx, hubs, "SELECT id FROM messages WHERE peer=?2 AND NOT EXISTS
                (SELECT 1 FROM routed_mail r WHERE r.id=messages.id)", peer, now)?;
            tx.execute("INSERT OR IGNORE INTO pending_deletes(hub,id,queued_at)
                SELECT h.hub,h.id,? FROM message_hubs h JOIN routed_mail r USING(id)
                JOIN hubs ON hubs.url=h.hub JOIN messages m USING(id) WHERE m.peer=?",params![now,peer])?;
            tx.execute("DELETE FROM messages WHERE peer=?", [peer])?;
            tx.execute("DELETE FROM meta WHERE key=?", [format!("history.whole.{peer}")])?;
            tx.execute(
                "DELETE FROM meta WHERE substr(key, 1, 15) = 'refetch.resume.' AND substr(key, length(key) - length(?1)) = ' ' || ?1",
                [peer],
            )?;
            tx.commit()?;
            Ok((ids, lids))
        })
    }

    /// Deletes `hub` owes: these message ids.
    pub fn queue_deletes(&self, hub: &str, ids: &[String], now: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            for id in ids {
                owe(&tx, &[hub.to_owned()], "SELECT ?2 AS id", id, now)?;
            }
            tx.commit()
        })
    }

    /// Deletes this hub owes that are due by `now_ms`: a bounded batch, the
    /// longest waiting first.
    pub fn due_deletes(&self, hub: &str, now_ms: u64) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT id FROM pending_deletes WHERE hub=? AND next_try_at<=?
                 ORDER BY next_try_at, queued_at LIMIT 100",
            )?;
            let rows = st.query_map(params![hub, now_ms.min(i64::MAX as u64) as i64], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// Deletes this hub still owes, due or not (a bounded batch).
    pub fn pending_deletes(&self, hub: &str) -> Result<Vec<String>> {
        self.due_deletes(hub, u64::MAX)
    }

    pub(crate) fn delete_done_tx(tx: &Connection, hub: &str, id: &str) -> rusqlite::Result<()> {
        tx.execute("DELETE FROM pending_deletes WHERE hub=? AND id=?", [hub, id])
            .map(|_| ())
    }

    pub fn delete_done(&self, hub: &str, id: &str) -> Result<()> {
        self.with(|c| Self::delete_done_tx(c, hub, id))
    }

    /// A delete the hub could not take now: try again later, waiting longer
    /// each time (30 s, doubling, at most an hour).
    pub fn delete_later(&self, hub: &str, id: &str, now_ms: u64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE pending_deletes SET attempts=attempts+1,
                   next_try_at=?3 + MIN(30000 * (1 << MIN(attempts, 7)), 3600000)
                 WHERE hub=?1 AND id=?2",
                params![hub, id, now_ms as i64],
            )
            .map(|_| ())
        })
    }

    /// Replace a message's body (a long one fetched whole).
    pub fn set_body(&self, id: &str, body: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE messages SET body=? WHERE id=?", params![body, id])
                .map(|_| ())
        })
    }

    /// A v2 hub says its sync cursor is not ours any more: forget ordinary
    /// messages that came from it so the device rebuilds its copy. A message
    /// another hub still holds stays (B3); queued outgoing messages always
    /// stay; routed custody (`routed_mail`) and its `message_hubs`/`route_file_proofs`
    /// rows stay preserved until an authoritative Mail hub reset contract exists.
    pub fn forget_hub_messages(&self, hub: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM messages WHERE state<>'queued'
                   AND id IN (SELECT id FROM message_hubs WHERE hub=?1)
                   AND NOT EXISTS (SELECT 1 FROM message_hubs o WHERE o.id=messages.id AND o.hub<>?1)
                   AND NOT EXISTS (SELECT 1 FROM routed_mail r WHERE r.id=messages.id)",
                [hub],
            )?;
            tx.execute(
                "DELETE FROM message_hubs WHERE hub=?1
                   AND NOT EXISTS (SELECT 1 FROM routed_mail r WHERE r.id=message_hubs.id)",
                [hub],
            )?;
            // what was paged back from it is gone too: page again
            tx.execute("DELETE FROM history_marks WHERE hub=?", [hub])?;
            tx.execute("DELETE FROM meta WHERE key=?", [refused_key(hub)])?;
            store_reactions::forget_hub(&tx, hub)?;
            tx.execute("DELETE FROM meta WHERE key=?", [store_reactions::reactions_cursor_key(hub)])?;
            relabel(&tx, hub)?;
            tx.commit()
        })
    }

    // ------------------------------------------------------- lazy history

    /// How many unread messages of a chat this device holds that `hub` has too, less its newest one, `listed`.
    pub(crate) fn unread_held(&self, hub: &str, peer: &str, listed: Option<&str>) -> Result<i64> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM messages m INDEXED BY messages_unread JOIN message_hubs h ON h.id=m.id AND h.hub=?1
                  WHERE m.peer=?2 AND m.outgoing=0 AND m.seen=0 AND m.id IS NOT ?3",
                params![hub, peer, listed],
                |r| r.get(0),
            )
        })
    }

    /// A hub's chat list says `n` of the chat's messages, not loaded here,
    /// are unread; `listed_id` is its newest message, stored with the list.
    pub fn set_old_unread(&self, hub: &str, peer: &str, n: i64, listed_id: Option<&str>) -> Result<()> {
        self.set_list_unread_with_auth(hub, peer, n, listed_id, None, RouteReadAuth::Unauthorized)
    }

    pub(crate) fn set_list_unread_tx(
        tx: &Connection,
        hub: &str,
        peer: &str,
        n: i64,
        listed_id: Option<&str>,
        preview: Option<&str>,
        auth: RouteReadAuth<'_>,
    ) -> rusqlite::Result<()> {
        let preview_allowed = match auth {
            RouteReadAuth::Authorized { uuid } => {
                store_routes::local_uuid(tx, hub)?.as_deref() == Some(uuid)
                    && store_routes::trust::enrolled(tx, hub, uuid)?
            }
            RouteReadAuth::Unauthorized => false,
        };
        let effective_preview = preview.filter(|_| preview_allowed);
        // Promotion can win between list ingestion and this statement.
        // Keep a separate estimate only while this exact preview waits under
        // an authorized enrolled hub.
        let binding = match (listed_id, effective_preview) {
            (Some(id), Some(d)) => store_routes::preview_scope(tx, hub, peer, id, d, auth)?,
            _ => None,
        };
        tx.execute(
            "INSERT INTO history_marks(hub, peer, old_unread, listed_id,member_preview,preview_scope)
             VALUES(?1,?2,?3,?4,(SELECT digest FROM route_pending WHERE hub=?1 AND id=?4 AND digest=?5 AND preview_seen=0),?6)
             ON CONFLICT(hub, peer) DO UPDATE SET old_unread=excluded.old_unread, listed_id=excluded.listed_id,
             member_preview=excluded.member_preview,preview_scope=excluded.preview_scope,member_due=0,
             member_status=CASE WHEN member_scope IS NOT NULL THEN 'incomplete' ELSE NULL END",
            params![hub, peer, n.max(0), listed_id, effective_preview, binding],
        )?;
        // a new count: what was taken off the old one counts again
        store_read_sync::forget_uncounted(tx, Some(hub), Some(peer)).map(|_| ())
    }

    pub(crate) fn set_list_unread_with_auth(
        &self,
        hub: &str,
        peer: &str,
        n: i64,
        listed_id: Option<&str>,
        preview: Option<&str>,
        auth: RouteReadAuth<'_>,
    ) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            Self::set_list_unread_tx(&tx, hub, peer, n, listed_id, preview, auth)?;
            tx.commit()
        })
    }

    #[cfg(test)]
    pub(crate) fn set_list_unread(
        &self,
        hub: &str,
        peer: &str,
        n: i64,
        listed_id: Option<&str>,
        preview: Option<&str>,
    ) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => RouteReadAuth::Authorized { uuid: u },
                None => RouteReadAuth::Unauthorized,
            };
            Self::set_list_unread_tx(&tx, hub, peer, n, listed_id, preview, auth)?;
            tx.commit()
        })
    }

    /// `hub` owes the chat with `peer` a delete of what it received before
    /// `before` (unix ms, the hub's clock). A later one replaces it.
    pub fn queue_chat_delete(&self, hub: &str, peer: &str, before: i64) -> Result<()> {
        self.set_chat_delete(hub, peer, &before.to_string())
    }

    /// Where a hub's owed chat delete has got to (`before`: a time or the
    /// hub's history cursor).
    pub fn set_chat_delete(&self, hub: &str, peer: &str, before: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO pending_chat_deletes(hub, peer, before) VALUES(?,?,?)
                 ON CONFLICT(hub, peer) DO UPDATE SET before=excluded.before",
                [hub, peer, before],
            )
            .map(|_| ())
        })
    }

    /// The chat deletes `hub` owes: (peer, before).
    pub fn chat_deletes(&self, hub: &str) -> Result<Vec<(String, String)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT peer, before FROM pending_chat_deletes WHERE hub=? LIMIT 100")?;
            let rows = st.query_map([hub], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    pub fn chat_delete_done(&self, hub: &str, peer: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM pending_chat_deletes WHERE hub=? AND peer=?", [hub, peer])
                .map(|_| ())
        })
    }

    /// The hub starts this device over: page every chat again.
    pub fn clear_history_marks(&self, hub: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM history_marks WHERE hub=?", [hub])?;
            store_read_sync::forget_uncounted(c, Some(hub), None).map(|_| ())
        })
    }

    /// How far back `hub` has loaded the chat with `peer` (None: not yet).
    pub fn history_mark(&self, hub: &str, peer: &str) -> Result<Option<HistoryMark>> {
        self.with(|c| {
            c.query_row(
                "SELECT before, oldest_ms, done, old_unread, listed_id FROM history_marks WHERE hub=? AND peer=?",
                [hub, peer],
                |r| {
                    Ok(HistoryMark {
                        before: r.get(0)?,
                        oldest_ms: r.get(1)?,
                        done: r.get(2)?,
                        old_unread: r.get(3)?,
                        listed_id: r.get(4)?,
                    })
                },
            )
            .optional()
        })
    }

    pub fn set_history_mark(&self, hub: &str, peer: &str, m: &HistoryMark) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO history_marks(hub, peer, before, oldest_ms, done, old_unread, listed_id)
                 VALUES(?,?,?,?,?,?,?)
                 ON CONFLICT(hub, peer) DO UPDATE SET before=excluded.before, oldest_ms=excluded.oldest_ms,
                   done=excluded.done, old_unread=excluded.old_unread, listed_id=excluded.listed_id",
                params![hub, peer, m.before, m.oldest_ms, m.done, m.old_unread, m.listed_id],
            )
            .map(|_| ())
        })
    }

    /// Roster entries that joined or changed (sync), merged into this hub's list.
    pub fn upsert_roster(&self, hub: &str, entries: &[RosterEntry]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            {
                let mut st = tx.prepare(
                    "INSERT INTO roster(address, hub, kind, kind_at, org_name, username, blurb, online, busy, dnd, last_seen, language, active, active_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)
                     ON CONFLICT(address, hub) DO UPDATE SET kind=excluded.kind, kind_at=excluded.kind_at, org_name=excluded.org_name,
                       username=excluded.username, blurb=excluded.blurb, online=excluded.online, busy=excluded.busy,
                       dnd=excluded.dnd, last_seen=excluded.last_seen, language=excluded.language,
                       active=excluded.active, active_at=excluded.active_at",
                )?;
                for e in entries {
                    st.execute(params![e.slug, hub, e.kind, e.kind_at.flatten(), e.org_name, e.username, e.blurb, e.online, e.busy, e.dnd, e.last_seen, e.language, e.active, e.active_at])?;
                    store_pictures::roster_owner(&tx,hub,e)?;
                }
            }
            store_membership::check_roster(&tx,hub)?;
            tx.commit()
        })
    }

    pub fn remove_roster(&self, hub: &str, addresses: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            for a in addresses {
                tx.execute(
                    "DELETE FROM roster WHERE hub=? AND address=?",
                    params![hub, a],
                )?;
            }
            store_membership::check_roster(&tx,hub)?;
            tx.commit()
        })
    }

    /// Exactly these addresses are online on this hub now.
    pub fn set_online(&self, hub: &str, online: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE roster SET online=0 WHERE hub=?", [hub])?;
            for a in online {
                tx.execute(
                    "UPDATE roster SET online=1 WHERE hub=? AND address=?",
                    params![hub, a],
                )?;
            }
            tx.commit()
        })
    }

    /// Exactly these addresses are busy on this hub now (Mail hub 2.3.0: the
    /// list comes with `online`; none from a hub before busy).
    pub fn set_busy(&self, hub: &str, busy: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE roster SET busy=0 WHERE hub=?", [hub])?;
            for a in busy {
                tx.execute(
                    "UPDATE roster SET busy=1 WHERE hub=? AND address=?",
                    params![hub, a],
                )?;
            }
            tx.commit()
        })
    }

    /// Exactly these addresses are on Do not disturb on this hub now (Mail
    /// hub 2.3.0: the list comes with `online`; none from a hub before it).
    pub fn set_dnd(&self, hub: &str, dnd: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE roster SET dnd=0 WHERE hub=?", [hub])?;
            for a in dnd {
                tx.execute(
                    "UPDATE roster SET dnd=1 WHERE hub=? AND address=?",
                    params![hub, a],
                )?;
            }
            tx.commit()
        })
    }

    /// Exactly these addresses are active now on this hub (Mail hub 2.6.0:
    /// `active_now` comes with `online` from a hub with `last_active`).
    pub fn set_active(&self, hub: &str, active: &[String]) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE roster SET active=0 WHERE hub=?", [hub])?;
            for a in active {
                tx.execute("UPDATE roster SET active=1 WHERE hub=? AND address=?", params![hub, a])?;
            }
            tx.commit()
        })
    }

    // ------------------------------------------------------ attachments

    pub fn set_attachment(
        &self,
        local_id: &str,
        state: &str,
        hub_id: Option<&str>,
        local_path: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE attachments SET state=?, hub_id=COALESCE(?, hub_id), local_path=COALESCE(?, local_path), error=? WHERE local_id=?",
                params![state, hub_id, local_path, error, local_id],
            )
            .map(|_| ())
        })
    }

    /// An upload's id on `hub` (a finished file, or a resumable session).
    pub fn set_upload(&self, local_id: &str, state: &str, hub_id: &str, hub: &str) -> Result<()> {
        let n=self.with(|c| c.execute(
            "UPDATE attachments SET upload_confirmed=CASE WHEN ?1='uploaded' THEN bytes WHEN hub_id=?2 AND hub=?3 THEN upload_confirmed ELSE 0 END,state=?1,hub_id=?2,hub=?3,error=NULL WHERE local_id=?4 AND (?1!='uploading' OR (state!='cancelled' AND EXISTS(SELECT 1 FROM messages m WHERE m.id=attachments.message_id AND m.state IN ('queued','sending'))))",
            params![state,hub_id,hub,local_id]))?;
        if n==0 {return Err(Error::Cancelled)} Ok(())
    }

    /// Bind an acknowledgement to this exact session and live upload. Late
    /// callbacks from a cancelled or replaced session cannot alter progress.
    pub(crate) fn upload_checkpoint(&self, local_id: &str, hub: &str, session: &str, confirmed: u64) -> Result<()> {
        let changed=self.with(|c|c.execute(
            "UPDATE attachments SET upload_confirmed=?1 WHERE local_id=?2 AND hub=?3 AND hub_id=?4 AND state='uploading' AND ?1<=bytes",
            params![confirmed,local_id,hub,session]))?;
        if changed==0 { return Err(crate::Error::Cancelled); }
        Ok(())
    }

    // ------------------------------------------------------------ drafts

    pub fn set_draft(&self, peer: &str, body: &str) -> Result<()> {
        self.set_draft_of(peer, body, None)
    }

    /// `set_draft` from a message box: `of` is the thread the box was opened on (`Thread.of`). A save that
    /// comes after that thread went and another took its name keeps nothing and changes nothing: the text
    /// was written for the thread that is gone (review 2026-12-04, second batch, finding 5).
    pub fn set_draft_of(&self, peer: &str, body: &str, of: Option<&str>) -> Result<()> {
        self.with(|c| {
            if let (Some(of), (contact, Some(thread))) = (of, crate::chat::split(peer)) {
                if store_threads::of(c, contact, thread)?.is_some_and(|now| now != of) {
                    return Ok(());
                }
            }
            // a thread this device does not have keeps no draft: the box of a thread that was just removed may
            // save once more, and that text must not wait under the name for a thread made later (what was
            // written is kept with what is left of the thread, store_threads.rs `dissolve`)
            if let (contact, Some(thread)) = crate::chat::split(peer) {
                let held: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM threads WHERE contact=? AND thread=?)", [contact, thread], |r| r.get(0))?;
                if !held {
                    return c.execute("DELETE FROM drafts WHERE peer=?", [peer]).map(|_| ());
                }
            }
            if body.is_empty() {
                c.execute("DELETE FROM drafts WHERE peer=?", [peer]).map(|_| ())
            } else {
                c.execute("INSERT INTO drafts(peer, body) VALUES(?,?) ON CONFLICT(peer) DO UPDATE SET body=excluded.body", [peer, body])
                    .map(|_| ())
            }
        })
    }

    pub fn draft(&self, peer: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row("SELECT body FROM drafts WHERE peer=?", [peer], |r| r.get(0))
                .optional()
        })
    }

    // ----------------------------------------------------------- helpers

    fn messages_where(&self, cond: &str, p: impl rusqlite::Params) -> Result<Vec<Message>> {
        self.with(|c| {
            let sql = format!(
                "SELECT m.id, m.peer, m.outgoing, m.hub, m.body, m.kind, m.reply_to, m.sent_at, m.received_at, m.created_at,
                        m.state, m.fetched_at, m.delivered_at, m.read_at, m.error, m.seen, m.meta, m.translation
                 FROM messages m WHERE {cond}"
            );
            let mut st = c.prepare(&sql)?;
            let mut msgs: Vec<Message> = st
                .query_map(p, |r| {
                    Ok(Message {
                        id: r.get(0)?,
                        peer: r.get(1)?,
                        outgoing: r.get(2)?,
                        hub: r.get(3)?,
                        hubs: Vec::new(),
                        body: r.get(4)?,
                        kind: r.get(5)?,
                        reply_to: r.get(6)?,
                        sent_at: r.get(7)?,
                        received_at: r.get(8)?,
                        created_at: r.get(9)?,
                        state: r.get(10)?,
                        fetched_at: r.get(11)?,
                        delivered_at: r.get(12)?,
                        read_at: r.get(13)?,
                        error: r.get(14)?,
                        seen: r.get(15)?,
                        attachments: Vec::new(),
                        qa: crate::questions::Meta::load(r.get::<_, Option<String>>(16)?.as_deref()),
                        translation: r
                            .get::<_, Option<String>>(17)?
                            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                            .and_then(|v| crate::hub_v2::Translation::checked(&v)),
                        reactions: Vec::new(),
                        pending_reactions: Vec::new(),
                        delivery: None,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            // one statement per 500 rows, not one per row
            for chunk in msgs.chunks_mut(500) {
                self.attach_queries.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let marks = vec!["?"; chunk.len()].join(",");
                let mut st = c.prepare(&format!(
                    "SELECT a.message_id, a.local_id, a.hub_id, a.hub, a.name, a.bytes, a.source, a.local_path, a.state, a.error, a.source_sha256, a.staged_path, j.state, j.confirmed, j.retry_at, j.error, a.upload_confirmed, j.restarted FROM attachments a LEFT JOIN download_jobs j ON j.local_id=a.local_id
                     WHERE a.message_id IN ({marks}) ORDER BY a.position"
                ))?;
                let mut by: std::collections::HashMap<String, Vec<Attachment>> = std::collections::HashMap::new();
                let rows = st.query_map(rusqlite::params_from_iter(chunk.iter().map(|m| m.id.as_str())), |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        Attachment {
                            upload_confirmed: r.get(16)?,
                            download: match r.get::<_, Option<String>>(12)? {
                                Some(state) => Some(DownloadStatus {restarted:r.get(17)?,state, confirmed:r.get(13)?, retry_at:r.get(14)?, error:r.get(15)?}),
                                None => None,
                            },
                            local_id: r.get(1)?,
                            hub_id: r.get(2)?,
                            hub: r.get(3)?,
                            name: r.get(4)?,
                            bytes: r.get::<_, i64>(5)? as u64,
                            source: r.get(6)?,
                            local_path: r.get(7)?,
                            state: r.get(8)?,
                            error: r.get(9)?,
                            source_sha256: r.get(10)?,
                            staged_path: r.get(11)?,
                        },
                    ))
                })?;
                for row in rows {
                    let (id, att) = row?;
                    by.entry(id).or_default().push(att);
                }
                for m in chunk.iter_mut() {
                    m.attachments = by.remove(&m.id).unwrap_or_default();
                }
            }
            store_reactions::load_for_messages(c, &mut msgs)?;
            forward_authors(c, &mut msgs)?;
            Ok(msgs)
        })
    }

    /// The `meta` column as it is kept (tests: what is and is not stored).
    #[cfg(test)]
    pub(crate) fn raw_meta(&self, id: &str) -> Result<Option<String>> {
        self.with(|c| c.query_row("SELECT meta FROM messages WHERE id=?", [id], |r| r.get(0)))
    }

    /// Whether all of a message's text is here: not while a long body is
    /// still on its way, nor when the rest of it left the hub.
    pub(crate) fn body_whole(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM body_fetches WHERE id=? AND (done=0 OR unavailable IS NOT NULL))",
                [id],
                |r| r.get(0),
            )
        })
    }
}

/// Who wrote each forwarded message among `msgs`, for the ones this device
/// can tell (USER 2026-11-29 m350d24bf7543, point 5): a forward's mark holds
/// a salted hash of its author's address, and it is read against this
/// device's own address, the chat's other party and the addresses its hubs
/// list (the address book). An author outside those stays unnamed. Found on
/// every read and never stored, so a contact who joins or leaves the address
/// book shows or hides from then on.
fn forward_authors(c: &Connection, msgs: &mut [Message]) -> rusqlite::Result<()> {
    if !msgs.iter().any(|m| m.qa.forward.as_ref().is_some_and(|f| f.who.is_some())) {
        return Ok(());
    }
    let me: Option<String> = c.query_row("SELECT value FROM meta WHERE key='identity.address'", [], |r| r.get(0)).optional()?;
    let book: Vec<String> = {
        let mut st = c.prepare("SELECT DISTINCT address FROM roster")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // a chat full of one forwarded thread hashes the book once per salt
    let mut seen: std::collections::HashMap<(String, String), Option<String>> = std::collections::HashMap::new();
    for m in msgs.iter_mut() {
        let peer = m.peer.clone();
        let Some(f) = m.qa.forward.as_mut() else { continue };
        let (Some(salt), Some(who)) = (f.salt.clone(), f.who.clone()) else { continue };
        // the two parties of this chat first: most forwards are of their own words
        let near = me.iter().map(String::as_str).chain(std::iter::once(crate::chat::contact(&peer)));
        f.from = match crate::forward::author(f, near) {
            Some(a) => Some(a),
            None => seen
                .entry((salt, who))
                .or_insert_with(|| crate::forward::author(f, book.iter().map(String::as_str)))
                .clone(),
        };
    }
    Ok(())
}

/// A locally accepted row is already part of this device's visible history.
/// Commit its boundary with admission, so a later lazy-sync start or a clock
/// rollback cannot hide it. Hub-synced historical outgoing rows do not call this.
fn show_local_outgoing(tx: &rusqlite::Connection, peer: &str, at: &str) -> rusqlite::Result<()> {
    let Some(ms) = history_ms(at) else { return Ok(()); };
    merge_history_floor(tx, peer, Some(ms))?;
    Ok(())
}

pub(crate) fn history_ms(at: &str) -> Option<i64> {
    humantime::parse_rfc3339_weak(at).ok()
        .and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}

/// Retiming an already visible row must preserve its admission atomically.
/// Hidden historical rows never lower the floor, and `all` needs no change.
fn preserve_visible_retime(tx: &rusqlite::Connection, peer: &str, before: &str, after: &str) -> rusqlite::Result<()> {
    if after >= before { return Ok(()); }
    let key = format!("history.floor.{peer}");
    let value: Option<String> = tx.query_row("SELECT value FROM meta WHERE key=?", [&key], |r| r.get(0)).optional()?;
    let Some(floor) = value.as_deref().and_then(|v| v.parse::<i64>().ok()) else { return Ok(()); };
    if history_ms(before).is_some_and(|ms| ms >= floor) {
        show_local_outgoing(tx, peer, after)?;
    }
    Ok(())
}

fn merge_history_floor(tx: &rusqlite::Connection, peer: &str, candidate: Option<i64>) -> rusqlite::Result<Option<i64>> {
    let key = format!("history.floor.{peer}");
    let old: Option<String> = tx.query_row("SELECT value FROM meta WHERE key=?", [&key], |r| r.get(0)).optional()?;
    let winner = if old.as_deref() == Some("all") {
        None
    } else {
        candidate.map(|n| old.as_deref().and_then(|v| v.parse::<i64>().ok()).map_or(n, |s| s.min(n)))
    };
    let value = winner.map_or_else(|| "all".to_owned(), |n| n.to_string());
    if old.as_deref() != Some(value.as_str()) {
        tx.execute("INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,value])?;
    }
    Ok(winner)
}

/// Each of `hubs` still in the store owes the delete of the ids `ids_sql`
/// selects (?2 = `arg`). A hub removed meanwhile owes nothing.
fn owe(tx: &rusqlite::Transaction, hubs: &[String], ids_sql: &str, arg: &str, now: &str) -> rusqlite::Result<()> {
    let sql = format!(
        "INSERT OR IGNORE INTO pending_deletes(hub, id, queued_at)
         SELECT h.url, d.id, ?3 FROM hubs h, ({ids_sql}) d WHERE h.url=?1"
    );
    let mut st = tx.prepare(&sql)?;
    for h in hubs {
        st.execute(params![h, arg, now])?;
    }
    Ok(())
}

/// Local ids of the attachments of the messages `cond` selects (?1 = `arg`).
fn attachment_ids(tx: &rusqlite::Connection, cond: &str, arg: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = tx.prepare(&format!(
        "SELECT a.local_id FROM attachments a JOIN messages m ON m.id=a.message_id WHERE {cond}"
    ))?;
    let rows = st.query_map([arg], |r| r.get(0))?;
    rows.collect()
}

#[cfg(test)]
#[path = "store_busy_tests.rs"]
mod busy_tests;

#[cfg(test)]
#[path = "store_last_active_tests.rs"]
mod last_active_tests;

#[cfg(test)]
#[path = "store_block_tests.rs"]
mod block_tests;

#[cfg(test)]
#[path = "store_lockdown_tests.rs"]
mod lockdown_tests;

#[cfg(test)]
#[path = "store_event_cost_tests.rs"]
mod event_cost_tests;

#[cfg(test)]
#[path = "store_send_scale_tests.rs"]
mod send_scale_tests;

#[cfg(test)]
#[path = "store_reactions_tests.rs"]
mod reactions_tests;

#[cfg(test)]
#[path = "store_thread_pin_tests.rs"]
mod thread_pin_tests;

#[cfg(test)]
fn legacy_schema_fixture(path: &Path, version: usize) -> Connection {
    let c = Connection::open(path).unwrap();
    c.execute_batch(SCHEMA).unwrap();
    for sql in MIGRATIONS.iter().take(version) { c.execute_batch(sql).unwrap(); }
    c.pragma_update(None, "user_version", version).unwrap();
    c
}

/// Bring a store up to the newest schema (MIGRATIONS).
fn migrate(con: &mut Connection) -> rusqlite::Result<()> {
    let have: usize = con.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(have) {
        let tx = con.transaction()?;
        tx.execute_batch(sql)?;
        if matches!(i+1, 43 | 44) {
            store_membership::restore_preview_scopes(&tx)?;
        }
        tx.pragma_update(None, "user_version", i + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// How far along the receipt ladder a state is; states only move forward.
fn rank(state: &str) -> u8 {
    match state {
        "sending" | "failed" => 1,
        "sent" => 2,
        "fetched" => 3,
        "delivered" => 4,
        "read" => 5,
        _ => 0, // queued, received
    }
}

/// Messages labelled with `hub`, which no longer holds them, now name a hub
/// that does (read receipts go there). Their attachments keep their own hub.
fn relabel(tx: &rusqlite::Transaction, hub: &str) -> rusqlite::Result<usize> {
    tx.execute(
        "UPDATE messages SET hub=(SELECT o.hub FROM message_hubs o WHERE o.id=messages.id ORDER BY o.hub LIMIT 1)
         WHERE hub=?1
           AND NOT EXISTS (SELECT 1 FROM message_hubs s WHERE s.id=messages.id AND s.hub=?1)
           AND EXISTS (SELECT 1 FROM message_hubs o WHERE o.id=messages.id)",
        [hub],
    )
}

// What a saved hub's sync keeps in `meta` under its URL.

/// Where this device's sync with the hub stands (the hub's cursor).
pub(crate) fn cursor_key(url: &str) -> String {
    format!("sync.cursor.{url}")
}

/// The oldest sync position from which something was refused for lack of a
/// read grant (a deletion, a message past a full waiting list): sync goes
/// back to it once there is one.
pub(crate) fn refused_key(url: &str) -> String {
    format!("sync.refused_from.{url}")
}

/// Where this device's copy of the hub's mail begins (lazy history).
pub(crate) fn start_key(url: &str) -> String {
    format!("sync.start_ms.{url}")
}

/// "1": the hub started from now on a device already in use (a chat had
/// been shown), so a chat only it carried fills back to its start; "0": a
/// new device. Absent: started before Hubchat 1.4.5 recorded it.
pub(crate) fn later_key(url: &str) -> String {
    format!("sync.added_later.{url}")
}

/// The hub's chat list is still to be taken in.
pub(crate) fn chats_key(url: &str) -> String {
    format!("sync.chat_list_due.{url}")
}

/// The hub's clock minus ours.
pub(crate) fn clock_key(url: &str) -> String {
    format!("hub.clock_offset_ms.{url}")
}

/// "1" when the hub advertised Mail hub 2.8.0 `client_kinds`.
pub(crate) fn hub_client_kinds_key(url: &str) -> String {
    format!("hub.client_kinds.{url}")
}

/// The revision of our picture the hub acknowledged.
pub(crate) fn picture_ack_key(url: &str) -> String {
    format!("picture.ack.{url}")
}

/// The hub's whole directory is to be fetched once more (migration 17).
pub(crate) fn directory_refresh_key(url: &str) -> String {
    format!("sync.directory_refresh_due.{url}")
}

/// The status we picked that the hub is still to be told (engine_status).
pub(crate) fn status_owed_key(url: &str) -> String {
    format!("status.owed.{url}")
}

/// The hub's last word on our status (engine_status).
pub(crate) fn status_said_key(url: &str) -> String {
    format!("status.said.{url}")
}

/// What the hub last heard of a browser's push subscription
/// (engine_webpush).
pub(crate) fn webpush_said_key(url: &str) -> String {
    format!("webpush.said.{url}")
}

/// The language we read in that the hub is still to be told
/// (engine_translation).
pub(crate) fn language_owed_key(url: &str) -> String {
    format!("language.owed.{url}")
}

/// The hub's last word on the language we read in (engine_translation).
pub(crate) fn language_said_key(url: &str) -> String {
    format!("language.said.{url}")
}

/// Forget what a hub's sync kept under its URL; its rows go with the hub.
/// A position kept after its directory rows were gone made the same URL,
/// added again, resume there: the hub sent only what had changed since, so
/// every contact unchanged since stayed out of the directory (user
/// 2026-10-13: "i cant re-message any of my old contacts").
fn forget_hub_sync(tx: &rusqlite::Transaction, url: &str) -> rusqlite::Result<()> {
    for key in [
        cursor_key(url),
        refused_key(url),
        start_key(url),
        later_key(url),
        chats_key(url),
        clock_key(url),
        hub_client_kinds_key(url),
        picture_ack_key(url),
        directory_refresh_key(url),
        status_owed_key(url),
        status_said_key(url),
        language_owed_key(url),
        language_said_key(url),
        webpush_said_key(url),
        store_threads::threads_cursor_key(url),
        store_threads::threads_refile_key(url),
        store_threads::hub_thread_pictures_key(url),
        store_reactions::reactions_cursor_key(url),
        store_reactions::hub_reactions_key(url),
        store_hub_enabled::disabled_key(url),
        store_feeds::hub_id_key(url),
        store_feeds::hub_names_key(url),
        store_feeds::hub_feeds_key(url),
        store_feeds::hub_max_feed_history_key(url),
        store_feeds::hub_feed_references_key(url),
        store_feeds::feeds_news_key(url),
        store_feeds::feeds_news_rebuild_key(url),
    ] {
        tx.execute("DELETE FROM meta WHERE key=?", [key])?;
    }
    store_pictures::forget_roster_owners(tx, url)
}

/// How far a message's time gives way to its hub's order: what a clock estimate can be off by. A clock that was really
/// wrong (minutes, hours) is put right as before.
const HUB_ORDER_MS: i64 = 2_000;

/// Two messages through one hub stay in the order that hub received them, though the estimate of its clock moved
/// between them: 1 ms after the one before, or 1 ms before the one after (another's: our own keeps the time we sent it).
fn in_its_hubs_order(tx: &rusqlite::Connection, id: &str) -> rusqlite::Result<()> {
    let row: Option<(String, String, String, String)> = tx
        .query_row(
            "SELECT peer, hub, received_at, created_at FROM messages WHERE id=? AND hub IS NOT NULL AND received_at IS NOT NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((peer, hub, received, at)) = row else { return Ok(()) };
    let (Some(early), Some(late)) = (shift_ms(&at, -HUB_ORDER_MS), shift_ms(&at, HUB_ORDER_MS)) else { return Ok(()) };
    let near = |sql: &str, bound: &str| tx.query_row(sql, params![peer, hub, received, at, bound], |r| r.get::<_, Option<String>>(0));
    let before = near(
        "SELECT MAX(created_at) FROM messages WHERE peer=?1 AND hub=?2 AND received_at<?3 AND created_at>=?4 AND created_at<=?5",
        &late,
    )?;
    let next = if let Some(before) = before {
        shift_ms(&before, 1)
    } else {
        near(
            "SELECT MIN(created_at) FROM messages WHERE peer=?1 AND hub=?2 AND received_at>?3 AND created_at<=?4 AND created_at>=?5 AND outgoing=0",
            &early,
        )?
        .and_then(|after| shift_ms(&after, -1))
    };
    if let Some(next) = next {
        preserve_visible_retime(tx, &peer, &at, &next)?;
        tx.execute("UPDATE messages SET created_at=? WHERE id=?", [&next, id])?;
    }
    Ok(())
}

/// A reply never sorts above the message it answers (hubs' clocks differ):
/// it goes 1 ms after its parent, and the replies below it (to a bounded
/// depth) after it in turn.
fn after_its_parent(tx: &rusqlite::Connection, id: &str) -> rusqlite::Result<()> {
    let Some((mut at, reply_to)) = tx
        .query_row(
            "SELECT created_at, reply_to FROM messages WHERE id=?",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    if let Some(parent) = reply_to {
        let p: Option<String> = tx
            .query_row("SELECT created_at FROM messages WHERE id=?", [&parent], |r| r.get(0))
            .optional()?;
        if let Some(next) = p.filter(|p| *p >= at).and_then(|p| shift_ms(&p, 1)) {
            tx.execute("UPDATE messages SET created_at=? WHERE id=?", [&next, id])?;
            at = next;
        }
    }
    // a reply to a reply stored before them both moves down the chain too
    let mut level = vec![(id.to_owned(), at)];
    for _ in 0..REPLY_CHAIN_DEPTH {
        let mut next_level = Vec::new();
        for (parent, at) in &level {
            let Some(next) = shift_ms(at, 1) else { continue };
            let moved: Vec<String> = {
                let mut st = tx.prepare("SELECT id FROM messages WHERE reply_to=? AND created_at<=? LIMIT 100")?;
                let rows = st.query_map([parent, at], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for child in moved {
                tx.execute("UPDATE messages SET created_at=? WHERE id=?", [&next, &child])?;
                next_level.push((child, next.clone()));
            }
        }
        if next_level.is_empty() {
            break;
        }
        level = next_level;
    }
    Ok(())
}

/// How far down a reply chain `after_its_parent` moves replies.
const REPLY_CHAIN_DEPTH: usize = 8;

/// An RFC 3339 time `ms` milliseconds later (earlier when negative), in
/// the form the store keeps (`now()`'s).
pub(crate) fn shift_ms(t: &str, ms: i64) -> Option<String> {
    let st = humantime::parse_rfc3339_weak(t).ok()?;
    let d = std::time::Duration::from_millis(ms.unsigned_abs());
    let st = if ms >= 0 { st.checked_add(d)? } else { st.checked_sub(d)? };
    Some(humantime::format_rfc3339_millis(st).to_string())
}

/// Record that `hub` holds a copy of message `id`.
fn held_by(tx: &rusqlite::Connection, id: &str, hub: &str) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO message_hubs(id, hub) VALUES(?,?)",
        [id, hub],
    )
}

/// Every message a multi-reply answers, so `card_answers` finds a card's
/// answers by index; a single reply's reply_to has its own.
fn link_replies(tx: &rusqlite::Connection, id: &str, replies: &[String]) -> rusqlite::Result<()> {
    for r in replies {
        tx.execute("INSERT OR IGNORE INTO reply_links(target, message_id) VALUES(?,?)", params![r, id])?;
    }
    Ok(())
}

fn insert_remote_attachment(
    tx: &rusqlite::Connection,
    hub: &str,
    msg: &str,
    i: usize,
    a: &AttachmentMeta,
) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT INTO attachments(local_id, message_id, position, hub_id, hub, name, bytes, state) VALUES(?,?,?,?,?,?,?,'remote')",
        params![uuid::Uuid::new_v4().simple().to_string(), msg, i as i64, a.id, hub, a.name, a.bytes as i64],
    )
}

/// What the UI hands the core to send.
#[derive(Debug, Clone, Deserialize)]
pub struct NewOutgoing {
    pub id: String,
    pub peer: String,
    pub body: String,
    pub kind: Option<String>,
    pub reply_to: Option<String>,
    #[serde(default)]
    pub attachments: Vec<NewAttachment>,
}

/// A file of a new outgoing message that is on a hub already (a copy the hub
/// made for a forward): its place among the message's files, and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyFile {
    pub position: usize,
    pub name: String,
    pub bytes: u64,
    pub hub_id: String,
    pub hub: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NewAttachment {
    pub name: String,
    pub bytes: u64,
    /// A filesystem path or (Android) a content:// URI.
    pub source: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(id: &str, from: &str) -> Envelope {
        Envelope {
            id: id.into(),
            from: from.into(),
            to: "me.000000".into(),
            body: "hi".into(),
            kind: None,
            thread_id: None,
            sent_at: None,
            received_at: "2026-10-08T10:00:00.000Z".into(),
            reply_to: None,
            attachments: vec![AttachmentMeta { sha256: None,
                id: "a1".into(),
                name: "f.txt".into(),
                bytes: 3,
            }],
            meta: None,
        }
    }

    #[test]
    fn incoming_is_deduplicated_and_counted_unread() {
        let s = Store::open_in_memory().unwrap();
        s.add_hub("http://h:7370", "t0").unwrap();
        assert!(s
            .insert_incoming("http://h:7370", &env("m1", "maya.111111"), "t1")
            .unwrap());
        assert!(!s
            .insert_incoming("http://h:7370", &env("m1", "maya.111111"), "t1")
            .unwrap());
        let chats = s.chats().unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].unread, 1);
        assert_eq!(chats[0].last.attachments[0].hub_id.as_deref(), Some("a1"));
        assert_eq!(s.mark_seen("maya.111111", "2026-10-09T00:00:00Z").unwrap().len(), 1);
        assert_eq!(s.chats().unwrap()[0].unread, 0);
        // when it was read is kept (Message info)
        let m = s.message("m1").unwrap().unwrap();
        assert_eq!(m.read_at.as_deref(), Some("2026-10-09T00:00:00Z"));
        assert!(s.mark_seen("maya.111111", "2026-10-09T01:00:00Z").unwrap().is_empty());
    }

    #[test]
    fn pages_of_history_skip_nothing_even_on_equal_times() {
        let s = Store::open_in_memory().unwrap();
        s.add_hub("http://h:7370", "t0").unwrap();
        // one poll's worth: the same local time for all five
        for id in ["m1", "m2", "m3", "m4", "m5"] {
            s.insert_incoming("http://h:7370", &env(id, "maya.111111"), "t1").unwrap();
        }
        let ids = |v: &[Message]| v.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let p1 = s.chat("maya.111111", None, None, 2).unwrap();
        assert_eq!(ids(&p1), ["m4", "m5"]);
        let cur = |m: &Message| (m.created_at.clone(), m.id.clone());
        let (t, id) = cur(&p1[0]);
        let p2 = s.chat("maya.111111", Some((&t, &id)), None, 2).unwrap();
        assert_eq!(ids(&p2), ["m2", "m3"]);
        let (t, id) = cur(&p2[0]);
        let p3 = s.chat("maya.111111", Some((&t, &id)), None, 2).unwrap();
        assert_eq!(ids(&p3), ["m1"]);
        // a re-read from the oldest shown keeps exactly that range
        let (t, id) = cur(&p2[0]);
        assert_eq!(ids(&s.chat("maya.111111", None, Some((&t, &id)), 5000).unwrap()), ["m2", "m3", "m4", "m5"]);
    }

    #[test]
    fn receipts_only_move_forward() {
        let s = Store::open_in_memory().unwrap();
        let m = NewOutgoing {
            id: "o1".into(),
            peer: "maya.111111".into(),
            body: "x".into(),
            kind: None,
            reply_to: None,
            attachments: vec![],
        };
        s.queue_outgoing(&m, "t1").unwrap();
        assert_eq!(s.queued().unwrap().len(), 1);
        s.mark_sent("o1", "http://h:7370", "t2").unwrap();
        let r = |state: &str| Receipt {
            id: "o1".into(),
            state: state.into(),
            fetched_at: Some("t3".into()),
            delivered_at: None,
            read_at: None,
        };
        s.apply_receipt(&r("read")).unwrap();
        s.apply_receipt(&r("fetched")).unwrap();
        assert_eq!(s.message("o1").unwrap().unwrap().state, "read");
        assert!(s.queued().unwrap().is_empty());
    }

    #[test]
    fn directory_merges_hubs() {
        let s = Store::open_in_memory().unwrap();
        for h in ["http://a:7370", "http://b:7370"] {
            s.add_hub(h, "t0").unwrap();
        }
        let e = |online| RosterEntry {
            picture_owner: None,
            slug: "maya.111111".into(),
            org_name: String::new(),
            username: "maya".into(),
            blurb: String::new(),
            online,
            busy: false,
            dnd: false,
            last_seen: None,
            kind: "chat".into(),
            picture: None,
            language: None,
            active: false,
            active_at: None,
            name_at: None,
            about_at: None,
            kind_at: None,
        };
        s.set_roster("http://a:7370", &[e(false)]).unwrap();
        s.set_roster("http://b:7370", &[e(true)]).unwrap();
        let d = s.directory().unwrap();
        assert_eq!(d.len(), 1);
        assert!(d[0].online);
        assert_eq!(d[0].hubs.len(), 2);
        s.remove_hub("http://b:7370").unwrap();
        assert_eq!(
            s.directory().unwrap()[0].hubs,
            vec!["http://a:7370".to_string()]
        );
    }

    fn synced(id: &str) -> SyncedMessage {
        SyncedMessage {
            env: env(id, "maya.111111"),
            fetched_at: None,
            delivered_at: None,
            read_at: None,
            seen_at: None,
            body_bytes: None,
            translation: None,
            thread: None,
            conversation: None, thread_ref: None, content_digest: None, route_facts: serde_json::Value::Null, reactions: vec![],
        }
    }

    /// B2: every hub that holds a message is known (the label alone was
    /// overwritten by each sync), and deletes owed by a hub that is down wait.
    #[test]
    fn every_hub_holding_a_message_is_known() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        s.upsert_synced(a, "me.000000", &synced("m1")).unwrap();
        s.upsert_synced(b, "me.000000", &synced("m1")).unwrap();
        s.insert_incoming(b, &env("m2", "maya.111111"), "t1").unwrap();
        assert_eq!(s.message_hubs("m1").unwrap(), [a, b]);
        assert_eq!(s.message_hubs("m2").unwrap(), [b]);
        // the label stays the hub it came through first
        assert_eq!(s.message("m1").unwrap().unwrap().hub.as_deref(), Some(a));
        // the delete is owed by the hubs named, a hub we don't have owes nothing
        let gone = "http://gone:7370".to_string();
        let lids = s.forget_message("m1", &[b.to_string(), gone.clone()], "t2").unwrap();
        assert_eq!(lids.len(), 1, "its attachment's transfer is to stop");
        assert!(s.message("m1").unwrap().is_none());
        assert!(s.message_hubs("m1").unwrap().is_empty());
        assert_eq!(s.pending_deletes(b).unwrap(), ["m1"]);
        assert!(s.pending_deletes(a).unwrap().is_empty());
        assert!(s.pending_deletes(&gone).unwrap().is_empty());
        s.forget_message("m1", &[b.to_string()], "t3").unwrap();
        assert_eq!(s.pending_deletes(b).unwrap(), ["m1"]);
        // a sync can't bring back a message whose delete is still owed
        assert!(!s.upsert_synced(a, "me.000000", &synced("m1")).unwrap());
        assert!(s.message("m1").unwrap().is_none());
        s.delete_done(b, "m1").unwrap();
        assert!(s.pending_deletes(b).unwrap().is_empty());
        // a removed hub owes nothing and holds nothing; the label moves on
        s.upsert_synced(a, "me.000000", &synced("m2")).unwrap();
        s.queue_deletes(b, &["x".into()], "t4").unwrap();
        s.remove_hub(b).unwrap();
        assert!(s.pending_deletes(b).unwrap().is_empty());
        assert_eq!(s.message_hubs("m2").unwrap(), [a]);
        assert_eq!(s.message("m2").unwrap().unwrap().hub.as_deref(), Some(a));
        // a hub removed while a delete is being queued: nothing to owe, no error
        s.queue_deletes(b, &["y".into()], "t5").unwrap();
    }

    /// Review finding 1: a chat deleted while a hub is down is owed message
    /// by message: a message that comes later is not in it.
    #[test]
    fn a_chat_delete_is_owed_message_by_message() {
        let s = Store::open_in_memory().unwrap();
        let b = "http://b:7370";
        s.add_hub(b, "t0").unwrap();
        s.insert_incoming(b, &env("c1", "maya.111111"), "t1").unwrap();
        s.insert_incoming(b, &env("c2", "maya.111111"), "t1").unwrap();
        s.insert_incoming(b, &env("p1", "pat.222222"), "t1").unwrap();
        let (mut ids, lids) = s.forget_chat("maya.111111", &[b.to_string()], "t2").unwrap();
        ids.sort();
        assert_eq!(ids, ["c1", "c2"]);
        assert_eq!(lids.len(), 2);
        let mut owed = s.pending_deletes(b).unwrap();
        owed.sort();
        assert_eq!(owed, ["c1", "c2"]);
        assert!(s.chat("maya.111111", None, None, 10).unwrap().is_empty());
        assert!(s.message("p1").unwrap().is_some());
        // maya writes again: the new message stays, and isn't owed
        s.insert_incoming(b, &env("c3", "maya.111111"), "t3").unwrap();
        assert_eq!(s.pending_deletes(b).unwrap().len(), 2);
        assert!(s.message("c3").unwrap().is_some());
    }

    /// Review finding 4: a delete the hub can't take now waits longer each
    /// time, and doesn't hold up the others.
    #[test]
    fn a_failing_delete_backs_off_without_blocking_the_rest() {
        let s = Store::open_in_memory().unwrap();
        let b = "http://b:7370";
        s.add_hub(b, "t0").unwrap();
        s.queue_deletes(b, &["d1".into(), "d2".into()], "t1").unwrap();
        assert_eq!(s.due_deletes(b, 1000).unwrap().len(), 2);
        s.delete_later(b, "d1", 1000).unwrap();
        assert_eq!(s.due_deletes(b, 1000).unwrap(), ["d2"]);
        assert_eq!(s.due_deletes(b, 31_000).unwrap(), ["d2", "d1"]);
        s.delete_later(b, "d1", 31_000).unwrap(); // second miss: 60 s
        assert_eq!(s.due_deletes(b, 90_999).unwrap(), ["d2"]);
        assert_eq!(s.due_deletes(b, 91_000).unwrap(), ["d2", "d1"]);
        for _ in 0..20 {
            s.delete_later(b, "d1", 0).unwrap();
        }
        assert!(s.due_deletes(b, 3_599_999).unwrap() == ["d2"], "an hour at most");
        assert_eq!(s.due_deletes(b, 3_600_000).unwrap(), ["d2", "d1"]);
        assert_eq!(s.pending_deletes(b).unwrap().len(), 2);
    }

    /// Review finding 3: a message deleted while it was being sent.
    #[test]
    fn a_send_landing_after_a_delete_says_so() {
        let s = Store::open_in_memory().unwrap();
        let b = "http://b:7370";
        s.add_hub(b, "t0").unwrap();
        let out = NewOutgoing {
            id: "o1".into(),
            peer: "maya.111111".into(),
            body: "hi".into(),
            kind: None,
            reply_to: None,
            attachments: vec![],
        };
        s.queue_outgoing(&out, "t1").unwrap();
        assert!(s.mark_sent("o1", b, "t2").unwrap());
        s.forget_message("o1", &[], "t3").unwrap();
        assert!(!s.mark_sent("o1", b, "t4").unwrap());
        assert!(s.message("o1").unwrap().is_none());
    }

    /// Review finding 5: attachment ids belong to the hub they came from;
    /// another holder's ids replace them once that hub no longer holds it.
    #[test]
    fn attachment_ids_follow_a_hub_that_holds_the_message() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        let me = "me.000000";
        let on = |id: &str| {
            let mut m = synced("m1");
            m.env.attachments[0].id = id.into();
            m
        };
        s.upsert_synced(a, me, &on("fa")).unwrap();
        s.upsert_synced(b, me, &on("fb")).unwrap();
        let att = |s: &Store| {
            let a = s.message("m1").unwrap().unwrap().attachments.remove(0);
            (a.hub_id.unwrap(), a.hub.unwrap())
        };
        assert_eq!(att(&s), ("fa".to_string(), a.to_string()), "A still holds it");
        // A starts over: the message stays (B), labelled B, ids still A's
        // until a hub that holds it says otherwise
        s.forget_hub_messages(a).unwrap();
        assert_eq!(s.message("m1").unwrap().unwrap().hub.as_deref(), Some(b));
        s.upsert_synced(b, me, &on("fb")).unwrap();
        assert_eq!(att(&s), ("fb".to_string(), b.to_string()));
        // A has it again: B's ids stay (B holds it)
        s.upsert_synced(a, me, &on("fa")).unwrap();
        assert_eq!(att(&s), ("fb".to_string(), b.to_string()));
        // an upload records its hub
        let lid = s.message("m1").unwrap().unwrap().attachments[0].local_id.clone();
        s.set_upload(&lid, "uploaded", "up1", a).unwrap();
        assert_eq!(att(&s), ("up1".to_string(), a.to_string()));
    }

    /// Queued outgoing messages never leave when a hub starts over.
    #[test]
    fn queued_messages_survive_a_hub_starting_over() {
        let s = Store::open_in_memory().unwrap();
        let a = "http://a:7370";
        s.add_hub(a, "t0").unwrap();
        let out = NewOutgoing {
            id: "q1".into(),
            peer: "maya.111111".into(),
            body: "waiting".into(),
            kind: None,
            reply_to: None,
            attachments: vec![],
        };
        s.queue_outgoing(&out, "t1").unwrap();
        s.upsert_synced(a, "me.000000", &synced("s1")).unwrap();
        s.forget_hub_messages(a).unwrap();
        assert!(s.message("q1").unwrap().is_some());
        assert!(s.message("s1").unwrap().is_none());
    }

    /// A store from before the multi-hub fixes (main's schema, with data)
    /// is brought up once: holders and attachment hubs from the old label.
    #[test]
    fn an_existing_store_is_migrated_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hubchat.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA).unwrap();
            c.execute_batch(
                "INSERT INTO hubs(url, added_at) VALUES('http://a:7370', 't0');
                 INSERT INTO messages(id, peer, outgoing, hub, body, created_at, state)
                   VALUES('old1', 'maya.111111', 0, 'http://a:7370', 'hi', 't1', 'received');
                 INSERT INTO messages(id, peer, outgoing, body, created_at, state)
                   VALUES('old2', 'maya.111111', 1, 'queued', 't2', 'queued');
                 INSERT INTO attachments(local_id, message_id, position, hub_id, name, bytes, state)
                   VALUES('l1', 'old1', 0, 'f1', 'f.txt', 3, 'remote');",
            )
            .unwrap();
        }
        let version = |s: &Store| -> usize {
            s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0))).unwrap()
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(version(&s), MIGRATIONS.len());
        assert_eq!(s.message_hubs("old1").unwrap(), ["http://a:7370"]);
        assert!(s.message_hubs("old2").unwrap().is_empty());
        let att = s.message("old1").unwrap().unwrap().attachments.remove(0);
        assert_eq!(att.hub.as_deref(), Some("http://a:7370"));
        s.queue_deletes("http://a:7370", &["x".into()], "t3").unwrap();
        drop(s);
        // opened again: nothing runs twice, nothing is lost
        let s = Store::open(&path).unwrap();
        assert_eq!(version(&s), MIGRATIONS.len());
        assert_eq!(s.pending_deletes("http://a:7370").unwrap(), ["x"]);
        // a wipe (another identity) doesn't run the migration again
        s.wipe().unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(version(&s), MIGRATIONS.len());
    }

    /// Every older schema a real store can have opens and reaches the newest:
    /// a store at user_version N holds exactly migrations 1..=N, because
    /// `migrate` commits each step with its version in one transaction.
    #[test]
    fn a_store_at_every_older_version_opens() {
        let dir = tempfile::tempdir().unwrap();
        for v in 0..=MIGRATIONS.len() {
            let path = dir.path().join(format!("v{v}.db"));
            drop(legacy_schema_fixture(&path, v));
            let s = Store::open(&path).unwrap_or_else(|e| panic!("a version-{v} store: {e:?}"));
            let got: usize = s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0))).unwrap();
            assert_eq!(got, MIGRATIONS.len(), "a version-{v} store");
        }
    }

    /// Hubchat Web can be served by an older server than the one a browser
    /// last used (spec, Version skew). Its store, written by the newer
    /// build, is refused and left exactly as it is: old code must not run
    /// on a schema it does not know. The apps' own `open` is unchanged.
    #[test]
    fn a_store_from_a_newer_build_is_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("newer.db");
        let newer = MIGRATIONS.len() + 2;
        {
            let s = Store::open(&path).unwrap();
            s.with(|c| {
                c.execute_batch("CREATE TABLE from_the_future (x INTEGER); INSERT INTO from_the_future VALUES (7);")?;
                c.pragma_update(None, "user_version", newer)
            })
            .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let Err(e) = Store::open_refusing_newer(&path) else { panic!("a newer store was opened") };
        let said = e.to_string();
        assert!(said.contains(NEWER_STORE), "{said}");
        assert!(said.contains(&format!("its schema is {newer}, this build knows {}", MIGRATIONS.len())), "{said}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "nothing was written to it");
        // the apps open as they always did
        let s = Store::open(&path).unwrap();
        assert_eq!(s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get::<_, usize>(0))).unwrap(), newer);
        drop(s);

        // a store of this build, an older one, and a new file all open
        let same = dir.path().join("same.db");
        drop(Store::open(&same).unwrap());
        Store::open_refusing_newer(&same).unwrap();
        let older = dir.path().join("older.db");
        drop(legacy_schema_fixture(&older, MIGRATIONS.len() - 1));
        let s = Store::open_refusing_newer(&older).unwrap();
        assert_eq!(s.with(|c| c.query_row("PRAGMA user_version", [], |r| r.get::<_, usize>(0))).unwrap(), MIGRATIONS.len());
        Store::open_refusing_newer(&dir.path().join("new.db")).unwrap();
    }

    /// Migration 17 (moved from tests/hub_removal.rs): a real version-16
    /// store fetches each saved hub's whole directory once more, so contacts
    /// a removal of the same address dropped come back without the user
    /// doing anything. Its sync position stays, and nothing is scheduled twice.
    #[test]
    fn a_store_from_before_the_fix_fetches_each_directory_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hubchat.sqlite3");
        let due = |u: &str| format!("sync.directory_refresh_due.{u}");
        let hubs = ["http://star-system:7378", "http://pendragon:7370"];
        {
            let c = legacy_schema_fixture(&path, 16);
            for u in hubs {
                c.execute("INSERT INTO hubs(url, added_at) VALUES(?, 't0')", [u]).unwrap();
                c.execute("INSERT INTO meta(key, value) VALUES(?, '2583-40-0')", [format!("sync.cursor.{u}")]).unwrap();
            }
        }
        let s = Store::open(&path).unwrap();
        for u in hubs {
            assert_eq!(s.meta(&due(u)).unwrap().as_deref(), Some("yes"), "{u}");
            assert_eq!(s.meta(&format!("sync.cursor.{u}")).unwrap().as_deref(), Some("2583-40-0"), "{u}");
        }
        s.delete_meta(&due(hubs[0])).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.meta(&due(hubs[0])).unwrap(), None, "scheduled again");
    }

    /// B3: a hub that starts its sync over drops only what no other hub
    /// still holds.
    #[test]
    fn a_hub_starting_over_keeps_what_another_hub_holds() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        let me = "me.000000";
        // on both hubs (synced from A, then from B), on A only, on B only
        s.upsert_synced(a, me, &synced("both")).unwrap();
        s.upsert_synced(b, me, &synced("both")).unwrap();
        s.upsert_synced(a, me, &synced("a-only")).unwrap();
        s.upsert_synced(b, me, &synced("b-only")).unwrap();
        s.forget_hub_messages(b).unwrap();
        assert!(s.message("both").unwrap().is_some(), "hub A still holds it");
        assert!(s.message("a-only").unwrap().is_some());
        assert!(s.message("b-only").unwrap().is_none(), "no hub holds it any more");
        // B's sync from the start brings back what it has; then A starts over
        s.upsert_synced(b, me, &synced("both")).unwrap();
        s.upsert_synced(b, me, &synced("b-only")).unwrap();
        s.forget_hub_messages(a).unwrap();
        assert!(s.message("both").unwrap().is_some(), "hub B still holds it");
        assert!(s.message("a-only").unwrap().is_none());
        assert!(s.message("b-only").unwrap().is_some());
    }

    #[test]
    fn history_marks_are_per_hub_and_chat_and_go_when_the_hub_starts_over() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        assert_eq!(s.history_mark(a, "pat").unwrap(), None);
        let m = HistoryMark {
            before: Some("1760000000123-7".into()),
            oldest_ms: Some(1760000000123),
            done: false,
            old_unread: 0,
            listed_id: None,
        };
        s.set_history_mark(a, "pat", &m).unwrap();
        s.set_history_mark(b, "pat", &HistoryMark { done: true, ..Default::default() })
            .unwrap();
        assert_eq!(s.history_mark(a, "pat").unwrap(), Some(m));
        assert_eq!(s.history_mark(a, "sam").unwrap(), None);
        // a hub starting over pages again; the other hub's mark stays
        s.forget_hub_messages(a).unwrap();
        assert_eq!(s.history_mark(a, "pat").unwrap(), None);
        assert!(s.history_mark(b, "pat").unwrap().unwrap().done);
        s.remove_hub(b).unwrap();
        assert_eq!(s.history_mark(b, "pat").unwrap(), None);
    }

    fn synced_at(id: &str, received_at: &str, reply_to: Option<&str>) -> SyncedMessage {
        let mut m = synced(id);
        m.env.received_at = received_at.into();
        m.env.reply_to = reply_to.map(Into::into);
        m.env.attachments.clear();
        m
    }

    fn created(s: &Store, id: &str) -> String {
        s.message(id).unwrap().unwrap().created_at
    }

    /// Lazy history ordering: hub times on our clock, a message on two hubs
    /// at the earliest of its times, a reply never above its parent.
    #[test]
    fn messages_sort_by_corrected_hub_time_earliest_copy_and_after_their_parent() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        let me = "me.000000";
        // hub A runs 5 s fast: its 10:00:05 is our 10:00:00
        s.upsert_synced_at(a, me, &synced_at("m1", "2026-10-08T10:00:05.000Z", None), 5000)
            .unwrap();
        assert_eq!(created(&s, "m1"), "2026-10-08T10:00:00.000Z");
        // the same message from hub B (on time) a second later: the earliest stays
        s.upsert_synced_at(b, me, &synced_at("m1", "2026-10-08T10:00:01.000Z", None), 0)
            .unwrap();
        assert_eq!(created(&s, "m1"), "2026-10-08T10:00:00.000Z");
        // and earlier through a third hub: that is the time now
        s.add_hub("http://c:7370", "t0").unwrap();
        s.upsert_synced_at("http://c:7370", me, &synced_at("m1", "2026-10-08T09:59:59.500Z", None), 0)
            .unwrap();
        assert_eq!(created(&s, "m1"), "2026-10-08T09:59:59.500Z");
        // a reply whose hub's clock puts it before its parent goes after it
        s.upsert_synced_at(b, me, &synced_at("r1", "2026-10-08T09:59:58.000Z", Some("m1")), 0)
            .unwrap();
        assert_eq!(created(&s, "r1"), "2026-10-08T09:59:59.501Z");
        // a reply stored before its parent moves when the parent comes
        s.upsert_synced_at(a, me, &synced_at("r2", "2026-10-08T08:00:00.000Z", Some("p2")), 0)
            .unwrap();
        s.upsert_synced_at(a, me, &synced_at("p2", "2026-10-08T08:00:00.000Z", None), 0)
            .unwrap();
        assert_eq!(created(&s, "r2"), "2026-10-08T08:00:00.001Z");
        // a reply to a reply, both stored before the first message: the chain follows
        s.upsert_synced_at(a, me, &synced_at("g3", "2026-10-08T06:00:00.000Z", Some("c3")), 0)
            .unwrap();
        s.upsert_synced_at(a, me, &synced_at("c3", "2026-10-08T06:00:00.000Z", Some("p3")), 0)
            .unwrap();
        s.upsert_synced_at(a, me, &synced_at("p3", "2026-10-08T06:30:00.000Z", None), 0)
            .unwrap();
        assert_eq!(created(&s, "c3"), "2026-10-08T06:30:00.001Z");
        assert_eq!(created(&s, "g3"), "2026-10-08T06:30:00.002Z");
        // equal times: by id
        s.upsert_synced_at(a, me, &synced_at("t-b", "2026-10-08T07:00:00.000Z", None), 0)
            .unwrap();
        s.upsert_synced_at(a, me, &synced_at("t-a", "2026-10-08T07:00:00.000Z", None), 0)
            .unwrap();
        let ids: Vec<String> = s
            .chat("maya.111111", None, None, 10)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["p3", "c3", "g3", "t-a", "t-b", "p2", "r2", "m1", "r1"]);
    }

    /// What one hub received in an order stays in it, though the estimate of the hub's clock moves between two
    /// messages (2026-12-23: a message sent 250 ms after another stayed above it for good).
    #[test]
    fn messages_through_one_hub_keep_its_order_while_the_clock_estimate_moves() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        let me = "me.000000";
        let ids = |s: &Store| s.chat("maya.111111", None, None, 50).unwrap().into_iter().map(|m| m.id).collect::<Vec<_>>();
        let put = |hub: &str, id: &str, at: &str, offset: i64| { s.upsert_live_synced_at(hub, me, &synced_at(id, at, None), offset).unwrap(); };
        put(a, "one", "2026-10-08T10:00:00.000Z", 0);
        put(a, "two", "2026-10-08T10:00:00.250Z", 900);
        assert_eq!(ids(&s), ["one", "two"]);
        put(a, "three", "2026-10-08T10:00:00.300Z", 900);
        assert_eq!(ids(&s), ["one", "two", "three"]);
        // an older one that comes later goes before them
        put(a, "zero", "2026-10-08T09:59:59.900Z", -400);
        assert_eq!(ids(&s), ["zero", "one", "two", "three"]);
        // a receipt through the same hub brings the same message again: it stays where it is
        let before = created(&s, "one");
        put(a, "one", "2026-10-08T10:00:00.000Z", 700);
        assert_eq!(created(&s, "one"), before);
        // the other hub's copy may be earlier, but not before what its first hub had before it
        put(b, "two", "2026-10-08T09:59:59.950Z", 0);
        assert_eq!(ids(&s), ["zero", "one", "two", "three"]);
        // messages of different hubs mix by time
        put(b, "between", "2026-10-08T10:00:01.000Z", 0);
        put(a, "last", "2026-10-08T10:00:02.000Z", 0);
        assert_eq!(ids(&s), ["zero", "one", "two", "three", "between", "last"]);
    }

    /// Giving way to its hub's order must not push a message below how far back the chat shows (review 2026-12-23).
    #[test]
    fn a_message_moved_before_the_first_one_shown_is_still_shown() {
        let s = Store::open_in_memory().unwrap();
        let (a, peer) = ("http://a:7370", "maya.111111");
        s.add_hub(a, "t0").unwrap();
        let me = "me.000000";
        s.upsert_live_synced_at(a, me, &synced_at("first", "2026-10-08T10:00:00.500Z", None), 0).unwrap();
        let floor = |s: &Store| s.meta(&format!("history.floor.{peer}")).unwrap().unwrap().parse::<i64>().unwrap();
        let shown = history_ms("2026-10-08T10:00:00.500Z").unwrap();
        s.set_meta(&format!("history.floor.{peer}"), &shown.to_string()).unwrap();
        // received before it, but a clock estimate that was off puts it after
        s.upsert_live_synced_at(a, me, &synced_at("before", "2026-10-08T10:00:00.400Z", None), -300).unwrap();
        assert_eq!(created(&s, "before"), "2026-10-08T10:00:00.499Z");
        assert_eq!(floor(&s), shown - 1, "the chat shows it");
        // what lies below the limit from the start stays hidden
        s.upsert_live_synced_at(a, me, &synced_at("old", "2026-10-08T09:00:00.000Z", None), 0).unwrap();
        assert_eq!(floor(&s), shown - 1);
    }

    /// A clock that was really wrong is still put right: the hub's order holds back seconds, not hours.
    #[test]
    fn a_clock_put_right_moves_messages_by_more_than_a_moment() {
        let s = Store::open_in_memory().unwrap();
        let a = "http://a:7370";
        s.add_hub(a, "t0").unwrap();
        let me = "me.000000";
        // this device ran an hour ahead, and is right again for the next one
        s.upsert_live_synced_at(a, me, &synced_at("ahead", "2026-10-08T10:00:00.000Z", None), -3_600_000).unwrap();
        assert_eq!(created(&s, "ahead"), "2026-10-08T11:00:00.000Z");
        s.upsert_live_synced_at(a, me, &synced_at("right", "2026-10-08T10:00:10.000Z", None), 0).unwrap();
        assert_eq!(created(&s, "right"), "2026-10-08T10:00:10.000Z");
        // and told again by the hub, the first one is put right too
        s.upsert_live_synced_at(a, me, &synced_at("ahead", "2026-10-08T10:00:00.000Z", None), 0).unwrap();
        assert_eq!(created(&s, "ahead"), "2026-10-08T10:00:00.000Z");
    }

    /// A hub's chat list counts unread messages not loaded here: they count
    /// as unread until loaded or the chat is read.
    #[test]
    fn unread_counts_what_a_hub_lists_but_isnt_loaded() {
        let s = Store::open_in_memory().unwrap();
        let (a, b) = ("http://a:7370", "http://b:7370");
        for h in [a, b] {
            s.add_hub(h, "t0").unwrap();
        }
        let peer = "maya.111111";
        assert!(s.upsert_synced(a, "me.000000", &synced_at("n1", "2026-10-08T10:00:00.000Z", None)).unwrap());
        s.set_old_unread(a, peer, 4, Some("n1")).unwrap();
        // each hub's own (a message both hold counts twice until loaded)
        s.set_old_unread(b, peer, 3, None).unwrap();
        assert_eq!(s.unread(peer).unwrap(), 8);
        assert_eq!(s.chats().unwrap()[0].unread, 8);
        // setting the count keeps the paging mark
        assert_eq!(s.history_mark(a, peer).unwrap().unwrap().old_unread, 4);
        s.mark_seen(peer, "t9").unwrap();
        assert_eq!(s.unread(peer).unwrap(), 0);
    }

    #[test]
    fn a_pinned_hub_is_kept_per_chat_and_goes_with_its_hub() {
        let s = Store::open_in_memory().unwrap();
        for h in ["http://a:7370", "http://b:7370"] {
            s.add_hub(h, "t0").unwrap();
        }
        assert_eq!(s.send_hub("maya.111111").unwrap(), None);
        s.set_send_hub("maya.111111", Some("http://a:7370")).unwrap();
        s.set_send_hub("maya.111111", Some("http://b:7370")).unwrap();
        s.set_send_hub("pat.222222", Some("http://a:7370")).unwrap();
        assert_eq!(s.send_hub("maya.111111").unwrap().as_deref(), Some("http://b:7370"));
        // a hub we don't have can't be pinned
        assert!(s.set_send_hub("maya.111111", Some("http://zz:7370")).is_err());
        // removing the hub: back to Automatic
        s.remove_hub("http://b:7370").unwrap();
        assert_eq!(s.send_hub("maya.111111").unwrap(), None);
        s.set_send_hub("pat.222222", None).unwrap();
        assert_eq!(s.send_hub("pat.222222").unwrap(), None);
    }

    /// Hubchat Web keeps this same store in the browser, so the SQLite
    /// binding has to be one that also builds for the browser target
    /// (rusqlite 0.42; 0.32 had no such build). The SQLite compiled into
    /// every app follows the binding: 3.46 before it, 3.53 with it.
    #[test]
    fn the_stores_sqlite_is_the_one_that_also_builds_for_the_browser() {
        assert!(
            rusqlite::version_number() >= 3_053_000,
            "SQLite {} is compiled in: the binding was not upgraded",
            rusqlite::version()
        );
    }

    #[test]
    fn directory_kind_merge_prefers_client_kinds_hubs_and_newer_kind_at() {
        let s = Store::open_in_memory().unwrap();
        s.set_meta("identity.address", "me.000000").unwrap();
        let legacy = "http://a-legacy.invalid:7370";
        let modern1 = "http://b-modern.invalid:7370";
        let modern2 = "http://c-modern.invalid:7370";
        s.add_hub(legacy, "t0").unwrap();
        s.add_hub(modern1, "t0").unwrap();
        s.add_hub(modern2, "t0").unwrap();
        s.set_hub_client_kinds(modern1, true).unwrap();
        s.set_hub_client_kinds(modern2, true).unwrap();
        let entry = |slug: &str, kind: &str, kind_at: Option<i64>| -> RosterEntry {
            serde_json::from_value(serde_json::json!({
                "slug": slug,
                "kind": kind,
                "kind_at": kind_at,
                "org_name": slug,
                "picture_owner": "a".repeat(64)
            }))
            .unwrap()
        };
        // Legacy hub (sorts first by URL!) says "org"; modern hub says "agent/org/ops" -> modern wins.
        s.set_roster(legacy, &[entry("acme.111111", "org", None)]).unwrap();
        s.set_roster(modern1, &[entry("acme.111111", "agent/org/ops", Some(100))]).unwrap();
        let dir = s.directory().unwrap();
        assert_eq!(dir[0].kind, "agent/org/ops");
        // Second modern hub with newer kind_at wins over older modern hub.
        s.set_roster(modern2, &[entry("acme.111111", "Bridge/Slack", Some(200))]).unwrap();
        let dir = s.directory().unwrap();
        assert_eq!(dir[0].kind, "Bridge/Slack");
        // Picture visibility applies to custom/agent kinds too, not just person/org.
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 1, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[1, 2, 3, 255]).unwrap();
        }
        let mut rec = crate::pictures::from_png(crate::pictures::next_revision(None).unwrap(), png, 1).unwrap();
        rec.meta.picture_owner = Some("a".repeat(64));
        assert!(s.merge_picture("me.000000", "acme.111111", &rec).unwrap());
        let dir = s.directory().unwrap();
        assert!(dir[0].picture.is_some(), "custom kind exposes picture metadata in directory");
    }
}

#[path = "staging_store.rs"]
mod staging_store;

#[path = "download_store.rs"]
mod download_store;
pub use download_store::DownloadJob;

#[path = "scheduler_store.rs"]
mod scheduler_store;

#[path = "transfer_view.rs"]
mod transfer_view;
pub use transfer_view::{TransferView, TransferPage, TransferHistoryView, TransferHistoryPage};

#[path = "outgoing_controls.rs"]
mod outgoing_controls;

#[path = "transfer_failures.rs"]
mod transfer_failures;
pub use transfer_failures::TransferFailure;

#[path = "download_gc_store.rs"]
mod download_gc_store;
pub(crate) use download_gc_store::ExportCleanup;

#[path = "body_store.rs"]
mod body_store;
pub(crate) use body_store::BodyFetch;

#[path = "close_dm.rs"]
mod close_dm;
#[path = "store_notification_reply.rs"]
mod store_notification_reply;

#[path = "store_hub_enabled.rs"]
mod store_hub_enabled;
#[path = "store_pictures.rs"]
mod store_pictures;

#[path = "store_questions.rs"]
mod store_questions;
#[path = "store_taskbar.rs"]
mod store_taskbar;
pub use store_questions::{DraftAnswers, DraftQuestion};

#[path = "store_tray.rs"]
mod store_tray;
#[path = "store_read_sync.rs"]
mod store_read_sync;
#[path = "store_membership.rs"]
mod store_membership;
pub(crate) use store_membership::Membership;
pub use store_read_sync::Unloaded;
pub use store_tray::{merge_recent, RecentFeed, TrayChat};
#[path = "store_shortcuts.rs"]
mod store_shortcuts;
pub use store_shortcuts::ShortcutContact;
#[path = "store_threads.rs"]
mod store_threads;
pub use store_threads::{Admitted, Picked, SendRef, Thread, ThreadMove, ThreadOn};
pub(crate) use store_threads::{threads_cursor_key, threads_refile_key};
#[path = "store_reactions.rs"]
mod store_reactions;
#[path = "store_feeds.rs"]
mod store_feeds;
pub(crate) use store_feeds::feeds_news_key;
pub use store_feeds::{feed_key, feed_link, feed_mention, feed_of, owned_feed_link, Came, DeliveryPut, Feed, FeedAlert, FeedFile, FeedLast, FeedPendingReaction, FeedPost, FeedQuote, FeedReaction, FeedWindow, NewestPage, PutPosts};
#[path = "store_feeds_write.rs"]
mod store_feeds_write;
pub use store_feeds_write::{FeedBodyPart, FeedDownloadJob, FeedFileOfPost, FeedPictureKept, FeedPreviewInfo, FeedNameStep, FeedOpOut, FeedReactionOut, FeedRemoval, FeedOut, OwnFeedFile, StagedFeedFile, FEED_BODY_INLINE_MAX, FEED_NO_ANSWER, FEED_RETRY_HORIZON_MS};
pub use store_reactions::{hub_reactions_key, reactions_cursor_key, ReactionDelta, NOTIFY_REACTIONS_KEY};

#[cfg(test)]
#[path = "store_routes_tests.rs"]
pub(crate) mod store_routes_tests;

-- 33: feeds (Hubchat 1.9.0, Mail hub 2.11.0 feature `feeds`; the team's
-- feeds-data-model.md rev 2, contract A1-A8 with contract-clarifications.md).
-- A feed is named by the hub's own id and its slug, so one hub under two saved
-- URLs keeps one row (lead 2026-12-17, question 1 = A); `hub` is the saved URL
-- it is routed through now. Removing that URL moves the row to another saved
-- URL with the same hub id, or removes it (store_feeds::forget_hub).
--
-- feeds: this account's feeds as this device knows them: the hub's word on the
-- feed (name, picture, the caller's own state) plus what this device keeps for
-- it: the read path's kept cursors (the window's older edge and the stretches a
-- jump skipped, feed_gaps), delivery's cursor bound to the subscription it came
-- from (K4), the last read_state revision applied in full (P7), the newest post
-- an alert was raised for (no second alert for it) and the window's floor
-- (`feedTrim`: posts below it are cached but not shown).
CREATE TABLE feeds (
  hub_id             TEXT NOT NULL,
  slug               TEXT NOT NULL,
  hub                TEXT NOT NULL,
  name               TEXT,
  name_by            TEXT,
  name_at            TEXT,
  picture_meta       TEXT,
  picture_by         TEXT,
  picture_at         TEXT,
  mode               TEXT NOT NULL DEFAULT 'off' CHECK (mode IN ('off', 'subscribe')),
  listed             INTEGER NOT NULL DEFAULT 0,
  rev                TEXT NOT NULL DEFAULT '0',
  start              INTEGER,
  read_rev           TEXT NOT NULL DEFAULT '0',
  read_through       INTEGER NOT NULL DEFAULT 0,
  last_inspected_at  TEXT,
  last_seen_post     TEXT,
  head               INTEGER,
  delivery_cursor    TEXT,
  delivery_rev       TEXT,
  rebuild            INTEGER NOT NULL DEFAULT 0,
  gone               INTEGER NOT NULL DEFAULT 0,
  alerted_seq        INTEGER NOT NULL DEFAULT 0,
  win_floor          INTEGER,
  edge_cursor        TEXT,
  edge_more          INTEGER,
  edge_more_unread   INTEGER,
  edge_unread_cursor TEXT,
  -- the lowest post of the page that set the edge: cached posts below it are
  -- among the edge's `more` and `more_unread` already (lead review me62d37abb86f)
  edge_lo            INTEGER,
  -- resolve's change position when the newest page was last read (K45): the
  -- copy is current while the hub still says it; NULL: read again
  read_changes       TEXT,
  -- confirmed in the create step, not on the hub yet (K20, model rev 4): the
  -- row lives while its window is open or a first post waits in feed_outbox;
  -- `pending_name` is the create step's Name, sent with that first post and
  -- dropped on `created: false`. Both cleared in the send receipt's transaction.
  pending_create     INTEGER NOT NULL DEFAULT 0,
  pending_name       TEXT,
  PRIMARY KEY (hub_id, slug)
);
CREATE INDEX feeds_by_hub ON feeds(hub);
-- the cached posts; `read`: read for this account as this device knows it
-- (a marking read, mark_read, read_state); `was_unread`: unread when this
-- device first loaded or showed it, until the feed is opened again;
-- `delivered`: came through delivery (never marked by coming)
CREATE TABLE feed_posts (
  hub_id      TEXT NOT NULL,
  slug        TEXT NOT NULL,
  id          TEXT NOT NULL,
  seq         INTEGER NOT NULL,
  sender      TEXT NOT NULL,
  author_ref  TEXT NOT NULL,
  at          TEXT NOT NULL,
  body        TEXT NOT NULL,
  body_bytes  INTEGER,
  reply_to    TEXT,
  reactions   TEXT NOT NULL DEFAULT '[]',
  removed     INTEGER NOT NULL DEFAULT 0,
  read        INTEGER NOT NULL DEFAULT 0,
  was_unread  INTEGER NOT NULL DEFAULT 0,
  delivered   INTEGER NOT NULL DEFAULT 0,
  -- a long post's whole text once feedBody fetched it (P1); put_posts leaves
  -- it alone, a removal clears it
  full_body   TEXT,
  -- delivery's rebuild after a reset (K40) showed it again
  rebuilt     INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (hub_id, slug, id),
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
CREATE UNIQUE INDEX feed_posts_by_seq ON feed_posts(hub_id, slug, seq);
CREATE INDEX feed_posts_unread ON feed_posts(hub_id, slug, seq) WHERE read = 0 AND removed = 0;
-- a post's files, and an own post's files before upload (write path): this
-- device's `local_id` names it in transfers
CREATE TABLE feed_files (
  local_id    TEXT PRIMARY KEY,
  hub_id      TEXT NOT NULL,
  slug        TEXT NOT NULL,
  post_id     TEXT NOT NULL,
  position    INTEGER NOT NULL,
  file_id     TEXT,
  name        TEXT NOT NULL,
  bytes       INTEGER NOT NULL,
  mime        TEXT,
  sha256      TEXT,
  source      TEXT,
  local_path  TEXT,
  state       TEXT NOT NULL,
  error       TEXT,
  confirmed   INTEGER NOT NULL DEFAULT 0,
  -- an own post's file (write path): the private copy taken at send (as
  -- attachments.staged_path), its upload's retry key (stored before the
  -- request) and the upload receipt's expiry. Keyed by the outbox id until the
  -- send receipt re-keys it to the hub's post id; put_posts then keeps
  -- local_id, source, local_path and state.
  staged_path TEXT,
  upload_op   TEXT,
  expires_at  TEXT,
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
CREATE UNIQUE INDEX feed_files_by_post ON feed_files(hub_id, slug, post_id, position);
CREATE TRIGGER feed_stage_deleted AFTER DELETE ON feed_files WHEN OLD.staged_path IS NOT NULL BEGIN
  INSERT OR IGNORE INTO staging_gc(path) VALUES(OLD.staged_path);
END;
-- a feed file's download, the twin of download_jobs (migrations 4, 8, 9, 18):
-- a feed file never shares an id with mail (design 4.5); download_gc and
-- export_abandoned are shared as they are
CREATE TABLE feed_download_jobs (
  local_id    TEXT PRIMARY KEY REFERENCES feed_files(local_id) ON DELETE CASCADE,
  partial     TEXT NOT NULL,
  destination TEXT NOT NULL,
  exported    INTEGER NOT NULL DEFAULT 0,
  retry_at    INTEGER NOT NULL DEFAULT 0,
  state       TEXT NOT NULL DEFAULT 'queued',
  attempt     INTEGER NOT NULL DEFAULT 0,
  confirmed   INTEGER NOT NULL DEFAULT 0,
  validator   TEXT,
  updated_ms  INTEGER NOT NULL DEFAULT 0,
  digest      TEXT,
  error       TEXT,
  cleanup_at  INTEGER NOT NULL DEFAULT 0,
  restarted   INTEGER NOT NULL DEFAULT 0,
  copy_key    TEXT NOT NULL DEFAULT ''
);
CREATE INDEX feed_download_history ON feed_download_jobs(local_id)
  WHERE state IN ('done','failed','expired','cancelled') OR (state IN ('publishing','exporting') AND error IS NOT NULL);
CREATE TRIGGER feed_download_initial_age AFTER INSERT ON feed_download_jobs WHEN NEW.updated_ms=0 BEGIN
  UPDATE feed_download_jobs SET updated_ms=CAST(strftime('%s','now') AS INTEGER)*1000 WHERE local_id=NEW.local_id;
END;
CREATE TRIGGER feed_download_partial_deleted AFTER DELETE ON feed_download_jobs BEGIN
  INSERT OR IGNORE INTO download_gc(path,local_id) VALUES(OLD.partial,OLD.local_id);
END;
CREATE TRIGGER feed_download_partial_replaced AFTER UPDATE OF partial ON feed_download_jobs WHEN OLD.partial!=NEW.partial BEGIN
  INSERT OR IGNORE INTO download_gc(path,local_id) VALUES(OLD.partial,OLD.local_id);
END;
CREATE TRIGGER feed_abandon_export_delete BEFORE DELETE ON feed_download_jobs
WHEN OLD.digest IS NOT NULL AND OLD.state IN ('publishing','exporting') BEGIN
  INSERT OR IGNORE INTO export_abandoned(key,source,local_id)
  VALUES(OLD.local_id||'-'||OLD.digest||OLD.copy_key,OLD.destination,OLD.local_id);
END;
CREATE TRIGGER feed_abandon_export_digest AFTER UPDATE OF digest ON feed_download_jobs
WHEN OLD.digest IS NOT NULL AND OLD.digest IS NOT NEW.digest AND OLD.state IN ('publishing','exporting') BEGIN
  INSERT OR IGNORE INTO export_abandoned(key,source,local_id)
  VALUES(OLD.local_id||'-'||OLD.digest||OLD.copy_key,OLD.destination,OLD.local_id);
END;
-- a feed post's "failed file" notice, the twin of transfer_failures (K30)
CREATE TABLE feed_transfer_failures (
  hub_id    TEXT NOT NULL,
  slug      TEXT NOT NULL,
  post_id   TEXT NOT NULL,
  episode   INTEGER NOT NULL DEFAULT 0,
  pending   INTEGER NOT NULL DEFAULT 0,
  delivered INTEGER NOT NULL DEFAULT 0,
  attempts  INTEGER NOT NULL DEFAULT 0,
  retry_at  INTEGER NOT NULL DEFAULT 0,
  error     TEXT,
  download  INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (hub_id, slug, post_id),
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
CREATE INDEX feed_transfer_failure_pending ON feed_transfer_failures(pending, retry_at, post_id);
-- the account's read marks above `feeds.read_through`, as read_state last said
-- them in full (P7): inclusive, ordered runs
CREATE TABLE feed_read_runs (
  hub_id TEXT NOT NULL,
  slug   TEXT NOT NULL,
  lo     INTEGER NOT NULL,
  hi     INTEGER NOT NULL,
  PRIMARY KEY (hub_id, slug, lo),
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
-- a stretch of read posts a jump skipped (design 5.3): it lies below the post
-- `above` (the oldest of the newer stretch) and above `floor` (the newest of
-- the older one); `cursor` is the before_cursor kept to fill it
CREATE TABLE feed_gaps (
  hub_id TEXT NOT NULL,
  slug   TEXT NOT NULL,
  above  INTEGER NOT NULL,
  floor  INTEGER NOT NULL,
  cursor TEXT NOT NULL,
  PRIMARY KEY (hub_id, slug, above),
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
-- a feed request in flight with its retry key (A1: persisted before sending;
-- `op`, or the Idempotency-Key of read and subscribe): `args` the canonical
-- request, so a retry resends exactly it; gone with its answer
CREATE TABLE feed_ops (
  op         TEXT PRIMARY KEY,
  hub_id     TEXT NOT NULL,
  slug       TEXT NOT NULL,
  kind       TEXT NOT NULL,
  args       TEXT NOT NULL,
  created_at TEXT NOT NULL,
  -- the write path's durable ops (remove, set-name, set-picture): retried in
  -- the background like a chat's pending deletes
  tries      INTEGER NOT NULL DEFAULT 0,
  next_at    INTEGER NOT NULL DEFAULT 0,
  error      TEXT,
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
-- read marks owed to the hub (feedShown): post ids, sent through mark_read
-- 100 at a time, with the visit (`inspected`)
CREATE TABLE feed_marks_owed (
  hub_id    TEXT NOT NULL,
  slug      TEXT NOT NULL,
  post_id   TEXT NOT NULL,
  PRIMARY KEY (hub_id, slug, post_id),
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
-- a post that is removed, or no longer cached, owes no read mark (K46)
CREATE TRIGGER feed_post_deleted_owes_no_mark AFTER DELETE ON feed_posts BEGIN
  DELETE FROM feed_marks_owed WHERE hub_id=OLD.hub_id AND slug=OLD.slug AND post_id=OLD.id;
END;
CREATE TRIGGER feed_post_removed_owes_no_mark AFTER UPDATE OF removed ON feed_posts WHEN NEW.removed=1 BEGIN
  DELETE FROM feed_marks_owed WHERE hub_id=OLD.hub_id AND slug=OLD.slug AND post_id=OLD.id;
END;
-- the write path: own posts not on the hub yet, and reactions waiting to go
CREATE TABLE feed_outbox (
  id                TEXT PRIMARY KEY,
  hub_id            TEXT NOT NULL,
  slug              TEXT NOT NULL,
  body              TEXT NOT NULL,
  reply_to          TEXT,
  create_if_missing INTEGER NOT NULL DEFAULT 0,
  name              TEXT,
  op                TEXT NOT NULL,
  -- a text over 64 KiB goes as body_part (A3): its upload's retry key, the
  -- staged file's id and digest; `body` keeps the text so the upload can be redone
  body_op           TEXT,
  body_file_id      TEXT,
  body_sha256       TEXT,
  state             TEXT NOT NULL CHECK (state IN ('queued', 'sending', 'failed')),
  error             TEXT,
  tries             INTEGER NOT NULL DEFAULT 0,
  next_at           INTEGER NOT NULL DEFAULT 0,
  created_at        TEXT NOT NULL,
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
CREATE INDEX feed_outbox_due ON feed_outbox(state, next_at);
CREATE TABLE feed_pending_reactions (
  hub_id  TEXT NOT NULL,
  slug    TEXT NOT NULL,
  post_id TEXT NOT NULL,
  emoji   TEXT NOT NULL,
  op      TEXT NOT NULL CHECK (op IN ('add', 'remove')),
  op_key  TEXT NOT NULL,
  tries   INTEGER NOT NULL DEFAULT 0,
  last_err TEXT,
  next_at INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (hub_id, slug, post_id, emoji),
  FOREIGN KEY (hub_id, slug) REFERENCES feeds(hub_id, slug) ON DELETE CASCADE
);
-- feed news whose fetch failed while the hub stayed connected (A6: kept
-- before the news cursor moves on): `kind` the hint's work (dirty, catch_up,
-- refresh, state, reset), tried again at a later sync answer on the
-- reactions' ladder; gone when it succeeds. No foreign key: a state hint may
-- name a feed this device holds no row for yet.
CREATE TABLE feed_news_due (
  hub_id  TEXT NOT NULL,
  slug    TEXT NOT NULL,
  kind    TEXT NOT NULL,
  tries   INTEGER NOT NULL DEFAULT 0,
  next_at INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (hub_id, slug, kind)
);

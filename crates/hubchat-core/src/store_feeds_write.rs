//! Feeds' write path in the store (B4; Mail hub 2.11.0, feature `feeds`;
//! contract A1, A3, A5 with contract-clarifications.md). Migration 33
//! (feeds.sql, B1's) holds the tables; this file holds what writes them.
//!
//! **Own posts not on the hub yet** live in `feed_outbox`, one row per post,
//! with the post's retry key (`op`) made and stored when the post is queued,
//! BEFORE any request goes out (A1). A retry, automatic or the user's, sends
//! the same key with the same arguments; nothing here ever makes a second key
//! for a post. The posts of one feed go out in order, one at a time, as a
//! chat's do (`send_heads`). An answer that never came puts the post back in
//! the queue with the chat's backoff; a refusal fails it with the hub's
//! words; after 7 days without an answer it fails too (A1: an older uncertain
//! operation is never retried automatically). `feedRetry` puts a failed post
//! back, with the same key.
//!
//! A feed confirmed in the create step and not on the hub yet
//! (`feeds.pending_create`, K20): every post queued for it carries
//! `create_if_missing` and the create step's name; the hub applies the name
//! only when that post really creates the feed. The receipt clears both.
use super::*;
use serde_json::Value;

/// How long an own post that got no answer is retried automatically (A1:
/// receipts are kept 30 days for 7 days of retry).
pub const FEED_RETRY_HORIZON_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// What a post that ran out of automatic retries says.
pub const FEED_NO_ANSWER: &str = "The hub didn't answer for 7 days. Retry to send it again.";

/// An own post not on the hub yet (`feed_outbox`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedOut {
    /// Our own id for it (api.newId()): the window's and the retry's.
    pub id: String,
    pub hub_id: String,
    pub slug: String,
    pub body: String,
    pub reply_to: Option<String>,
    pub create_if_missing: bool,
    pub name: Option<String>,
    /// Its retry key, stored when it was queued (A1).
    pub op: String,
    /// `queued`, `sending` or `failed`.
    pub state: String,
    pub error: Option<String>,
    pub tries: i64,
    pub next_at: i64,
    pub created_at: String,
}

/// A fresh retry key: 1 to 64 ASCII letters and digits (A1).
pub(crate) fn new_feed_op(prefix: char) -> String {
    format!("{prefix}{}", uuid::Uuid::new_v4().simple())
}

/// The longest text a post carries inline; a longer one goes as `body_part`
/// (P1: the hub serves a post's text whole up to 64 KiB).
pub const FEED_BODY_INLINE_MAX: usize = 64 * 1024;

/// A file of a new post, copied privately already (`crate::staging`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFeedFile {
    pub name: String,
    pub bytes: u64,
    /// The path or content:// URI it was picked from (shown before upload).
    pub source: String,
    /// The private copy that goes up, whatever happens to the source.
    pub staged_path: String,
    pub sha256: String,
}

/// An own post's file on its way to the hub (`feed_files`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFeedFile {
    pub local_id: String,
    pub position: i64,
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    pub staged_path: Option<String>,
    pub source: Option<String>,
    /// The hub's id once uploaded.
    pub file_id: Option<String>,
    /// The upload's retry key, stored before the request (A1).
    pub upload_op: String,
    pub expires_at: Option<String>,
    pub state: String,
}

/// A long post's text as an upload (P1, A3 `body_part`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedBodyPart {
    pub op: String,
    pub file_id: Option<String>,
    pub sha256: Option<String>,
}

const OUT_COLS: &str = "id, hub_id, slug, body, reply_to, create_if_missing, name, op, state, error, tries, next_at, created_at";

fn out_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FeedOut> {
    Ok(FeedOut {
        id: r.get(0)?,
        hub_id: r.get(1)?,
        slug: r.get(2)?,
        body: r.get(3)?,
        reply_to: r.get(4)?,
        create_if_missing: r.get(5)?,
        name: r.get(6)?,
        op: r.get(7)?,
        state: r.get(8)?,
        error: r.get(9)?,
        tries: r.get(10)?,
        next_at: r.get(11)?,
        created_at: r.get(12)?,
    })
}

fn ms_of(t: &str) -> Option<i64> {
    let st = humantime::parse_rfc3339_weak(t).ok()?;
    st.duration_since(std::time::SystemTime::UNIX_EPOCH).ok().map(|d| d.as_millis() as i64)
}

impl Store {
    /// Queue an own post on a feed this device has a row for. Its retry key
    /// is made and stored here, before anything goes to the hub (A1). The same
    /// id again (a second press) is the same post and changes nothing.
    pub fn queue_feed_post(&self, hub_id: &str, slug: &str, id: &str, body: &str, reply_to: Option<&str>, created_at: &str) -> Result<FeedOut> {
        self.queue_feed_post_with(hub_id, slug, id, body, reply_to, &[], created_at)
    }

    /// `queue_feed_post` with the post's files, staged already (private
    /// copies with their digests, `crate::staging`): each gets its row in
    /// `feed_files` under the post's own id and its upload key, to go up for
    /// this feed only (design 4.5). A text over `FEED_BODY_INLINE_MAX` gets
    /// its upload key (`body_op`) now too.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_feed_post_with(
        &self,
        hub_id: &str,
        slug: &str,
        id: &str,
        body: &str,
        reply_to: Option<&str>,
        files: &[StagedFeedFile],
        created_at: &str,
    ) -> Result<FeedOut> {
        let got = self.with(|c| {
            let tx = c.transaction()?;
            if let Some(had) = tx.query_row(&format!("SELECT {OUT_COLS} FROM feed_outbox WHERE id=?"), [id], out_row).optional()? {
                return Ok(Ok(had));
            }
            let feed: Option<(bool, bool, Option<String>)> = tx
                .query_row("SELECT gone, pending_create, pending_name FROM feeds WHERE hub_id=? AND slug=?", [hub_id, slug], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            let Some((gone, pending, name)) = feed else { return Ok(Err("This feed isn't open on this device.")) };
            if gone {
                return Ok(Err("This feed was removed by the hub's operator: nothing can be sent to it."));
            }
            let op = new_feed_op('m');
            let body_op = (body.len() > FEED_BODY_INLINE_MAX).then(|| new_feed_op('b'));
            tx.execute(
                "INSERT INTO feed_outbox(id, hub_id, slug, body, reply_to, create_if_missing, name, op, body_op, state, created_at)
                 VALUES(?,?,?,?,?,?,?,?,?,'queued',?)",
                params![id, hub_id, slug, body, reply_to, pending, if pending { name } else { None }, op, body_op, created_at],
            )?;
            for (i, f) in files.iter().enumerate() {
                tx.execute(
                    "INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, sha256, source, staged_path, upload_op, state)
                     VALUES(?,?,?,?,?,?,?,?,?,?,?,'pending')",
                    params![uuid::Uuid::new_v4().simple().to_string(), hub_id, slug, id, i as i64, f.name, f.bytes as i64, f.sha256, f.source,
                        f.staged_path, new_feed_op('u')],
                )?;
            }
            let out = tx.query_row(&format!("SELECT {OUT_COLS} FROM feed_outbox WHERE id=?"), [id], out_row)?;
            tx.commit()?;
            Ok(Ok(out))
        })?;
        got.map_err(|why| Error::Refused(why.into()))
    }

    /// One own post not on the hub yet.
    pub fn feed_outbox_post(&self, id: &str) -> Result<Option<FeedOut>> {
        self.with(|c| c.query_row(&format!("SELECT {OUT_COLS} FROM feed_outbox WHERE id=?"), [id], out_row).optional())
    }

    /// The posts due to go now: per feed, the oldest that is queued or was
    /// being sent, when its wait is over (a later post never overtakes it).
    pub(crate) fn feed_send_heads(&self, now_ms: i64) -> Result<Vec<FeedOut>> {
        self.with(|c| {
            let mut q = c.prepare(&format!(
                "SELECT {OUT_COLS} FROM feed_outbox o
                  WHERE o.state IN ('queued','sending') AND o.next_at<=?1
                    AND NOT EXISTS(SELECT 1 FROM feed_outbox p WHERE p.hub_id=o.hub_id AND p.slug=o.slug
                      AND p.state IN ('queued','sending') AND (p.created_at, p.id) < (o.created_at, o.id))
                  ORDER BY o.created_at, o.id LIMIT 64"
            ))?;
            let rows = q.query_map([now_ms], out_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The post goes out now: `sending`. False when it is no longer queued.
    pub(crate) fn feed_post_start(&self, id: &str) -> Result<bool> {
        self.with(|c| c.execute("UPDATE feed_outbox SET state='sending' WHERE id=? AND state IN ('queued','sending')", [id]).map(|n| n > 0))
    }

    /// No answer, or one that means "later": back in the queue with the
    /// chat's backoff and the SAME key. Past the 7-day horizon it fails.
    pub(crate) fn feed_post_later(&self, id: &str, now_ms: i64) -> Result<()> {
        let Some(out) = self.feed_outbox_post(id)? else { return Ok(()) };
        if ms_of(&out.created_at).is_some_and(|t| now_ms - t >= FEED_RETRY_HORIZON_MS) {
            return self.feed_post_failed(id, FEED_NO_ANSWER);
        }
        self.with(|c| {
            c.execute(
                "UPDATE feed_outbox SET state='queued', tries=MIN(tries+1, 8),
                    next_at=?2+MIN(300000, 1000*(1 << MIN(tries+1, 8))) WHERE id=?1 AND state IN ('queued','sending')",
                params![id, now_ms],
            )
            .map(|_| ())
        })
    }

    /// Refused: the post fails with the hub's words, keeping its key.
    pub(crate) fn feed_post_failed(&self, id: &str, why: &str) -> Result<()> {
        let files: Option<(String, String)> = self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE feed_outbox SET state='failed', error=?2 WHERE id=?1", params![id, why])?;
            // a post with files that failed owes the chat's "failed file" notice (K30)
            let f = tx
                .query_row(
                    "SELECT o.hub_id, o.slug FROM feed_outbox o WHERE o.id=?
                       AND EXISTS(SELECT 1 FROM feed_files f WHERE f.hub_id=o.hub_id AND f.slug=o.slug AND f.post_id=o.id)",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            tx.commit()?;
            Ok(f)
        })?;
        if let Some((hub_id, slug)) = files {
            self.feed_failure_note(&hub_id, &slug, id, why, false)?;
        }
        Ok(())
    }

    /// `feedRetry`: a failed post goes back in the queue with its SAME key and
    /// arguments (A1). False when no failed post has that id in that feed.
    pub fn feed_post_retry(&self, hub_id: &str, slug: &str, id: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE feed_outbox SET state='queued', error=NULL, tries=0, next_at=0 WHERE id=? AND hub_id=? AND slug=? AND state='failed'",
                [id, hub_id, slug],
            )?;
            if n > 0 {
                tx.execute(
                    "UPDATE feed_transfer_failures SET episode=episode+1, pending=0, delivered=0, attempts=0, retry_at=0, error=NULL
                      WHERE hub_id=? AND slug=? AND post_id=?",
                    [hub_id, slug, id],
                )?;
                // a file that failed or was cancelled goes up again; one the hub has keeps its id
                tx.execute(
                    "UPDATE feed_files SET state=CASE WHEN file_id IS NULL THEN 'pending' ELSE 'uploaded' END, error=NULL
                      WHERE hub_id=? AND slug=? AND post_id=? AND state IN ('failed','cancelled','uploading')",
                    [hub_id, slug, id],
                )?;
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// An own post's files in order, with what their uploads need.
    pub(crate) fn feed_post_files(&self, hub_id: &str, slug: &str, id: &str) -> Result<Vec<OwnFeedFile>> {
        self.with(|c| {
            let mut q = c.prepare(
                "SELECT local_id, position, name, bytes, COALESCE(sha256, ''), staged_path, source, file_id, COALESCE(upload_op, ''), expires_at, state
                   FROM feed_files WHERE hub_id=? AND slug=? AND post_id=? ORDER BY position",
            )?;
            let rows = q
                .query_map([hub_id, slug, id], |r| {
                    Ok(OwnFeedFile {
                        local_id: r.get(0)?,
                        position: r.get(1)?,
                        name: r.get(2)?,
                        bytes: r.get::<_, i64>(3)? as u64,
                        sha256: r.get(4)?,
                        staged_path: r.get(5)?,
                        source: r.get(6)?,
                        file_id: r.get(7)?,
                        upload_op: r.get(8)?,
                        expires_at: r.get(9)?,
                        state: r.get(10)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The upload of an own file starts. False when the file was cancelled
    /// or its post is no longer being sent.
    pub(crate) fn feed_file_uploading(&self, local_id: &str) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE feed_files SET state='uploading', error=NULL WHERE local_id=? AND state IN ('pending','uploading')
                   AND EXISTS(SELECT 1 FROM feed_outbox o WHERE o.id=feed_files.post_id AND o.hub_id=feed_files.hub_id
                     AND o.slug=feed_files.slug AND o.state='sending')",
                [local_id],
            )
            .map(|n| n > 0)
        })
    }

    /// The hub staged the file: its id, and when it drops it unattached.
    pub(crate) fn feed_file_uploaded(&self, local_id: &str, file_id: &str, expires_at: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feed_files SET state='uploaded', file_id=?2, expires_at=?3, confirmed=1, error=NULL WHERE local_id=?1 AND state<>'cancelled'",
                params![local_id, file_id, expires_at],
            )
            .map(|_| ())
        })
    }

    /// An upload that stopped: `pending` (it goes up again with the same key)
    /// or `failed` (with why).
    pub(crate) fn feed_file_stopped(&self, local_id: &str, state: &str, why: Option<&str>) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE feed_files SET state=?2, error=?3 WHERE local_id=?1 AND state<>'cancelled'", params![local_id, state, why]).map(|_| ())
        })
    }

    /// The hub has dropped (or is about to drop) an own post's unattached
    /// uploads: each goes up again as a NEW upload with a new key, the long
    /// text too. The post keeps its own key: the hub refused the send that
    /// named the old ids, so it holds no receipt for it (A1).
    pub(crate) fn feed_uploads_expired(&self, hub_id: &str, slug: &str, id: &str) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let lids = {
                let mut q = tx.prepare("SELECT local_id FROM feed_files WHERE hub_id=? AND slug=? AND post_id=? AND file_id IS NOT NULL")?;
                let rows = q.query_map([hub_id, slug, id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            for lid in lids {
                tx.execute(
                    "UPDATE feed_files SET file_id=NULL, expires_at=NULL, confirmed=0, upload_op=?2, state='pending' WHERE local_id=?1",
                    params![lid, new_feed_op('u')],
                )?;
            }
            tx.execute(
                "UPDATE feed_outbox SET body_file_id=NULL, body_sha256=NULL, body_op=?2 WHERE id=?1 AND body_file_id IS NOT NULL",
                params![id, new_feed_op('b')],
            )?;
            tx.commit()
        })
    }

    /// A long post's text as an upload: its key, and the hub's id once staged.
    pub(crate) fn feed_body_part(&self, id: &str) -> Result<Option<FeedBodyPart>> {
        self.with(|c| {
            c.query_row("SELECT body_op, body_file_id, body_sha256 FROM feed_outbox WHERE id=? AND body_op IS NOT NULL", [id], |r| {
                Ok(FeedBodyPart { op: r.get(0)?, file_id: r.get(1)?, sha256: r.get(2)? })
            })
            .optional()
        })
    }

    /// The hub staged a long post's text.
    pub(crate) fn feed_body_uploaded(&self, id: &str, file_id: &str, sha256: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_outbox SET body_file_id=?2, body_sha256=?3 WHERE id=?1", params![id, file_id, sha256]).map(|_| ()))
    }

    /// `feedCancelTransfer` on an own file still going up: the file is
    /// cancelled and its post fails, as a chat's does
    /// (outgoing_controls.rs `cancel_upload`). False when it isn't one.
    pub(crate) fn feed_cancel_upload(&self, hub_id: &str, slug: &str, post_id: &str, local_id: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE feed_files SET state='cancelled', error=NULL WHERE local_id=?4 AND hub_id=?1 AND slug=?2 AND post_id=?3
                   AND state IN ('pending','uploading')
                   AND EXISTS(SELECT 1 FROM feed_outbox o WHERE o.id=?3 AND o.hub_id=?1 AND o.slug=?2 AND o.state IN ('queued','sending'))",
                params![hub_id, slug, post_id, local_id],
            )?;
            if n > 0 {
                tx.execute("UPDATE feed_outbox SET state='failed', error='Upload cancelled. Retry to send it again.' WHERE id=?", [post_id])?;
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// The hub took the post: it leaves the outbox and becomes an ordinary
    /// cached post, our own and read, under the hub's id, in one transaction.
    /// Its files follow it to the hub's post id. A pending feed is on the hub
    /// now. A post delivery already brought keeps what delivery said.
    /// K63: in a feed this account only inspects the post counts as seen: in
    /// this same transaction it becomes the row's last seen post (never one
    /// further back) and the post's `at` its visit time (never an earlier
    /// one), so the row has its post and a time at once; its mark is owed
    /// (`feed_marks_owed`, with the visit), and the hub's answer replaces
    /// both (`heard_visit`). Returns whether such a mark is owed.
    pub(crate) fn feed_post_sent(&self, out: &FeedOut, sent: &crate::hub_feeds_write::FeedSent, me: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let gone = tx.execute("DELETE FROM feed_outbox WHERE id=?", [out.id.as_str()])?;
            if gone == 0 {
                return Ok(false);
            }
            tx.execute(
                "INSERT OR IGNORE INTO feed_posts(hub_id, slug, id, seq, sender, author_ref, at, body, reply_to, read)
                 VALUES(?,?,?,?,?,'',?,?,?,1)",
                params![out.hub_id, out.slug, sent.post_id, sent.seq as i64, me, sent.at, out.body, out.reply_to],
            )?;
            // the private copies are done with: the post is on the hub
            tx.execute(
                "INSERT OR IGNORE INTO staging_gc(path) SELECT staged_path FROM feed_files
                  WHERE hub_id=?1 AND slug=?2 AND post_id=?3 AND staged_path IS NOT NULL",
                params![out.hub_id, out.slug, out.id],
            )?;
            // delivery may have brought the post first: our own rows (with
            // their sources) take the places of its copies of the same files
            tx.execute(
                "DELETE FROM feed_files WHERE hub_id=?1 AND slug=?2 AND post_id=?4
                   AND EXISTS(SELECT 1 FROM feed_files m WHERE m.hub_id=?1 AND m.slug=?2 AND m.post_id=?3)",
                params![out.hub_id, out.slug, out.id, sent.post_id],
            )?;
            tx.execute(
                "UPDATE feed_files SET post_id=?4, staged_path=NULL, state='uploaded', error=NULL WHERE hub_id=?1 AND slug=?2 AND post_id=?3",
                params![out.hub_id, out.slug, out.id, sent.post_id],
            )?;
            tx.execute(
                "UPDATE feeds SET pending_create=0, pending_name=NULL, head=MAX(COALESCE(head, 0), ?3) WHERE hub_id=?1 AND slug=?2",
                params![out.hub_id, out.slug, sent.seq as i64],
            )?;
            // K52: a creating receipt owes the feed's `list` request with it,
            // so a crash before the listing can't lose it (the core's form;
            // `list_created_feed` then sends with this key). No row: nothing
            // to list.
            if out.create_if_missing {
                let fresh = uuid::Uuid::new_v4().simple().to_string();
                match super::store_feeds::owe_list_in(&tx, &out.hub_id, &out.slug, &fresh, &crate::engine::now()) {
                    Ok(_) | Err(rusqlite::Error::QueryReturnedNoRows) => {}
                    Err(e) => return Err(e),
                }
            }
            // K63: an own post in a feed this account only inspects counts as
            // seen (a subscribed feed's row follows its newest post already)
            let inspecting = tx
                .query_row("SELECT mode<>'subscribe' FROM feeds WHERE hub_id=?1 AND slug=?2", params![out.hub_id, out.slug], |r| r.get::<_, bool>(0))
                .optional()?
                .unwrap_or(false);
            if inspecting {
                tx.execute(
                    "UPDATE feeds SET last_seen_post=?3 WHERE hub_id=?1 AND slug=?2
                       AND COALESCE((SELECT seq FROM feed_posts p WHERE p.hub_id=?1 AND p.slug=?2 AND p.id=feeds.last_seen_post), -1) < ?4",
                    params![out.hub_id, out.slug, sent.post_id, sent.seq as i64],
                )?;
                tx.execute(
                    "UPDATE feeds SET last_inspected_at=?3 WHERE hub_id=?1 AND slug=?2
                       AND (last_inspected_at IS NULL OR julianday(last_inspected_at) IS NULL OR julianday(last_inspected_at) < julianday(?3))",
                    params![out.hub_id, out.slug, sent.at],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO feed_marks_owed(hub_id, slug, post_id) VALUES(?1, ?2, ?3)",
                    params![out.hub_id, out.slug, sent.post_id],
                )?;
            }
            tx.commit()?;
            Ok(inspecting)
        })
    }

    /// The window's own posts not on the hub yet, oldest first, after the
    /// cached ones (model: `FeedPost.state` set; `seq` empty).
    pub fn feed_outbox_posts(&self, hub_id: &str, slug: &str, me: &str) -> Result<Vec<FeedPost>> {
        let key = feed_key(hub_id, slug);
        let rows = self.with(|c| {
            let mut q = c.prepare(&format!("SELECT {OUT_COLS} FROM feed_outbox WHERE hub_id=? AND slug=? ORDER BY created_at, id"))?;
            let rows = q.query_map([hub_id, slug], out_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        let files = self.with(|c| {
            let mut q = c.prepare(
                "SELECT f.post_id, f.file_id, f.local_id, f.name, f.bytes, f.mime, f.source, f.local_path, f.state, f.error
                   FROM feed_files f JOIN feed_outbox o ON o.id=f.post_id AND o.hub_id=f.hub_id AND o.slug=f.slug
                  WHERE f.hub_id=? AND f.slug=? ORDER BY f.post_id, f.position",
            )?;
            let rows = q
                .query_map([hub_id, slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        FeedFile {
                            id: r.get(1)?,
                            local_id: r.get(2)?,
                            name: r.get(3)?,
                            bytes: r.get::<_, i64>(4)? as u64,
                            mime: r.get(5)?,
                            source: r.get(6)?,
                            local_path: r.get(7)?,
                            state: r.get(8)?,
                            error: r.get(9)?,
                            download: None,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        Ok(rows
            .into_iter()
            .map(|o| FeedPost {
                files: files.iter().filter(|(p, _)| *p == o.id).map(|(_, f)| f.clone()).collect(),
                id: o.id,
                key: key.clone(),
                seq: String::new(),
                from: me.to_owned(),
                author_ref: String::new(),
                outgoing: true,
                at: o.created_at,
                body: o.body,
                body_bytes: None,
                reply_to: o.reply_to,
                quote: None,
                reactions: vec![],
                removed: false,
                unread: false,
                was_unread: false,
                skipped_above: false,
                state: Some(o.state),
                error: o.error,
                pending_reactions: vec![],
            })
            .collect())
    }
}

/// A reaction waiting to go out (`feed_pending_reactions`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedReactionOut {
    pub hub_id: String,
    pub slug: String,
    pub post_id: String,
    pub emoji: String,
    /// `add` or `remove`.
    pub op: String,
    /// Its retry key (A1), new whenever the queued op changes.
    pub op_key: String,
    /// How often it was sent: above 0 it may have reached the hub.
    pub tries: i64,
}

/// A durable write waiting in `feed_ops` (remove; name and picture while
/// their answer is uncertain).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedOpOut {
    pub op: String,
    pub hub_id: String,
    pub slug: String,
    /// `remove`, `name` or `picture`.
    pub kind: String,
    pub args: Value,
    pub tries: i64,
}

/// What `feedRemovePost` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedRemoval {
    /// An own post not on the hub yet: it is gone from the queue.
    Unqueued,
    /// An own post on the hub: it shows removed here, and the removal goes out.
    Queued,
}

/// What a name change does on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedNameStep {
    /// A feed not on the hub yet: the create step's name changed here; the
    /// first post carries it (model rev 4).
    Pending,
    /// Send it with this retry key.
    Send(String),
}

fn op_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FeedOpOut> {
    let args: String = r.get(4)?;
    Ok(FeedOpOut {
        op: r.get(0)?,
        hub_id: r.get(1)?,
        slug: r.get(2)?,
        kind: r.get(3)?,
        args: serde_json::from_str(&args).unwrap_or(Value::Null),
        tries: r.get(5)?,
    })
}

fn backoff_ms(tries: i64) -> i64 {
    (1000_i64 << tries.clamp(0, 8)).min(300_000)
}

impl Store {
    /// `feedReact`: queue a reaction on a cached post. A change that undoes a
    /// queued one never sent cancels it; one that may have been sent is
    /// replaced, with a new key (it is another request). Asking for what the
    /// hub already says is nothing. True when the queue changed.
    pub(crate) fn queue_feed_reaction(&self, hub_id: &str, slug: &str, post_id: &str, emoji: &str, op: &str, me: &str) -> Result<bool> {
        let got = self.with(|c| {
            let tx = c.transaction()?;
            let post: Option<(String, bool)> = tx
                .query_row("SELECT reactions, removed FROM feed_posts WHERE hub_id=? AND slug=? AND id=?", [hub_id, slug, post_id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            let Some((reactions, removed)) = post else { return Ok(Err("This post isn't on the hub yet.")) };
            if removed {
                return Ok(Err("This post was removed."));
            }
            let reactions: Vec<crate::hub_feeds::HubFeedReaction> = serde_json::from_str(&reactions).unwrap_or_default();
            let mine_now = reactions.iter().any(|x| x.emoji == emoji && x.actors.iter().any(|a| a == me));
            let settled = (op == "add") == mine_now;
            let queued: Option<(String, i64)> = tx
                .query_row(
                    "SELECT op, tries FROM feed_pending_reactions WHERE hub_id=? AND slug=? AND post_id=? AND emoji=?",
                    [hub_id, slug, post_id, emoji],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let changed = match queued {
                Some((q, _)) if q == op => false,
                Some((_, 0)) if settled => {
                    tx.execute("DELETE FROM feed_pending_reactions WHERE hub_id=? AND slug=? AND post_id=? AND emoji=?", [hub_id, slug, post_id, emoji])?;
                    true
                }
                None if settled => false,
                _ => {
                    tx.execute(
                        "INSERT INTO feed_pending_reactions(hub_id, slug, post_id, emoji, op, op_key) VALUES(?,?,?,?,?,?)
                         ON CONFLICT(hub_id, slug, post_id, emoji) DO UPDATE SET op=excluded.op, op_key=excluded.op_key, tries=0, last_err=NULL, next_at=0",
                        params![hub_id, slug, post_id, emoji, op, new_feed_op('e')],
                    )?;
                    true
                }
            };
            tx.commit()?;
            Ok(Ok(changed))
        })?;
        got.map_err(|why| Error::Invalid(why.into()))
    }

    /// The reactions waiting to go out on a feed's posts (the window's
    /// `FeedPost.pending_reactions`).
    pub fn feed_pending_reactions(&self, hub_id: &str, slug: &str) -> Result<Vec<(String, super::store_feeds::FeedPendingReaction)>> {
        self.with(|c| {
            let mut q = c.prepare("SELECT post_id, emoji, op FROM feed_pending_reactions WHERE hub_id=? AND slug=? ORDER BY post_id, emoji")?;
            let rows = q
                .query_map([hub_id, slug], |r| Ok((r.get::<_, String>(0)?, super::store_feeds::FeedPendingReaction { emoji: r.get(1)?, op: r.get(2)? })))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The hubs (by id) with reactions or removals due now.
    pub(crate) fn feed_control_hubs(&self, now_ms: i64) -> Result<Vec<String>> {
        self.with(|c| {
            let mut q = c.prepare(
                "SELECT hub_id FROM feed_pending_reactions WHERE next_at<=?1 UNION SELECT hub_id FROM feed_ops WHERE kind='remove' AND next_at<=?1",
            )?;
            let rows = q.query_map([now_ms], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Reactions due now, oldest wait first.
    pub(crate) fn feed_reactions_due(&self, hub_id: &str, now_ms: i64) -> Result<Vec<FeedReactionOut>> {
        self.with(|c| {
            let mut q = c.prepare(
                "SELECT hub_id, slug, post_id, emoji, op, op_key, tries FROM feed_pending_reactions WHERE hub_id=? AND next_at<=? ORDER BY next_at, rowid LIMIT 32",
            )?;
            let rows = q
                .query_map(params![hub_id, now_ms], |r| {
                    Ok(FeedReactionOut {
                        hub_id: r.get(0)?,
                        slug: r.get(1)?,
                        post_id: r.get(2)?,
                        emoji: r.get(3)?,
                        op: r.get(4)?,
                        op_key: r.get(5)?,
                        tries: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// A reaction goes out now (from here on it may reach the hub).
    pub(crate) fn feed_reaction_attempt(&self, r: &FeedReactionOut) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_pending_reactions SET tries=tries+1 WHERE op_key=?", [r.op_key.as_str()]).map(|_| ()))
    }

    /// Settled: the hub took it (its reactions for the post replace ours when
    /// it sent them) or refused it. A row replaced meanwhile stays.
    pub(crate) fn feed_reaction_done(&self, r: &FeedReactionOut, reactions: Option<&[crate::hub_feeds::HubFeedReaction]>) -> Result<()> {
        let json = reactions.map(|x| serde_json::to_string(x).unwrap_or_else(|_| "[]".into()));
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM feed_pending_reactions WHERE op_key=?", [r.op_key.as_str()])?;
            if let Some(json) = json {
                tx.execute(
                    "UPDATE feed_posts SET reactions=?4 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0",
                    params![r.hub_id, r.slug, r.post_id, json],
                )?;
            }
            tx.commit()
        })
    }

    /// No answer, or "later": it waits with the chat's backoff, same key.
    pub(crate) fn feed_reaction_later(&self, r: &FeedReactionOut, now_ms: i64, why: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feed_pending_reactions SET next_at=?2, last_err=?3 WHERE op_key=?1",
                params![r.op_key, now_ms + backoff_ms(r.tries + 1), why],
            )
            .map(|_| ())
        })
    }

    /// `feedRemovePost` ("Remove for everyone"). An own post not on the hub
    /// yet leaves the queue (not while it is being sent). An own post on the
    /// hub shows removed here at once and its removal is queued with its retry
    /// key; only the author can remove a post (A5).
    pub(crate) fn queue_feed_removal(&self, hub_id: &str, slug: &str, post_id: &str, me: &str, now: &str) -> Result<FeedRemoval> {
        let got = self.with(|c| {
            let tx = c.transaction()?;
            let out: Option<String> =
                tx.query_row("SELECT state FROM feed_outbox WHERE id=? AND hub_id=? AND slug=?", [post_id, hub_id, slug], |r| r.get(0)).optional()?;
            if let Some(state) = out {
                if state == "sending" {
                    return Ok(Err("This post is being sent. Remove it once it's on the hub."));
                }
                tx.execute("DELETE FROM feed_files WHERE hub_id=? AND slug=? AND post_id=?", [hub_id, slug, post_id])?;
                tx.execute("DELETE FROM feed_outbox WHERE id=?", [post_id])?;
                tx.commit()?;
                return Ok(Ok(FeedRemoval::Unqueued));
            }
            let post: Option<(String, bool)> = tx
                .query_row("SELECT sender, removed FROM feed_posts WHERE hub_id=? AND slug=? AND id=?", [hub_id, slug, post_id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            match post {
                None => return Ok(Err("This post isn't here any more.")),
                Some((from, _)) if from != me => return Ok(Err("Only your own posts can be removed.")),
                Some((_, true)) => return Ok(Ok(FeedRemoval::Queued)),
                Some(_) => {}
            }
            let args = serde_json::json!({ "post_id": post_id }).to_string();
            let had: bool = tx
                .query_row("SELECT EXISTS(SELECT 1 FROM feed_ops WHERE hub_id=? AND slug=? AND kind='remove' AND args=?)", [hub_id, slug, args.as_str()], |r| {
                    r.get(0)
                })?;
            if !had {
                tx.execute(
                    "INSERT INTO feed_ops(op, hub_id, slug, kind, args, created_at) VALUES(?,?,?,'remove',?,?)",
                    params![new_feed_op('d'), hub_id, slug, args, now],
                )?;
            }
            tx.commit()?;
            Ok(Ok(FeedRemoval::Queued))
        })?;
        got.map_err(|why| Error::Invalid(why.into()))
    }

    /// `feedDiscardPost`: drop an own post that isn't on the hub, queued or
    /// failed, with its files (their staged copies go to the staging sweep
    /// by trigger). Nothing is told to the hub. A post being sent waits for
    /// its answer; a post on the hub is removed for everyone instead.
    /// True when the hub may hold it: a try went out and its answer never
    /// came (`tries`, the 7-day failure), or its key was used (`used_words`).
    pub(crate) fn discard_feed_outbox_post(&self, hub_id: &str, slug: &str, id: &str, used_words: &str) -> Result<bool> {
        let got = self.with(|c| {
            let tx = c.transaction()?;
            let row: Option<(String, i64, Option<String>)> = tx
                .query_row("SELECT state, tries, error FROM feed_outbox WHERE id=? AND hub_id=? AND slug=?", [id, hub_id, slug], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            let maybe_there = match &row {
                None => return Ok(Err("This post isn't waiting to be sent. A post on the hub is removed for everyone.")),
                Some((state, _, _)) if state == "sending" => return Ok(Err("This post is being sent. Remove it once it's on the hub.")),
                Some((_, tries, error)) => *tries > 0 || error.as_deref().is_some_and(|e| e == FEED_NO_ANSWER || e == used_words),
            };
            tx.execute("DELETE FROM feed_files WHERE hub_id=? AND slug=? AND post_id=?", [hub_id, slug, id])?;
            tx.execute("DELETE FROM feed_outbox WHERE id=?", [id])?;
            tx.commit()?;
            Ok(Ok(maybe_there))
        })?;
        got.map_err(|why| Error::Invalid(why.into()))
    }

    /// Durable writes of one kind due now for a hub.
    pub(crate) fn feed_ops_due(&self, hub_id: &str, kind: &str, now_ms: i64) -> Result<Vec<FeedOpOut>> {
        self.with(|c| {
            let mut q = c.prepare(
                "SELECT op, hub_id, slug, kind, args, tries FROM feed_ops WHERE hub_id=? AND kind=? AND next_at<=? ORDER BY created_at, op LIMIT 32",
            )?;
            let rows = q.query_map(params![hub_id, kind, now_ms], op_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// A durable write goes out now.
    pub(crate) fn feed_op_attempt(&self, op: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_ops SET tries=tries+1 WHERE op=?", [op]).map(|_| ()))
    }

    /// No answer, or "later": the same key after the chat's backoff.
    pub(crate) fn feed_op_later(&self, op: &FeedOpOut, now_ms: i64, why: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_ops SET next_at=?2, error=?3 WHERE op=?1", params![op.op, now_ms + backoff_ms(op.tries + 1), why]).map(|_| ()))
    }

    /// `feedSetName`: on a feed not on the hub yet the create step's name
    /// changes here. Otherwise the retry key: the same as an earlier try of
    /// this very value whose answer never came, or a new one (an older try of
    /// another value is dropped: it is another request).
    pub(crate) fn feed_name_step(&self, hub_id: &str, slug: &str, name: Option<&str>, now: &str) -> Result<FeedNameStep> {
        self.feed_value_step(hub_id, slug, "name", serde_json::json!({ "name": name }), now, |tx| {
            tx.execute("UPDATE feeds SET pending_name=?3 WHERE hub_id=?1 AND slug=?2 AND pending_create=1", params![hub_id, slug, name])
        })
    }

    /// `feedSetPicture`: the retry key for this picture (or for a clear), as
    /// for a name. A feed not on the hub yet has no picture to set.
    pub(crate) fn feed_picture_step(&self, hub_id: &str, slug: &str, sha256: Option<&str>, now: &str) -> Result<FeedNameStep> {
        self.feed_value_step(hub_id, slug, "picture", serde_json::json!({ "sha256": sha256 }), now, |_| Ok(0))
    }

    fn feed_value_step(
        &self,
        hub_id: &str,
        slug: &str,
        kind: &str,
        args: Value,
        now: &str,
        pending: impl FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<usize>,
    ) -> Result<FeedNameStep> {
        let args = args.to_string();
        self.with(|c| {
            let tx = c.transaction()?;
            let row: Option<(bool, bool)> =
                tx.query_row("SELECT pending_create, gone FROM feeds WHERE hub_id=? AND slug=?", [hub_id, slug], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((is_pending, gone)) = row else { return Ok(Err("This feed isn't open on this device.")) };
            if gone {
                return Ok(Err("This feed was removed by the hub's operator."));
            }
            if is_pending {
                if pending(&tx)? == 0 {
                    return Ok(Err("Send the first post to create this feed, then change it."));
                }
                tx.commit()?;
                return Ok(Ok(FeedNameStep::Pending));
            }
            let same: Option<String> = tx
                .query_row("SELECT op FROM feed_ops WHERE hub_id=? AND slug=? AND kind=? AND args=?", [hub_id, slug, kind, args.as_str()], |r| r.get(0))
                .optional()?;
            let op = match same {
                Some(op) => op,
                None => {
                    tx.execute("DELETE FROM feed_ops WHERE hub_id=? AND slug=? AND kind=?", [hub_id, slug, kind])?;
                    let op = new_feed_op(if kind == "name" { 'n' } else { 'i' });
                    tx.execute("INSERT INTO feed_ops(op, hub_id, slug, kind, args, created_at) VALUES(?,?,?,?,?,?)", params![op, hub_id, slug, kind, args, now])?;
                    op
                }
            };
            tx.commit()?;
            Ok(Ok(FeedNameStep::Send(op)))
        })?
        .map_err(|why: &str| Error::Invalid(why.into()))
    }

    /// The hub took a name change: who made it and when (A3; the hub's clock).
    pub(crate) fn feed_named(&self, hub_id: &str, slug: &str, op: &str, named: &crate::hub_feeds_write::FeedNamed) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM feed_ops WHERE op=?", [op])?;
            // a later change heard meanwhile (a newer stamp) wins
            tx.execute(
                "UPDATE feeds SET name=?3, name_by=?4, name_at=?5 WHERE hub_id=?1 AND slug=?2 AND (name_at IS NULL OR name_at<=?5)",
                params![hub_id, slug, named.name, named.by, named.at],
            )?;
            tx.commit()
        })
    }

    /// The hub took a picture change (K29): its revision, who and when.
    pub(crate) fn feed_pictured(&self, hub_id: &str, slug: &str, op: &str, meta: &crate::pictures::PictureMeta, by: Option<&str>, at: &str) -> Result<()> {
        let json = serde_json::to_string(meta).unwrap_or_default();
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM feed_ops WHERE op=?", [op])?;
            tx.execute(
                "UPDATE feeds SET picture_meta=?3, picture_by=?4, picture_at=?5 WHERE hub_id=?1 AND slug=?2 AND (picture_at IS NULL OR picture_at<=?5)",
                params![hub_id, slug, json, by, at],
            )?;
            tx.commit()
        })
    }
}

/// What a feed file's preview starts from (`Engine::feed_preview_info`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedPreviewInfo {
    pub name: String,
    pub bytes: u64,
    /// Our own post's file: its preview copy is kept, as a chat's sent picture's is.
    pub own: bool,
    pub sources: Vec<String>,
}

/// A feed file's download (`feed_download_jobs` with its file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedDownloadJob {
    pub local_id: String,
    pub hub_id: String,
    pub slug: String,
    pub post_id: String,
    pub file_id: String,
    pub name: String,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub partial: String,
    pub destination: String,
    pub state: String,
    pub attempt: i64,
    pub confirmed: u64,
    pub copy_key: String,
}

/// A file of a stored post, for opening, previews and media (only a file
/// that is on a stored post of that feed: lead's check 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedFileOfPost {
    pub local_id: String,
    pub file_id: Option<String>,
    pub name: String,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub source: Option<String>,
    pub staged_path: Option<String>,
    pub local_path: Option<String>,
    pub state: String,
    /// Our own post (on the hub, or still in the outbox).
    pub own: bool,
}

const JOB_COLS: &str = "j.local_id, f.hub_id, f.slug, f.post_id, COALESCE(f.file_id, ''), f.name, f.bytes, f.sha256, j.partial, j.destination, j.state, j.attempt, j.confirmed, j.copy_key";

fn job_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FeedDownloadJob> {
    Ok(FeedDownloadJob {
        local_id: r.get(0)?,
        hub_id: r.get(1)?,
        slug: r.get(2)?,
        post_id: r.get(3)?,
        file_id: r.get(4)?,
        name: r.get(5)?,
        bytes: r.get::<_, i64>(6)? as u64,
        sha256: r.get(7)?,
        partial: r.get(8)?,
        destination: r.get(9)?,
        state: r.get(10)?,
        attempt: r.get(11)?,
        confirmed: r.get::<_, i64>(12)? as u64,
        copy_key: r.get(13)?,
    })
}

impl Store {
    /// A file of a stored post of this feed: a live post this device has, or
    /// an own post still in the outbox. None for anything else.
    pub(crate) fn feed_file_of(&self, hub_id: &str, slug: &str, post_id: &str, local_id: &str, me: &str) -> Result<Option<FeedFileOfPost>> {
        self.with(|c| {
            c.query_row(
                "SELECT f.local_id, f.file_id, f.name, f.bytes, f.sha256, f.source, f.staged_path, f.local_path, f.state,
                        COALESCE((SELECT p.sender=?5 FROM feed_posts p WHERE p.hub_id=f.hub_id AND p.slug=f.slug AND p.id=f.post_id), 1)
                   FROM feed_files f
                  WHERE f.hub_id=?1 AND f.slug=?2 AND f.post_id=?3 AND f.local_id=?4
                    AND (EXISTS(SELECT 1 FROM feed_posts p WHERE p.hub_id=f.hub_id AND p.slug=f.slug AND p.id=f.post_id AND p.removed=0)
                      OR EXISTS(SELECT 1 FROM feed_outbox o WHERE o.hub_id=f.hub_id AND o.slug=f.slug AND o.id=f.post_id))",
                params![hub_id, slug, post_id, local_id, me],
                |r| {
                    Ok(FeedFileOfPost {
                        local_id: r.get(0)?,
                        file_id: r.get(1)?,
                        name: r.get(2)?,
                        bytes: r.get::<_, i64>(3)? as u64,
                        sha256: r.get(4)?,
                        source: r.get(5)?,
                        staged_path: r.get(6)?,
                        local_path: r.get(7)?,
                        state: r.get(8)?,
                        own: r.get(9)?,
                    })
                },
            )
            .optional()
        })
    }

    /// `feedDownload`: queue a download of a file of a stored live post. A
    /// finished one is kept unless a fresh copy is asked for; a failed,
    /// cancelled or expired one starts again. False when nothing changed.
    pub(crate) fn queue_feed_download(&self, hub_id: &str, slug: &str, post_id: &str, local_id: &str, partial: &str, dest: &str, fresh: bool) -> Result<bool> {
        let got = self.with(|c| {
            let tx = c.transaction()?;
            let ok: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM feed_files f JOIN feed_posts p ON p.hub_id=f.hub_id AND p.slug=f.slug AND p.id=f.post_id
                   WHERE f.hub_id=? AND f.slug=? AND f.post_id=? AND f.local_id=? AND f.file_id IS NOT NULL AND p.removed=0)",
                [hub_id, slug, post_id, local_id],
                |r| r.get(0),
            )?;
            if !ok {
                return Ok(Err("This file isn't on the hub."));
            }
            let had: Option<String> = tx.query_row("SELECT state FROM feed_download_jobs WHERE local_id=?", [local_id], |r| r.get(0)).optional()?;
            match had.as_deref() {
                Some("queued" | "running") => return Ok(Ok(false)),
                Some("done") if !fresh => return Ok(Ok(false)),
                Some(_) => {
                    let key = if fresh { format!("-{}", uuid::Uuid::new_v4().simple()) } else { String::new() };
                    tx.execute(
                        "UPDATE feed_download_jobs SET partial=?2, destination=?3, state='queued', confirmed=0, validator=NULL, digest=NULL,
                           error=NULL, retry_at=0, restarted=0, copy_key=CASE WHEN ?4='' THEN copy_key ELSE ?4 END WHERE local_id=?1",
                        params![local_id, partial, dest, key],
                    )?;
                }
                None => {
                    tx.execute("INSERT INTO feed_download_jobs(local_id, partial, destination) VALUES(?,?,?)", params![local_id, partial, dest])?;
                }
            }
            tx.execute("UPDATE feed_files SET state='downloading', error=NULL WHERE local_id=?", [local_id])?;
            tx.commit()?;
            Ok(Ok(true))
        })?;
        got.map_err(|why| Error::Invalid(why.into()))
    }

    /// Downloads due now: queued, or left `running` by a worker that ended
    /// without settling it (the process ended, the task panicked), as the
    /// chat's queue takes them. The launcher skips one with a live worker.
    pub(crate) fn feed_downloads_due(&self, now_ms: i64) -> Result<Vec<FeedDownloadJob>> {
        self.with(|c| {
            let mut q = c.prepare(&format!(
                "SELECT {JOB_COLS} FROM feed_download_jobs j JOIN feed_files f ON f.local_id=j.local_id
                  WHERE j.state IN ('queued','running') AND j.retry_at<=? ORDER BY j.retry_at, j.local_id LIMIT 16"
            ))?;
            let rows = q.query_map([now_ms], job_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// One download.
    pub(crate) fn feed_download_job(&self, local_id: &str) -> Result<Option<FeedDownloadJob>> {
        self.with(|c| {
            c.query_row(&format!("SELECT {JOB_COLS} FROM feed_download_jobs j JOIN feed_files f ON f.local_id=j.local_id WHERE j.local_id=?"), [local_id], job_row)
                .optional()
        })
    }

    /// A download starts (again, after a worker that died): its attempt
    /// number, or None when it is neither queued nor left running.
    pub(crate) fn feed_download_begin(&self, local_id: &str) -> Result<Option<i64>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute("UPDATE feed_download_jobs SET state='running', attempt=attempt+1, error=NULL WHERE local_id=? AND state IN ('queued','running')", [local_id])?;
            let a = if n > 0 { Some(tx.query_row("SELECT attempt FROM feed_download_jobs WHERE local_id=?", [local_id], |r| r.get(0))?) } else { None };
            tx.commit()?;
            Ok(a)
        })
    }

    /// Mail's rule (`expire_download_partial`): progress saved more than a day
    /// ago starts over in a new partial; the old one goes to the download
    /// sweeper (trigger `feed_download_partial_replaced`). True when it did.
    pub(crate) fn feed_download_restart_if_old(&self, local_id: &str, attempt: i64, new_partial: &str, now_ms: i64) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE feed_download_jobs SET partial=?3, confirmed=0, updated_ms=?4, error='Starting over: the earlier progress was more than a day old.'
                  WHERE local_id=?1 AND attempt=?2 AND state='running' AND updated_ms<=?4-86400000",
                params![local_id, attempt, new_partial, now_ms],
            )
            .map(|n| n > 0)
        })
    }

    /// A worker ended without settling its download (a panic): it fails with
    /// the chat's words and can be retried. True when it was still running.
    pub(crate) fn feed_download_worker_failed(&self, local_id: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE feed_download_jobs SET state='failed', error='Transfer worker stopped unexpectedly; retry' WHERE local_id=? AND state='running'",
                [local_id],
            )?;
            if n > 0 {
                tx.execute("UPDATE feed_files SET state='failed', error='Transfer worker stopped unexpectedly; retry' WHERE local_id=?", [local_id])?;
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// Whether a finished download may still be published: it is this
    /// attempt's, still running, and its file row is still here (a post
    /// withdrawn meanwhile takes both away).
    pub(crate) fn feed_download_current(&self, local_id: &str, attempt: i64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM feed_download_jobs j JOIN feed_files f ON f.local_id=j.local_id WHERE j.local_id=? AND j.attempt=? AND j.state='running')",
                params![local_id, attempt],
                |r| r.get(0),
            )
        })
    }

    /// The bytes saved so far (durable), for a resume.
    pub(crate) fn feed_download_saved(&self, local_id: &str, attempt: i64, confirmed: u64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feed_download_jobs SET confirmed=?3, updated_ms=CAST(strftime('%s','now') AS INTEGER)*1000 WHERE local_id=?1 AND attempt=?2 AND state='running'",
                params![local_id, attempt, confirmed as i64],
            )
            .map(|_| ())
        })
    }

    /// No answer, or "later": the download waits and resumes from what it saved.
    pub(crate) fn feed_download_later(&self, local_id: &str, attempt: i64, now_ms: i64, why: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE feed_download_jobs SET state='queued', retry_at=?3, error=?4 WHERE local_id=?1 AND attempt=?2 AND state='running'",
                params![local_id, attempt, now_ms + backoff_ms(attempt), why],
            )
            .map(|_| ())
        })
    }

    /// The download ended without the file: `failed` or `expired` (the hub no
    /// longer has it), with why. Says whether it was still this attempt's.
    pub(crate) fn feed_download_ended(&self, local_id: &str, attempt: i64, state: &str, why: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE feed_download_jobs SET state=?3, error=?4, confirmed=0 WHERE local_id=?1 AND attempt=?2 AND state='running'",
                params![local_id, attempt, state, why],
            )?;
            if n > 0 {
                tx.execute("UPDATE feed_files SET state=?2, error=?3 WHERE local_id=?1", params![local_id, state, why])?;
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// The file is saved where the user finds it (a path, or on Android the
    /// platform's own place for it). `export`: the platform's publish key,
    /// whose receipt the chat's export sweeper commits (`export_cleanup`,
    /// with no bytes of ours to delete).
    pub(crate) fn feed_download_done(&self, local_id: &str, attempt: i64, path: &str, export: Option<&str>) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE feed_download_jobs SET state='done', destination=?3, error=NULL WHERE local_id=?1 AND attempt=?2 AND state='running'",
                params![local_id, attempt, path],
            )?;
            if n > 0 {
                tx.execute("UPDATE feed_files SET state='done', local_path=?2, error=NULL WHERE local_id=?1", params![local_id, path])?;
                if let Some(key) = export {
                    tx.execute("INSERT OR IGNORE INTO export_cleanup(key, source, local_id) VALUES(?1, '', ?2)", params![key, local_id])?;
                }
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// Whether a post is still kept: live in `feed_posts`, or ours in the outbox.
    pub(crate) fn feed_post_kept(&self, hub_id: &str, slug: &str, post_id: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM feed_posts WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0)
                     OR EXISTS(SELECT 1 FROM feed_outbox WHERE hub_id=?1 AND slug=?2 AND id=?3)",
                [hub_id, slug, post_id],
                |r| r.get(0),
            )
        })
    }

    /// The hub no longer has a feed file (410 on a read of it).
    pub(crate) fn feed_file_expired(&self, local_id: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_files SET state='expired' WHERE local_id=? AND state IN ('remote','cancelled','failed')", [local_id]).map(|_| ()))
    }

    /// `feedCancelTransfer` on a download: it stops and can be asked again.
    pub(crate) fn feed_cancel_download(&self, local_id: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute("UPDATE feed_download_jobs SET state='cancelled', error=NULL WHERE local_id=? AND state IN ('queued','running')", [local_id])?;
            if n > 0 {
                tx.execute("UPDATE feed_files SET state='cancelled', error=NULL WHERE local_id=?", [local_id])?;
            }
            tx.commit()?;
            Ok(n > 0)
        })
    }

    /// The download state of a feed's files (the window's `FeedFile.download`).
    pub fn feed_download_status(&self, hub_id: &str, slug: &str) -> Result<Vec<(String, DownloadStatus)>> {
        self.with(|c| {
            let mut q = c.prepare(
                "SELECT j.local_id, j.restarted, j.state, j.confirmed, j.retry_at, j.error FROM feed_download_jobs j
                   JOIN feed_files f ON f.local_id=j.local_id WHERE f.hub_id=? AND f.slug=?",
            )?;
            let rows = q
                .query_map([hub_id, slug], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        DownloadStatus { restarted: r.get(1)?, state: r.get(2)?, confirmed: r.get::<_, i64>(3)? as u64, retry_at: r.get::<_, i64>(4)? as u64, error: r.get(5)? },
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// A post's text as `feedBody` answers it: the whole text when this device
    /// has it (a short post, or a long one fetched before), else None with
    /// whether the post is long. Err when no live post has that id.
    pub(crate) fn feed_post_text(&self, hub_id: &str, slug: &str, post_id: &str) -> Result<Option<std::result::Result<String, ()>>> {
        self.with(|c| {
            c.query_row(
                "SELECT body, body_bytes, full_body, removed FROM feed_posts WHERE hub_id=? AND slug=? AND id=?",
                [hub_id, slug, post_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, bool>(3)?)),
            )
            .optional()
            .map(|row| {
                row.and_then(|(body, long, full, removed)| match (removed, full, long) {
                    (true, _, _) => None,
                    (false, Some(full), _) => Some(Ok(full)),
                    (false, None, None) => Some(Ok(body)),
                    (false, None, Some(_)) => Some(Err(())),
                })
            })
        })
    }

    /// Keep a long post's whole text (P1); a removed post keeps nothing.
    pub(crate) fn feed_keep_full_body(&self, hub_id: &str, slug: &str, post_id: &str, text: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_posts SET full_body=?4 WHERE hub_id=?1 AND slug=?2 AND id=?3 AND removed=0", params![hub_id, slug, post_id, text]).map(|_| ()))
    }
}

impl Store {
    /// K30: a feed post's file failed (an upload, or a download when
    /// `download`): its "failed file" notice is owed, once per episode, as
    /// for a chat's message (transfer_failures.rs `queue`).
    pub(crate) fn feed_failure_note(&self, hub_id: &str, slug: &str, post_id: &str, why: &str, download: bool) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT OR IGNORE INTO feed_transfer_failures(hub_id, slug, post_id) SELECT ?1, ?2, ?3 WHERE EXISTS(SELECT 1 FROM feeds WHERE hub_id=?1 AND slug=?2)",
                [hub_id, slug, post_id],
            )?;
            tx.execute(
                "UPDATE feed_transfer_failures SET pending=1, download=CASE WHEN error IS NULL THEN ?5 ELSE download END, error=COALESCE(error, ?4)
                  WHERE hub_id=?1 AND slug=?2 AND post_id=?3 AND delivered=0 AND attempts<10",
                params![hub_id, slug, post_id, why, download],
            )?;
            tx.commit()
        })
    }


    /// The notices due now, each as the platform gets it (`peer` is the feed's
    /// key, `message_id` the post's id), with the feed it is about.
    pub(crate) fn feed_failures_due(&self, now_ms: i64) -> Result<Vec<(TransferFailure, String, String)>> {
        self.with(|c| {
            let mut q = c.prepare(
                "SELECT hub_id, slug, post_id, episode, attempts, COALESCE(error, ''), download FROM feed_transfer_failures
                  WHERE pending=1 AND retry_at<=? ORDER BY retry_at, post_id LIMIT 16",
            )?;
            let rows = q
                .query_map([now_ms], |r| {
                    let (hub_id, slug): (String, String) = (r.get(0)?, r.get(1)?);
                    Ok((
                        TransferFailure {
                            message_id: r.get(2)?,
                            peer: feed_key(&hub_id, &slug),
                            episode: r.get(3)?,
                            attempts: r.get(4)?,
                            error: r.get(5)?,
                            download: r.get(6)?,
                        },
                        hub_id,
                        slug,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// The platform took the notice (or refused it: it is tried again later).
    pub(crate) fn feed_failure_settled(&self, hub_id: &str, slug: &str, n: &TransferFailure, delivered: bool, now_ms: i64) -> Result<()> {
        self.with(|c| {
            if delivered {
                c.execute(
                    "UPDATE feed_transfer_failures SET pending=0, delivered=1 WHERE hub_id=? AND slug=? AND post_id=? AND episode=?",
                    params![hub_id, slug, n.message_id, n.episode],
                )
            } else {
                c.execute(
                    "UPDATE feed_transfer_failures SET attempts=attempts+1, retry_at=?5,
                       pending=CASE WHEN attempts+1>=10 THEN 0 ELSE pending END WHERE hub_id=?1 AND slug=?2 AND post_id=?3 AND episode=?4",
                    params![hub_id, slug, n.message_id, n.episode, now_ms + backoff_ms(n.attempts + 1)],
                )
            }
            .map(|_| ())
        })
    }
}

#[cfg(test)]
impl Store {
    /// Tests: mark a feed confirmed in the create step and not on the hub yet.
    pub(crate) fn feed_test_pending(&self, hub_id: &str, slug: &str, name: Option<&str>) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE feeds SET pending_create=1, pending_name=?3 WHERE hub_id=?1 AND slug=?2", params![hub_id, slug, name]).map(|_| ())
        })
    }

    /// Tests: every waiting reaction and durable write is due now.
    pub(crate) fn feed_test_due_now(&self) -> Result<()> {
        self.with(|c| c.execute_batch("UPDATE feed_pending_reactions SET next_at=0; UPDATE feed_ops SET next_at=0;"))
    }

    /// Tests: a feed's name, who set it and when.
    pub(crate) fn feed_test_name(&self, hub_id: &str, slug: &str) -> Result<(Option<String>, Option<String>, Option<String>)> {
        self.with(|c| c.query_row("SELECT name, name_by, name_at FROM feeds WHERE hub_id=? AND slug=?", [hub_id, slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))
    }

    /// Tests: the bytes a download saved before.
    pub(crate) fn feed_test_download_saved(&self, local_id: &str, confirmed: u64) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_download_jobs SET confirmed=? WHERE local_id=?", params![confirmed as i64, local_id]).map(|_| ()))
    }

    /// Tests: when a download's progress was last saved.
    pub(crate) fn feed_test_download_age(&self, local_id: &str, updated_ms: i64) -> Result<()> {
        self.with(|c| c.execute("UPDATE feed_download_jobs SET updated_ms=? WHERE local_id=?", params![updated_ms, local_id]).map(|_| ()))
    }

    /// Tests: a feed's pending flags.
    pub(crate) fn feed_test_pending_flags(&self, hub_id: &str, slug: &str) -> Result<(bool, Option<String>)> {
        self.with(|c| c.query_row("SELECT pending_create, pending_name FROM feeds WHERE hub_id=? AND slug=?", [hub_id, slug], |r| Ok((r.get(0)?, r.get(1)?))))
    }
}

/// What `feedPicture` starts from (`Store::feed_picture_kept`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedPictureKept {
    /// The feed's row on this device, if it has one: its picture's metadata
    /// and when the hub last said the picture changed (`picture_at`).
    pub row: Option<(Option<crate::pictures::PictureMeta>, Option<String>)>,
    /// The picture kept here (bytes, or a clear's record) and its time.
    pub kept: Option<(crate::pictures::PictureRecord, String)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptFeedPicture {
    record: crate::pictures::PictureRecord,
    at: String,
}

/// At most 80 feeds' pictures are kept (as for threads). Over that, the
/// oldest kept for feeds with no row here go first (K68); the oldest of the
/// others only when a feed with a row is being kept (`rows_too`).
fn trim_feed_pictures(tx: &rusqlite::Transaction, rows_too: bool) -> rusqlite::Result<()> {
    const KEEP: usize = 80;
    let kept: Vec<(i64, String)> = tx
        .prepare("SELECT rowid, key FROM meta WHERE key LIKE 'feed_picture.data.%' ORDER BY rowid")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut over = kept.len().saturating_sub(KEEP);
    if over == 0 {
        return Ok(());
    }
    let (mut rowless, mut with_row) = (vec![], vec![]);
    for (rowid, key) in kept {
        let mut parts = key.trim_start_matches("feed_picture.data.").splitn(3, '\n');
        let (_owner, hub_id, slug) = (parts.next(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let has_row: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM feeds WHERE hub_id=? AND slug=?)", [hub_id, slug], |r| r.get(0))?;
        if has_row {
            with_row.push(rowid)
        } else {
            rowless.push(rowid)
        }
    }
    let order = rowless.into_iter().chain(if rows_too { with_row } else { vec![] });
    for rowid in order {
        if over == 0 {
            break;
        }
        tx.execute("DELETE FROM meta WHERE rowid=?", [rowid])?;
        over -= 1;
    }
    Ok(())
}

/// Where a feed picture is kept: per identity and feed, as a thread's is.
fn feed_picture_data_key(owner: &str, hub_id: &str, slug: &str) -> String {
    format!("feed_picture.data.{owner}\n{hub_id}\n{slug}")
}

impl Store {
    /// The feed's word on its picture and the picture kept for it.
    pub(crate) fn feed_picture_kept(&self, owner: &str, hub_id: &str, slug: &str) -> Result<FeedPictureKept> {
        self.with(|c| {
            let row: Option<(Option<String>, Option<String>)> = c
                .query_row("SELECT picture_meta, picture_at FROM feeds WHERE hub_id=? AND slug=?", [hub_id, slug], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let kept: Option<String> =
                c.query_row("SELECT value FROM meta WHERE key=?", [feed_picture_data_key(owner, hub_id, slug)], |r| r.get(0)).optional()?;
            Ok(FeedPictureKept {
                row: row.map(|(m, at)| (m.and_then(|j| serde_json::from_str(&j).ok()), at)),
                kept: kept.and_then(|j| serde_json::from_str::<KeptFeedPicture>(&j).ok()).map(|k| (k.record, k.at)),
            })
        })
    }

    /// Tests: keep `record` as the picture of a feed for `owner`, as `feedPicture` does.
    #[cfg(test)]
    pub(crate) fn keep_feed_picture_for_test(&self, owner: &str, hub_id: &str, slug: &str, record: &crate::pictures::PictureRecord) {
        self.keep_feed_picture(owner, hub_id, slug, record, None, "2026-12-17T10:00:00.000Z").unwrap();
    }

    /// Keep a verified picture (or a clear's record) the hub gave or took,
    /// at most 80 feeds' pictures as for threads, and move the feed's row
    /// to it unless the row already knows a later one. Returns whether the
    /// row changed.
    pub(crate) fn keep_feed_picture(
        &self,
        owner: &str,
        hub_id: &str,
        slug: &str,
        record: &crate::pictures::PictureRecord,
        by: Option<&str>,
        at: &str,
    ) -> Result<bool> {
        let kept = serde_json::to_string(&KeptFeedPicture { record: record.clone(), at: at.to_owned() }).unwrap_or_default();
        let meta = serde_json::to_string(&record.meta).unwrap_or_default();
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![feed_picture_data_key(owner, hub_id, slug), kept],
            )?;
            trim_feed_pictures(&tx, true)?;
            let moved = tx.execute(
                "UPDATE feeds SET picture_meta=?3, picture_by=?4, picture_at=?5 WHERE hub_id=?1 AND slug=?2
                   AND (picture_at IS NULL OR picture_at<=?5)
                   AND (picture_meta IS NULL OR json_extract(picture_meta, '$.revision')<=?6)
                   AND (picture_meta IS NOT ?3 OR picture_by IS NOT ?4 OR picture_at IS NOT ?5)",
                params![hub_id, slug, meta, by, at, record.meta.revision],
            )?;
            tx.commit()?;
            Ok(moved > 0)
        })
    }

    /// K68: keep the picture (or a clear's record) of a feed this device
    /// holds no row for, at `at`. It moves no row, and never pushes out the
    /// picture of a feed that has one.
    pub(crate) fn keep_unlisted_feed_picture(&self, owner: &str, hub_id: &str, slug: &str, record: &crate::pictures::PictureRecord, at: &str) -> Result<()> {
        let kept = serde_json::to_string(&KeptFeedPicture { record: record.clone(), at: at.to_owned() }).unwrap_or_default();
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![feed_picture_data_key(owner, hub_id, slug), kept],
            )?;
            trim_feed_pictures(&tx, false)?;
            tx.commit()
        })
    }

    /// The hub has no picture for this feed (never set, or no such feed).
    pub(crate) fn drop_feed_picture(&self, owner: &str, hub_id: &str, slug: &str) -> Result<()> {
        self.with(|c| c.execute("DELETE FROM meta WHERE key=?", [feed_picture_data_key(owner, hub_id, slug)]).map(|_| ()))
    }
}

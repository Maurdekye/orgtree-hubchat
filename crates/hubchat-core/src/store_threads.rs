//! The thread catalog (Mail hub 2.7.0, feature `threads`; docs/threads.md):
//! each hub's word on the threads we have with a contact, kept per hub and
//! merged for the window. A thread's messages are an ordinary chat whose key
//! is `<contact>/<thread>` (`crate::chat`).
use super::*;

use crate::hub_threads::{HubThread, ThreadActiveMap, ThreadChange};
use crate::pictures::{PictureMeta, PictureRecord};

/// A thread as the window shows it: one row for the same name with the same
/// contact, whichever of our hubs hold it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Thread {
    /// Its chat key, `<contact>/<thread>`.
    pub key: String,
    pub contact: String,
    pub thread: String,
    /// Merged open/closed state across holding hubs by newest
    /// clock-offset-normalized `state_at` (exact ties stay open). A close or
    /// reopen picked here counts at once, before its hubs have taken it.
    pub open: bool,
    /// The hubs that hold it, by address.
    pub hubs: Vec<String>,
    /// Which conversation this is, as an opaque word this device made when
    /// the first of our hubs named the thread. It stays while any hub
    /// still holds the thread (a hub that joins or leaves does not change
    /// it) and ends with `dissolve`: a thread made later under the same
    /// name has another. A message box says it with what it saves
    /// (`set_draft_of`).
    pub of: String,
    /// The other side is active in this thread right now on any hub that holds
    /// it (Mail hub 2.8.0, feature `client_kinds`).
    pub active: bool,
    /// The latest last-active time any hub says for the other side in this
    /// thread (Mail hub 2.8.0).
    pub active_at: Option<String>,
    /// The hub that said `active_at`: the time is on its clock, so the UI
    /// words it against that hub's clock offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_hub: Option<String>,
    pub created_by: Option<String>,
    pub created_at: Option<String>,
    pub state_by: Option<String>,
    pub state_at: Option<String>,
    /// The contact's DM was closed on this device ("Close DM"): the window
    /// lists none of its chats until mail comes. Apart from that, a thread
    /// shows with its contact even when no message was ever exchanged
    /// (review 2026-12-04, finding 4).
    pub closed_dm: bool,
    /// Active winning picture metadata across hubs (Mail hub 2.8.0+, `thread_pictures`);
    /// None when unset or when the winning revision is a removal tombstone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureMeta>,
}

/// One hub's copy of a thread.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadOn {
    pub hub: String,
    pub id: String,
    pub open: bool,
    pub rev: i64,
    /// A close (false) or reopen (true) picked here that the hub is still
    /// to be told.
    pub owed: Option<bool>,
    /// The close (false) or reopen (true) the hub is being asked for right
    /// now: its answer has not come yet.
    pub telling: Option<bool>,
    pub peer_owner: Option<String>,
    pub picture: Option<PictureMeta>,
}

/// One durable pending move creating/adopting a thread on a newly pinned hub.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThreadMove {
    pub contact: String,
    pub thread: String,
    pub target_hub: String,
    pub thread_of: String,
    pub op: String,
    pub priority: i64,
    pub state: String,
    pub refusal_code: Option<String>,
    pub attempts: i64,
    pub next_try_at: i64,
    pub last_error: Option<String>,
}

fn thread_owner_matches(c: &rusqlite::Connection, owner: &str) -> rusqlite::Result<bool> {
    Ok(c.query_row("SELECT value FROM meta WHERE key='identity.address'", [], |r| r.get::<_, String>(0))
        .optional()?
        .as_deref()
        == Some(owner))
}

fn parse_pic_meta(raw: Option<String>) -> Option<PictureMeta> {
    raw.and_then(|s| serde_json::from_str::<PictureMeta>(&s).ok())
        .map(|mut m| { m.picture_owner = None; m })
        .filter(PictureMeta::valid)
}

fn thread_pic_data_key(owner: &str, contact: &str, thread: &str, hub: &str, id: &str, peer_owner: &str) -> String {
    format!("thread_picture.data.{owner}\n{}\n{hub}\n{id}\n{peer_owner}", crate::chat::key(contact, Some(thread)))
}

fn purge_thread_pic_data_for_chat(tx: &rusqlite::Transaction<'_>, contact: &str, thread: &str) -> rusqlite::Result<()> {
    let needle = format!("\n{}\n", crate::chat::key(contact, Some(thread)));
    tx.execute("DELETE FROM meta WHERE key LIKE 'thread_picture.data.%' AND instr(key, ?1) > 0", [needle])?;
    Ok(())
}

fn purge_thread_pic_data_for_row(tx: &rusqlite::Transaction<'_>, hub: &str, contact: &str, thread: &str) -> rusqlite::Result<()> {
    let needle = format!("\n{}\n{hub}\n", crate::chat::key(contact, Some(thread)));
    tx.execute("DELETE FROM meta WHERE key LIKE 'thread_picture.data.%' AND instr(key, ?1) > 0", [needle])?;
    Ok(())
}

fn purge_thread_pic_data_for_hub(tx: &rusqlite::Transaction<'_>, hub: &str) -> rusqlite::Result<()> {
    let needle = format!("\n{hub}\n");
    tx.execute("DELETE FROM meta WHERE key LIKE 'thread_picture.data.%' AND instr(key, ?1) > 0", [needle])?;
    Ok(())
}

/// Where this device's thread news from the hub stands (its cursor).
pub(crate) fn threads_cursor_key(url: &str) -> String {
    format!("threads.cursor.{url}")
}

/// The hub's threads are still to be sorted out of the mail this device
/// stored flat before it knew threads (migration 26; engine_threads).
pub(crate) fn threads_refile_key(url: &str) -> String {
    format!("threads.refile_due.{url}")
}

/// Whether `url` has already been seen advertising Mail hub 2.9.0+ `thread_pictures`.
/// Transitioning to supported atomically deletes `threads.cursor.<url>` so upgrading
/// clients (and live hubs upgrading 2.8.0 -> 2.9.0) replay thread news once to backfill
/// `picture_meta` and `peer_owner`.
pub(crate) fn hub_thread_pictures_key(url: &str) -> String {
    format!("hub.thread_pictures.{url}")
}

/// Whether each question of chat `key` still waits, by the taskbar's rule
/// (taskbar_later_reply.sql): for after messages moved between chats.
fn retime_attention(tx: &rusqlite::Connection, key: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE taskbar_questions SET pending=NOT (
           EXISTS(SELECT 1 FROM messages a WHERE a.peer=taskbar_questions.peer AND a.outgoing=1
             AND a.created_at>(SELECT created_at FROM messages WHERE id=taskbar_questions.id))
           OR EXISTS(SELECT 1 FROM messages a WHERE a.peer=taskbar_questions.peer AND a.outgoing=1
             AND a.id IN (SELECT id FROM messages WHERE reply_to=taskbar_questions.id
                          UNION SELECT message_id FROM reply_links WHERE target=taskbar_questions.id)))
         WHERE peer=?",
        [key],
    )?;
    Ok(())
}

/// A stored message belongs to chat `key` after all (a device that kept
/// thread mail flat before it knew threads; a hub's word on where a message
/// is): it moves there with its question mark. Nothing is notified again.
pub(super) fn refile_one(tx: &rusqlite::Connection, id: &str, from: &str, key: &str) -> rusqlite::Result<()> {
    if from == key {
        return Ok(());
    }
    tx.execute("UPDATE messages SET peer=? WHERE id=?", [key, id])?;
    tx.execute("UPDATE taskbar_questions SET peer=? WHERE id=?", [key, id])?;
    retime_attention(tx, from)?;
    retime_attention(tx, key)?;
    // it is on screen where it now belongs, as it was where it came from
    if let Some(ms) = tx
        .query_row("SELECT created_at FROM messages WHERE id=?", [id], |r| r.get::<_, String>(0))
        .optional()?
        .as_deref()
        .and_then(history_ms)
    {
        let shown = match tx.query_row("SELECT value FROM meta WHERE key=?", [format!("history.floor.{from}")], |r| r.get::<_, String>(0)).optional()? {
            None => false,
            Some(v) if v == "all" => true,
            Some(v) => v.parse::<i64>().is_ok_and(|floor| ms >= floor),
        };
        if shown {
            merge_history_floor(tx, key, Some(ms))?;
        }
    }
    Ok(())
}

/// A thread is gone from every hub that held it. What was received and what
/// was sent in it is the contact's main conversation again (the hub put its
/// mail there, or holds none).
///
/// What was NEVER SENT stays the removed thread's own (review 2026-12-04,
/// finding 1): a queued or half-sent message was written for that thread and
/// may go nowhere else, least of all into the main conversation as a plain
/// message, and neither may its draft. Those rows and the draft move to a
/// chat of their own (`chat::gone`), where the unsent rows stop as failed
/// with words the reader can act on. Its name is no thread name, so nothing
/// there can be sent or retried, and a thread made later under the same name
/// starts with neither the old draft nor the old messages. The main
/// conversation's own draft is not touched.
fn dissolve(tx: &rusqlite::Transaction<'_>, contact: &str, thread: &str) -> rusqlite::Result<()> {
    let key = crate::chat::key(contact, Some(thread));
    // the conversation ends here: a thread made later under the name is another (`Thread.of`)
    tx.execute("DELETE FROM meta WHERE key=?", [of_key(contact, thread)])?;
    tx.execute("DELETE FROM pending_thread_moves WHERE contact=? AND thread=?", [contact, thread])?;
    purge_thread_pic_data_for_chat(tx, contact, thread)?;
    let unsent: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages WHERE peer=?1 AND outgoing=1 AND state IN ('queued','sending','failed'))
             OR EXISTS(SELECT 1 FROM drafts WHERE peer=?1) OR EXISTS(SELECT 1 FROM draft_answers WHERE peer=?1)",
        [key.as_str()],
        |r| r.get(0),
    )?;
    if unsent {
        let counter = format!("threads.gone.{key}");
        let n = tx.query_row("SELECT value FROM meta WHERE key=?", [counter.as_str()], |r| r.get::<_, String>(0)).optional()?.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0) + 1;
        tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?, ?)", params![counter, n.to_string()])?;
        let left = crate::chat::key(contact, Some(&crate::chat::gone(thread, n)));
        tx.execute(
            "UPDATE messages SET peer=?2, error=CASE WHEN state IN ('queued','sending') THEN ?3 ELSE error END, state='failed'
              WHERE peer=?1 AND outgoing=1 AND state IN ('queued','sending','failed')",
            params![key, left, crate::chat::THREAD_GONE],
        )?;
        // The draft becomes an unsent message of what is left, stopped like the others. A draft alone has no
        // chat to show it in (the list is made of messages) and the box that would show it is not there for
        // what is left of a thread: as a message it is found, read and copied, after a restart too (review
        // 2026-12-04). Its draft row goes, so no box can bring it back.
        let draft: Option<String> = tx.query_row("SELECT body FROM drafts WHERE peer=?", [key.as_str()], |r| r.get(0)).optional()?;
        if let Some(body) = draft.filter(|b| !b.trim().is_empty()) {
            let now = crate::engine::now();
            tx.execute(
                "INSERT INTO messages(id, peer, outgoing, body, kind, reply_to, sent_at, created_at, state, error)
                 VALUES(?,?,1,?,NULL,NULL,?,?,'failed',?)",
                params![uuid::Uuid::new_v4().to_string(), left, body, now, now, crate::chat::THREAD_GONE],
            )?;
        }
        tx.execute("DELETE FROM drafts WHERE peer=?", [key.as_str()])?;
        tx.execute("UPDATE draft_answers SET peer=?2 WHERE peer=?1", [key.as_str(), left.as_str()])?;
    }
    tx.execute("UPDATE messages SET peer=?2 WHERE peer=?1", [key.as_str(), contact])?;
    tx.execute("UPDATE taskbar_questions SET peer=?2 WHERE peer=?1", [key.as_str(), contact])?;
    retime_attention(tx, contact)?;
    tx.execute("DELETE FROM history_marks WHERE peer=?", [key.as_str()])?;
    tx.execute("DELETE FROM pending_chat_deletes WHERE peer=?", [key.as_str()])?;
    // Hub pins belong to the contact (never a thread), so dissolving a thread keeps the contact's pin.
    tx.execute("DELETE FROM meta WHERE key IN (?1, ?2)", [format!("history.floor.{key}"), format!("history.whole.{key}")])?;
    Ok(())
}

/// Hub `url` is being removed from this device: its copies of threads go, and a thread no other hub holds is
/// dissolved as when its hub removes it (history joins the main conversation, what was never sent stays under
/// what is left of it, and the conversation's word ends, so a thread made later under the name is another).
/// Called before the hub's row is deleted, which would only drop the rows (review 2026-12-04, HC-20).
/// Returns the chats whose rows changed (a dissolved thread's own chat and its contact's main conversation), for
/// the window to read again (review 2026-12-04, HC-21).
pub(crate) fn forget_hub(tx: &rusqlite::Transaction<'_>, url: &str) -> rusqlite::Result<Vec<String>> {
    let held: Vec<(String, String)> = {
        let mut st = tx.prepare("SELECT contact, thread FROM threads WHERE hub=?")?;
        let rows = st.query_map([url], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute("DELETE FROM threads WHERE hub=?", [url])?;
    purge_thread_pic_data_for_hub(tx, url)?;
    let mut touched = std::collections::BTreeSet::new();
    for (contact, thread) in held {
        if !held_elsewhere(tx, url, &contact, &thread)? {
            dissolve(tx, &contact, &thread)?;
            touched.insert(contact.clone());
        }
        touched.insert(crate::chat::key(&contact, Some(&thread)));
    }
    Ok(touched.into_iter().collect())
}

/// The hubs that hold a thread, each with its id of it, as JSON `{"<hub>": "<id>"}`.
pub(crate) fn ids_json(c: &rusqlite::Connection, contact: &str, thread: &str) -> rusqlite::Result<String> {
    let mut st = c.prepare("SELECT hub, id FROM threads WHERE contact=? AND thread=? ORDER BY hub")?;
    let rows = st.query_map([contact, thread], |r| Ok((r.get::<_, String>(0)?, serde_json::Value::String(r.get(1)?))))?;
    let map: serde_json::Map<String, serde_json::Value> = rows.collect::<rusqlite::Result<_>>()?;
    Ok(serde_json::Value::Object(map).to_string())
}

/// `ids_json`, with the ids a send was admitted with for the hubs that held the thread then.
pub(crate) fn ids_since(c: &rusqlite::Connection, contact: &str, thread: &str, of: Option<&Admitted>) -> rusqlite::Result<String> {
    let now = ids_json(c, contact, thread)?;
    let Some(of) = of else { return Ok(now) };
    let read = |s: &str| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(s).unwrap_or_default();
    let mut ids = read(&now);
    ids.extend(read(&of.ids));
    Ok(serde_json::Value::Object(ids).to_string())
}

/// Where `Thread.of` of a conversation is kept (the `meta` table).
fn of_key(contact: &str, thread: &str) -> String {
    format!("threads.of.{}", crate::chat::key(contact, Some(thread)))
}

/// `Thread.of` for one thread (None: no hub holds it).
pub(crate) fn of(c: &rusqlite::Connection, contact: &str, thread: &str) -> rusqlite::Result<Option<String>> {
    let held: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM threads WHERE contact=? AND thread=?)", [contact, thread], |r| r.get(0))?;
    if !held {
        return Ok(None);
    }
    let word: Option<String> = c.query_row("SELECT value FROM meta WHERE key=?", [of_key(contact, thread)], |r| r.get(0)).optional()?;
    Ok(Some(word.unwrap_or_default()))
}

/// What `Store::pick_thread_open` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    /// recorded for the thread's hubs
    Owed,
    /// no hub holds a thread of that name
    Gone,
    /// the thread there now is not the conversation the choice was made on
    Other,
}

/// A thread as a send was admitted for it (`Store::thread_admitted`): which conversation (`Thread.of`) and
/// the hubs that held it then, each with its id (JSON, as `messages.thread_ids` keeps it).
#[derive(Debug, Clone, PartialEq)]
pub struct Admitted {
    pub of: String,
    pub ids: String,
}

/// What the send worker may do with a queued thread message on one hub (`Store::thread_send_ref`).
#[derive(Debug, Clone, PartialEq)]
pub enum SendRef {
    /// send it, as the thread with this id on that hub
    As(String),
    /// the row is no longer this chat's to send (deleted, or what is left of a removed thread): leave it
    NotMine,
    /// that hub does not hold the thread the message was written for
    NotThere,
}

fn held_elsewhere(tx: &rusqlite::Transaction<'_>, hub: &str, contact: &str, thread: &str) -> rusqlite::Result<bool> {
    tx.query_row("SELECT EXISTS(SELECT 1 FROM threads WHERE contact=?1 AND thread=?2 AND hub<>?3)", [contact, thread, hub], |r| r.get(0))
}

/// Returns whether an earlier thread of the name was dissolved (its history joined the main conversation).
pub(super) fn put(tx: &rusqlite::Transaction<'_>, hub: &str, t: &HubThread) -> rusqlite::Result<bool> {
    let inc_owner = t.peer_owner.as_deref().filter(|s| crate::pictures::valid_owner(s));
    let inc_pic = t.picture.as_ref().and_then(|p| {
        let mut p = p.clone();
        p.picture_owner = None;
        p.valid().then_some(p)
    });
    // the same name under another id is another thread: the old one went
    // while this device was away
    let old: Option<(String, Option<String>, Option<String>)> = tx
        .query_row("SELECT id, peer_owner, picture_meta FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, &t.with, &t.thread], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let mut dissolved = false;
    let mut clear_pic_bytes = false;
    let mut same_row_old: Option<(Option<String>, Option<PictureMeta>)> = None;
    if let Some((old_id, old_owner, old_pic_raw)) = old {
        if old_id != t.id {
            tx.execute("DELETE FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, &t.with, &t.thread])?;
            purge_thread_pic_data_for_row(tx, hub, &t.with, &t.thread)?;
            if !held_elsewhere(tx, hub, &t.with, &t.thread)? {
                dissolve(tx, &t.with, &t.thread)?;
                dissolved = true;
            }
        } else {
            same_row_old = Some((old_owner, parse_pic_meta(old_pic_raw)));
        }
    }
    let (next_owner, next_pic) = match same_row_old {
        None => (inc_owner.map(str::to_owned), inc_pic),
        Some((old_owner, old_pic)) => {
            if let (Some(inc), Some(prev)) = (inc_owner, old_owner.as_deref()) {
                if inc != prev {
                    // Peer address turnover on this hub: never inherit previous owner's picture or bytes.
                    clear_pic_bytes = true;
                    (Some(inc.to_owned()), inc_pic)
                } else {
                    let chosen = match (old_pic, inc_pic) {
                        (Some(o), Some(n)) if n.revision > o.revision => { clear_pic_bytes = true; Some(n) }
                        (None, Some(n)) => { clear_pic_bytes = true; Some(n) }
                        (o, _) => o,
                    };
                    (Some(prev.to_owned()), chosen)
                }
            } else {
                let merged_owner = inc_owner.map(str::to_owned).or(old_owner);
                let chosen = match (old_pic, inc_pic) {
                    (Some(o), Some(n)) if n.revision > o.revision => { clear_pic_bytes = true; Some(n) }
                    (None, Some(n)) => { clear_pic_bytes = true; Some(n) }
                    (o, _) => o,
                };
                (merged_owner, chosen)
            }
        }
    };
    let next_pic_json = next_pic.as_ref().map(|p| serde_json::to_string(p).unwrap());
    let updated = tx.execute(
        "INSERT INTO threads(hub, contact, thread, id, open, rev, created_by, created_at, state_by, state_at, active_at, peer_owner, picture_meta)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(hub, contact, thread) DO UPDATE SET open=excluded.open, rev=excluded.rev,
           created_by=excluded.created_by, created_at=excluded.created_at, state_by=excluded.state_by,
           state_at=excluded.state_at, active_at=excluded.active_at, peer_owner=excluded.peer_owner,
           picture_meta=excluded.picture_meta, stale=0,
           -- what was picked here is done once the hub says the same
           owed=CASE WHEN threads.owed=excluded.open THEN NULL ELSE threads.owed END,
           owed_rev=CASE WHEN threads.owed=excluded.open THEN NULL ELSE threads.owed_rev END,
           owed_at=CASE WHEN threads.owed=excluded.open THEN NULL ELSE threads.owed_at END
         -- a row from before the hub's news started over takes its word whatever its rev
         WHERE excluded.rev >= threads.rev OR threads.stale=1",
        params![hub, t.with, t.thread, t.id, t.open(), t.rev, t.created_by, t.created_at, t.state_by, t.state_at, t.active_at, next_owner, next_pic_json],
    )?;
    if updated > 0 && clear_pic_bytes {
        purge_thread_pic_data_for_row(tx, hub, &t.with, &t.thread)?;
    }
    // If this hub reports a state_at strictly newer than a sibling hub's unconfirmed opposite local pick
    // (e.g., we closed while sibling was offline, then the peer reopened on this hub at a later time),
    // clear that stale opposite debt on the sibling so reconnecting doesn't undo the newer remote state.
    if updated > 0 {
        if let Some(hub_ms) = t.state_at.as_deref().and_then(history_ms) {
            let offset_ms: i64 = tx
                .query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key=?", [format!("hub.clock_offset_ms.{hub}")], |r| r.get(0))
                .optional()?
                .unwrap_or(0);
            let adj_ms = hub_ms.saturating_sub(offset_ms);
            let siblings: Vec<(String, bool, Option<String>)> = {
                let mut st = tx.prepare("SELECT hub, owed, owed_at FROM threads WHERE contact=? AND thread=? AND hub<>? AND owed IS NOT NULL")?;
                let rows = st.query_map([t.with.as_str(), t.thread.as_str(), hub], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for (sib_hub, sib_owed, sib_owed_at) in siblings {
                if sib_owed != t.open() && sib_owed_at.as_deref().and_then(history_ms).is_some_and(|oms| adj_ms > oms) {
                    tx.execute(
                        "UPDATE threads SET owed=NULL, owed_rev=NULL, owed_at=NULL WHERE hub=? AND contact=? AND thread=?",
                        params![sib_hub, t.with, t.thread],
                    )?;
                }
            }
        }
    }
    // the conversation's own word, made once and kept while any hub holds the thread
    tx.execute("INSERT OR IGNORE INTO meta(key, value) VALUES(?, ?)", params![of_key(&t.with, &t.thread), uuid::Uuid::new_v4().simple().to_string()])?;
    Ok(dissolved)
}

fn merged_threads_conn(c: &rusqlite::Connection, contact_filter: Option<&str>) -> rusqlite::Result<Vec<Thread>> {
    let sql = if contact_filter.is_some() {
        "SELECT contact, thread, hub, open, owed, telling, owed_at, active_now, active_at, created_by, created_at, state_by, state_at,
                EXISTS(SELECT 1 FROM closed_dms d WHERE d.peer=threads.contact),
                COALESCE((SELECT value FROM meta WHERE key='threads.of.' || threads.contact || '/' || threads.thread), ''),
                COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key='hub.clock_offset_ms.' || threads.hub), 0),
                picture_meta
         FROM threads WHERE contact=? ORDER BY contact, thread, hub"
    } else {
        "SELECT contact, thread, hub, open, owed, telling, owed_at, active_now, active_at, created_by, created_at, state_by, state_at,
                EXISTS(SELECT 1 FROM closed_dms d WHERE d.peer=threads.contact),
                COALESCE((SELECT value FROM meta WHERE key='threads.of.' || threads.contact || '/' || threads.thread), ''),
                COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key='hub.clock_offset_ms.' || threads.hub), 0),
                picture_meta
         FROM threads ORDER BY contact, thread, hub"
    };
    let mut st = c.prepare(sql)?;
    let map_row = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, bool>(3)?,
            r.get::<_, Option<bool>>(4)?,
            r.get::<_, Option<bool>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<bool>>(7)?,
            r.get::<_, Option<String>>(8)?,
            r.get::<_, Option<String>>(9)?,
            r.get::<_, Option<String>>(10)?,
            r.get::<_, Option<String>>(11)?,
            r.get::<_, Option<String>>(12)?,
            r.get::<_, bool>(13)?,
            r.get::<_, String>(14)?,
            r.get::<_, i64>(15)?,
            r.get::<_, Option<String>>(16)?,
        ))
    };
    let rows_vec = if let Some(contact) = contact_filter {
        st.query_map([contact], map_row)?.collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        st.query_map([], map_row)?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut out: Vec<Thread> = Vec::new();
    let mut best_adj: Option<i64> = None;
    let mut best_state_adj: Option<i64> = None;
    let mut best_open_at: Option<i64> = None;
    let mut best_pic: Option<PictureMeta> = None;
    let adjusted = |at: Option<&str>, offset_ms: i64| -> Option<i64> {
        at.and_then(history_ms).map(|ms| ms.saturating_sub(offset_ms))
    };
    for (contact, thread, hub, raw_open, owed, telling, owed_at, active, active_at, created_by, created_at, state_by, state_at, closed_dm, of, offset_ms, pic_raw) in rows_vec {
        let active = active.unwrap_or(false);
        let eff_open = owed.or(telling).unwrap_or(raw_open);
        let state_adj = adjusted(state_at.as_deref(), offset_ms);
        let eff_open_at = if owed.is_some() || telling.is_some() {
            owed_at.as_deref().and_then(history_ms).or(Some(i64::MAX))
        } else {
            state_adj
        };
        let cand_adj = adjusted(active_at.as_deref(), offset_ms);
        let cand_pic = parse_pic_meta(pic_raw);
        match out.last_mut() {
            Some(t) if t.contact == contact && t.thread == thread => {
                // Multi-hub open convergence (user 2026-12-08 ruling #3): latest clock-offset-normalized
                // state timestamp wins; exact timestamp ties preserve open=true.
                match (eff_open_at, best_open_at) {
                    (Some(c), Some(b)) if c > b => {
                        t.open = eff_open;
                        best_open_at = Some(c);
                    }
                    (Some(c), Some(b)) if c == b => {
                        t.open |= eff_open;
                    }
                    (Some(c), None) => {
                        t.open = eff_open;
                        best_open_at = Some(c);
                    }
                    (None, None) => {
                        t.open |= eff_open;
                    }
                    _ => {}
                }
                t.active |= active;
                let wins = match (cand_adj, best_adj) {
                    (Some(c), Some(b)) => c > b,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => active_at > t.active_at,
                };
                if wins {
                    t.active_at = active_at;
                    t.active_hub = Some(hub.clone());
                    best_adj = cand_adj;
                }
                t.hubs.push(hub);
                let state_wins = match (state_adj, best_state_adj) {
                    (Some(c), Some(b)) => c > b,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => state_at > t.state_at,
                };
                if state_wins {
                    t.state_at = state_at;
                    t.state_by = state_by;
                    best_state_adj = state_adj;
                }
                if t.created_at.is_none() || (created_at.is_some() && created_at < t.created_at) {
                    t.created_at = created_at;
                    t.created_by = created_by;
                }
                if let Some(p) = cand_pic {
                    if best_pic.as_ref().is_none_or(|b| p.revision > b.revision) {
                        t.picture = p.sha256.is_some().then(|| p.clone());
                        best_pic = Some(p);
                    }
                }
            }
            _ => {
                let active_hub = active_at.as_ref().map(|_| hub.clone());
                best_adj = cand_adj;
                best_state_adj = state_adj;
                best_open_at = eff_open_at;
                let picture = cand_pic.as_ref().filter(|p| p.sha256.is_some()).cloned();
                best_pic = cand_pic;
                out.push(Thread {
                    key: crate::chat::key(&contact, Some(&thread)),
                    contact,
                    thread,
                    open: eff_open,
                    of,
                    hubs: vec![hub],
                    active,
                    active_at,
                    active_hub,
                    closed_dm,
                    created_by,
                    created_at,
                    state_by,
                    state_at,
                    picture,
                })
            }
        }
    }
    Ok(out)
}

impl Store {
    /// Record whether `url` advertises Mail hub 2.9.0+ `thread_pictures`.
    /// Returns `true` when `url` transitions from not advertising it to advertising it,
    /// and atomically deletes `threads.cursor.<url>` in the same SQLite transaction so
    /// the next sync replays thread news from the beginning once to backfill `picture_meta`
    /// and `peer_owner` for existing threads whose pictures were set before this client
    /// (or hub) upgraded.
    pub fn set_hub_thread_pictures(&self, url: &str, supported: bool) -> Result<bool> {
        let key = hub_thread_pictures_key(url);
        let cur = threads_cursor_key(url);
        self.with(|c| {
            let tx = c.transaction()?;
            if supported {
                let was: Option<String> = tx
                    .query_row("SELECT value FROM meta WHERE key=?", [&key], |r| r.get(0))
                    .optional()?;
                if was.as_deref() != Some("1") {
                    tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?, '1')", [&key])?;
                    tx.execute("DELETE FROM meta WHERE key=?", [&cur])?;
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

    /// Thread news from `hub` (sync's `threads`, or a list): threads that
    /// are new or changed there and ones it removed; `reset` first forgets
    /// what the hub said before (its news starts over). Returns the chat
    /// keys this touched.
    pub fn hear_threads(&self, hub: &str, changes: &[ThreadChange], reset: bool) -> Result<Vec<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let mut touched = std::collections::BTreeSet::new();
            if reset {
                // what it still has comes again; what it has not named when
                // its snapshot ends is gone (`threads_snapshot_done`)
                tx.execute("UPDATE threads SET stale=1 WHERE hub=?", [hub])?;
            }
            for ch in changes {
                match ch {
                    ThreadChange::Is(t) => {
                        if !crate::chat::valid_thread(&t.thread) || t.with.is_empty() || t.with.contains('/') {
                            continue;
                        }
                        // another thread took the name: the earlier one's history joined the main
                        // conversation, whose open view is told too (review 2026-12-04, HC-12)
                        if put(&tx, hub, t)? {
                            touched.insert(t.with.clone());
                        }
                        touched.insert(crate::chat::key(&t.with, Some(&t.thread)));
                    }
                    ThreadChange::Gone { id, with, thread } => {
                        // by ITS id only: a removal record of an earlier thread of this name (a hub keeps
                        // them) must not take the thread this device holds now, in a reset either, where
                        // every row is stale until the hub names it again. What a reset does not name again
                        // goes when its snapshot ends (`threads_snapshot_done`; review 2026-12-04)
                        let n = tx.execute("DELETE FROM threads WHERE hub=? AND contact=? AND thread=? AND id=?", [hub, with, thread, id])?;
                        if n > 0 {
                            purge_thread_pic_data_for_row(&tx, hub, with, thread)?;
                        }
                        if n > 0 && !held_elsewhere(&tx, hub, with, thread)? {
                            dissolve(&tx, with, thread)?;
                            touched.insert(with.clone());
                        }
                        touched.insert(crate::chat::key(with, Some(thread)));
                    }
                }
            }
            tx.commit()?;
            Ok(touched.into_iter().collect())
        })
    }

    /// A reset's snapshot is complete: what `hub` did not list again is gone.
    pub fn threads_snapshot_done(&self, hub: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let gone: Vec<(String, String)> = {
                let mut st = tx.prepare("SELECT contact, thread FROM threads WHERE hub=? AND stale=1")?;
                let rows = st.query_map([hub], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut touched = Vec::new();
            for (contact, thread) in gone {
                tx.execute("DELETE FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, &contact, &thread])?;
                purge_thread_pic_data_for_row(&tx, hub, &contact, &thread)?;
                if !held_elsewhere(&tx, hub, &contact, &thread)? {
                    dissolve(&tx, &contact, &thread)?;
                    touched.push(contact.clone());
                }
                touched.push(crate::chat::key(&contact, Some(&thread)));
            }
            tx.commit()?;
            Ok(touched)
        })
    }

    /// `Thread.of` of one thread: which conversation it is now (None: no hub holds it).
    pub fn thread_of(&self, contact: &str, thread: &str) -> Result<Option<String>> {
        self.with(|c| of(c, contact, thread))
    }

    /// The thread as a send is admitted for it now, read in one step (None: no hub holds it).
    pub fn thread_admitted(&self, contact: &str, thread: &str) -> Result<Option<Admitted>> {
        self.with(|c| {
            let Some(word) = of(c, contact, thread)? else { return Ok(None) };
            Ok(Some(Admitted { of: word, ids: ids_json(c, contact, thread)? }))
        })
    }

    /// The hubs queued message `id` may still go through: those that hold, under the id the message was
    /// queued with, the thread it was written for. Automatic sending picks among these only, so a hub whose
    /// copy was replaced is not chosen while another original copy can take the message (review 2026-12-04).
    pub fn thread_send_hubs(&self, id: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let row: Option<(String, Option<String>)> = c.query_row("SELECT peer, thread_ids FROM messages WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            let Some((peer, Some(ids))) = row else { return Ok(Vec::new()) };
            let (contact, Some(thread)) = crate::chat::split(&peer) else { return Ok(Vec::new()) };
            let queued: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&ids).unwrap_or_default();
            let mut st = c.prepare("SELECT hub, id FROM threads WHERE contact=? AND thread=? ORDER BY hub")?;
            let rows = st.query_map([contact, thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut out = Vec::new();
            for row in rows {
                let (hub, held) = row?;
                if queued.get(&hub).and_then(|v| v.as_str()) == Some(held.as_str()) {
                    out.push(hub);
                }
            }
            Ok(out)
        })
    }

    /// Nothing is being asked of `hub` (its sync starts a turn, or a request ended without an answer).
    pub fn clear_thread_telling(&self, hub: &str) -> Result<()> {
        self.with(|c| c.execute("UPDATE threads SET telling=NULL WHERE hub=? AND telling IS NOT NULL", [hub]).map(|_| ()))
    }

    /// Take the close (false) or reopen (true) that `hub` is owed for the thread with id `id`, to ask it now:
    /// true only while THAT decision is still the one owed (the same choice, made at the same revision, for the
    /// same thread). One that was taken back or changed since the list of what is owed was read is not asked
    /// (review 2026-12-04: a cancelled second close was still sent). The row then says what is being asked
    /// (`telling`): until the answer is here, a choice made in the window is weighed against it, not against
    /// the state the hub last told (`Engine::set_thread_open`).
    pub fn claim_thread_telling(&self, hub: &str, contact: &str, thread: &str, id: &str, open: bool, rev: Option<i64>) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE threads SET telling=?5 WHERE hub=?1 AND contact=?2 AND thread=?3 AND id=?4 AND owed=?5 AND owed_rev IS ?6",
                params![hub, contact, thread, id, open, rev],
            )
            .map(|n| n == 1)
        })
    }

    /// One thread as `hub` just told it (the answer to a create, a close or
    /// a reopen).
    pub fn put_thread(&self, hub: &str, t: &HubThread) -> Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            put(&tx, hub, t)?;
            tx.commit()
        })
    }

    /// The answer to a close or reopen that was asked of `hub` for the thread with id `id` (`answer`: the
    /// thread as the hub has it now; None: the hub refused, or cannot be asked). All of it applies only
    /// while this device still holds THAT thread on that hub: an answer that comes after the thread went and
    /// another took its name says nothing of the new one, and does not end a close or reopen picked for it
    /// since (review 2026-12-04, second batch, finding 5). The debt ends unless another was picked
    /// meanwhile. Returns whether it applied.
    pub fn thread_state_told(&self, hub: &str, contact: &str, thread: &str, id: &str, open: bool, answer: Option<&HubThread>) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let now: Option<String> = tx.query_row("SELECT id FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, contact, thread], |r| r.get(0)).optional()?;
            if now.as_deref() != Some(id) {
                return Ok(false);
            }
            let applied = match answer.filter(|t| t.id == id && t.with == contact && t.thread == thread) {
                Some(t) => {
                    put(&tx, hub, t)?;
                    true
                }
                None => false,
            };
            // What was asked is done. A DIFFERENT choice made while it was on its way stays owed (review
            // 2026-12-04: Close, then Reopen before the Close was answered, ended closed with nothing queued):
            // it was made knowing the first, so it goes out on the revision the hub just answered with. One
            // that asks for what the hub now says is owed nothing (`put` ends it, as does the line below).
            tx.execute(
                "UPDATE threads SET telling=NULL,
                        owed=CASE WHEN owed=?5 OR owed=open THEN NULL ELSE owed END,
                        owed_rev=CASE WHEN owed=?5 OR owed=open THEN NULL WHEN ?6 THEN rev ELSE owed_rev END,
                        owed_at=CASE WHEN owed=?5 OR owed=open THEN NULL ELSE owed_at END
                  WHERE hub=?1 AND contact=?2 AND thread=?3 AND id=?4",
                params![hub, contact, thread, id, open, applied],
            )?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// What the send worker may do with queued message `id` of chat `peer` (a thread's key) on `hub`, read in
    /// ONE step: the row as it is now, the ids it was queued with (`messages.thread_ids`) and the id `hub`
    /// has for the name now. It goes out only when the row is still this chat's and that hub still holds
    /// the thread it was written for; the id to send it under is the one it was queued with.
    pub fn thread_send_ref(&self, id: &str, peer: &str, hub: &str) -> Result<SendRef> {
        let (contact, Some(thread)) = crate::chat::split(peer) else { return Ok(SendRef::NotMine) };
        self.with(|c| {
            let row: Option<(String, String, Option<String>)> = c.query_row("SELECT peer, state, thread_ids FROM messages WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
            let Some((now_peer, state, ids)) = row else { return Ok(SendRef::NotMine) };
            if now_peer != peer || state == "failed" {
                return Ok(SendRef::NotMine);
            }
            let queued: Option<String> = ids
                .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
                .and_then(|v| v.get(hub).and_then(|x| x.as_str()).map(str::to_owned));
            let held: Option<String> = c.query_row("SELECT id FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, contact, thread], |r| r.get(0)).optional()?;
            Ok(match (queued, held) {
                (Some(q), Some(h)) if q == h && !q.is_empty() => SendRef::As(q),
                _ => SendRef::NotThere,
            })
        })
    }

    /// Which threads the other side is active in right now on `hub`, as an
    /// answer with the presence sets says it (`thread_active`, Mail hub 2.8.0):
    /// exactly these are active now, every other thread there is not. True
    /// when anything moved.
    pub fn hear_thread_active(&self, hub: &str, active: Option<&ThreadActiveMap>) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let had: Vec<(String, String, Option<bool>)> = {
                let mut st = tx.prepare("SELECT contact, thread, active_now FROM threads WHERE hub=?")?;
                let rows = st.query_map([hub], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut moved = false;
            for (contact, thread, prev) in had {
                let now = active
                    .and_then(|m| m.get(&contact))
                    .is_some_and(|list| list.iter().any(|t| t == &thread));
                if prev != Some(now) {
                    tx.execute("UPDATE threads SET active_now=? WHERE hub=? AND contact=? AND thread=?", params![now, hub, contact, thread])?;
                    moved = true;
                }
            }
            tx.commit()?;
            Ok(moved)
        })
    }

    /// Every thread this device knows, merged over the hubs that hold it:
    /// by contact, then by name.
    pub fn threads(&self) -> Result<Vec<Thread>> {
        self.with(|c| merged_threads_conn(c, None))
    }

    /// The hubs that hold thread `thread` with `contact`, each with its own
    /// word on it.
    pub fn thread_hubs(&self, contact: &str, thread: &str) -> Result<Vec<ThreadOn>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub, id, open, rev, owed, telling, peer_owner, picture_meta FROM threads WHERE contact=? AND thread=? ORDER BY hub")?;
            let rows = st.query_map([contact, thread], |r| {
                Ok(ThreadOn {
                    hub: r.get(0)?,
                    id: r.get(1)?,
                    open: r.get(2)?,
                    rev: r.get(3)?,
                    owed: r.get(4)?,
                    telling: r.get(5)?,
                    peer_owner: r.get(6)?,
                    picture: parse_pic_meta(r.get(7)?),
                })
            })?;
            rows.collect()
        })
    }

    /// Highest observed picture revision across hubs holding `(contact, thread)`, including tombstones,
    /// so explicit edits always mint strictly above any prior active picture or removal.
    pub fn thread_picture_meta_all(&self, contact: &str, thread: &str) -> Result<Option<PictureMeta>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT picture_meta FROM threads WHERE contact=? AND thread=?")?;
            let rows = st.query_map([contact, thread], |r| r.get::<_, Option<String>>(0))?;
            let mut best: Option<PictureMeta> = None;
            for raw in rows {
                if let Some(p) = parse_pic_meta(raw?) {
                    if best.as_ref().is_none_or(|b| p.revision > b.revision) {
                        best = Some(p);
                    }
                }
            }
            Ok(best)
        })
    }

    /// Cached verified bytes for the winning active picture of `(contact, thread)`, scoped to `owner`, `hub`, `id`, and `peer_owner`.
    pub fn thread_picture(&self, owner: &str, contact: &str, thread: &str) -> Result<Option<PictureRecord>> {
        self.with(|c| {
            if !thread_owner_matches(c, owner)? {
                return Ok(None);
            }
            let mut st = c.prepare("SELECT hub, id, peer_owner, picture_meta FROM threads WHERE contact=? AND thread=? ORDER BY hub")?;
            let rows: Vec<(String, String, Option<String>, Option<PictureMeta>)> = st
                .query_map([contact, thread], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, parse_pic_meta(r.get(3)?)))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let Some(best_rev) = rows.iter().filter_map(|(_, _, _, m)| m.as_ref()).map(|m| m.revision.clone()).max() else {
                return Ok(None);
            };
            for (hub, id, peer_owner, meta) in rows {
                let Some(meta) = meta else { continue };
                if meta.revision != best_rev {
                    continue;
                }
                if meta.sha256.is_none() {
                    return Ok(None);
                }
                let Some(po) = peer_owner.as_deref().filter(|s| crate::pictures::valid_owner(s)) else {
                    continue;
                };
                let key = thread_pic_data_key(owner, contact, thread, &hub, &id, po);
                if let Some(data) = c.query_row("SELECT value FROM meta WHERE key=?", [key], |r| r.get::<_, String>(0)).optional()? {
                    return Ok(Some(PictureRecord { meta, data: Some(data) }));
                }
            }
            Ok(None)
        })
    }

    /// Verify and store a fetched or uploaded thread picture for `(hub, contact, thread)`, bounded to 80 cached entries.
    /// Returns true if metadata or cached bytes changed.
    pub fn merge_thread_picture(
        &self,
        owner: &str,
        hub: &str,
        contact: &str,
        thread: &str,
        id: &str,
        peer_owner: &str,
        record: &PictureRecord,
    ) -> Result<bool> {
        if !crate::pictures::valid_owner(peer_owner) {
            return Ok(false);
        }
        let mut clean = record.clone();
        clean.meta.picture_owner = None;
        clean.decoded()?;
        self.with(|c| {
            let tx = c.transaction()?;
            if !thread_owner_matches(&tx, owner)? {
                return Ok(false);
            }
            let row: Option<(String, Option<String>, Option<String>)> = tx
                .query_row("SELECT id, peer_owner, picture_meta FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, contact, thread], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            let Some((cur_id, cur_owner, cur_pic_raw)) = row else {
                return Ok(false);
            };
            if cur_id != id {
                return Ok(false);
            }
            if cur_owner.as_deref().is_some_and(|o| o != peer_owner) {
                return Ok(false);
            }
            let old_pic = parse_pic_meta(cur_pic_raw);
            if let Some(old) = &old_pic {
                if old.revision > clean.meta.revision || (old.revision == clean.meta.revision && old != &clean.meta) {
                    return Ok(false);
                }
            }
            let meta_changed = old_pic.as_ref().is_none_or(|o| clean.meta.revision > o.revision) || cur_owner.is_none();
            if meta_changed {
                let meta_json = serde_json::to_string(&clean.meta).unwrap();
                tx.execute(
                    "UPDATE threads SET peer_owner=?, picture_meta=? WHERE hub=? AND contact=? AND thread=? AND id=?",
                    params![peer_owner, meta_json, hub, contact, thread, id],
                )?;
                purge_thread_pic_data_for_row(&tx, hub, contact, thread)?;
            }
            let key = thread_pic_data_key(owner, contact, thread, hub, id, peer_owner);
            let had_data: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM meta WHERE key=?)", [key.as_str()], |r| r.get(0))?;
            if let Some(data) = &clean.data {
                tx.execute("INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, data])?;
                tx.execute(
                    "DELETE FROM meta WHERE key IN (SELECT key FROM meta WHERE key LIKE 'thread_picture.data.%' ORDER BY rowid DESC LIMIT -1 OFFSET 80)",
                    [],
                )?;
            } else {
                purge_thread_pic_data_for_row(&tx, hub, contact, thread)?;
            }
            tx.commit()?;
            Ok(meta_changed || (!had_data && clean.data.is_some()))
        })
    }

    /// A Close (`open` false) or Reopen picked in the window, recorded in ONE step: the thread is read and the
    /// choice written in the same transaction, so a row of a thread that went cannot have its choice recorded
    /// against the thread that took the name between the two (review 2026-12-04). `of`: the conversation
    /// (`Thread.of`) of the row the choice was made on; None (a choice by name: the draft row's Reopen) takes
    /// the thread that is there. Each hub that does not already say so is owed the choice, also one that is
    /// being asked right now (`telling`): its answer ends that, and a request that breaks off is made again. While
    /// the hubs say different things every one is owed it: a message may have reopened the thread on a hub whose news is not here yet. For a
    /// hub that has that state already it changes nothing.
    pub fn pick_thread_open(&self, contact: &str, thread: &str, open: bool, of: Option<&str>) -> Result<Picked> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(word) = self::of(&tx, contact, thread)? else { return Ok(Picked::Gone) };
            if of.is_some_and(|o| o != word) {
                return Ok(Picked::Other);
            }
            let now = crate::engine::now();
            let differ: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE contact=?2 AND thread=?3 AND open<>?1)",
                params![open, contact, thread],
                |r| r.get(0),
            )?;
            tx.execute(
                "UPDATE threads SET owed_rev=CASE WHEN done THEN NULL WHEN owed IS NULL THEN rev ELSE owed_rev END,
                                    owed=CASE WHEN done THEN NULL ELSE ?1 END,
                                    owed_at=CASE WHEN done THEN NULL ELSE ?4 END
                   FROM (SELECT rowid AS n, telling IS NULL AND open=?1 AND NOT ?5 AND owed IS NOT ?1 AS done FROM threads
                          WHERE contact=?2 AND thread=?3) AS now
                  WHERE threads.rowid=now.n",
                params![open, contact, thread, now, differ],
            )?;
            tx.commit()?;
            Ok(Picked::Owed)
        })
    }

    /// A close (`Some(false)`) or reopen (`Some(true)`) picked here that
    /// `hub` is still to be told, or (None) nothing owed any more.
    pub fn set_thread_owed(&self, hub: &str, contact: &str, thread: &str, open: Option<bool>) -> Result<()> {
        let now = open.map(|_| crate::engine::now());
        self.with(|c| {
            // the revision this device saw when the choice was made goes with it (review 2026-12-04, finding
            // 3): the hub applies the change only to that revision, so a close picked while away never
            // undoes a reopen that happened since. Picked again before it is told, the first one's stands
            c.execute(
                "UPDATE threads SET owed=?1,
                                    owed_rev=CASE WHEN ?1 IS NULL THEN NULL WHEN owed IS NULL THEN rev ELSE owed_rev END,
                                    owed_at=CASE WHEN ?1 IS NULL THEN NULL ELSE ?5 END
                  WHERE hub=?2 AND contact=?3 AND thread=?4",
                params![open, hub, contact, thread, now],
            )
            .map(|_| ())
        })
    }

    /// `hub` says the thread is open already: it is owed no reopen.
    pub(crate) fn forget_open_reopen(&self, hub: &str, contact: &str, thread: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE threads SET owed=NULL, owed_rev=NULL, owed_at=NULL
                  WHERE hub=? AND contact=? AND thread=? AND owed=1 AND open=1 AND telling IS NULL",
                [hub, contact, thread],
            )
            .map(|_| ())
        })
    }

    /// What `hub` is still to be told: (contact, thread, open, the revision
    /// the choice was made at, the hub's id of the thread it was made
    /// about). The id is the row's own: a thread of the name under another
    /// id replaces the row, and the choice goes with the old one (`put`).
    pub fn threads_owed(&self, hub: &str) -> Result<Vec<(String, String, bool, Option<i64>, String)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT contact, thread, owed, owed_rev, id FROM threads WHERE hub=? AND owed IS NOT NULL ORDER BY contact, thread")?;
            let rows = st.query_map([hub], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
            rows.collect()
        })
    }

    /// When the close or reopen `hub` is owed was picked here.
    pub(crate) fn thread_owed_at(&self, hub: &str, contact: &str, thread: &str) -> Result<Option<i64>> {
        self.with(|c| {
            let at: Option<Option<String>> = c
                .query_row("SELECT owed_at FROM threads WHERE hub=? AND contact=? AND thread=?", [hub, contact, thread], |r| r.get(0))
                .optional()?;
            Ok(at.flatten().as_deref().and_then(history_ms))
        })
    }

    /// The names of the threads `hub` holds with anyone: (contact, thread).
    pub fn hub_threads(&self, hub: &str) -> Result<Vec<(String, String)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT contact, thread FROM threads WHERE hub=? ORDER BY contact, thread")?;
            let rows = st.query_map([hub], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    /// Every chat key this device holds messages of with `contact`: its
    /// main conversation and its threads.
    pub fn chats_with(&self, contact: &str) -> Result<Vec<String>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT DISTINCT peer FROM messages WHERE contact=? ORDER BY peer")?;
            let rows = st.query_map([contact], |r| r.get(0))?;
            rows.collect()
        })
    }

    // --------------------------------------------------------- automatic thread moves on pin switch

    /// Cancel pending thread moves for `contact` (all when `keep_hub` is None, else targeting other hubs).
    pub fn cancel_thread_moves_for_contact(&self, contact: &str, keep_hub: Option<&str>) -> Result<usize> {
        self.with(|c| match keep_hub {
            Some(hub) => c.execute("DELETE FROM pending_thread_moves WHERE contact=? AND target_hub<>?", [contact, hub]),
            None => c.execute("DELETE FROM pending_thread_moves WHERE contact=?", [contact]),
        })
    }

    /// Enqueue durable moves onto `target_hub` for every currently OPEN thread of `contact` that
    /// `target_hub` does not yet hold, cancelling any moves for `contact` aimed at other hubs.
    /// Priority: 0 = `active_thread`, 1 = open thread with queued/sending outgoing messages, 2 = other open threads.
    pub fn queue_thread_moves_for_pin(&self, contact: &str, target_hub: &str, active_thread: Option<&str>) -> Result<usize> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM pending_thread_moves WHERE contact=? AND target_hub<>?", [contact, target_hub])?;
            let threads = merged_threads_conn(&tx, Some(contact))?;
            let mut queued = 0usize;
            for t in threads {
                if !t.open || t.of.is_empty() || t.hubs.iter().any(|h| h == target_hub) {
                    continue;
                }
                let prio: i64 = if active_thread == Some(t.thread.as_str()) {
                    0
                } else {
                    let has_unsent: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM messages WHERE peer=? AND outgoing=1 AND state IN ('queued','sending'))",
                        [&t.key],
                        |r| r.get(0),
                    )?;
                    if has_unsent { 1 } else { 2 }
                };
                let existing_of: Option<String> = tx
                    .query_row(
                        "SELECT thread_of FROM pending_thread_moves WHERE contact=? AND thread=? AND target_hub=?",
                        [contact, t.thread.as_str(), target_hub],
                        |r| r.get(0),
                    )
                    .optional()?;
                if existing_of.as_deref() == Some(t.of.as_str()) {
                    tx.execute(
                        "UPDATE pending_thread_moves
                            SET priority=MIN(priority, ?4),
                                state=CASE WHEN state='refused' THEN 'queued' ELSE state END,
                                refusal_code=CASE WHEN state='refused' THEN NULL ELSE refusal_code END,
                                next_try_at=0,
                                last_error=CASE WHEN state='refused' THEN NULL ELSE last_error END
                          WHERE contact=?1 AND thread=?2 AND target_hub=?3",
                        params![contact, t.thread, target_hub, prio],
                    )?;
                } else {
                    let op = uuid::Uuid::new_v4().simple().to_string();
                    tx.execute(
                        "INSERT INTO pending_thread_moves(contact, thread, target_hub, thread_of, op, priority, state, refusal_code, attempts, next_try_at, last_error)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'queued', NULL, 0, 0, NULL)
                         ON CONFLICT(contact, thread, target_hub) DO UPDATE SET
                           thread_of=excluded.thread_of, op=excluded.op, priority=excluded.priority,
                           state='queued', refusal_code=NULL, attempts=0, next_try_at=0, last_error=NULL",
                        params![contact, t.thread, target_hub, t.of, op, prio],
                    )?;
                }
                queued += 1;
            }
            tx.commit()?;
            Ok(queued)
        })
    }

    /// Lazily enqueue moving a single thread (e.g. a closed thread explicitly reopened while pinned)
    /// onto `target_hub` when `target_hub` does not yet hold it.
    pub fn queue_single_thread_move(&self, contact: &str, thread: &str, target_hub: &str) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let Some(word) = of(&tx, contact, thread)? else {
                return Ok(false);
            };
            let held: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE hub=? AND contact=? AND thread=?)",
                [target_hub, contact, thread],
                |r| r.get(0),
            )?;
            if held {
                return Ok(false);
            }
            let existing_of: Option<String> = tx
                .query_row(
                    "SELECT thread_of FROM pending_thread_moves WHERE contact=? AND thread=? AND target_hub=?",
                    [contact, thread, target_hub],
                    |r| r.get(0),
                )
                .optional()?;
            if existing_of.as_deref() == Some(word.as_str()) {
                tx.execute(
                    "UPDATE pending_thread_moves SET priority=0, state='queued', refusal_code=NULL, next_try_at=0, last_error=NULL
                      WHERE contact=? AND thread=? AND target_hub=?",
                    [contact, thread, target_hub],
                )?;
            } else {
                let op = uuid::Uuid::new_v4().simple().to_string();
                tx.execute(
                    "INSERT INTO pending_thread_moves(contact, thread, target_hub, thread_of, op, priority, state, refusal_code, attempts, next_try_at, last_error)
                     VALUES(?1, ?2, ?3, ?4, ?5, 0, 'queued', NULL, 0, 0, NULL)
                     ON CONFLICT(contact, thread, target_hub) DO UPDATE SET
                       thread_of=excluded.thread_of, op=excluded.op, priority=0,
                       state='queued', refusal_code=NULL, attempts=0, next_try_at=0, last_error=NULL",
                    params![contact, thread, target_hub, word, op],
                )?;
            }
            tx.commit()?;
            Ok(true)
        })
    }

    /// Reset any in-flight `moving` rows for `target_hub` back to `queued` (session start / crash recovery).
    pub fn clear_moving_thread_moves(&self, target_hub: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE pending_thread_moves SET state='queued' WHERE target_hub=? AND state='moving'", [target_hub])
                .map(|_| ())
        })
    }

    /// Re-queue previously refused moves for `target_hub` whose blocker has cleared
    /// (`no_threads` once `has_threads` is true, or `not_listed` once the contact appears in `roster`).
    pub fn requeue_recoverable_thread_moves(&self, target_hub: &str, has_threads: bool) -> Result<usize> {
        self.with(|c| {
            let mut n = 0usize;
            if has_threads {
                n += c.execute(
                    "UPDATE pending_thread_moves SET state='queued', refusal_code=NULL, last_error=NULL, next_try_at=0
                      WHERE target_hub=? AND state='refused' AND refusal_code='no_threads'",
                    [target_hub],
                )?;
            }
            n += c.execute(
                "UPDATE pending_thread_moves SET state='queued', refusal_code=NULL, last_error=NULL, next_try_at=0
                  WHERE target_hub=?1 AND state='refused' AND refusal_code='not_listed'
                    AND EXISTS(SELECT 1 FROM roster r WHERE r.hub=?1 AND r.address=pending_thread_moves.contact)",
                [target_hub],
            )?;
            Ok(n)
        })
    }

    /// Re-queue `not_listed` moves for `target_hub` whose contact is now present in `roster`
    /// (safe to call inside `admit_roster_batch` without acquiring runtime locks).
    pub fn requeue_not_listed_thread_moves(&self, target_hub: &str) -> Result<usize> {
        self.with(|c| {
            c.execute(
                "UPDATE pending_thread_moves SET state='queued', refusal_code=NULL, last_error=NULL, next_try_at=0
                  WHERE target_hub=?1 AND state='refused' AND refusal_code='not_listed'
                    AND EXISTS(SELECT 1 FROM roster r WHERE r.hub=?1 AND r.address=pending_thread_moves.contact)",
                [target_hub],
            )
        })
    }

    /// Queued moves due to run now on `target_hub`, ordered by priority (active thread, queued msgs, newest activity).
    pub fn due_thread_moves(&self, target_hub: &str, now_ms: i64) -> Result<Vec<ThreadMove>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT contact, thread, target_hub, thread_of, op, priority, state, refusal_code, attempts, next_try_at, last_error
                   FROM pending_thread_moves m
                  WHERE m.target_hub=?1 AND m.state='queued' AND m.next_try_at<=?2
                  ORDER BY m.priority ASC,
                           COALESCE((SELECT MAX(COALESCE(t.active_at, t.created_at)) FROM threads t WHERE t.contact=m.contact AND t.thread=m.thread), '') DESC,
                           m.contact ASC, m.thread ASC",
            )?;
            let rows = st.query_map(params![target_hub, now_ms], |r| {
                Ok(ThreadMove {
                    contact: r.get(0)?,
                    thread: r.get(1)?,
                    target_hub: r.get(2)?,
                    thread_of: r.get(3)?,
                    op: r.get(4)?,
                    priority: r.get(5)?,
                    state: r.get(6)?,
                    refusal_code: r.get(7)?,
                    attempts: r.get(8)?,
                    next_try_at: r.get(9)?,
                    last_error: r.get(10)?,
                })
            })?;
            rows.collect()
        })
    }

    /// Earliest future `next_try_at` (unix ms) among queued deferred moves for `target_hub`.
    pub fn next_thread_move_at(&self, target_hub: &str) -> Result<Option<i64>> {
        self.with(|c| {
            c.query_row(
                "SELECT MIN(next_try_at) FROM pending_thread_moves WHERE target_hub=? AND state='queued' AND next_try_at>0",
                [target_hub],
                |r| r.get(0),
            )
        })
    }

    pub fn mark_thread_move_moving(&self, contact: &str, thread: &str, target_hub: &str) -> Result<bool> {
        self.with(|c| {
            c.execute(
                "UPDATE pending_thread_moves SET state='moving' WHERE contact=? AND thread=? AND target_hub=? AND state='queued'",
                [contact, thread, target_hub],
            )
            .map(|n| n == 1)
        })
    }

    pub fn defer_thread_move(&self, contact: &str, thread: &str, target_hub: &str, next_try_at: i64, error: Option<&str>, bump_attempts: bool) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE pending_thread_moves
                    SET state='queued',
                        attempts=CASE WHEN ?6 THEN attempts + 1 ELSE attempts END,
                        next_try_at=?4,
                        last_error=?5
                  WHERE contact=?1 AND thread=?2 AND target_hub=?3",
                params![contact, thread, target_hub, next_try_at, error, bump_attempts],
            )
            .map(|_| ())
        })
    }

    pub fn refuse_thread_move(&self, contact: &str, thread: &str, target_hub: &str, code: &str, error: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE pending_thread_moves SET state='refused', refusal_code=?4, last_error=?5, next_try_at=0
                  WHERE contact=?1 AND thread=?2 AND target_hub=?3",
                params![contact, thread, target_hub, code, error],
            )
            .map(|_| ())
        })
    }

    pub fn delete_thread_move(&self, contact: &str, thread: &str, target_hub: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM pending_thread_moves WHERE contact=? AND thread=? AND target_hub=?",
                [contact, thread, target_hub],
            )
            .map(|_| ())
        })
    }

    pub fn thread_move_for(&self, contact: &str, thread: &str, target_hub: &str) -> Result<Option<ThreadMove>> {
        self.with(|c| {
            c.query_row(
                "SELECT contact, thread, target_hub, thread_of, op, priority, state, refusal_code, attempts, next_try_at, last_error
                   FROM pending_thread_moves WHERE contact=? AND thread=? AND target_hub=?",
                [contact, thread, target_hub],
                |r| {
                    Ok(ThreadMove {
                        contact: r.get(0)?,
                        thread: r.get(1)?,
                        target_hub: r.get(2)?,
                        thread_of: r.get(3)?,
                        op: r.get(4)?,
                        priority: r.get(5)?,
                        state: r.get(6)?,
                        refusal_code: r.get(7)?,
                        attempts: r.get(8)?,
                        next_try_at: r.get(9)?,
                        last_error: r.get(10)?,
                    })
                },
            )
            .optional()
        })
    }

    /// Whether any hub row of `(contact, thread)` currently carries a pending local Close (`owed = 0`).
    pub fn thread_has_pending_close(&self, contact: &str, thread: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE contact=? AND thread=? AND COALESCE(owed, telling)=0)",
                [contact, thread],
                |r| r.get(0),
            )
        })
    }

    /// Atomically finish a thread move onto `target_hub`:
    /// verifies `Thread.of == expected_of`, saves `(target_hub, hub_thread)`, propagates any in-flight
    /// close (or clears stale off-pin reopen debt), merges `target_hub -> hub_thread.id` into all
    /// outgoing `queued`/`sending`/`failed` messages of `<contact>/<thread>`, wakes send retries,
    /// and removes the `pending_thread_moves` row.
    pub fn complete_thread_move(
        &self,
        target_hub: &str,
        contact: &str,
        thread: &str,
        expected_of: &str,
        hub_thread: &HubThread,
    ) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM pending_thread_moves WHERE contact=? AND thread=? AND target_hub=?",
                [contact, thread, target_hub],
            )?;
            if of(&tx, contact, thread)?.as_deref() != Some(expected_of) {
                tx.commit()?;
                return Ok(false);
            }
            let pending_close: Option<String> = tx
                .query_row(
                    "SELECT owed_at FROM threads WHERE contact=? AND thread=? AND hub<>? AND owed=0 LIMIT 1",
                    [contact, thread, target_hub],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            put(&tx, target_hub, hub_thread)?;
            if let Some(close_at) = pending_close {
                if hub_thread.open() {
                    tx.execute(
                        "UPDATE threads SET owed=0, owed_rev=rev, owed_at=?4 WHERE hub=?1 AND contact=?2 AND thread=?3",
                        params![target_hub, contact, thread, close_at],
                    )?;
                }
            } else if hub_thread.open() {
                // Lazy reopen succeeded on the pinned hub: clear any local reopen debt on off-pin siblings
                // so unpinning later doesn't send a stale reopen to the old hub.
                tx.execute(
                    "UPDATE threads SET owed=NULL, owed_rev=NULL, owed_at=NULL WHERE contact=? AND thread=? AND hub<>? AND owed=1",
                    [contact, thread, target_hub],
                )?;
            }
            expand_thread_ids_tx(&tx, contact, thread, target_hub, &hub_thread.id)?;
            let key = crate::chat::key(contact, Some(thread));
            tx.execute(
                "UPDATE transfer_send_state SET retry_at=0
                  WHERE message_id IN (SELECT id FROM messages WHERE peer=? AND outgoing=1 AND state IN ('queued','sending'))",
                [&key],
            )?;
            tx.commit()?;
            Ok(true)
        })
    }

    /// When `target_hub` already holds `(contact, thread)` (e.g. learned via sync before our create ran),
    /// merge its id into unsent outgoing rows and clear the move entry atomically.
    pub fn adopt_existing_thread_move(&self, target_hub: &str, contact: &str, thread: &str, expected_of: &str) -> Result<Option<String>> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM pending_thread_moves WHERE contact=? AND thread=? AND target_hub=?",
                [contact, thread, target_hub],
            )?;
            if of(&tx, contact, thread)?.as_deref() != Some(expected_of) {
                tx.commit()?;
                return Ok(None);
            }
            let existing_id: Option<String> = tx
                .query_row("SELECT id FROM threads WHERE hub=? AND contact=? AND thread=?", [target_hub, contact, thread], |r| r.get(0))
                .optional()?;
            if let Some(id) = existing_id.as_deref() {
                expand_thread_ids_tx(&tx, contact, thread, target_hub, id)?;
                let key = crate::chat::key(contact, Some(thread));
                tx.execute(
                    "UPDATE transfer_send_state SET retry_at=0
                      WHERE message_id IN (SELECT id FROM messages WHERE peer=? AND outgoing=1 AND state IN ('queued','sending'))",
                    [&key],
                )?;
            }
            tx.commit()?;
            Ok(existing_id)
        })
    }
}

pub(super) fn expand_thread_ids_tx(tx: &rusqlite::Transaction<'_>, contact: &str, thread: &str, target_hub: &str, target_id: &str) -> rusqlite::Result<()> {
    let key = crate::chat::key(contact, Some(thread));
    let rows: Vec<(String, Option<String>)> = {
        let mut st = tx.prepare(
            "SELECT id, thread_ids FROM messages WHERE peer=? AND outgoing=1 AND state IN ('queued','sending','failed')",
        )?;
        let iter = st.query_map([&key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        iter.collect::<rusqlite::Result<_>>()?
    };
    for (msg_id, raw_ids) in rows {
        let mut map = raw_ids
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(s).ok())
            .unwrap_or_default();
        map.insert(target_hub.to_owned(), serde_json::Value::String(target_id.to_owned()));
        let next = serde_json::Value::Object(map).to_string();
        tx.execute("UPDATE messages SET thread_ids=? WHERE id=?", [&next, &msg_id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub_v2::SyncedMessage;

    const HUB: &str = "http://one.invalid:7370";
    const HUB2: &str = "http://two.invalid:7370";
    const ME: &str = "me.000000";
    const ORG: &str = "acme.111111";

    fn t(id: &str, thread: &str, state: &str, rev: i64) -> HubThread {
        serde_json::from_value(serde_json::json!({
            "id": id, "with": ORG, "peer_owner": "o1", "thread": thread, "state": state, "rev": rev,
            "created_by": ME, "created_at": "2026-12-03T10:00:00.000Z", "state_by": ME, "state_at": "2026-12-03T10:00:00.000Z"
        }))
        .unwrap()
    }
    fn is(id: &str, thread: &str, state: &str, rev: i64) -> ThreadChange {
        ThreadChange::Is(t(id, thread, state, rev))
    }
    fn msg(id: &str, from: &str, thread: Option<&str>, at: &str) -> SyncedMessage {
        let to = if from == ME { ORG } else { ME };
        let mut v = serde_json::json!({ "id": id, "from": from, "to": to, "body": id, "received_at": at });
        if let Some(t) = thread {
            v["thread"] = t.into();
        }
        serde_json::from_value(v).unwrap()
    }
    fn store() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.add_hub(HUB, "t0").unwrap();
        s.add_hub(HUB2, "t0").unwrap();
        s
    }

    #[test]
    fn the_same_thread_on_two_hubs_is_one_row_open_while_any_holds_it_open() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1), is("2", "billing", "closed", 2)], false).unwrap();
        s.hear_threads(HUB2, &[is("9", "release-notes", "closed", 4)], false).unwrap();
        let all = s.threads().unwrap();
        assert_eq!(all.iter().map(|t| (t.key.as_str(), t.open, t.hubs.len())).collect::<Vec<_>>(), [("acme.111111/billing", false, 1), ("acme.111111/release-notes", true, 2)]);
        // closed on the last hub that held it open: closed
        s.hear_threads(HUB, &[is("1", "release-notes", "closed", 2)], false).unwrap();
        assert!(!s.threads().unwrap()[1].open);
        // an older word never undoes a newer one
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        assert!(!s.threads().unwrap()[1].open);
    }

    /// Multi-hub open convergence (user 2026-12-08 ruling #3): with different
    /// `state_at` values across holding hubs, the newest clock-offset-normalized
    /// state wins in either direction; only exact normalized ties stay open.
    #[test]
    fn two_hubs_with_different_state_at_converge_to_the_newest_state() {
        let s = store();
        let at = |id: &str, thread: &str, state: &str, rev: i64, state_at: Option<&str>| {
            let mut row = t(id, thread, state, rev);
            row.state_at = state_at.map(str::to_owned);
            ThreadChange::Is(row)
        };
        let row_of = |s: &Store, name: &str| {
            s.threads().unwrap().into_iter().find(|t| t.thread == name).unwrap()
        };

        // Both hubs start open; HUB2 created slightly later than HUB.
        s.hear_threads(HUB, &[at("1", "release-notes", "open", 1, Some("2026-12-08T10:00:00.000Z"))], false).unwrap();
        s.hear_threads(HUB2, &[at("9", "release-notes", "open", 1, Some("2026-12-08T10:00:01.000Z"))], false).unwrap();
        let r = row_of(&s, "release-notes");
        assert_eq!((r.open, r.hubs.len(), r.state_at.as_deref()), (true, 2, Some("2026-12-08T10:00:01.000Z")));

        // Strictly newer close on HUB beats older open on HUB2 (HUB sorts first, HUB2 second).
        s.hear_threads(HUB, &[at("1", "release-notes", "closed", 2, Some("2026-12-08T10:00:05.000Z"))], false).unwrap();
        let r = row_of(&s, "release-notes");
        assert_eq!((r.open, r.state_at.as_deref()), (false, Some("2026-12-08T10:00:05.000Z")));

        // Strictly newer reopen on HUB2 beats older close on HUB.
        s.hear_threads(HUB2, &[at("9", "release-notes", "open", 2, Some("2026-12-08T10:00:10.000Z"))], false).unwrap();
        let r = row_of(&s, "release-notes");
        assert_eq!((r.open, r.state_at.as_deref()), (true, Some("2026-12-08T10:00:10.000Z")));

        // Reverse direction: older open on HUB, strictly newer close on HUB2.
        s.hear_threads(HUB, &[at("1", "release-notes", "open", 3, Some("2026-12-08T10:00:12.000Z"))], false).unwrap();
        s.hear_threads(HUB2, &[at("9", "release-notes", "closed", 3, Some("2026-12-08T10:00:15.000Z"))], false).unwrap();
        let r = row_of(&s, "release-notes");
        assert_eq!((r.open, r.state_at.as_deref()), (false, Some("2026-12-08T10:00:15.000Z")));

        // Clock-offset normalization: HUB runs +60s fast, so 10:01:30Z normalizes to 10:00:30Z,
        // losing to HUB2's 10:00:45Z (offset 0) even though HUB's raw timestamp is larger.
        s.set_meta(&crate::store::clock_key(HUB), "60000").unwrap();
        s.set_meta(&crate::store::clock_key(HUB2), "0").unwrap();
        s.hear_threads(HUB, &[at("1", "release-notes", "open", 4, Some("2026-12-08T10:01:30.000Z"))], false).unwrap();
        s.hear_threads(HUB2, &[at("9", "release-notes", "closed", 4, Some("2026-12-08T10:00:45.000Z"))], false).unwrap();
        let r = row_of(&s, "release-notes");
        assert_eq!((r.open, r.state_at.as_deref()), (false, Some("2026-12-08T10:00:45.000Z")));

        // Exact normalized tie (HUB 10:02:00Z - 60s == HUB2 10:01:00Z) preserves open=true.
        s.hear_threads(HUB, &[at("1", "release-notes", "open", 5, Some("2026-12-08T10:02:00.000Z"))], false).unwrap();
        s.hear_threads(HUB2, &[at("9", "release-notes", "closed", 5, Some("2026-12-08T10:01:00.000Z"))], false).unwrap();
        assert!(row_of(&s, "release-notes").open);

        // A timestamped state_at beats a missing (None) state_at.
        s.hear_threads(HUB, &[at("2", "billing", "open", 1, None)], false).unwrap();
        s.hear_threads(HUB2, &[at("8", "billing", "closed", 1, Some("2026-12-08T10:00:00.000Z"))], false).unwrap();
        assert!(!row_of(&s, "billing").open);
    }

    #[test]
    fn a_close_picked_here_shows_at_once_and_is_owed_until_the_hub_says_it() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.set_thread_owed(HUB, ORG, "release-notes", Some(false)).unwrap();
        assert!(!s.threads().unwrap()[0].open, "closed for the window before the hub took it");
        assert_eq!(s.threads_owed(HUB).unwrap(), [(ORG.to_owned(), "release-notes".to_owned(), false, Some(1), "1".to_owned())], "with the revision it was picked at and the thread's id");
        // the hub's word that it is closed ends the debt
        s.hear_threads(HUB, &[is("1", "release-notes", "closed", 2)], false).unwrap();
        assert!(s.threads_owed(HUB).unwrap().is_empty());
        assert!(!s.threads().unwrap()[0].open);
    }

    #[test]
    fn a_choice_keeps_the_revision_it_was_made_at_whatever_comes_after() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 3)], false).unwrap();
        s.set_thread_owed(HUB, ORG, "release-notes", Some(false)).unwrap();
        // the other side closed it and reopened it while this device was away: the news moves the row's
        // revision, never the choice's, so the hub can tell the choice is older than what it has
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 5)], false).unwrap();
        assert_eq!(s.threads_owed(HUB).unwrap(), [(ORG.to_owned(), "release-notes".to_owned(), false, Some(3), "1".to_owned())]);
        assert_eq!(s.thread_hubs(ORG, "release-notes").unwrap()[0].rev, 5);
        // picked again before it is told: still the first one's revision
        s.set_thread_owed(HUB, ORG, "release-notes", Some(true)).unwrap();
        s.set_thread_owed(HUB, ORG, "release-notes", Some(false)).unwrap();
        assert_eq!(s.threads_owed(HUB).unwrap()[0].3, Some(3));
        // told, or dropped: nothing is kept of it
        s.set_thread_owed(HUB, ORG, "release-notes", None).unwrap();
        assert!(s.threads_owed(HUB).unwrap().is_empty());
        s.set_thread_owed(HUB, ORG, "release-notes", Some(false)).unwrap();
        assert_eq!(s.threads_owed(HUB).unwrap()[0].3, Some(5), "a new choice is made at what is known now");
    }

    #[test]
    fn thread_active_and_active_at_merge_across_hubs() {
        let s = store();
        let mut t1 = t("1", "release-notes", "open", 1);
        t1.active_at = Some("2026-12-05T10:00:00.000Z".into());
        let mut t1b = t("9", "release-notes", "open", 1);
        t1b.active_at = Some("2026-12-05T12:00:00.000Z".into());
        s.hear_threads(HUB, &[ThreadChange::Is(t1), is("2", "billing", "open", 1)], false).unwrap();
        s.hear_threads(HUB2, &[ThreadChange::Is(t1b)], false).unwrap();
        assert!(!s.threads().unwrap()[0].active);
        let said: ThreadActiveMap =
            serde_json::from_value(serde_json::json!({ ORG: ["release-notes"] })).unwrap();
        assert!(s.hear_thread_active(HUB, Some(&said)).unwrap());
        assert!(!s.hear_thread_active(HUB, Some(&said)).unwrap(), "the same word again moves nothing");
        let all = s.threads().unwrap();
        assert_eq!((all[0].active, all[0].active_at.as_deref()), (false, None));
        assert_eq!(
            (all[1].active, all[1].active_at.as_deref(), all[1].active_hub.as_deref()),
            (true, Some("2026-12-05T12:00:00.000Z"), Some(HUB2))
        );
        // an answer with presence and no thread_active: none is active on that hub
        assert!(s.hear_thread_active(HUB, None).unwrap());
        assert!(s.threads().unwrap().iter().all(|t| !t.active));
    }

    #[test]
    fn thread_mail_is_its_own_chat_with_its_own_unread_count() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        assert!(s.upsert_synced(HUB, ME, &msg("m1", ORG, None, "2026-12-03T10:00:00.000Z")).unwrap());
        assert!(s.upsert_synced(HUB, ME, &msg("m2", ORG, Some("release-notes"), "2026-12-03T10:00:01.000Z")).unwrap());
        assert!(s.upsert_synced(HUB, ME, &msg("m3", ORG, Some("release-notes"), "2026-12-03T10:00:02.000Z")).unwrap());
        let chats = s.chats().unwrap();
        assert_eq!(chats.iter().map(|c| (c.peer.as_str(), c.unread)).collect::<Vec<_>>(), [("acme.111111/release-notes", 2), ("acme.111111", 1)]);
        assert_eq!(s.chat("acme.111111/release-notes", None, None, 50).unwrap().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["m2", "m3"]);
        assert_eq!(s.chat(ORG, None, None, 50).unwrap().len(), 1);
        // reading the thread leaves the main conversation unread
        s.mark_seen("acme.111111/release-notes", "t1").unwrap();
        assert_eq!((s.unread(ORG).unwrap(), s.unread("acme.111111/release-notes").unwrap()), (1, 0));
        assert_eq!(s.chats_with(ORG).unwrap(), ["acme.111111", "acme.111111/release-notes"]);
    }

    #[test]
    fn mail_kept_flat_moves_into_its_thread_once_the_hub_says_where_it_is() {
        let s = store();
        // stored by a build before threads: all in the contact's one chat
        assert!(s.upsert_synced(HUB, ME, &msg("old", ORG, None, "2026-12-03T10:00:00.000Z")).unwrap());
        assert_eq!(s.unread(ORG).unwrap(), 1);
        // the hub's word on it now names its thread: it moves, nothing is new
        assert!(!s.upsert_synced(HUB, ME, &msg("old", ORG, Some("release-notes"), "2026-12-03T10:00:00.000Z")).unwrap());
        assert_eq!((s.unread(ORG).unwrap(), s.unread("acme.111111/release-notes").unwrap()), (0, 1));
        assert_eq!(s.message("old").unwrap().unwrap().peer, "acme.111111/release-notes");
        // a later answer without the thread (another device's plain copy) never moves it back
        assert!(!s.upsert_synced(HUB2, ME, &msg("old", ORG, None, "2026-12-03T10:00:00.000Z")).unwrap());
        assert_eq!(s.message("old").unwrap().unwrap().peer, "acme.111111/release-notes");
    }

    #[test]
    fn a_thread_gone_from_its_last_hub_leaves_its_mail_in_the_main_conversation() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.hear_threads(HUB2, &[is("9", "release-notes", "open", 1)], false).unwrap();
        s.upsert_synced(HUB, ME, &msg("m1", ORG, Some("release-notes"), "2026-12-03T10:00:00.000Z")).unwrap();
        let gone = |id: &str| ThreadChange::Gone { id: id.into(), with: ORG.into(), thread: "release-notes".into() };
        // still held on the other hub: the chat stays
        s.hear_threads(HUB, &[gone("1")], false).unwrap();
        assert_eq!(s.message("m1").unwrap().unwrap().peer, "acme.111111/release-notes");
        assert_eq!(s.threads().unwrap()[0].hubs, [HUB2]);
        // gone from the last one: its mail is the contact's again
        let touched = s.hear_threads(HUB2, &[gone("9")], false).unwrap();
        assert!(touched.contains(&ORG.to_owned()) && touched.contains(&"acme.111111/release-notes".to_owned()));
        assert!(s.threads().unwrap().is_empty());
        assert_eq!(s.message("m1").unwrap().unwrap().peer, ORG);
        // the same name made again is a new, empty thread
        s.hear_threads(HUB, &[is("77", "release-notes", "open", 1)], false).unwrap();
        assert!(s.chat("acme.111111/release-notes", None, None, 50).unwrap().is_empty());
    }

    #[test]
    fn what_was_never_sent_stays_the_removed_threads_own() {
        let s = store();
        let key = "acme.111111/release-notes";
        let queue = |id: &str| {
            s.queue_outgoing(&NewOutgoing { id: id.into(), peer: key.into(), body: format!("unsent {id}"), kind: None, reply_to: None, attachments: vec![] }, "2026-12-03T10:00:05.000Z").unwrap()
        };
        let gone = |id: &str| ThreadChange::Gone { id: id.into(), with: ORG.into(), thread: "release-notes".into() };
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.upsert_synced(HUB, ME, &msg("got", ORG, Some("release-notes"), "2026-12-03T10:00:00.000Z")).unwrap();
        queue("q1");
        queue("q2");
        s.fail_send("q2", "the hub was away").unwrap();
        s.set_draft(key, "half a thought").unwrap();
        s.set_draft(ORG, "for the main conversation").unwrap();
        s.hear_threads(HUB, &[gone("1")], false).unwrap();
        let left = "acme.111111/release-notes~1";
        // POSITIVE CONTROL: what was received is the contact's main conversation again
        assert_eq!(s.message("got").unwrap().unwrap().peer, ORG);
        // what was never sent keeps its thread: stopped, with words to act on; an earlier failure keeps its own
        let (q1, q2) = (s.message("q1").unwrap().unwrap(), s.message("q2").unwrap().unwrap());
        assert_eq!((q1.peer.as_str(), q1.state.as_str(), q1.error.as_deref()), (left, "failed", Some(crate::chat::THREAD_GONE)));
        assert_eq!((q2.peer.as_str(), q2.state.as_str(), q2.error.as_deref()), (left, "failed", Some("the hub was away")));
        assert!(s.queued().unwrap().is_empty(), "nothing of it is left for the queue");
        // the thread's draft goes with what is left of it, as an unsent message; the main conversation's is its own
        let kept: Vec<_> = s.chat(left, None, None, 50).unwrap().into_iter().filter(|m| m.body == "half a thought").collect();
        assert_eq!(kept.iter().map(|m| (m.outgoing, m.state.as_str(), m.error.as_deref())).collect::<Vec<_>>(), [(true, "failed", Some(crate::chat::THREAD_GONE))]);
        assert_eq!(s.draft(left).unwrap(), None);
        assert_eq!(s.draft(ORG).unwrap().as_deref(), Some("for the main conversation"));
        assert_eq!(s.draft(key).unwrap(), None);
        // a thread made later under the same name starts with none of it
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        assert!(s.chat(key, None, None, 50).unwrap().is_empty());
        assert_eq!(s.draft(key).unwrap(), None);
        // and what a second removal leaves is kept apart from the first's
        queue("q3");
        s.hear_threads(HUB, &[gone("2")], false).unwrap();
        assert_eq!(s.message("q3").unwrap().unwrap().peer, "acme.111111/release-notes~2");
        assert_eq!(s.message("q1").unwrap().unwrap().peer, left);
        // the same holds when the news only names the new thread (removed and made again while away)
        s.hear_threads(HUB, &[is("3", "release-notes", "open", 1)], false).unwrap();
        queue("q4");
        s.hear_threads(HUB, &[is("4", "release-notes", "open", 1)], false).unwrap();
        assert_eq!(s.message("q4").unwrap().unwrap().peer, "acme.111111/release-notes~3");
    }

    #[test]
    fn a_name_under_another_id_is_another_thread() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 5)], false).unwrap();
        s.upsert_synced(HUB, ME, &msg("m1", ORG, Some("release-notes"), "2026-12-03T10:00:00.000Z")).unwrap();
        // removed and made again while this device was away: the news names only the new one
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        assert_eq!(s.thread_hubs(ORG, "release-notes").unwrap()[0].id, "2");
        assert_eq!(s.message("m1").unwrap().unwrap().peer, ORG, "the old thread's mail is not the new thread's");
    }

    /// Review 2026-12-04: a thread with nothing unsent but a draft.
    #[test]
    fn a_removed_threads_draft_alone_is_kept_where_it_is_found_and_no_late_save_brings_it_back() {
        let s = store();
        let key = "acme.111111/release-notes";
        let left = "acme.111111/release-notes~1";
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.set_draft(key, "only a draft").unwrap();
        assert_eq!(s.draft(key).unwrap().as_deref(), Some("only a draft"), "POSITIVE CONTROL: a thread this device has keeps its draft");
        s.hear_threads(HUB, &[ThreadChange::Gone { id: "1".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        // it has a chat of its own, so the list shows it, with the text as an unsent message
        assert!(s.chats().unwrap().iter().any(|c| c.peer == left), "what is left is listed");
        let rows = s.chat(left, None, None, 50).unwrap();
        assert_eq!(rows.iter().map(|m| (m.body.as_str(), m.state.as_str(), m.error.as_deref())).collect::<Vec<_>>(), [("only a draft", "failed", Some(crate::chat::THREAD_GONE))]);
        assert!(s.queued().unwrap().is_empty());
        // the box that was open on the thread saves once more, late: the thread is not there, nothing is kept
        s.set_draft(key, "only a draft, late").unwrap();
        assert_eq!(s.draft(key).unwrap(), None);
        // a thread made later under the name starts empty and keeps its own draft
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        assert_eq!(s.draft(key).unwrap(), None);
        s.set_draft(key, "new words").unwrap();
        assert_eq!(s.draft(key).unwrap().as_deref(), Some("new words"));
    }

    /// Review 2026-12-04: in a reset every row is stale until the hub names it again, and the hub's removal
    /// record of an EARLIER thread of the name can come before the live one.
    #[test]
    fn a_removal_record_of_an_earlier_thread_does_not_take_the_one_held_now() {
        let s = store();
        let key = "acme.111111/release-notes";
        let gone = |id: &str| ThreadChange::Gone { id: id.into(), with: ORG.into(), thread: "release-notes".into() };
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        s.queue_outgoing(&NewOutgoing { id: "q1".into(), peer: key.into(), body: "unsent".into(), kind: None, reply_to: None, attachments: vec![] }, "2026-12-03T10:00:05.000Z").unwrap();
        s.set_draft(key, "kept").unwrap();
        // the first page of a snapshot names only the earlier thread's removal
        s.hear_threads(HUB, &[gone("1")], true).unwrap();
        let q1 = s.message("q1").unwrap().unwrap();
        assert_eq!((q1.peer.as_str(), q1.state.as_str()), (key, "queued"), "the thread held now keeps its queued mail");
        assert_eq!(s.draft(key).unwrap().as_deref(), Some("kept"));
        // the live row comes, the snapshot ends: nothing was taken
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        s.threads_snapshot_done(HUB).unwrap();
        assert_eq!(s.thread_hubs(ORG, "release-notes").unwrap()[0].id, "2");
        assert_eq!(s.message("q1").unwrap().unwrap().peer, key);
        // POSITIVE CONTROL: its own removal record does take it
        s.hear_threads(HUB, &[gone("2")], false).unwrap();
        assert!(s.message("q1").unwrap().unwrap().peer.starts_with("acme.111111/release-notes~"));
    }

    /// Review 2026-12-04, second batch, finding 2: the worker reads row and destination in one step, and the
    /// id is the one the message was queued with.
    #[test]
    fn a_queued_thread_message_goes_only_as_the_thread_it_was_queued_for() {
        let s = store();
        let key = "acme.111111/release-notes";
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.hear_threads(HUB2, &[is("5", "release-notes", "open", 1)], false).unwrap();
        s.queue_outgoing(&NewOutgoing { id: "q1".into(), peer: key.into(), body: "for 1 and 5".into(), kind: None, reply_to: None, attachments: vec![] }, "2026-12-03T10:00:05.000Z").unwrap();
        assert_eq!(s.thread_send_ref("q1", key, HUB).unwrap(), SendRef::As("1".into()), "POSITIVE CONTROL");
        // another thread takes the name on one hub (the other still holds the first, so nothing is dissolved)
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        assert_eq!(s.message("q1").unwrap().unwrap().peer, key);
        assert_eq!(s.thread_send_ref("q1", key, HUB).unwrap(), SendRef::NotThere, "never as the thread made later under the name");
        assert_eq!(s.thread_send_ref("q1", key, HUB2).unwrap(), SendRef::As("5".into()), "the hub that still holds its thread takes it");
        // a message queued now is for what is there now
        s.queue_outgoing(&NewOutgoing { id: "q2".into(), peer: key.into(), body: "for 2 and 5".into(), kind: None, reply_to: None, attachments: vec![] }, "2026-12-03T10:00:06.000Z").unwrap();
        assert_eq!(s.thread_send_ref("q2", key, HUB).unwrap(), SendRef::As("2".into()));
        // what is left of a removed thread, and a main conversation's message, are not a thread's to send
        s.hear_threads(HUB, &[ThreadChange::Gone { id: "2".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        s.hear_threads(HUB2, &[ThreadChange::Gone { id: "5".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        assert_eq!(s.thread_send_ref("q1", key, HUB2).unwrap(), SendRef::NotMine);
        assert_eq!(s.thread_send_ref("nope", key, HUB).unwrap(), SendRef::NotMine);
    }

    /// Second batch (07:49Z): a send is admitted for one conversation, and its files are copied before it is
    /// queued. A thread that went meanwhile, with another under its name, queues nothing.
    #[test]
    fn a_send_admitted_for_one_thread_is_not_queued_in_the_one_made_meanwhile() {
        let s = store();
        let key = "acme.111111/release-notes";
        let out = |id: &str| NewOutgoing { id: id.into(), peer: key.into(), body: "written in the first".into(), kind: None, reply_to: None, attachments: vec![] };
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        let first = s.thread_admitted(ORG, "release-notes").unwrap().expect("held");
        assert!(s.queue_prepared_for(&out("ok"), "2026-12-03T10:00:05.000Z", &[], &[], None, &[], Some(&first)).unwrap(), "POSITIVE CONTROL");
        // while the next one's files were being copied, another thread took the name
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        assert!(!s.queue_prepared_for(&out("late"), "2026-12-03T10:00:06.000Z", &[], &[], None, &[], Some(&first)).unwrap());
        assert!(s.message("late").unwrap().is_none(), "nothing was queued");
        // or the thread simply went
        s.hear_threads(HUB, &[ThreadChange::Gone { id: "2".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        assert!(!s.queue_prepared_for(&out("gone"), "2026-12-03T10:00:07.000Z", &[], &[], None, &[], Some(&first)).unwrap());
        assert_eq!(s.thread_of(ORG, "release-notes").unwrap(), None);
    }

    /// The ids a message keeps are those of the moment it was admitted, and automatic sending picks among the
    /// hubs that still hold that thread under them (review 2026-12-04, first hand-in of round 2).
    #[test]
    fn a_message_goes_through_a_hub_that_still_holds_the_thread_it_was_admitted_for() {
        let s = store();
        let key = "acme.111111/release-notes";
        let out = |id: &str| NewOutgoing { id: id.into(), peer: key.into(), body: id.into(), kind: None, reply_to: None, attachments: vec![] };
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.hear_threads(HUB2, &[is("5", "release-notes", "open", 1)], false).unwrap();
        let admitted = s.thread_admitted(ORG, "release-notes").unwrap().expect("held");
        // while its files are copied, one hub's copy is replaced; the other still holds the conversation
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        assert_eq!(s.thread_of(ORG, "release-notes").unwrap().as_deref(), Some(admitted.of.as_str()), "the same conversation");
        assert!(s.queue_prepared_for(&out("x"), "2026-12-03T10:00:05.000Z", &[], &[], None, &[], Some(&admitted)).unwrap());
        assert_eq!(s.thread_send_hubs("x").unwrap(), vec![HUB2.to_owned()], "only the hub with the original copy");
        assert_eq!(s.thread_send_ref("x", key, HUB).unwrap(), SendRef::NotThere, "never as the copy made meanwhile");
        assert_eq!(s.thread_send_ref("x", key, HUB2).unwrap(), SendRef::As("5".into()));
        // POSITIVE CONTROL: one queued now may take either hub
        s.queue_outgoing(&out("y"), "2026-12-03T10:00:06.000Z").unwrap();
        assert_eq!(s.thread_send_hubs("y").unwrap(), vec![HUB.to_owned(), HUB2.to_owned()]);
        // the last original copy goes: none is left to choose
        s.hear_threads(HUB2, &[is("6", "release-notes", "open", 1)], false).unwrap();
        assert!(s.thread_send_hubs("x").unwrap().is_empty());
    }

    /// Close, then Reopen before the hub answered the Close: the later choice stays owed and goes out on the
    /// revision the hub answered with (review 2026-12-04: it ended closed with nothing queued).
    #[test]
    fn a_choice_made_while_the_one_before_is_being_told_is_kept() {
        let s = store();
        let name = "release-notes";
        // what Engine::set_thread_open decides for one hub's copy
        let pick = |s: &Store, open: bool| {
            assert_eq!(s.pick_thread_open(ORG, name, open, None).unwrap(), Picked::Owed);
        };
        s.hear_threads(HUB, &[is("1", name, "open", 1)], false).unwrap();
        pick(&s, false);
        // the hub is being asked to close it; before its answer, Reopen is picked
        assert!(s.claim_thread_telling(HUB, ORG, name, "1", false, Some(1)).unwrap(), "POSITIVE CONTROL: what is owed is taken");
        pick(&s, true);
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].owed, Some(true), "the later choice is owed");
        // the hub answers the Close
        assert!(s.thread_state_told(HUB, ORG, name, "1", false, Some(&t("1", name, "closed", 2))).unwrap());
        assert_eq!(s.threads_owed(HUB).unwrap(), [(ORG.to_owned(), name.to_owned(), true, Some(2), "1".to_owned())], "the reopen is still to be told, on the answered revision");
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].telling, None);
        // ...and its answer ends it
        assert!(s.thread_state_told(HUB, ORG, name, "1", true, Some(&t("1", name, "open", 3))).unwrap());
        assert!(s.threads_owed(HUB).unwrap().is_empty());
        // POSITIVE CONTROL: with nothing being told, picking back what the hub says owes nothing
        pick(&s, false);
        pick(&s, true);
        assert!(s.threads_owed(HUB).unwrap().is_empty());
        // the same choice again while the hub is being asked: it is still owed if that request breaks off...
        pick(&s, false);
        assert!(s.claim_thread_telling(HUB, ORG, name, "1", false, Some(3)).unwrap());
        pick(&s, false);
        s.clear_thread_telling(HUB).unwrap();
        assert_eq!(s.threads_owed(HUB).unwrap(), [(ORG.to_owned(), name.to_owned(), false, Some(3), "1".to_owned())], "asked again");
        // ...also when it was taken back in between, and nothing once it is answered
        assert!(s.claim_thread_telling(HUB, ORG, name, "1", false, Some(3)).unwrap());
        pick(&s, true);
        pick(&s, false);
        s.clear_thread_telling(HUB).unwrap();
        assert_eq!(s.threads_owed(HUB).unwrap().len(), 1);
        assert!(s.claim_thread_telling(HUB, ORG, name, "1", false, Some(3)).unwrap());
        pick(&s, false);
        assert!(s.thread_state_told(HUB, ORG, name, "1", false, None).unwrap());
        assert!(s.threads_owed(HUB).unwrap().is_empty(), "answered");
        // a refusal of what was asked leaves a later choice that asks for what the hub has owed nothing
        pick(&s, false);
        assert!(s.claim_thread_telling(HUB, ORG, name, "1", false, Some(3)).unwrap());
        pick(&s, true);
        assert!(s.thread_state_told(HUB, ORG, name, "1", false, None).unwrap());
        assert!(s.threads_owed(HUB).unwrap().is_empty(), "the hub kept it open, which is what was picked last");
        // A decision taken back, or made anew, after the list of what is owed was read is not asked: the list
        // says (close, revision 3); meanwhile the close is taken back
        pick(&s, false);
        let listed = s.threads_owed(HUB).unwrap();
        assert_eq!(listed, [(ORG.to_owned(), name.to_owned(), false, Some(3), "1".to_owned())]);
        pick(&s, true);
        assert!(!s.claim_thread_telling(HUB, ORG, name, "1", false, Some(3)).unwrap(), "the cancelled close is not sent");
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].telling, None);
        // nor is one listed for a thread that another has replaced since
        pick(&s, false);
        s.hear_threads(HUB, &[is("2", name, "open", 1)], false).unwrap();
        assert!(!s.claim_thread_telling(HUB, ORG, name, "1", false, Some(3)).unwrap());
    }

    /// A message reopened the thread on both hubs and this device has heard it from one so far. The choice goes
    /// to both: the other one still says what it said before.
    #[test]
    fn a_choice_goes_to_every_hub_while_they_say_different_things() {
        for close in [true, false] {
            let s = store();
            let name = "release-notes";
            let (was, now) = if close { ("closed", "open") } else { ("open", "closed") };
            s.hear_threads(HUB, &[is("1", name, was, 2)], false).unwrap();
            s.hear_threads(HUB2, &[is("5", name, was, 2)], false).unwrap();
            // CONTROL: what both say already is told to none
            s.pick_thread_open(ORG, name, !close, None).unwrap();
            assert!(s.threads_owed(HUB).unwrap().is_empty() && s.threads_owed(HUB2).unwrap().is_empty());
            s.hear_threads(HUB, &[is("1", name, now, 3)], false).unwrap();
            let owed = |hub: &str| s.threads_owed(hub).unwrap().into_iter().map(|o| (o.2, o.3)).collect::<Vec<_>>();
            s.pick_thread_open(ORG, name, !close, None).unwrap();
            assert_eq!(owed(HUB), [(!close, Some(3))]);
            assert_eq!(owed(HUB2), [(!close, Some(2))], "it may have changed there too");
            // the first hub is done; the same choice again takes nothing back from the other
            assert!(s.thread_state_told(HUB, ORG, name, "1", !close, Some(&t("1", name, was, 4))).unwrap());
            s.pick_thread_open(ORG, name, !close, None).unwrap();
            assert!(owed(HUB).is_empty());
            assert_eq!(owed(HUB2), [(!close, Some(2))]);
            // the news comes, and the choice still stands
            s.hear_threads(HUB2, &[is("5", name, now, 3)], false).unwrap();
            assert_eq!(owed(HUB2).len(), 1);
            assert!(s.thread_state_told(HUB2, ORG, name, "5", !close, Some(&t("5", name, was, 4))).unwrap());
            assert!(owed(HUB2).is_empty());
        }
    }

    /// Review 2026-12-04, HC-13: a reply typed on a thread's notification is a message of that thread, sent as
    /// one, and a thread that is gone takes none.
    #[test]
    fn a_notification_reply_in_a_thread_is_queued_for_that_thread() {
        let s = store();
        let me = "me.000000";
        s.set_meta("identity.address", me).unwrap();
        let key = "acme.111111/release-notes";
        let (live, late) = ("bb05866b-b96c-46c0-ae3f-236b3dd65fa2", "cc05866b-b96c-46c0-ae3f-236b3dd65fa3");
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        // (a thread's reply with no conversation named is not admitted, whatever was shown before)
        assert!(s.queue_notification_reply(me, "aa05866b-b96c-46c0-ae3f-236b3dd65fa1", key, "of nothing").is_err());
        assert!(s.queue_notification_reply_of(me, "aa05866b-b96c-46c0-ae3f-236b3dd65fa8", key, "of nothing", Some("")).is_err());
        let one = s.thread_of(ORG, "release-notes").unwrap().unwrap();
        assert!(s.queue_notification_reply_of(me, live, key, "from the notification", Some(&one)).unwrap());
        // a notification of a message in the thread is of this chat and this conversation
        assert_eq!(s.notice_target(live, key).unwrap(), (key.to_owned(), one.clone()));
        // what the shell is given for a message accepted into conversation `of` of chat `key`
        let notice = |s: &Store, id: &str, of: &str| {
            let ev = crate::engine::Event::Incoming { owner: me.into(), peer: key.into(), id: id.into(), of: of.into(), preview: "hello".into(), quiet: false };
            crate::notification_reply::incoming_notice(&ev, s, true).map(|n| (n.peer.clone(), n.of.clone(), n.can_reply()))
        };
        assert_eq!(notice(&s, live, &one), Some((key.to_owned(), one.clone(), true)), "POSITIVE CONTROL: it can be answered, in its thread");
        assert_eq!(notice(&s, live, ""), Some((key.to_owned(), String::new(), false)), "a thread's message with no conversation proven: no reply");
        assert_eq!(s.thread_send_hubs(live).unwrap(), vec![HUB.to_owned()], "the worker has a hub to send it through");
        assert_eq!(s.thread_send_ref(live, key, HUB).unwrap(), SendRef::As("1".into()));
        // the thread goes: a reply to an old notification of it is refused, and nothing is queued
        s.hear_threads(HUB, &[ThreadChange::Gone { id: "1".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        assert!(s.queue_notification_reply_of(me, late, key, "too late", Some(&one)).is_err());
        assert!(s.message(late).unwrap().is_none());
        // POSITIVE CONTROL: the main conversation takes a reply as it always did
        assert!(s.queue_notification_reply(me, late, ORG, "plain").unwrap());
        // A notification is of one conversation: its reply, typed after that thread went and another took the
        // name, is refused (review 2026-12-04). A notification of the new thread is answered in the new one.
        let (old, new) = ("dd05866b-b96c-46c0-ae3f-236b3dd65fa4", "ee05866b-b96c-46c0-ae3f-236b3dd65fa5");
        s.hear_threads(HUB, &[is("3", "release-notes", "open", 1)], false).unwrap();
        let three = s.thread_of(ORG, "release-notes").unwrap().unwrap();
        s.hear_threads(HUB, &[is("4", "release-notes", "open", 1)], false).unwrap();
        assert!(s.queue_notification_reply_of(me, old, key, "for thread 3", Some(&three)).is_err());
        assert!(s.message(old).unwrap().is_none());
        let four = s.thread_of(ORG, "release-notes").unwrap().unwrap();
        assert!(s.queue_notification_reply_of(me, new, key, "for thread 4", Some(&four)).unwrap());
        assert_eq!(s.thread_send_ref(new, key, HUB).unwrap(), SendRef::As("4".into()));
        // A NOTIFICATION SHOWN LATE (held for a translation) follows its message: the message of thread 1 left
        // the thread's chat when that thread went, so its notification is not of the thread that has the name
        // now and carries no word of it (review 2026-12-04)
        let (chat, word) = s.notice_target(live, key).unwrap();
        assert_ne!(chat, key, "the message is not in the thread's chat any more");
        assert_ne!(word, four, "and its notification does not get the replacement's word");
        assert_eq!(s.notice_target(new, key).unwrap(), (key.to_owned(), four.clone()), "POSITIVE CONTROL: a message of the thread that is there");
        // ...so no notification is shown for the old message when it is released now, whichever word it is
        // released with: a thread's notification never falls back to another chat (plan section 3). The new
        // thread's own message can be answered there
        assert_eq!(notice(&s, live, &one), None);
        assert_eq!(notice(&s, live, &four), None);
        assert_eq!(notice(&s, new, &four), Some((key.to_owned(), four.clone(), true)), "POSITIVE CONTROL");
        // a message accepted into the thread before (word `three`) that somehow still lay in the chat would not
        // be answered into the thread that is there
        assert_eq!(notice(&s, new, &three), Some((key.to_owned(), String::new(), false)));
        // ANDROID carries the word from the notification that was answered through its saved work: a reply
        // saved for thread 4 that runs after thread 5 took the name, and after a notification of thread 5 was
        // shown, is still refused; one that carries thread 5's word is taken (review 2026-12-04, finding 1)
        s.hear_threads(HUB, &[is("5", "release-notes", "open", 1)], false).unwrap();
        let five = s.thread_of(ORG, "release-notes").unwrap().unwrap();
        assert_ne!(four, five, "POSITIVE CONTROL: another conversation");
        let (saved, fresh) = ("ff05866b-b96c-46c0-ae3f-236b3dd65fa6", "ab05866b-b96c-46c0-ae3f-236b3dd65fa7");
        assert!(s.queue_notification_reply_of(me, saved, key, "saved for thread 4", Some(&four)).is_err());
        assert!(s.message(saved).unwrap().is_none());
        assert!(s.queue_notification_reply_of(me, fresh, key, "for thread 5", Some(&five)).unwrap());
        assert_eq!(s.thread_send_ref(fresh, key, HUB).unwrap(), SendRef::As("5".into()));
    }

    /// HC-18: what the hub is being asked shows until its answer, whatever was picked and taken back meanwhile.
    #[test]
    fn a_close_on_its_way_reads_closed_after_a_reopen_was_picked_and_taken_back() {
        let s = store();
        let name = "release-notes";
        let pick = |s: &Store, open: bool| {
            assert_eq!(s.pick_thread_open(ORG, name, open, None).unwrap(), Picked::Owed);
        };
        s.hear_threads(HUB, &[is("1", name, "open", 1)], false).unwrap();
        assert!(s.threads().unwrap()[0].open, "POSITIVE CONTROL");
        pick(&s, false);
        assert!(s.claim_thread_telling(HUB, ORG, name, "1", false, Some(1)).unwrap());
        pick(&s, true);
        assert!(s.threads().unwrap()[0].open, "the reopen picked meanwhile shows");
        pick(&s, false);
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].owed, Some(false), "taken back: still owed, should the close on its way break off");
        assert!(!s.threads().unwrap()[0].open, "and the window reads closed, not the state the hub last told");
        assert!(s.thread_state_told(HUB, ORG, name, "1", false, Some(&t("1", name, "closed", 2))).unwrap());
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].owed, None, "the answer ends it");
        assert!(!s.threads().unwrap()[0].open);
    }

    /// A Close picked on the row of a thread that went is not recorded against the thread that has its name now
    /// (review 2026-12-04): the row's conversation is compared in the step that records the choice.
    #[test]
    fn a_close_picked_on_a_thread_that_went_does_not_close_its_replacement() {
        let s = store();
        let name = "release-notes";
        s.hear_threads(HUB, &[is("1", name, "open", 1)], false).unwrap();
        let old = s.thread_of(ORG, name).unwrap().expect("POSITIVE CONTROL: the thread has its conversation word");
        // the thread goes and another takes its name while the window still shows the old row
        s.hear_threads(HUB, &[is("2", name, "open", 1)], false).unwrap();
        let new = s.thread_of(ORG, name).unwrap().unwrap();
        assert_ne!(old, new, "POSITIVE CONTROL: another conversation");
        assert_eq!(s.pick_thread_open(ORG, name, false, Some(&old)).unwrap(), Picked::Other);
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].owed, None, "nothing is owed for the replacement");
        assert!(s.threads().unwrap()[0].open, "and it reads open");
        // POSITIVE CONTROL: picked on the row that is there, it is recorded
        assert_eq!(s.pick_thread_open(ORG, name, false, Some(&new)).unwrap(), Picked::Owed);
        assert_eq!(s.thread_hubs(ORG, name).unwrap()[0].owed, Some(false));
        // no thread of the name at all
        assert_eq!(s.pick_thread_open(ORG, "no-such", false, None).unwrap(), Picked::Gone);
    }

    /// HC-20: a hub removed from this device takes its threads the way a removal does.
    #[test]
    fn removing_a_hub_dissolves_the_threads_only_it_held() {
        let s = store();
        let out = |id: &str, key: &str| NewOutgoing { id: id.into(), peer: key.into(), body: id.into(), kind: None, reply_to: None, attachments: vec![] };
        s.hear_threads(HUB, &[is("1", "only-here", "open", 1), is("2", "on-both", "open", 1)], false).unwrap();
        s.hear_threads(HUB2, &[is("9", "on-both", "open", 1)], false).unwrap();
        s.queue_outgoing(&out("q1", "acme.111111/only-here"), "2026-12-03T10:00:05.000Z").unwrap();
        s.queue_outgoing(&out("q2", "acme.111111/on-both"), "2026-12-03T10:00:06.000Z").unwrap();
        let (first, both) = (s.thread_of(ORG, "only-here").unwrap().unwrap(), s.thread_of(ORG, "on-both").unwrap().unwrap());
        // the chats the window must read again: the main conversation and both thread chats (review HC-21)
        assert_eq!(s.remove_hub(HUB).unwrap(), vec![ORG.to_owned(), "acme.111111/on-both".to_owned(), "acme.111111/only-here".to_owned()]);
        assert_eq!(s.thread_of(ORG, "only-here").unwrap(), None);
        assert!(s.message("q1").unwrap().unwrap().peer.starts_with("acme.111111/only-here~"), "what was never sent stays with what is left of it");
        // the thread the other hub still holds is the same conversation, with its queued mail
        assert_eq!(s.thread_of(ORG, "on-both").unwrap(), Some(both));
        assert_eq!(s.message("q2").unwrap().unwrap().peer, "acme.111111/on-both");
        assert_eq!(s.thread_send_hubs("q2").unwrap(), vec![HUB2.to_owned()]);
        // a thread made later under the dissolved name is another conversation
        s.add_hub(HUB, "t1").unwrap();
        s.hear_threads(HUB, &[is("7", "only-here", "open", 1)], false).unwrap();
        assert_ne!(s.thread_of(ORG, "only-here").unwrap(), Some(first));
    }

    /// Second batch, finding 5: a late answer is about the thread it was asked for.
    #[test]
    fn a_late_answer_to_a_close_says_nothing_of_the_thread_made_since() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.set_thread_owed(HUB, ORG, "release-notes", Some(false)).unwrap();
        // the thread goes and another takes the name; a close is picked for the new one too
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        s.set_thread_owed(HUB, ORG, "release-notes", Some(false)).unwrap();
        let before = s.thread_hubs(ORG, "release-notes").unwrap();
        // the hub's answer to the FIRST close arrives now
        assert!(!s.thread_state_told(HUB, ORG, "release-notes", "1", false, Some(&t("1", "release-notes", "closed", 2))).unwrap());
        assert_eq!(s.thread_hubs(ORG, "release-notes").unwrap(), before, "the new thread's row and its own pending close are as they were");
        assert_eq!(s.threads_owed(HUB).unwrap().len(), 1);
        // POSITIVE CONTROL: the answer for the thread held now applies and ends its debt
        assert!(s.thread_state_told(HUB, ORG, "release-notes", "2", false, Some(&t("2", "release-notes", "closed", 2))).unwrap());
        let now = s.thread_hubs(ORG, "release-notes").unwrap();
        assert_eq!((now[0].id.as_str(), now[0].open, now[0].owed), ("2", false, None));
    }

    /// Second batch, finding 5: a box opened on a thread saves for that thread only.
    #[test]
    fn a_late_save_from_the_box_of_an_earlier_thread_keeps_nothing() {
        let s = store();
        let key = "acme.111111/release-notes";
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        let first = s.threads().unwrap()[0].of.clone();
        s.set_draft_of(key, "typed in the first", Some(&first)).unwrap();
        assert_eq!(s.draft(key).unwrap().as_deref(), Some("typed in the first"), "POSITIVE CONTROL");
        s.set_draft(key, "").unwrap();
        // another thread takes the name, and something is being written in it
        // (a second hub that comes to hold the SAME thread, and goes again, leaves the conversation what it is)
        s.hear_threads(HUB2, &[is("7", "release-notes", "open", 1)], false).unwrap();
        assert_eq!(s.threads().unwrap()[0].of, first, "another hub's copy is the same conversation");
        s.hear_threads(HUB2, &[ThreadChange::Gone { id: "7".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        assert_eq!(s.threads().unwrap()[0].of, first, "while one hub still holds it, it is the same conversation");
        s.set_draft_of(key, "still the first", Some(&first)).unwrap();
        assert_eq!(s.draft(key).unwrap().as_deref(), Some("still the first"));
        s.set_draft(key, "").unwrap();
        s.hear_threads(HUB, &[is("2", "release-notes", "open", 1)], false).unwrap();
        let second = s.threads().unwrap()[0].of.clone();
        assert_ne!(first, second);
        s.set_draft_of(key, "typed in the second", Some(&second)).unwrap();
        // the first box saves once more as it closes: nothing of it is kept, and the second's draft stays
        s.set_draft_of(key, "typed in the first, late", Some(&first)).unwrap();
        s.set_draft_of(key, "", Some(&first)).unwrap();
        assert_eq!(s.draft(key).unwrap().as_deref(), Some("typed in the second"));
        let picks = crate::store::DraftAnswers { replies: vec!["m1".into()], ..Default::default() };
        s.set_draft_answers_of(key, &picks, Some(&first)).unwrap();
        assert_eq!(s.draft_answers(key).unwrap(), None);
        s.set_draft_answers_of(key, &picks, Some(&second)).unwrap();
        assert!(s.draft_answers(key).unwrap().is_some());
        // with no thread of the name at all, a save that names one keeps nothing either
        s.hear_threads(HUB, &[ThreadChange::Gone { id: "2".into(), with: ORG.into(), thread: "release-notes".into() }], false).unwrap();
        s.set_draft_answers_of(key, &picks, Some(&second)).unwrap();
        assert_eq!(s.draft_answers(key).unwrap(), None);
        // nor does one that names none (HC-20)
        s.set_draft_answers(key, &picks).unwrap();
        assert_eq!(s.draft_answers(key).unwrap(), None);
    }

    #[test]
    fn a_reset_keeps_what_the_hub_lists_again_and_drops_the_rest() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 3), is("2", "billing", "open", 1)], false).unwrap();
        s.upsert_synced(HUB, ME, &msg("m1", ORG, Some("billing"), "2026-12-03T10:00:00.000Z")).unwrap();
        // the first page of a snapshot: the hub's word wins whatever the rev, and
        // what is not named yet stays as it was
        s.hear_threads(HUB, &[is("1", "release-notes", "closed", 1)], true).unwrap();
        assert_eq!(s.threads().unwrap().iter().map(|t| (t.thread.as_str(), t.open)).collect::<Vec<_>>(), [("billing", true), ("release-notes", false)]);
        assert_eq!(s.message("m1").unwrap().unwrap().peer, "acme.111111/billing");
        // the snapshot ended without it: gone
        s.threads_snapshot_done(HUB).unwrap();
        assert_eq!(s.message("m1").unwrap().unwrap().peer, ORG);
        assert_eq!(s.threads().unwrap().len(), 1);
    }

    #[test]
    fn a_thread_counts_for_its_contact_in_the_tray_and_a_closed_contact_hides_its_threads() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1)], false).unwrap();
        s.upsert_synced(HUB, ME, &msg("m1", ORG, None, "2026-12-03T10:00:00.000Z")).unwrap();
        s.upsert_synced(HUB, ME, &msg("m2", ORG, Some("release-notes"), "2026-12-03T10:00:01.000Z")).unwrap();
        let (rows, any) = s.tray_overview().unwrap();
        assert!(any);
        assert_eq!(rows.iter().map(|r| (r.peer.as_str(), r.unread)).collect::<Vec<_>>(), [(ORG, 2)], "one entry per contact, every message once");
        assert_eq!(s.shortcut_contacts(true, None).unwrap().iter().map(|r| r.peer.as_str()).collect::<Vec<_>>(), [ORG]);
        // Close DM hides the contact and its threads on this device
        s.close_dm(ORG).unwrap();
        assert!(s.chats().unwrap().is_empty());
        // new mail in a thread brings the contact back
        s.upsert_live_synced_at(HUB, ME, &msg("m3", ORG, Some("release-notes"), "2026-12-03T10:00:02.000Z"), 0).unwrap();
        assert_eq!(s.chats().unwrap().len(), 2);
    }

    /// User 2026-12-04: "closed threads should just disappear"; "a thread should only be visible in hubchat if its
    /// open". The window has no row for a closed thread, so the totals must not count what is in one: an unread
    /// badge or a dot would point at nothing that can be opened (coordinator-opus 2026-12-04).
    #[test]
    fn what_is_in_a_closed_thread_is_not_counted_by_the_tray_or_the_taskbar() {
        let s = store();
        s.hear_threads(HUB, &[is("1", "release-notes", "open", 1), is("2", "billing", "open", 1)], false).unwrap();
        s.upsert_synced(HUB, ME, &msg("m1", ORG, None, "2026-12-03T10:00:00.000Z")).unwrap();
        s.upsert_synced(HUB, ME, &msg("m2", ORG, Some("release-notes"), "2026-12-03T10:00:01.000Z")).unwrap();
        s.upsert_synced(HUB, ME, &msg("m3", ORG, Some("billing"), "2026-12-03T10:00:02.000Z")).unwrap();
        let mut q = msg("q1", ORG, Some("billing"), "2026-12-03T10:00:03.000Z");
        q.env.kind = Some("question".into());
        s.upsert_synced(HUB, ME, &q).unwrap();
        let tray = |s: &Store| { let (rows, any) = s.tray_overview().unwrap(); (rows.iter().map(|r| (r.peer.clone(), r.unread)).collect::<Vec<_>>(), any) };
        assert_eq!(tray(&s), (vec![(ORG.to_string(), 4)], true), "POSITIVE CONTROL: open threads count with their contact");
        assert_eq!(s.taskbar_counts().unwrap(), (4, 1), "POSITIVE CONTROL");
        assert!(s.taskbar_attention().unwrap());
        // billing is closed: its two unread messages and its question leave every total
        s.hear_threads(HUB, &[is("2", "billing", "closed", 2)], false).unwrap();
        assert_eq!(tray(&s), (vec![(ORG.to_string(), 2)], true));
        assert_eq!(s.taskbar_counts().unwrap(), (2, 0));
        // the other thread too: only the main conversation's message is left
        s.hear_threads(HUB, &[is("1", "release-notes", "closed", 2)], false).unwrap();
        assert_eq!(tray(&s), (vec![(ORG.to_string(), 1)], true));
        assert_eq!(s.taskbar_counts().unwrap(), (1, 0));
        // nothing but closed threads has anything unread: no dot at all
        s.with(|c| { c.execute("UPDATE messages SET seen=1 WHERE id='m1'", [])?; Ok(()) }).unwrap();
        assert_eq!(tray(&s), (vec![(ORG.to_string(), 0)], false), "a closed thread's unread mail lights no dot");
        assert_eq!(s.taskbar_counts().unwrap(), (0, 0));
        assert!(!s.taskbar_attention().unwrap());
        // reopened: what was in it counts again
        s.hear_threads(HUB, &[is("2", "billing", "open", 3)], false).unwrap();
        assert_eq!(tray(&s), (vec![(ORG.to_string(), 2)], true));
        assert_eq!(s.taskbar_counts().unwrap(), (2, 1));
        assert!(s.taskbar_attention().unwrap());
        // the chats themselves are still listed for the window to judge: this is about the totals only
        assert_eq!(s.chats().unwrap().len(), 3);
    }

    #[test]
    fn a_question_in_a_thread_waits_in_that_thread_only() {
        let s = store();
        let mut q = msg("q1", ORG, Some("release-notes"), "2026-12-03T10:00:00.000Z");
        q.env.kind = Some("question".into());
        s.upsert_synced(HUB, ME, &q).unwrap();
        s.upsert_synced(HUB, ME, &msg("m1", ORG, None, "2026-12-03T10:00:01.000Z")).unwrap();
        let chats = s.chats().unwrap();
        let of = |key: &str| chats.iter().find(|c| c.peer == key).map(|c| c.needs_answer).unwrap();
        assert_eq!((of(ORG), of("acme.111111/release-notes")), (0, 1));
        // an answer in the main conversation does not settle the thread's question
        s.upsert_synced(HUB, ME, &msg("a1", ME, None, "2026-12-03T10:00:05.000Z")).unwrap();
        assert_eq!(s.chats().unwrap().iter().find(|c| c.peer == "acme.111111/release-notes").unwrap().needs_answer, 1);
        s.upsert_synced(HUB, ME, &msg("a2", ME, Some("release-notes"), "2026-12-03T10:00:06.000Z")).unwrap();
        assert_eq!(s.chats().unwrap().iter().find(|c| c.peer == "acme.111111/release-notes").unwrap().needs_answer, 0);
    }

    #[test]
    fn thread_active_at_merge_normalizes_hub_clock_offsets() {
        let s = store();
        let hub_fast = "https://a-fast.example";
        let hub_true = "https://b-true.example";
        let hub_slow = "https://c-slow.example";
        s.add_hub(hub_fast, "t0").unwrap();
        s.add_hub(hub_true, "t0").unwrap();
        s.add_hub(hub_slow, "t0").unwrap();
        s.set_meta(&crate::store::clock_key(hub_fast), "600000").unwrap(); // +10m fast
        s.set_meta(&crate::store::clock_key(hub_true), "0").unwrap();      // on time
        s.set_meta(&crate::store::clock_key(hub_slow), "-600000").unwrap(); // -10m slow

        let mut on_fast = t("1", "skew", "open", 1);
        // Real time 12:00:00Z -> fast hub (+10m) reports 12:10:00Z
        on_fast.active_at = Some("2026-12-05T12:10:00.000Z".into());
        let mut on_true = t("2", "skew", "open", 1);
        // Real time 12:05:00Z (5m NEWER) -> true hub (0m) reports 12:05:00Z
        on_true.active_at = Some("2026-12-05T12:05:00.000Z".into());

        s.hear_threads(hub_fast, &[ThreadChange::Is(on_fast)], false).unwrap();
        s.hear_threads(hub_true, &[ThreadChange::Is(on_true)], false).unwrap();
        let row = s.threads().unwrap().into_iter().find(|t| t.thread == "skew").unwrap();
        assert_eq!(
            (row.active_at.as_deref(), row.active_hub.as_deref()),
            (Some("2026-12-05T12:05:00.000Z"), Some(hub_true)),
            "true hub's genuinely newer event must outrank +10m fast hub's raw string"
        );

        // Now a -10m slow hub reports 11:58:00Z (real time 12:08:00Z, newest of all!)
        let mut on_slow = t("3", "skew", "open", 1);
        on_slow.active_at = Some("2026-12-05T11:58:00.000Z".into());
        s.hear_threads(hub_slow, &[ThreadChange::Is(on_slow)], false).unwrap();
        let row2 = s.threads().unwrap().into_iter().find(|t| t.thread == "skew").unwrap();
        assert_eq!(
            (row2.active_at.as_deref(), row2.active_hub.as_deref()),
            (Some("2026-12-05T11:58:00.000Z"), Some(hub_slow)),
            "slow hub's genuinely newest event must win and keep its original timestamp + hub"
        );
    }

    fn png_1x1(rgba: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut bytes, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        bytes
    }

    #[test]
    fn thread_picture_lww_tombstone_turnover_and_cache_cap() {
        let s = store();
        s.set_meta("identity.address", ME).unwrap();
        let po_a = "a".repeat(64);
        let po_b = "b".repeat(64);
        let rev1 = "00000000000000000100-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string();
        let rev2 = "00000000000000000200-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string();
        let pic1 = crate::pictures::from_png(rev1.clone(), png_1x1([10, 20, 30, 255]), 1).unwrap();
        let tomb2 = PictureRecord::removed(rev2.clone());

        let mut on1 = t("id-1", "design", "open", 1);
        on1.peer_owner = Some(po_a.clone());
        on1.picture = Some(pic1.meta.clone());
        let mut on2 = t("id-2", "design", "open", 1);
        on2.peer_owner = Some(po_a.clone());
        on2.picture = Some(tomb2.meta.clone());

        s.hear_threads(HUB, &[ThreadChange::Is(on1.clone())], false).unwrap();
        assert!(s.merge_thread_picture(ME, HUB, ORG, "design", "id-1", &po_a, &pic1).unwrap());
        assert_eq!(s.thread_picture(ME, ORG, "design").unwrap(), Some(pic1.clone()));
        assert_eq!(s.threads().unwrap()[0].picture, Some(pic1.meta.clone()));

        // Wrong peer_owner or wrong id is rejected.
        assert!(!s.merge_thread_picture(ME, HUB, ORG, "design", "id-1", &po_b, &pic1).unwrap());
        assert!(!s.merge_thread_picture(ME, HUB, ORG, "design", "other-id", &po_a, &pic1).unwrap());

        // Winning tombstone on HUB2 suppresses older active picture on HUB.
        s.hear_threads(HUB2, &[ThreadChange::Is(on2)], false).unwrap();
        assert_eq!(s.threads().unwrap()[0].picture, None);
        assert_eq!(s.thread_picture(ME, ORG, "design").unwrap(), None);
        assert_eq!(s.thread_picture_meta_all(ORG, "design").unwrap(), Some(tomb2.meta.clone()));

        // Peer address turnover on HUB clears prior owner's picture + cached bytes.
        s.hear_threads(HUB2, &[ThreadChange::Gone { id: "id-2".into(), with: ORG.into(), thread: "design".into() }], false).unwrap();
        assert_eq!(s.threads().unwrap()[0].picture, Some(pic1.meta.clone()));
        assert!(s.thread_picture(ME, ORG, "design").unwrap().is_some());
        let mut turned = t("id-1", "design", "open", 2);
        turned.peer_owner = Some(po_b.clone());
        turned.picture = None;
        s.hear_threads(HUB, &[ThreadChange::Is(turned)], false).unwrap();
        assert_eq!(s.threads().unwrap()[0].picture, None);
        assert_eq!(s.thread_picture(ME, ORG, "design").unwrap(), None);

        // New thread id under the same name never inherits old picture.
        let mut with_pic = t("id-1", "design", "open", 3);
        with_pic.peer_owner = Some(po_b.clone());
        with_pic.picture = Some(pic1.meta.clone());
        s.hear_threads(HUB, &[ThreadChange::Is(with_pic)], false).unwrap();
        assert!(s.merge_thread_picture(ME, HUB, ORG, "design", "id-1", &po_b, &pic1).unwrap());
        assert!(s.thread_picture(ME, ORG, "design").unwrap().is_some());
        let mut replaced = t("id-99", "design", "open", 1);
        replaced.peer_owner = Some(po_b.clone());
        replaced.picture = None;
        s.hear_threads(HUB, &[ThreadChange::Is(replaced)], false).unwrap();
        assert_eq!(s.threads().unwrap()[0].picture, None);
        assert_eq!(s.thread_picture(ME, ORG, "design").unwrap(), None);

        // Cache cap stays <= 80 entries and switching identity hides cached bytes.
        for i in 0..85u32 {
            let name = format!("t-{i}");
            let mut row = t(&format!("tid-{i}"), &name, "open", 1);
            row.peer_owner = Some(po_a.clone());
            s.hear_threads(HUB, &[ThreadChange::Is(row)], false).unwrap();
            let rec = crate::pictures::from_png(
                format!("{:020}-{:032x}", i + 1, i + 1),
                png_1x1([i as u8, 10, 20, 255]),
                1,
            ).unwrap();
            assert!(s.merge_thread_picture(ME, HUB, ORG, &name, &format!("tid-{i}"), &po_a, &rec).unwrap());
        }
        let cached: i64 = s.with(|c| c.query_row("SELECT COUNT(*) FROM meta WHERE key LIKE 'thread_picture.data.%'", [], |r| r.get(0))).unwrap();
        assert!(cached <= 80, "expected <= 80 cached thread pictures, got {cached}");
        assert!(s.thread_picture("other.999999", ORG, "t-84").unwrap().is_none());
    }

    #[test]
    fn set_hub_thread_pictures_atomically_resets_cursor_once_and_forgets_with_hub() {
        let s = Store::open_in_memory().unwrap();
        s.add_hub(HUB, "primordial").unwrap();
        s.set_meta(&threads_cursor_key(HUB), "42").unwrap();

        // Not supported yet: leaves saved threads cursor untouched.
        assert!(!s.set_hub_thread_pictures(HUB, false).unwrap());
        assert_eq!(s.meta(&threads_cursor_key(HUB)).unwrap().as_deref(), Some("42"));
        assert!(s.meta(&hub_thread_pictures_key(HUB)).unwrap().is_none());

        // First transition to supported: records flag AND clears threads cursor in one transaction.
        assert!(s.set_hub_thread_pictures(HUB, true).unwrap());
        assert_eq!(s.meta(&hub_thread_pictures_key(HUB)).unwrap().as_deref(), Some("1"));
        assert!(s.meta(&threads_cursor_key(HUB)).unwrap().is_none());

        // Subsequent reconnect after sync advances cursor: idempotent, keeps cursor intact.
        s.set_meta(&threads_cursor_key(HUB), "42").unwrap();
        assert!(!s.set_hub_thread_pictures(HUB, true).unwrap());
        assert_eq!(s.meta(&threads_cursor_key(HUB)).unwrap().as_deref(), Some("42"));

        // Removing the hub clears hub.thread_pictures.<url> along with its cursor.
        s.remove_hub(HUB).unwrap();
        assert!(s.meta(&hub_thread_pictures_key(HUB)).unwrap().is_none());
        assert!(s.meta(&threads_cursor_key(HUB)).unwrap().is_none());
    }
}

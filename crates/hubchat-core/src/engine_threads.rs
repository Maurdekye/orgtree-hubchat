//! Threads (Mail hub 2.7.0, feature `threads`; docs/threads.md; Orgtree
//! docket implement-threads-mail-hub-2-7-0-hubchat-1-6-0-o, user 2026-12-03
//! "several conversations at once with the same contact"). A thread is a
//! named side conversation with one contact. Here it is an ordinary chat
//! whose key is `<contact>/<thread>` (`crate::chat`), so its messages,
//! drafts, unread count, history pages, typing and send queue are its own
//! with no code of their own. This file is what is about threads as such.
//!
//! **Heard.** Each hub with the feature is asked for thread news on every
//! sync (`threads`, the last answer's thread cursor) and tells which threads
//! are new, closed, reopened or removed; the catalog keeps each hub's word
//! (`store_threads`) and the window is told (`Event::Threads`). The same
//! thread with the same contact on two hubs is one row, open while any of
//! them holds it open. With the presence sets comes which threads the other
//! side is active in now (`thread_active`), and each thread row carries its
//! peer's last-active timestamp (`active_at`, Mail hub 2.8.0 `client_kinds`).
//!
//! **Picked here.** A thread is made on the hub the chat with that contact
//! would use now, when that hub has threads; nothing is kept here before the
//! hub made it. A close or reopen is owed to every hub that holds the
//! thread, shows at once, and is told by that hub's sync before its next
//! request (a pick wakes a parked sync, `status_wake`).
//!
//! **Mail.** A message for a thread goes out through the thread route only,
//! through a hub that holds the thread: never as a plain message. History,
//! the chat list and "Delete chat" ask a hub with threads for one thread or
//! for the main conversation only (`Scope`).
//!
//! **Upgrade.** A device that stored thread mail flat (an older build on a
//! hub with threads) sorts it into its threads once per hub (`refile`):
//! each thread's history is read again and its messages move to the
//! thread's chat. Nothing is notified again.

use std::borrow::Cow;

use super::{Engine, Event};
use crate::hub_threads::{Refused, Scope, ThreadNews, FEATURE};
use crate::hub_v2::SyncedMessage;
use crate::store::{threads_cursor_key, threads_refile_key, Thread};
use crate::{chat, Error, HubClient, Result};

/// Threads per page of a hub's thread list.
const LIST_PAGE: u32 = 200;

/// What `create_thread` did.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Created {
    pub thread: Thread,
    /// The hub already had a thread of that name with this contact (made on
    /// another device, or by the other side, a moment ago): nothing was
    /// made, and the window offers to open or reopen it.
    pub existed: bool,
}

/// A message of a page asked for one thread is in that thread, and one of a
/// page asked for the main conversation is in none, whatever the answer
/// says of it.
pub(super) fn placed<'a>(m: &'a SyncedMessage, scope: Scope<'_>) -> Cow<'a, SyncedMessage> {
    let want = match scope {
        Scope::Thread(t) => Some(t),
        Scope::Main => None,
        Scope::Pair => return Cow::Borrowed(m),
    };
    if m.thread.as_deref() == want {
        return Cow::Borrowed(m);
    }
    let mut m = m.clone();
    m.thread = want.map(str::to_owned);
    Cow::Owned(m)
}

impl Engine {
    /// Whether hub `url` has threads.
    pub(super) fn has_threads(&self, url: &str) -> bool {
        self.hubs.lock().unwrap().get(url).is_some_and(|h| h.status.features.iter().any(|f| f == FEATURE))
    }

    /// Which part of a pair's mail chat `key` is on hub `url`. None: that
    /// hub does not hold it (a thread it does not list; only a hub with
    /// threads lists any), so nothing of it is asked for there. A thread
    /// goes by the catalog alone, which is kept while a hub is away; a main
    /// conversation by the hub's features, known whenever it can be asked.
    pub(super) fn scope_on<'a>(&self, url: &str, key: &'a str) -> Result<Option<Scope<'a>>> {
        Ok(match chat::thread(key) {
            None => Some(if self.has_threads(url) { Scope::Main } else { Scope::Pair }),
            Some(t) => self.store.thread_hubs(chat::contact(key), t)?.iter().any(|h| h.hub == url).then_some(Scope::Thread(t)),
        })
    }

    /// Our hubs that can carry chat `key`'s messages, with whether the
    /// contact is online there: the hubs that list the contact and, for a
    /// thread, hold the thread.
    pub(super) fn reaching(&self, key: &str) -> Result<Vec<(String, bool)>> {
        let (contact, thread) = chat::split(key);
        let mut reaching = self.store.hubs_reaching(contact)?;
        if let Some(t) = thread {
            let on = self.store.thread_hubs(contact, t)?;
            reaching.retain(|(u, _)| on.iter().any(|h| &h.hub == u));
        }
        Ok(reaching)
    }

    /// Every thread this device knows, merged over the hubs that hold it.
    pub fn threads(&self) -> Result<Vec<Thread>> {
        self.store.threads()
    }

    fn thread_of(&self, contact: &str, name: &str) -> Result<Option<Thread>> {
        Ok(self.store.threads()?.into_iter().find(|t| t.contact == contact && t.thread == name))
    }

    /// Make the thread `name` with `contact`: on the hub the chat with that
    /// contact would use now when it has threads, else on another connected
    /// hub of ours that lists the contact and has them. Nothing is kept
    /// here unless a hub made it (or already had it).
    pub async fn create_thread(&self, contact: &str, name: &str) -> Result<Created> {
        if !chat::valid_thread(name) {
            return Err(Error::Invalid("A thread's name is 1 to 64 lowercase letters and digits, in groups joined by single hyphens.".into()));
        }
        if contact == self.me.address() {
            return Err(Error::Invalid("that's you".into()));
        }
        if let Some(thread) = self.thread_of(contact, name)? {
            return Ok(Created { thread, existed: true });
        }
        let connected = self.connected_hubs();
        let route = self.route(contact, &connected)?;
        // the hub its messages take now first, then our other hubs that list it
        let mut order: Vec<(String, HubClient)> = route.next.iter().map(|(u, c, _)| (u.clone(), c.clone())).collect();
        for (u, c, _) in &connected {
            if route.reaching.iter().any(|(r, _)| r == u) && !order.iter().any(|(o, _)| o == u) {
                order.push((u.clone(), c.clone()));
            }
        }
        if order.is_empty() {
            return Err(Error::Invalid("None of your hubs that list this contact is connected.".into()));
        }
        let Some((url, client)) = order.into_iter().find(|(u, _)| self.has_threads(u)) else {
            return Err(Error::Invalid("This contact's hub has no threads yet (it needs Mail hub 2.7.0 or later).".into()));
        };
        let op = uuid::Uuid::new_v4().simple().to_string();
        let (made, existed) = match client.create_thread(&self.me, contact, name, &op).await {
            Ok(t) => (t, false),
            Err(Refused::Exists(t)) => (*t, true),
            Err(Refused::Other(e)) => return Err(e),
        };
        self.store.put_thread(&url, &made)?;
        self.host.event(Event::Threads);
        let thread = self.thread_of(contact, name)?.ok_or_else(|| Error::Invalid("the hub answered with another thread".into()))?;
        Ok(Created { thread, existed })
    }

    /// Close (`open` false) or reopen a thread, for both sides: owed to
    /// every hub that holds it, shown at once, told by each hub's sync.
    pub fn set_thread_open(&self, contact: &str, name: &str, open: bool) -> Result<()> {
        self.set_thread_open_of(contact, name, open, None)
    }

    /// `set_thread_open` for the row the user picked it on: `of` is that row's `Thread.of`. When the thread
    /// went and another has its name, nothing is recorded and the user is told (review 2026-12-04).
    pub fn set_thread_open_of(&self, contact: &str, name: &str, open: bool, of: Option<&str>) -> Result<()> {
        // a hub that already says so is owed nothing. A close or reopen that is being asked of the hub
        // right now counts as said: picked again the other way before its answer, the new choice is owed
        // (it is told after the answer, on the answer's revision; `thread_state_told`)
        match self.store.pick_thread_open(contact, name, open, of)? {
            crate::store::Picked::Owed => {}
            crate::store::Picked::Gone => return Err(Error::Invalid("None of your hubs has this thread any more.".into())),
            crate::store::Picked::Other => {
                // the window's list is behind: it reads the threads again
                self.host.event(Event::Threads);
                return Err(Error::Invalid(crate::chat::THREAD_REPLACED.into()));
            }
        }
        self.host.event(Event::Threads);
        self.status_wake.notify_waiters();
        Ok(())
    }

    /// Tell the hub the closes and reopens it is owed (its sync calls this
    /// before each request). Taken: its word is kept and nothing is owed.
    /// Refused (a 4xx: a block, a lockdown, a thread it no longer has): owed
    /// no longer, and the row shows the hub's word again. A server error
    /// waits for the next turn; a network failure ends the session.
    pub(super) async fn tell_threads(&self, client: &HubClient, url: &str, features: &[String]) -> Result<()> {
        // nothing is being asked of this hub while its sync is here (a turn that broke off left its mark)
        self.store.clear_thread_telling(url)?;
        let able = features.iter().any(|f| f == FEATURE);
        // A choice made while the one before it was on its way becomes owed when that one is answered: it is told
        // in this same turn, not after the next long poll (review 2026-12-04, HC-18). A thread whose hub failed
        // (5xx) waits for the next turn, and the passes are bounded.
        let mut waits: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
        let mut any = false;
        for _pass in 0..4 {
            let owed: Vec<_> = self.store.threads_owed(url)?.into_iter().filter(|o| !waits.contains(&(o.0.clone(), o.1.clone()))).collect();
            if owed.is_empty() {
                break;
            }
            any = true;
            self.tell_owed(client, url, able, owed, &mut waits).await?;
        }
        if any {
            self.host.event(Event::Threads);
        }
        Ok(())
    }

    /// One pass of `tell_threads` over what was owed when it was read. `waits` gains the threads whose request
    /// the hub failed, or that were not this pass's to ask.
    async fn tell_owed(&self, client: &HubClient, url: &str, able: bool, owed: Vec<(String, String, bool, Option<i64>, String)>, waits: &mut std::collections::HashSet<(String, String)>) -> Result<()> {
        for (contact, thread, open, rev, id) in owed {
            // What comes back is about the thread with THIS id: the store applies it, and ends the debt, only
            // while this device still holds that thread on this hub (`thread_state_told`). An answer that
            // comes after another thread took the name changes nothing of the new one (second batch, finding 5).
            if !able {
                self.store.thread_state_told(url, &contact, &thread, &id, open, None)?;
                continue;
            }
            // only while this very decision is still the one owed: the list above was read before the requests
            // of the threads before this one, and the choice may have been taken back since
            if !self.store.claim_thread_telling(url, &contact, &thread, &id, open, rev)? {
                continue;
            }
            match client.set_thread_state(&self.me, &contact, &thread, open, rev, Some(&id)).await {
                Ok(t) => {
                    // the thread changed on the hub since the choice was made here: the hub's state
                    // stands, and the reader is told that theirs was not applied
                    if self.store.thread_state_told(url, &contact, &thread, &id, open, Some(&t))? && t.open() != open {
                        self.host.event(Event::ThreadKept { peer: crate::chat::key(&contact, Some(&thread)), open: t.open() });
                    }
                }
                Err(e) => match e.status() {
                    Some(400..=499) => {
                        self.store.thread_state_told(url, &contact, &thread, &id, open, None)?;
                    }
                    Some(_) => {
                        self.store.clear_thread_telling(url)?;
                        waits.insert((contact, thread));
                    }
                    None => {
                        self.store.clear_thread_telling(url)?;
                        return Err(e);
                    }
                },
            }
        }
        Ok(())
    }

    /// A sync answer's thread news: kept, and the window told. `snapshot`:
    /// a snapshot that started over is under way (its last page has not
    /// come yet). Returns whether one still is: until it ends the thread
    /// cursor is not saved, so a session that breaks off asks again.
    pub(super) fn hear_thread_news(&self, url: &str, news: &ThreadNews, snapshot: bool) -> Result<bool> {
        let snapshot = snapshot || news.reset;
        let mut touched = self.store.hear_threads(url, &news.changes, news.reset)?;
        if snapshot && !news.more {
            touched.extend(self.store.threads_snapshot_done(url)?);
        }
        if !touched.is_empty() || news.reset {
            self.host.event(Event::Threads);
            for key in touched {
                // a thread that went leaves its mail in the main conversation
                self.host.event(Event::ChatFilled { peer: key });
            }
        }
        Ok(snapshot && news.more)
    }

    /// The hub's thread list for a device that starts from now on it
    /// (`take_chat_list`): each thread, its newest message and how many of
    /// its messages are unread and not loaded here.
    pub(super) async fn take_thread_list(&self, client: &HubClient, url: &str) -> Result<()> {
        let me = self.me.address();
        let offset = self.offset(url);
        let mut after: Option<String> = None;
        loop {
            let (rows, next) = client.threads(&self.me, after.as_deref(), LIST_PAGE).await?;
            for row in &rows {
                if !chat::valid_thread(&row.thread.thread) {
                    continue;
                }
                self.store.put_thread(url, &row.thread)?;
                let key = chat::key(&row.thread.with, Some(&row.thread.thread));
                let mut listed = None;
                if let Some(m) = &row.last {
                    if !m.env.body.starts_with(crate::link::LINK_MESSAGE_PREFIX) {
                        let m = placed(m, Scope::Thread(&row.thread.thread));
                        self.store.upsert_synced_at(url, &me, &m, offset)?;
                        self.body_changed.notify_one();
                        listed = Some(m.env.id.clone());
                    }
                }
                let listed_unread = row.last.as_ref().is_some_and(|m| listed.is_some() && m.env.from != me && !m.read_by_reader());
                self.store.set_old_unread(url, &key, row.unread - i64::from(listed_unread), listed.as_deref())?;
                self.host.event(Event::Chat { peer: key });
            }
            match next {
                Some(n) if !rows.is_empty() => after = Some(n),
                _ => break,
            }
        }
        self.host.event(Event::Threads);
        Ok(())
    }

    /// Sort the thread mail this device stored flat into its threads, once
    /// per hub (store migration 26 asks for it; a hub added later owes
    /// nothing): each of the hub's threads is read again from its newest
    /// message back to its start, and what is already here moves into the
    /// thread's chat. It waits until the hub's threads are known, goes on
    /// where it stopped, and notifies nothing.
    pub(super) async fn refile(&self, client: &HubClient, url: &str) -> Result<()> {
        let due = threads_refile_key(url);
        if self.store.meta(&due)?.is_none() {
            return Ok(());
        }
        if !self.has_threads(url) {
            // a hub without threads holds none: asked again once it has them
            return Ok(());
        }
        if self.store.meta(&threads_cursor_key(url))?.is_none() {
            return Ok(());
        }
        let mut whole = true;
        for (contact, thread) in self.store.hub_threads(url)? {
            let key = chat::key(&contact, Some(&thread));
            match self.refetch_from(url, client, &key).await? {
                Some((_, true)) => {}
                Some((_, false)) => whole = false,
                None => return Ok(()),
            }
            self.host.event(Event::ChatFilled { peer: contact });
            self.host.event(Event::ChatFilled { peer: key });
        }
        if whole {
            self.store.delete_meta(&due)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(thread: Option<&str>) -> SyncedMessage {
        let mut v = serde_json::json!({ "id": "m1", "from": "acme.111111", "to": "me.000000", "body": "x", "received_at": "2026-12-03T10:00:00.000Z" });
        if let Some(t) = thread {
            v["thread"] = t.into();
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_page_asked_for_one_thread_is_filed_in_it() {
        assert_eq!(placed(&msg(None), Scope::Thread("release-notes")).thread.as_deref(), Some("release-notes"));
        assert_eq!(placed(&msg(Some("other")), Scope::Thread("release-notes")).thread.as_deref(), Some("release-notes"));
        assert_eq!(placed(&msg(Some("other")), Scope::Main).thread, None);
        // a hub without threads: as it came
        assert_eq!(placed(&msg(None), Scope::Pair).thread, None);
        assert!(matches!(placed(&msg(Some("release-notes")), Scope::Thread("release-notes")), Cow::Borrowed(_)));
    }
}

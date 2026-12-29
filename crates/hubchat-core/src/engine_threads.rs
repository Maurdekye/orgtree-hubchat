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
//! thread with the same contact on two hubs is one row whose open/closed
//! state follows the newest clock-offset-normalized `state_at` (exact ties
//! stay open). With the presence sets comes which threads the other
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

use super::{Engine, Event, HubState};
use crate::hub_threads::{Refused, Scope, ThreadNews, FEATURE, FEATURE_PICTURES};
use crate::hub_v2::SyncedMessage;
use crate::pictures::{from_png, next_revision, PictureRecord};
use crate::store::{threads_cursor_key, threads_refile_key, Thread};
use crate::{chat, Error, HubClient, Result};
use orgtree_mailhub_routing::threads::{need, Kept, Need, Place};

/// How long a message waits for its thread to be on the other connected hubs.
const COPY_WAIT_MS: u64 = 3_000;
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
    // A negotiated envelope must carry its own original thread binding.
    // Never manufacture it from the history request's scope.
    if m.content_digest.is_some() || m.thread.as_deref() == want {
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
        let (url, client) = if let Some(pin) = route.pinned.as_deref().filter(|p| route.next.as_ref().is_none_or(|n| n.0 == *p)) {
            // On the priority hub, unless another one stands in for it (`priority_route`).
            let Some((u, c, _)) = connected.iter().find(|(u, _, _)| u == pin).cloned() else {
                let disabled = !self.store.hub_enabled(pin).unwrap_or(true);
                return Err(Error::Invalid(
                    if disabled {
                        "This contact's pinned hub is disabled on this device."
                    } else {
                        "This contact's pinned hub isn't connected right now."
                    }
                    .into(),
                ));
            };
            if !route.reaching.iter().any(|(r, _)| r == pin) {
                return Err(Error::Invalid("This contact's pinned hub doesn't list this contact.".into()));
            }
            if !self.has_threads(&u) {
                return Err(Error::Invalid("This contact's pinned hub has no threads yet (it needs Mail hub 2.7.0 or later).".into()));
            }
            (u, c)
        } else {
            // the hub its messages take now first, then our other hubs that list it
            // (what it reaches of the contact's devices and of ours decides, as for a message)
            let first = self.thread_first_on(contact, route.next.as_ref())?;
            let first = first.and_then(|f| connected.iter().find(|(u, _, _)| *u == f));
            let mut order: Vec<(String, HubClient)> = first.or(route.next.as_ref()).map(|(u, c, _)| (u.clone(), c.clone())).into_iter().collect();
            for (u, c, _) in &connected {
                if route.reaching.iter().any(|(r, _)| r == u) && !order.iter().any(|(o, _)| o == u) {
                    order.push((u.clone(), c.clone()));
                }
            }
            if order.is_empty() {
                return Err(Error::Invalid("None of your hubs that list this contact is connected.".into()));
            }
            let Some(chosen) = order.into_iter().find(|(u, _)| self.has_threads(u)) else {
                return Err(Error::Invalid("This contact's hub has no threads yet (it needs Mail hub 2.7.0 or later).".into()));
            };
            chosen
        };
        let op = uuid::Uuid::new_v4().simple().to_string();
        let (made, existed) = match client.create_thread(&self.me, contact, name, &op, None).await {
            Ok(t) => (t, false),
            Err(Refused::Exists(t)) => (*t, true),
            Err(Refused::RateLimited { detail, .. }) => return Err(Error::Hub { status: 429, detail }),
            Err(Refused::Other(e)) => return Err(e),
        };
        self.store.put_thread(&url, &made)?;
        if !existed {
            // our other hubs get it from their own syncs
            self.store.owe_thread_copies(contact, name, &url)?;
            self.status_wake.notify_waiters();
        }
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
        // Closed threads are not eagerly moved on pin switch (user 2026-12-08 ruling #2);
        // explicitly reopening one while pinned to a hub that doesn't hold it lazily moves it there.
        if open {
            if let Some(pin) = self.store.send_hub(contact)? {
                let _ = self.store.queue_single_thread_move(contact, name, &pin)?;
            }
        }
        self.host.event(Event::Threads);
        self.status_wake.notify_waiters();
        Ok(())
    }

    fn hub_display_name(&self, url: &str) -> String {
        self.hubs
            .lock()
            .unwrap()
            .get(url)
            .map(|h| h.status.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| url.to_owned())
    }

    /// Best-effort mirror of the winning cached thread picture (or removal tombstone) onto `url`
    /// right after moving a thread there. Preserves the exact revision so Mail hub's LWW makes it idempotent.
    async fn mirror_thread_picture_to_hub(
        &self,
        client: &HubClient,
        url: &str,
        features: &[String],
        contact: &str,
        thread: &str,
        hub_thread: &crate::hub_threads::HubThread,
    ) {
        if !features.iter().any(|f| f == FEATURE_PICTURES) {
            return;
        }
        if self.kept_off(contact, url) {
            return;
        }
        let owner = self.me.address();
        let record = match self.store.thread_picture(&owner, contact, thread) {
            Ok(Some(cached)) => {
                if hub_thread.picture.as_ref().is_some_and(|p| p.revision >= cached.meta.revision) {
                    return;
                }
                cached
            }
            Ok(None) => {
                let Ok(Some(best_meta)) = self.store.thread_picture_meta_all(contact, thread) else {
                    return;
                };
                if best_meta.sha256.is_some() {
                    return;
                }
                if !hub_thread.picture.as_ref().is_some_and(|p| p.sha256.is_some() && p.revision < best_meta.revision) {
                    return;
                }
                PictureRecord::removed(best_meta.revision)
            }
            Err(_) => return,
        };
        if let Ok(answer) = client.set_thread_picture(&self.me, contact, thread, Some(&hub_thread.id), &record).await {
            let _ = self.admit_thread_picture(client, &answer);
        }
    }

    /// Execute durable pending thread moves targeting `url` (called at the top of `sync_session`
    /// before `tell_threads`, woken immediately by `set_send_hub` via `status_wake`).
    pub(super) async fn tell_thread_moves(&self, client: &HubClient, url: &str, features: &[String], roster_ready: bool) -> Result<()> {
        self.store.clear_moving_thread_moves(url)?;
        let has_threads = features.iter().any(|f| f == FEATURE);
        if self.store.requeue_recoverable_thread_moves(url, has_threads)? > 0 {
            self.host.event(Event::Threads);
        }
        let now_ms = super::unix_ms() as i64;
        let due = self.store.due_thread_moves(url, now_ms)?;
        if due.is_empty() {
            return Ok(());
        }
        let hub_name = self.hub_display_name(url);
        for m in due {
            let key = chat::key(&m.contact, Some(&m.thread));
            // Pre-flight pin recheck: superseded switches (A -> B -> C or back to Automatic) cancel cleanly.
            if self.store.send_hub(&m.contact)?.as_deref() != Some(url) {
                self.store.delete_thread_move(&m.contact, &m.thread, url)?;
                continue;
            }
            // Pre-flight conversation identity check: never revive a dissolved or replaced thread.
            if self.store.thread_of(&m.contact, &m.thread)?.as_deref() != Some(m.thread_of.as_str()) {
                self.store.delete_thread_move(&m.contact, &m.thread, url)?;
                continue;
            }
            // Already held on `url` (e.g. learned via sync): adopt id into queued messages and clear move.
            if let Some(existing) = self.store.thread_hubs(&m.contact, &m.thread)?.into_iter().find(|h| h.hub == url) {
                if self.store.adopt_existing_thread_move(url, &m.contact, &m.thread, &m.thread_of)?.is_some() {
                    self.host.event(Event::Threads);
                    self.host.event(Event::Chat { peer: key.clone() });
                    self.host.event(Event::ChatFilled { peer: key.clone() });
                    self.queue_changed.notify_one();
                    self.status_wake.notify_waiters();
                    let synthetic = crate::hub_threads::HubThread {
                        id: existing.id,
                        with: m.contact.clone(),
                        peer_owner: existing.peer_owner,
                        thread: m.thread.clone(),
                        state: if existing.open { "open".into() } else { "closed".into() },
                        rev: existing.rev,
                        created_by: None,
                        created_at: None,
                        state_by: None,
                        state_at: None,
                        active_at: None,
                        picture: existing.picture,
                    };
                    self.mirror_thread_picture_to_hub(client, url, features, &m.contact, &m.thread, &synthetic).await;
                }
                continue;
            }
            if !has_threads {
                let err = format!("{hub_name} doesn't support threads (needs Mail hub 2.7.0+).");
                self.store.refuse_thread_move(&m.contact, &m.thread, url, "no_threads", &err)?;
                self.host.event(Event::Threads);
                self.host.event(Event::Chat { peer: key });
                continue;
            }
            if !self.store.hub_lists_contact(url, &m.contact)? {
                if !roster_ready {
                    continue;
                }
                let err = format!("{} isn't registered on {hub_name}.", m.contact);
                self.store.refuse_thread_move(&m.contact, &m.thread, url, "not_listed", &err)?;
                self.host.event(Event::Threads);
                self.host.event(Event::Chat { peer: key });
                continue;
            }
            if !self.store.mark_thread_move_moving(&m.contact, &m.thread, url)? {
                continue;
            }
            self.host.event(Event::Chat { peer: key.clone() });
            let hub_thread = match client.create_thread(&self.me, &m.contact, &m.thread, &m.op, None).await {
                Ok(t) => t,
                Err(Refused::Exists(existing)) => {
                    let want_open = !self.store.thread_has_pending_close(&m.contact, &m.thread)?;
                    if !existing.open() && want_open {
                        if self.store.send_hub(&m.contact)?.as_deref() != Some(url) {
                            self.store.delete_thread_move(&m.contact, &m.thread, url)?;
                            continue;
                        }
                        match client
                            .set_thread_state(&self.me, &m.contact, &m.thread, true, Some(existing.rev), Some(&existing.id), None)
                            .await
                        {
                            Ok(reopened) => reopened,
                            Err(e) => match e.status() {
                                Some(400 | 402..=404 | 410 | 422) => {
                                    let code = if e.status() == Some(403) { "forbidden" } else { "refused" };
                                    self.store.refuse_thread_move(&m.contact, &m.thread, url, code, &e.to_string())?;
                                    self.host.event(Event::Threads);
                                    self.host.event(Event::Chat { peer: key });
                                    continue;
                                }
                                Some(401) => {
                                    self.store.clear_moving_thread_moves(url)?;
                                    return Err(e);
                                }
                                Some(_) => {
                                    let delay_ms = (1_000i64 << (m.attempts.min(6) as u32)).min(60_000);
                                    self.store.defer_thread_move(&m.contact, &m.thread, url, (super::unix_ms() as i64) + delay_ms, Some(&e.to_string()), true)?;
                                    self.host.event(Event::Chat { peer: key });
                                    continue;
                                }
                                None => {
                                    self.store.clear_moving_thread_moves(url)?;
                                    return Err(e);
                                }
                            },
                        }
                    } else {
                        *existing
                    }
                }
                Err(Refused::RateLimited { retry_after_secs, detail }) => {
                    let wait_ms = (retry_after_secs.max(1) as i64) * 1000;
                    self.store.defer_thread_move(&m.contact, &m.thread, url, (super::unix_ms() as i64) + wait_ms, Some(&detail), false)?;
                    self.host.event(Event::Chat { peer: key });
                    break;
                }
                Err(Refused::Other(e)) => match e.status() {
                    Some(401) => {
                        self.store.clear_moving_thread_moves(url)?;
                        return Err(e);
                    }
                    Some(400 | 403 | 404 | 410 | 422) => {
                        let code = match e.status() {
                            Some(403) => "forbidden",
                            Some(422) => "limit",
                            _ => "refused",
                        };
                        self.store.refuse_thread_move(&m.contact, &m.thread, url, code, &e.to_string())?;
                        self.host.event(Event::Threads);
                        self.host.event(Event::Chat { peer: key });
                        continue;
                    }
                    Some(_) => {
                        let delay_ms = (1_000i64 << (m.attempts.min(6) as u32)).min(60_000);
                        self.store.defer_thread_move(&m.contact, &m.thread, url, (super::unix_ms() as i64) + delay_ms, Some(&e.to_string()), true)?;
                        self.host.event(Event::Chat { peer: key });
                        continue;
                    }
                    None => {
                        self.store.clear_moving_thread_moves(url)?;
                        return Err(e);
                    }
                },
            };
            if self.store.complete_thread_move(url, &m.contact, &m.thread, &m.thread_of, &hub_thread)? {
                self.host.event(Event::Threads);
                self.host.event(Event::Chat { peer: key.clone() });
                self.host.event(Event::ChatFilled { peer: key.clone() });
                self.queue_changed.notify_one();
                self.status_wake.notify_waiters();
                self.mirror_thread_picture_to_hub(client, url, features, &m.contact, &m.thread, &hub_thread).await;
            }
        }
        Ok(())
    }

    /// Somebody here writes in this thread: the other shared hubs with multi-hub delivery get it too (user
    /// 2026-12-22, "on the next message"). Older messages stay where they are.
    pub(super) fn spread_thread(&self, peer: &str) -> Result<()> {
        let (contact, Some(thread)) = chat::split(peer) else { return Ok(()) };
        if chat::is_gone(thread) {
            return Ok(());
        }
        let holders = self.store.thread_holders(contact, thread)?;
        let Some(first) = holders.first() else { return Ok(()) };
        let owner = match &first.owner {
            Some(o) => Some(o.clone()),
            None => self.store.route_owner(&first.hub, contact)?,
        };
        let mut without = Vec::new();
        for url in self.copy_hubs()? {
            // the same person there; a hub that is down gets it when it is back
            if !holders.iter().any(|h| h.hub == url) && owner.is_some() && self.store.route_owner(&url, contact)? == owner {
                without.push(url);
            }
        }
        if !without.is_empty() && self.store.owe_thread_to(contact, thread, &without, super::unix_ms() as i64)? {
            self.status_wake.notify_waiters();
        }
        Ok(())
    }

    /// `spread_thread` for a message about to be queued in the conversation `of` (None: in the thread that is
    /// there). Nothing for one that is no longer it: that message is refused.
    pub(super) fn spread_for(&self, peer: &str, of: Option<&str>) {
        let (contact, Some(thread)) = chat::split(peer) else { return };
        let done = self.store.thread_of(contact, thread).and_then(|now| match (of, now) {
            (Some(of), now) if now.as_deref() != Some(of) => Ok(()),
            _ => self.spread_thread(peer),
        });
        if let Err(e) = done {
            crate::diag::failure("adding a thread to the other hubs", &e);
        }
    }

    /// A message in a thread that is just being added to other hubs waits a moment for the connected ones, so
    /// it can take them. Never long: one that is slow gets the thread later, and the message goes without it.
    pub(super) async fn wait_for_thread_copies(&self, peer: &str) -> Result<()> {
        let (contact, Some(thread)) = chat::split(peer) else { return Ok(()) };
        let until = super::unix_ms() + COPY_WAIT_MS;
        while super::unix_ms() < until && self.store.thread_copies_coming(contact, thread)?.iter().any(|u| self.takes_copies(u)) {
            crate::rt::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Make the copies of our threads that `url` still owes (docs/multi-hub.md, "Threads"; its sync
    /// calls this before each request). The shared `need` decides; a hub's clear no ends it.
    pub(super) async fn tell_thread_copies(&self, client: &HubClient, url: &str, features: &[String], roster_ready: bool) -> Result<()> {
        for copy in self.store.due_thread_copies(url, super::unix_ms() as i64)? {
            let holders = self.store.thread_holders(&copy.contact, &copy.thread)?;
            let owner = self.store.route_owner(url, &copy.contact)?;
            let owners: Vec<Option<String>> = holders
                .iter()
                .map(|h| Ok(match &h.owner {
                    Some(o) => Some(o.clone()),
                    None => self.store.route_owner(&h.hub, &copy.contact)?,
                }))
                .collect::<Result<_>>()?;
            // another address of a hub that has it already
            let id = self.store.trusted_hub_id(url)?;
            let twin = id.is_some() && holders.iter().any(|h| h.hub != url && self.store.trusted_hub_id(&h.hub).ok().flatten() == id);
            // Some(false) once it is clear; a key or read grant may still be on its way
            let able = if !features.iter().any(|f| f == FEATURE) || !features.iter().any(|f| f == "message_copies_v1") {
                Some(false)
            } else {
                (roster_ready && self.takes_copies(url) && id.is_some()).then_some(true)
            };
            let mut places: Vec<Place<'_>> = holders
                .iter()
                .zip(&owners)
                .map(|(h, o)| Place { hub: &h.hub, able: Some(true), owner: o.as_deref(), copy: Some(Kept { open: h.open, state_at_ms: h.state_at_ms }) })
                .collect();
            if !holders.iter().any(|h| h.hub == url) {
                places.push(Place { hub: url, able, owner: owner.as_deref(), copy: None });
            }
            match need(url, &places) {
                _ if twin => {
                    self.store.forget_thread_copy(&copy, url)?;
                    continue;
                }
                Need::Nothing => {
                    self.store.forget_thread_copy(&copy, url)?;
                    continue;
                }
                Need::Wait => {
                    self.store.thread_copy_tried(&copy, url, super::unix_ms() as i64, 0)?;
                    continue;
                }
                Need::Make => {}
            }
            let now = super::unix_ms() as i64;
            let age = holders.iter().filter_map(|h| h.state_at_ms).max().map(|at| (now - at).max(0));
            self.store.thread_copy_tried(&copy, url, now, 0)?;
            let made = match client.create_thread(&self.me, &copy.contact, &copy.thread, &copy.op, age).await {
                Ok(t) => t,
                // it is there, whoever made it
                Err(Refused::Exists(t)) => *t,
                Err(Refused::RateLimited { retry_after_secs, .. }) => {
                    self.store.thread_copy_tried(&copy, url, super::unix_ms() as i64, retry_after_secs.max(1) as i64 * 1000)?;
                    break;
                }
                Err(Refused::Other(e)) => match e.status() {
                    Some(401) | None => return Err(e),
                    Some(400..=499) => {
                        crate::diag::failure(&format!("no copy of a thread on {}", crate::diag::tag("hub", url)), &e);
                        self.store.thread_copy_refused(&copy, url, super::unix_ms() as i64)?;
                        continue;
                    }
                    Some(_) => continue,
                },
            };
            if self.store.thread_copied(&copy, url, &made)? {
                self.host.event(Event::Threads);
                self.host.event(Event::Chat { peer: chat::key(&copy.contact, Some(&copy.thread)) });
                self.queue_changed.notify_one();
                self.wake_legs();
                self.mirror_thread_picture_to_hub(client, url, features, &copy.contact, &copy.thread, &made).await;
            }
        }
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
            let mut owed = Vec::new();
            for o in self.store.threads_owed(url)? {
                if waits.contains(&(o.0.clone(), o.1.clone())) {
                    continue;
                }
                // Re-check current contact pin at drain time:
                // - Reopen (`open == true`): the priority hub, and every holding hub with multi-hub delivery.
                // - Explicit Close (`open == false`) converges across all connected holding hubs
                //   (user 2026-12-08 ruling #3).
                if o.2 && self.kept_off(&o.0, url) {
                    // never told; and nothing to tell where it is open anyway, or a later close there wouldn't count
                    self.store.forget_open_reopen(url, &o.0, &o.1)?;
                    waits.insert((o.0, o.1));
                    continue;
                }
                owed.push(o);
            }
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
            if open && self.kept_off(&contact, url) {
                waits.insert((contact, thread));
                continue;
            }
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
            let age = if self.takes_copies(url) {
                self.store.thread_owed_at(url, &contact, &thread)?.map(|at| (super::unix_ms() as i64 - at).max(0))
            } else {
                None
            };
            match client.set_thread_state(&self.me, &contact, &thread, open, rev, Some(&id), age).await {
                Ok(t) => {
                    // the thread changed on the hub since the choice was made here: the hub's state
                    // stands, and the reader is told that theirs was not applied
                    if self.store.thread_state_told(url, &contact, &thread, &id, open, Some(&t))? && t.open() != open {
                        self.host.event(Event::ThreadKept { peer: crate::chat::key(&contact, Some(&thread)), open: t.open() });
                    }
                }
                Err(e) => match e.status() {
                    Some(400..=428 | 430..=499) => {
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
    pub(super) async fn take_thread_list(
        &self,
        client: &HubClient,
        url: &str,
        grant: Option<&super::engine_enrollment::ReadGrant>,
    ) -> Result<()> {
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
                let mut preview: Option<&str> = None;
                let mut rejected_protected = false;
                if let Some(raw_m) = &row.last {
                    if !raw_m.env.body.starts_with(crate::link::LINK_MESSAGE_PREFIX) {
                        let m = placed(raw_m, Scope::Thread(&row.thread.thread));
                        let protected = crate::store::is_wire_protected(&m);
                        // A reconnect can finish a pending live delivery here.
                        // Preserve its saved alert decision and wake the receipt drain.
                        let outcome = self.listed_copy(url, &me, &m, offset, grant)?;
                        if outcome.accepted {
                            if outcome.hub_added_to_existing {
                                self.host.event(Event::ChatFilled { peer: outcome.peer });
                            }
                            self.body_changed.notify_one();
                            listed = Some(raw_m.env.id.clone());
                        } else if protected {
                            if grant.is_some_and(|g| self.grant_still_valid(g).unwrap_or(false)) {
                                if raw_m.body_bytes.is_some() {
                                    self.body_changed.notify_one();
                                }
                                listed = Some(raw_m.env.id.clone());
                                preview = raw_m.content_digest.as_deref();
                            } else {
                                rejected_protected = true;
                            }
                        } else {
                            listed = Some(raw_m.env.id.clone());
                        }
                    }
                }
                if !rejected_protected {
                    let listed_unread = row.last.as_ref().is_some_and(|m| {
                        listed.is_some() && m.env.from != me && !m.read_by_reader()
                    });
                    // (as in `take_chat_list`)
                    let unread = row.unread - i64::from(listed_unread) - self.store.unread_held(url, &key, listed.as_deref())?;
                    let preview_digest = if listed_unread { preview } else { None };
                    let recorded = if let Some(g) = grant.filter(|_| preview_digest.is_some()) {
                        self.commit_authorized_read(g, |tx| {
                            crate::store::Store::set_list_unread_tx(
                                tx,
                                url,
                                &key,
                                unread,
                                listed.as_deref(),
                                preview_digest,
                                crate::store::RouteReadAuth::Authorized { uuid: &g.hub_id },
                            )
                        })?
                        .is_some()
                    } else {
                        self.store.set_list_unread_with_auth(
                            url,
                            &key,
                            unread,
                            listed.as_deref(),
                            None,
                            crate::store::RouteReadAuth::Unauthorized,
                        )?;
                        true
                    };
                    if recorded {
                        self.host.event(Event::Chat { peer: key });
                    }
                }
            }
            match next {
                Some(n) if !rows.is_empty() => after = Some(n),
                _ => break,
            }
        }
        self.host.event(Event::Threads);
        Ok(())
    }

    fn admit_thread_picture(&self, client: &HubClient, answer: &crate::hub_threads::ThreadPictureAnswer) -> Result<bool> {
        client
            .session_commit(|| {
                if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let url = client.address().as_str();
                let mut changed = false;
                if let Some(row) = &answer.thread_row {
                    self.store.put_thread(url, row)?;
                    changed = true;
                }
                if let Some(pic) = &answer.picture {
                    let owner = self.me.address();
                    changed |= self.store.merge_thread_picture(&owner, url, &answer.with, &answer.thread, &answer.id, &answer.peer_owner, pic)?;
                }
                if changed {
                    self.host.event(Event::Threads);
                }
                Ok(changed)
            })
            .ok_or(Error::FilePaused)?
    }

    /// On-demand picture bytes for `(contact, thread)`: returns the verified cached copy when present,
    /// or queries connected hubs holding the thread that advertise `thread_pictures`.
    pub async fn thread_picture(&self, contact: &str, thread: &str) -> Result<Option<PictureRecord>> {
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let owner = self.me.address();
        if let Some(cached) = self.store.thread_picture(&owner, contact, thread)? {
            return Ok(Some(cached));
        }
        let best_meta = self.store.thread_picture_meta_all(contact, thread)?;
        if best_meta.as_ref().is_some_and(|m| m.sha256.is_none()) {
            return Ok(None);
        }
        let mut rows = self.store.thread_hubs(contact, thread)?;
        if rows.is_empty() {
            return Ok(None);
        }
        if let Some(pin) = self.store.send_hub(contact)? {
            rows.retain(|r| r.hub == pin);
            if rows.is_empty() {
                return Ok(None);
            }
        }
        // Prefer hubs whose known metadata matches the winning active revision.
        if let Some(target_rev) = best_meta.as_ref().map(|m| m.revision.as_str()) {
            rows.sort_by_key(|r| r.picture.as_ref().map(|p| p.revision.as_str()) != Some(target_rev));
        }
        let clients: Vec<(HubClient, String)> = {
            let hubs = self.hubs.lock().unwrap();
            rows.into_iter()
                .filter_map(|r| {
                    let h = hubs.get(&r.hub)?;
                    if h.status.state == HubState::Connected && h.status.features.iter().any(|f| f == FEATURE_PICTURES) {
                        Some((h.client.clone(), r.id))
                    } else {
                        None
                    }
                })
                .collect()
        };
        for (client, id) in clients {
            if self.store.send_hub(contact)?.as_deref().is_some_and(|p| p != client.address().as_str()) {
                continue;
            }
            if let Ok(answer) = client.thread_picture(&self.me, contact, thread, Some(&id)).await {
                let _ = self.admit_thread_picture(&client, &answer);
                if let Some(cached) = self.store.thread_picture(&owner, contact, thread)? {
                    return Ok(Some(cached));
                }
            }
        }
        self.store.thread_picture(&owner, contact, thread)
    }

    /// Set (`Some((png, size))`) or remove (`None`) a thread's picture across connected hubs holding
    /// the thread that support `thread_pictures`. Refuses cleanly on older hubs or replaced threads.
    pub async fn set_thread_picture(
        &self,
        contact: &str,
        thread: &str,
        of: Option<&str>,
        normalized: Option<(Vec<u8>, u32)>,
    ) -> Result<PictureRecord> {
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let Some(cur_of) = self.store.thread_of(contact, thread)? else {
            return Err(Error::Invalid("None of your hubs has this thread any more.".into()));
        };
        if of.is_some_and(|expected| expected != cur_of) {
            self.host.event(Event::Threads);
            return Err(Error::Invalid(crate::chat::THREAD_REPLACED.into()));
        }
        let mut rows = self.store.thread_hubs(contact, thread)?;
        if rows.is_empty() {
            return Err(Error::Invalid("None of your hubs has this thread any more.".into()));
        }
        let pinned = self.store.send_hub(contact)?;
        if let Some(pin) = pinned.as_deref() {
            rows.retain(|r| r.hub == pin);
            if rows.is_empty() {
                return Err(Error::Invalid("This contact's pinned hub doesn't hold this thread.".into()));
            }
        }
        let mut any_connected = false;
        let targets: Vec<(HubClient, String)> = {
            let hubs = self.hubs.lock().unwrap();
            rows.into_iter()
                .filter_map(|r| {
                    let h = hubs.get(&r.hub)?;
                    if h.status.state != HubState::Connected {
                        return None;
                    }
                    any_connected = true;
                    if h.status.features.iter().any(|f| f == FEATURE_PICTURES) {
                        Some((h.client.clone(), r.id))
                    } else {
                        None
                    }
                })
                .collect()
        };
        if targets.is_empty() {
            return Err(Error::Invalid(
                if any_connected {
                    if pinned.is_some() {
                        "This contact's pinned hub doesn't support thread pictures yet (needs Mail hub 2.9.0 or later)."
                    } else {
                        "This thread's hub doesn't support thread pictures yet (needs Mail hub 2.9.0 or later)."
                    }
                } else if pinned.is_some() {
                    "This contact's pinned hub isn't connected right now."
                } else {
                    "None of your hubs that hold this thread is connected."
                }
                .into(),
            ));
        }
        let observed = self.store.thread_picture_meta_all(contact, thread)?;
        let rev = next_revision(observed.as_ref())?;
        let record = match normalized {
            Some((png, size)) => from_png(rev, png, size)?,
            None => PictureRecord::removed(rev),
        };
        let mut winning: Option<PictureRecord> = None;
        let mut first_err: Option<Error> = None;
        for (client, id) in targets {
            if self.store.send_hub(contact)?.as_deref().is_some_and(|p| p != client.address().as_str()) {
                continue;
            }
            match client.set_thread_picture(&self.me, contact, thread, Some(&id), &record).await {
                Ok(answer) => {
                    self.admit_thread_picture(&client, &answer)?;
                    if let Some(pic) = answer.picture {
                        if winning.as_ref().is_none_or(|w| pic.meta.revision > w.meta.revision) {
                            winning = Some(pic);
                        }
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some(pic) = winning {
            Ok(pic)
        } else {
            Err(first_err.unwrap_or_else(|| Error::Invalid("Could not update thread picture.".into())))
        }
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
                Some((_, _, true)) => {}
                Some((_, _, false)) => whole = false,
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
        let me = crate::Identity::generate("tpic-test").unwrap();
        s.set_meta("identity.address", &me.address()).unwrap();
        Engine::new(s, me, crate::hub::Profile { kind: "person".into(), ..Default::default() }, std::sync::Arc::new(StubHost))
    }

    fn attach_hub(e: &Engine, url: &str, features: Vec<&str>) -> HubClient {
        let stop = crate::hub::CancelFlag::default();
        let client = HubClient::new(crate::HubAddress::parse(url).unwrap()).bind_stop(stop.clone());
        e.store.add_hub(url, "tpic").unwrap();
        e.hubs.lock().unwrap().insert(
            url.to_string(),
            crate::engine::HubRuntime {
                client: client.clone(),
                stop,
                read_grant: None,
                retry_now: std::sync::Arc::new(tokio::sync::Notify::new()),
                kick: std::sync::Arc::new(tokio::sync::Notify::new()),
                fill: std::sync::Arc::new(tokio::sync::Notify::new()),
                status: crate::engine::HubStatus { hub_id: None, slug: None, max_feed_history: None,
                    url: url.to_string(),
                    name: "tpic".into(),
                    state: HubState::Connected,
                    error: None,
                    retry_at_ms: None,
                    max_attachment_bytes: 1_000_000,
                    features: features.into_iter().map(str::to_owned).collect(),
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
        client
    }

    fn tiny_png() -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut bytes, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[42, 128, 220, 255]).unwrap();
        bytes
    }

    async fn mock_hub(answers: Vec<serde_json::Value>) -> (String, tokio::task::JoinHandle<Vec<(String, serde_json::Value)>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let mut seen = Vec::new();
            for ans in answers {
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
                let headers = String::from_utf8_lossy(&bytes[..split]).to_string();
                let len = headers
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap()))
                    .unwrap_or(0);
                while bytes.len() < split + len {
                    let n = sock.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                }
                let body = if len > 0 { serde_json::from_slice(&bytes[split..split + len]).unwrap() } else { serde_json::Value::Null };
                let req_line = headers.lines().next().unwrap().to_owned();
                seen.push((req_line, body));
                let data = ans.to_string();
                sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", data.len(), data).as_bytes())
                    .await
                    .unwrap();
            }
            seen
        });
        (url, handle)
    }

    #[tokio::test]
    async fn thread_picture_fetch_set_remove_and_old_hub_refusal() {
        let e = test_engine();
        let peer = "acme.111111";
        let po = "a".repeat(64);
        let wrong_po = "b".repeat(64);
        let initial = from_png(next_revision(None).unwrap(), tiny_png(), 1).unwrap();

        // 1) Old hub without `thread_pictures`: set_thread_picture refuses cleanly.
        let old_url = "http://127.0.0.1:7991";
        attach_hub(&e, old_url, vec!["threads"]);
        let old_row: crate::hub_threads::HubThread = serde_json::from_value(serde_json::json!({
            "id": "old-1", "with": peer, "peer_owner": po, "thread": "legacy", "state": "open", "rev": 1
        })).unwrap();
        e.store.put_thread(old_url, &old_row).unwrap();
        let err = e.set_thread_picture(peer, "legacy", None, Some((tiny_png(), 1))).await.unwrap_err();
        assert!(err.to_string().contains("doesn't support thread pictures"), "got: {err}");

        // 2) Capable hub: GET rejects mismatched peer_owner, accepts matching peer_owner & caches,
        //    POST refuses stale `of`, then succeeds for set & remove.
        let removed_ans = PictureRecord::removed("00000009000000000002-cccccccccccccccccccccccccccccccc".into());
        let uploaded_ans = from_png("00000009000000000001-dddddddddddddddddddddddddddddddd".into(), tiny_png(), 1).unwrap();
        let (url, server) = mock_hub(vec![
            // First GET: wrong peer_owner -> ignored, not cached
            serde_json::json!({ "id": "t-1", "with": peer, "peer_owner": wrong_po, "thread": "design", "picture": initial }),
            // Second GET: matching peer_owner -> accepted & cached
            serde_json::json!({ "id": "t-1", "with": peer, "peer_owner": po, "thread": "design", "picture": initial }),
            // First POST (set): returns updated thread + picture
            serde_json::json!({
                "changed": true, "id": "t-1", "with": peer, "peer_owner": po,
                "thread": { "id": "t-1", "with": peer, "peer_owner": po, "thread": "design", "state": "open", "rev": 2, "picture": uploaded_ans.meta },
                "picture": uploaded_ans
            }),
            // Second POST (remove): returns tombstone
            serde_json::json!({
                "changed": true, "id": "t-1", "with": peer, "peer_owner": po,
                "thread": { "id": "t-1", "with": peer, "peer_owner": po, "thread": "design", "state": "open", "rev": 3, "picture": removed_ans.meta },
                "picture": removed_ans
            }),
        ]).await;
        attach_hub(&e, &url, vec!["threads", "thread_pictures"]);
        let row: crate::hub_threads::HubThread = serde_json::from_value(serde_json::json!({
            "id": "t-1", "with": peer, "peer_owner": po, "thread": "design", "state": "open", "rev": 1, "picture": initial.meta
        })).unwrap();
        e.store.put_thread(&url, &row).unwrap();
        let cur_of = e.store.thread_of(peer, "design").unwrap().unwrap();

        assert!(e.thread_picture(peer, "design").await.unwrap().is_none(), "mismatched peer_owner must not cache");
        let got = e.thread_picture(peer, "design").await.unwrap().unwrap();
        assert_eq!(got, initial);
        // Cached hit does not trigger another request.
        assert_eq!(e.thread_picture(peer, "design").await.unwrap().unwrap(), initial);

        // Wrong `of` refuses without contacting the hub.
        let replaced_err = e.set_thread_picture(peer, "design", Some("stale-of"), Some((tiny_png(), 1))).await.unwrap_err();
        assert!(replaced_err.to_string().contains(crate::chat::THREAD_REPLACED), "got: {replaced_err}");

        // Set picture succeeds.
        let set_res = e.set_thread_picture(peer, "design", Some(&cur_of), Some((tiny_png(), 1))).await.unwrap();
        assert_eq!(set_res, uploaded_ans);
        assert_eq!(e.threads().unwrap().into_iter().find(|t| t.thread == "design").unwrap().picture, Some(uploaded_ans.meta.clone()));

        // Remove picture succeeds and clears active metadata + cache.
        let rm_res = e.set_thread_picture(peer, "design", Some(&cur_of), None).await.unwrap();
        assert_eq!(rm_res.meta.sha256, None);
        assert_eq!(e.threads().unwrap().into_iter().find(|t| t.thread == "design").unwrap().picture, None);
        assert_eq!(e.thread_picture(peer, "design").await.unwrap(), None);

        let seen = server.await.unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen[0].0.starts_with("GET /api/threads/picture?"));
        assert!(seen[2].0.starts_with("POST /api/threads/picture "));
        assert_eq!(seen[2].1["thread_ref"], "t-1");
        assert!(seen[3].1["picture"]["data"].is_null());
        e.shutdown();
    }

    struct BackfillState {
        version: String,
        features: Vec<String>,
        two_page: bool,
        pending_typing_only: bool,
        picture: Option<PictureRecord>,
        sync_reqs: Vec<(Option<String>, u64)>,
        pic_gets: usize,
        parked_syncs: usize,
    }

    async fn start_backfill_hub(
        peer: &'static str,
        peer_owner: String,
        initial: BackfillState,
    ) -> (String, std::sync::Arc<std::sync::Mutex<BackfillState>>, std::sync::Arc<tokio::sync::Notify>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = std::sync::Arc::new(std::sync::Mutex::new(initial));
        let notify = std::sync::Arc::new(tokio::sync::Notify::new());
        let (st_srv, nt_srv) = (state.clone(), notify.clone());
        let task = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (st, nt, po) = (st_srv.clone(), nt_srv.clone(), peer_owner.clone());
                tokio::spawn(async move {
                    let mut bytes = Vec::new();
                    let mut buf = [0u8; 8192];
                    let split = loop {
                        let n = match sock.read(&mut buf).await {
                            Ok(n) if n > 0 => n,
                            _ => return,
                        };
                        bytes.extend_from_slice(&buf[..n]);
                        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&bytes[..split]).to_string();
                    let len = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    while bytes.len() < split + len {
                        let n = match sock.read(&mut buf).await {
                            Ok(n) if n > 0 => n,
                            _ => return,
                        };
                        bytes.extend_from_slice(&buf[..n]);
                    }
                    let req_line = head.lines().next().unwrap_or("").to_string();
                    let req_json: serde_json::Value = if len > 0 {
                        serde_json::from_slice(&bytes[split..split + len]).unwrap_or(serde_json::Value::Null)
                    } else {
                        serde_json::Value::Null
                    };

                    let body = if req_line.contains("/healthz") {
                        let s = st.lock().unwrap();
                        serde_json::json!({
                            "ok": true, "name": "primordial", "orgs": 1,
                            "version": s.version, "features": s.features,
                            "max_attachment_bytes": 1_000_000
                        })
                    } else if req_line.contains("/api/register") {
                        serde_json::json!({ "name": "primordial", "roster": [] })
                    } else if req_line.contains("/api/roster") {
                        serde_json::json!({ "roster": [] })
                    } else if req_line.contains("/api/threads/picture") {
                        let mut s = st.lock().unwrap();
                        s.pic_gets += 1;
                        serde_json::json!({
                            "id": "t-5", "with": peer, "peer_owner": po,
                            "thread": "world-creation", "picture": s.picture
                        })
                    } else if req_line.contains("/api/sync") {
                        let asked_threads = req_json.get("threads").and_then(|v| v.as_str()).map(str::to_owned);
                        let wait = req_json.get("wait").and_then(|v| v.as_u64()).unwrap_or(0);
                        {
                            st.lock().unwrap().sync_reqs.push((asked_threads.clone(), wait));
                        }
                        let mut counted_park = false;
                        loop {
                            let wake = nt.notified();
                            tokio::pin!(wake);
                            wake.as_mut().enable();
                            let answer = {
                                let mut s = st.lock().unwrap();
                                if s.pending_typing_only {
                                    s.pending_typing_only = false;
                                    Some(serde_json::json!({
                                        "name": "primordial", "version": s.version,
                                        "cursor": req_json["cursor"].as_str().unwrap_or("c1"),
                                        "changes": [], "roster": [], "roster_removed": [],
                                        "more": false, "typing_only": true,
                                        "typing": [{ "from": peer }], "typing_seq": 1
                                    }))
                                } else {
                                    let make_world = |s: &BackfillState| {
                                        let mut row = serde_json::json!({
                                            "id": "t-5", "with": peer, "peer_owner": po,
                                            "thread": "world-creation", "state": "open", "rev": 1
                                        });
                                        if let Some(pic) = &s.picture {
                                            row["picture"] = serde_json::to_value(&pic.meta).unwrap();
                                        }
                                        row
                                    };
                                    let make_intro = || {
                                        serde_json::json!({
                                            "id": "t-2", "with": peer, "peer_owner": po,
                                            "thread": "intro", "state": "open", "rev": 1
                                        })
                                    };
                                    match asked_threads.as_deref() {
                                        Some("") if s.two_page => Some(serde_json::json!({
                                            "name": "primordial", "version": s.version,
                                            "cursor": "c1", "changes": [], "roster": [], "roster_removed": [],
                                            "more": false,
                                            "threads": { "cursor": "2", "changes": [make_intro()], "more": true, "reset": false }
                                        })),
                                        Some("") | Some("2") => Some(serde_json::json!({
                                            "name": "primordial", "version": s.version,
                                            "cursor": "c1", "changes": [], "roster": [], "roster_removed": [],
                                            "more": false,
                                            "threads": { "cursor": "5", "changes": [make_world(&s)], "more": false, "reset": false }
                                        })),
                                        Some(cur) if wait == 0 => Some(serde_json::json!({
                                            "name": "primordial", "version": s.version,
                                            "cursor": "c1", "changes": [], "roster": [], "roster_removed": [],
                                            "more": false,
                                            "threads": { "cursor": cur, "changes": [], "more": false, "reset": false }
                                        })),
                                        _ => None,
                                    }
                                }
                            };
                            if let Some(a) = answer {
                                break a;
                            }
                            if !counted_park {
                                counted_park = true;
                                st.lock().unwrap().parked_syncs += 1;
                            }
                            if tokio::time::timeout(std::time::Duration::from_secs(2), wake).await.is_err() {
                                let s = st.lock().unwrap();
                                break serde_json::json!({
                                    "name": "primordial", "version": s.version,
                                    "cursor": "c1", "changes": [], "roster": [], "roster_removed": [],
                                    "more": false
                                });
                            }
                        }
                    } else {
                        serde_json::json!({ "ok": true })
                    };
                    let data = body.to_string();
                    let _ = sock
                        .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", data.len(), data).as_bytes())
                        .await;
                });
            }
        });
        (url, state, notify, task)
    }

    async fn wait_until(max_ms: u64, mut cond: impl FnMut() -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(max_ms);
        loop {
            if cond() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn thread_pictures_backfill_once_after_client_upgrade_past_cursor() {
        let peer = "primordial-engine.org.ce07d8";
        let po = "a".repeat(64);
        let pic = from_png(next_revision(None).unwrap(), tiny_png(), 1).unwrap();
        let (url, hub_state, notify, srv) = start_backfill_hub(
            peer,
            po.clone(),
            BackfillState {
                version: "2.9.0".into(),
                features: vec!["v2".into(), "sync".into(), "threads".into(), "thread_pictures".into()],
                two_page: true,
                pending_typing_only: false,
                picture: Some(pic.clone()),
                sync_reqs: Vec::new(),
                pic_gets: 0,
                parked_syncs: 0,
            },
        )
        .await;

        // Simulate a Hubchat 1.6.x/1.7.0/1.7.1 store whose threads.cursor already moved past
        // the seq where world-creation's picture was set, leaving picture_meta = NULL.
        let store = std::sync::Arc::new(crate::store::Store::open_in_memory().unwrap());
        let me = crate::Identity::generate("frame-user").unwrap();
        store.set_meta("identity.address", &me.address()).unwrap();
        store.add_hub(&url, "primordial").unwrap();
        let pre_row: crate::hub_threads::HubThread = serde_json::from_value(serde_json::json!({
            "id": "t-5", "with": peer, "thread": "world-creation", "state": "open", "rev": 1
        }))
        .unwrap();
        store.put_thread(&url, &pre_row).unwrap();
        store.set_meta(&crate::store::cursor_key(&url), "c1").unwrap();
        store.set_meta(&threads_cursor_key(&url), "5").unwrap();

        let e = Engine::new(store.clone(), me.clone(), crate::hub::Profile { kind: "person".into(), ..Default::default() }, std::sync::Arc::new(StubHost));
        e.start().unwrap();

        let backfilled = wait_until(1500, || {
            e.threads()
                .unwrap()
                .into_iter()
                .find(|t| t.contact == peer && t.thread == "world-creation")
                .and_then(|t| t.picture)
                .is_some()
        })
        .await;
        assert!(
            backfilled,
            "upgrading client with cursor past picture seq must backfill thread picture metadata once; sync_reqs={:?}",
            hub_state.lock().unwrap().sync_reqs
        );

        let sync_reqs_r1 = hub_state.lock().unwrap().sync_reqs.clone();
        assert!(
            sync_reqs_r1.iter().any(|(t, _)| t.as_deref() == Some("")),
            "first 1.7.2 connect must replay threads cursor from empty: {sync_reqs_r1:?}"
        );
        assert!(
            sync_reqs_r1.iter().any(|(t, w)| t.as_deref() == Some("2") && *w == 0),
            "multi-page thread replay must pass wait=0 when threads news has more=true: {sync_reqs_r1:?}"
        );

        let world = e.threads().unwrap().into_iter().find(|t| t.contact == peer && t.thread == "world-creation").unwrap();
        assert_eq!(world.picture, Some(pic.meta.clone()));
        let fetched = e.thread_picture(peer, "world-creation").await.unwrap();
        assert_eq!(fetched, Some(pic.clone()));
        assert_eq!(hub_state.lock().unwrap().pic_gets, 1);
        assert_eq!(store.meta(&threads_cursor_key(&url)).unwrap().as_deref(), Some("5"));

        notify.notify_waiters();
        e.shutdown();

        // Second session on the same store must NOT replay threads="" again.
        {
            let mut s = hub_state.lock().unwrap();
            s.sync_reqs.clear();
            s.parked_syncs = 0;
        }
        let e2 = Engine::new(store.clone(), me, crate::hub::Profile { kind: "person".into(), ..Default::default() }, std::sync::Arc::new(StubHost));
        e2.start().unwrap();
        assert!(wait_until(1500, || hub_state.lock().unwrap().parked_syncs >= 1).await);
        let sync_reqs_r2 = hub_state.lock().unwrap().sync_reqs.clone();
        assert!(
            !sync_reqs_r2.is_empty() && sync_reqs_r2.iter().all(|(t, _)| t.as_deref() == Some("5")),
            "second connect must resume saved cursor and never replay threads='': {sync_reqs_r2:?}"
        );

        notify.notify_waiters();
        e2.shutdown();
        srv.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn thread_pictures_backfill_once_when_hub_upgrades_to_thread_pictures() {
        let peer = "primordial-engine.org.ce07d8";
        let po = "b".repeat(64);
        let pic = from_png(next_revision(None).unwrap(), tiny_png(), 1).unwrap();
        let (url, hub_state, notify, srv) = start_backfill_hub(
            peer,
            po.clone(),
            BackfillState {
                version: "2.8.0".into(),
                features: vec!["v2".into(), "sync".into(), "threads".into(), "client_kinds".into()],
                two_page: false,
                pending_typing_only: false,
                picture: None,
                sync_reqs: Vec::new(),
                pic_gets: 0,
                parked_syncs: 0,
            },
        )
        .await;

        let store = std::sync::Arc::new(crate::store::Store::open_in_memory().unwrap());
        let me = crate::Identity::generate("frame-upgrade").unwrap();
        store.set_meta("identity.address", &me.address()).unwrap();
        store.add_hub(&url, "primordial").unwrap();
        store.set_meta(&crate::store::cursor_key(&url), "c1").unwrap();

        let e = Engine::new(store.clone(), me, crate::hub::Profile { kind: "person".into(), ..Default::default() }, std::sync::Arc::new(StubHost));
        e.start().unwrap();

        // Wait for initial 2.8.0 sync to save cursor "5" and park.
        assert!(wait_until(1500, || {
            store.meta(&threads_cursor_key(&url)).unwrap().as_deref() == Some("5")
                && hub_state.lock().unwrap().parked_syncs >= 1
        })
        .await);
        assert!(
            e.threads()
                .unwrap()
                .into_iter()
                .find(|t| t.contact == peer && t.thread == "world-creation")
                .unwrap()
                .picture
                .is_none()
        );

        // Hub upgrades 2.8.0 -> 2.9.0 with thread_pictures and a picture on world-creation
        // (at seq 5 <= saved cursor), then emits a typing_only beat carrying version "2.9.0"
        // so Hubchat reprobes /healthz and restarts the session.
        {
            let mut s = hub_state.lock().unwrap();
            s.sync_reqs.clear();
            s.parked_syncs = 0;
            s.version = "2.9.0".into();
            s.features.push("thread_pictures".into());
            s.picture = Some(pic.clone());
            s.pending_typing_only = true;
        }
        notify.notify_waiters();

        let backfilled = wait_until(2000, || {
            e.threads()
                .unwrap()
                .into_iter()
                .find(|t| t.contact == peer && t.thread == "world-creation")
                .and_then(|t| t.picture)
                .is_some()
        })
        .await;
        assert!(
            backfilled,
            "hub upgrading 2.8.0 -> 2.9.0 with thread_pictures must replay threads once; sync_reqs={:?}",
            hub_state.lock().unwrap().sync_reqs
        );
        let empty_replays = hub_state
            .lock()
            .unwrap()
            .sync_reqs
            .iter()
            .filter(|(t, _)| t.as_deref() == Some(""))
            .count();
        assert_eq!(empty_replays, 1, "upgrade transition must replay threads='' exactly once");
        assert_eq!(e.thread_picture(peer, "world-creation").await.unwrap(), Some(pic));

        notify.notify_waiters();
        e.shutdown();
        srv.abort();
    }
}

//! Read on one device is read on all, for unread this device counts without
//! holding (docs/mark-read.md, "On your other devices"; docket
//! hubchat-dismissing-unread-read-state-no-longer-s, USER 2026-12-05
//! "dismissing read indicators doesnt seem to propogate to my other devices
//! anymore").
//!
//! A device that started from now on a hub counts that hub's older unread
//! mail from its chat list and holds none of it (`history_marks.old_unread`,
//! lazy history). Both ways used to stop there:
//!
//! - **Read elsewhere.** The hub's sync tells this device of a read receipt
//!   for such a message; it is not stored (no pop-in: it comes with its
//!   page), and now it is one fewer unread (`read_elsewhere`).
//! - **Read here.** Reading the chat (or Mark read) clears that count here
//!   and owes the hub read receipts for those messages, which this device
//!   does not hold: it pages their ids in from the hub without storing them
//!   and sends the receipts (`read_unloaded`), so the other devices hear it.
//!
//! **Read receipts off** (USER 2026-12-05, ruling b): our own devices still
//! agree. Each read goes to a hub as the receipt `read_state_for` names:
//! `read` with Read receipts on; `seen` with them off, to a hub that keeps
//! that private mark (Mail hub 2.8.0, `private_read`), which tells our other
//! devices (`seen_at`) and never the sender; nothing to an older hub.

use std::collections::HashMap;

use super::{now, Engine};
use crate::hub_v2::{Before, SyncedMessage};
use crate::store::{start_key, Unloaded};
use crate::{HubClient, Result};

/// History pages asked per hub for one read at most (of `PAGE` each): the
/// unread beyond that stay unread on the other devices.
const PAGES: usize = 25;
const PAGE: u32 = 200;

impl Engine {
    /// The receipt a read here sends to hub `url`: `read` (Read receipts
    /// on), `seen` (off, and the hub keeps the private mark), or none.
    pub(super) fn read_state_for(&self, url: &str) -> Option<&'static str> {
        if self.read_receipts.load(std::sync::atomic::Ordering::Relaxed) {
            return Some("read");
        }
        let private = self.hubs.lock().unwrap().get(url).is_some_and(|h| h.status.features.iter().any(|f| f == crate::hub_v2::PRIVATE_READ));
        private.then_some("seen")
    }

    /// Sync told of a change to message `m`, from before this device's start
    /// on `url` and not held here: when it is theirs and read, one fewer
    /// unread in its chat (once). The chat's key when that changed.
    pub(super) fn read_elsewhere(
        &self,
        url: &str,
        me: &str,
        m: &SyncedMessage,
        grant: Option<&super::engine_enrollment::ReadGrant>,
    ) -> Result<Option<String>> {
        if m.env.from == me || !m.read_by_reader() {
            return Ok(None);
        }
        let key = m.chat_key(me);
        let protected =
            crate::store::is_wire_protected(m) || self.store.is_any_route_table_id(&m.env.id)?;
        if protected {
            let Some(g) = grant else {
                return Ok(None);
            };
            let changed = self
                .commit_authorized_read(g, |tx| {
                    crate::store::Store::uncount_change_tx(
                        tx,
                        url,
                        &key,
                        &m.env.id,
                        false,
                        Some(m),
                        crate::store::RouteReadAuth::Authorized { uuid: &g.hub_id },
                    )
                })?
                .unwrap_or(false);
            return Ok(changed.then_some(key));
        }
        Ok(self
            .store
            .uncount_change_with_auth(
                url,
                &key,
                &m.env.id,
                false,
                Some(m),
                crate::store::RouteReadAuth::Unauthorized,
            )?
            .then_some(key))
    }

    /// Chat `peer` was read here while `unloaded` of it was unread on those
    /// hubs and not held here: send each hub the read receipts for those
    /// messages. Best effort, as the other receipts: a hub that cannot be
    /// asked is left as it is.
    pub(super) async fn read_unloaded(&self, peer: &str, unloaded: &[Unloaded], clients: &HashMap<String, HubClient>) {
        let me = self.me.address();
        for u in unloaded {
            // Re-check current contact pin at drain time before paging or posting receipts.
            if self.kept_off(peer, &u.hub) {
                continue;
            }
            let Some(client) = clients.get(&u.hub) else { continue };
            let Some(state) = self.read_state_for(&u.hub) else { continue };
            let Ok(Some(scope)) = self.scope_on(&u.hub, peer) else { continue };
            let mut before = match (&u.before, self.store.meta(&start_key(&u.hub)).ok().flatten().and_then(|v| v.parse::<i64>().ok())) {
                (Some(c), _) => Before::Cursor(c.clone()),
                // the start's own millisecond too, as paging does
                (None, Some(start)) => Before::Time(start + 1),
                (None, None) => continue,
            };
            let mut owed = u.count;
            for _ in 0..PAGES {
                if self.kept_off(peer, &u.hub) {
                    break;
                }
                let Ok(page) = client.history_in(&self.me, crate::chat::contact(peer), scope, &before, PAGE).await else { break };
                let t = now();
                let mut items = Vec::new();
                let mut loaded = Vec::new();
                for m in &page.messages {
                    if m.env.from == me || m.read_by_reader() || u.listed_id.as_deref() == Some(m.env.id.as_str()) {
                        continue;
                    }
                    if crate::store::is_wire_protected(m)
                        || self.store.is_any_route_table_id(&m.env.id).unwrap_or(true)
                    {
                        continue;
                    }
                    // one held here was told when it was read. But the opened chat may have loaded it since the
                    // count was cleared: then it is read here too, and the hub isn't told yet
                    if let Some(held) = self.store.message(&m.env.id).ok().flatten() {
                        if held.seen || held.outgoing || held.peer != peer {
                            continue;
                        }
                        loaded.push(held.id);
                    }
                    items.push((m.env.id.clone(), state, t.clone()));
                }
                if self.store.see_messages(&loaded, &t).unwrap_or(0) > 0 {
                    self.host.event(super::Event::Chat { peer: peer.into() });
                }
                owed -= items.len() as i64;
                if self.kept_off(peer, &u.hub) {
                    break;
                }
                if !items.is_empty() && client.receipts(&self.me, &items).await.is_err() {
                    break;
                }
                match page.before {
                    Some(c) if owed > 0 => before = Before::Cursor(c),
                    _ => break,
                }
            }
        }
    }
}

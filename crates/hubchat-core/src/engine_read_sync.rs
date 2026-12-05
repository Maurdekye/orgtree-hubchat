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
//!   Only with Read receipts on, as for the messages it holds.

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
    /// Sync told of a change to message `m`, from before this device's start
    /// on `url` and not held here: when it is theirs and read, one fewer
    /// unread in its chat (once). The chat's key when that changed.
    pub(super) fn read_elsewhere(&self, url: &str, me: &str, m: &SyncedMessage) -> Result<Option<String>> {
        if m.env.from == me || m.read_at.is_none() {
            return Ok(None);
        }
        let key = m.chat_key(me);
        Ok(self.store.uncount_read_elsewhere(url, &key, &m.env.id)?.then_some(key))
    }

    /// Chat `peer` was read here while `unloaded` of it was unread on those
    /// hubs and not held here: send each hub the read receipts for those
    /// messages. Best effort, as the other receipts: a hub that cannot be
    /// asked is left as it is.
    pub(super) async fn read_unloaded(&self, peer: &str, unloaded: &[Unloaded], clients: &HashMap<String, HubClient>) {
        let me = self.me.address();
        for u in unloaded {
            let Some(client) = clients.get(&u.hub) else { continue };
            let Ok(Some(scope)) = self.scope_on(&u.hub, peer) else { continue };
            let mut before = match (&u.before, self.store.meta(&start_key(&u.hub)).ok().flatten().and_then(|v| v.parse::<i64>().ok())) {
                (Some(c), _) => Before::Cursor(c.clone()),
                // the start's own millisecond too, as paging does
                (None, Some(start)) => Before::Time(start + 1),
                (None, None) => continue,
            };
            let mut owed = u.count;
            for _ in 0..PAGES {
                let Ok(page) = client.history_in(&self.me, crate::chat::contact(peer), scope, &before, PAGE).await else { break };
                let t = now();
                let mut items = Vec::new();
                for m in &page.messages {
                    if m.env.from == me || m.read_at.is_some() || u.listed_id.as_deref() == Some(m.env.id.as_str()) {
                        continue;
                    }
                    // one that came since is held here and was told already
                    if self.store.message(&m.env.id).ok().flatten().is_some() {
                        continue;
                    }
                    items.push((m.env.id.clone(), "read", t.clone()));
                }
                owed -= items.len() as i64;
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

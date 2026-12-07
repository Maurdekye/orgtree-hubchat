//! Reaction sync, outbound queue draining, and opt-in notification emission
//! (Mail hub 2.9.0, feature `reactions`).

use std::collections::BTreeSet;

use super::{unix_ms, Engine, Event};
use crate::reactions::{ReactionNews, FEATURE};
use crate::{Error, HubClient, Result};

/// Backoff sequence (ms) for retryable 429 / 5xx reaction POST failures.
const RETRY_MS: [i64; 4] = [2_000, 5_000, 15_000, 30_000];

impl Engine {
    /// Whether hub `url` advertises Mail hub 2.9.0 `reactions` (from its live
    /// `/healthz` features or persisted `hub.reactions.<url>` when offline).
    pub fn has_reactions(&self, url: &str) -> bool {
        let live = self
            .hubs
            .lock()
            .unwrap()
            .get(url)
            .map(|h| h.status.features.iter().any(|f| f == FEATURE));
        if live == Some(true) {
            return true;
        }
        // While disconnected/connecting before healthz ran, fall back to the
        // last known persisted feature flag so offline reactions can queue.
        let known_live = self
            .hubs
            .lock()
            .unwrap()
            .get(url)
            .is_some_and(|h| !h.status.features.is_empty());
        if known_live {
            return false;
        }
        self.store.hub_supports_reactions(url).unwrap_or(false)
    }

    /// Add or remove a reaction on `message_id`. Routes ONLY to the hub(s)
    /// holding `message_id` that support `"reactions"` (and when the contact
    /// is pinned to a hub, ONLY to that pinned hub — never silently falling
    /// back to another hub), updates local SQLite optimistically, emits
    /// `Event::ChatFilled`, and wakes parked sync loops.
    pub fn react(&self, message_id: &str, emoji: &str, op: &str) -> Result<()> {
        let mut hubs_holding = self.store.message_hubs(message_id)?;
        if hubs_holding.is_empty() {
            return Err(Error::Invalid(
                "This message hasn't been sent to a hub yet.".into(),
            ));
        }
        let pinned = match self.store.message(message_id)? {
            Some(m) => self.store.send_hub(&m.peer)?,
            None => None,
        };
        if let Some(pin) = pinned.as_deref() {
            hubs_holding.retain(|u| u == pin);
            if hubs_holding.is_empty() {
                return Err(Error::Invalid(
                    "This message isn't on this contact's pinned hub.".into(),
                ));
            }
        }
        let eligible: Vec<String> = hubs_holding
            .into_iter()
            .filter(|u| self.has_reactions(u))
            .collect();
        if eligible.is_empty() {
            return Err(Error::Invalid(
                "This hub needs an update for reactions.".into(),
            ));
        }
        let peer = self.store.queue_local_reaction(
            message_id,
            &self.me.address(),
            emoji,
            op,
            &super::now(),
            &eligible,
        )?;
        self.host.event(Event::ChatFilled { peer });
        self.status_wake.notify_waiters();
        Ok(())
    }

    /// Drain queued `pending_reactions` owed to `url` before the next sync,
    /// re-checking each contact's current hub pin (`chat_hub`) at drain time.
    /// When pinned, sends ONLY via the pinned hub and ONLY if that hub holds
    /// the message; otherwise keeps the reaction queued in a visible waiting state.
    /// - 200: remove matching pending row(s) and apply authoritative snapshot.
    /// - 403 / 404 / 422: terminal refusal → drop pending op, revert optimistic
    ///   pill, emit `Event::ChatFilled` + `Event::ReactionFailed` toast.
    /// - 429 / 5xx: schedule retry backoff and continue syncing.
    /// - Network failure: propagate error so the hub session reconnects.
    pub(super) async fn tell_reactions(
        &self,
        client: &HubClient,
        url: &str,
        features: &[String],
    ) -> Result<()> {
        let now = unix_ms() as i64;
        let pending = self.store.drainable_pending_reactions_for_hub(url, now)?;
        if pending.is_empty() {
            return Ok(());
        }
        let me = self.me.address();
        if !features.iter().any(|f| f == FEATURE) {
            for (item, peer, pinned_here) in pending {
                // Re-check current pin: never drop a reaction pinned to another hub.
                let cur_pin = self.store.send_hub(&peer)?;
                if cur_pin.as_deref().is_some_and(|p| p != url) {
                    continue;
                }
                let all_hubs = pinned_here || cur_pin.as_deref() == Some(url);
                if all_hubs && !self.store.message_held_on_hub(&item.message_id, url)? {
                    continue;
                }
                if let Some(peer) = self.store.drop_pending_reaction_for(
                    url,
                    &item.message_id,
                    &item.emoji,
                    &item.op,
                    &me,
                    all_hubs,
                )? {
                    self.host.event(Event::ChatFilled { peer: peer.clone() });
                    self.host.event(Event::ReactionFailed {
                        peer,
                        message_id: item.message_id,
                        reason: "This hub needs an update for reactions.".into(),
                    });
                }
            }
            return Ok(());
        }
        for (item, peer, _) in pending {
            // Re-check current pin immediately before each network POST (pin may
            // have changed while an earlier item awaited its HTTP round-trip).
            let cur_pin = self.store.send_hub(&peer)?;
            if cur_pin.as_deref().is_some_and(|p| p != url) {
                continue;
            }
            let pinned_here = cur_pin.as_deref() == Some(url);
            if pinned_here && !self.store.message_held_on_hub(&item.message_id, url)? {
                continue;
            }
            match client
                .react(&self.me, &item.message_id, &item.emoji, &item.op)
                .await
            {
                Ok(res) => {
                    if let Some(peer) = self.store.complete_pending_reaction_for(
                        url,
                        &item.message_id,
                        &item.emoji,
                        &item.op,
                        &res.reactions,
                        &me,
                        pinned_here,
                    )? {
                        self.host.event(Event::ChatFilled { peer });
                    }
                }
                Err(e) if matches!(e.status(), Some(403) | Some(404) | Some(422)) => {
                    let reason = match e.status() {
                        Some(403) => "You can't react to messages in this conversation.".into(),
                        Some(404) => "That message is no longer on the hub.".into(),
                        _ => e.to_string(),
                    };
                    if let Some(peer) = self.store.drop_pending_reaction_for(
                        url,
                        &item.message_id,
                        &item.emoji,
                        &item.op,
                        &me,
                        pinned_here,
                    )? {
                        self.host.event(Event::ChatFilled { peer: peer.clone() });
                        self.host.event(Event::ReactionFailed {
                            peer,
                            message_id: item.message_id,
                            reason,
                        });
                    }
                }
                Err(e) if e.status().is_some() => {
                    let idx = (item.tries as usize).min(RETRY_MS.len() - 1);
                    let next = unix_ms() as i64 + RETRY_MS[idx];
                    self.store.retry_pending_reaction_for(
                        url,
                        &item.message_id,
                        &item.emoji,
                        &item.op,
                        &e.to_string(),
                        next,
                        pinned_here,
                    )?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Apply `SyncResult.reactions` from `url`.
    /// - Updates `message_reaction_hubs` and projects union into `message_reactions`.
    /// - Emits `Event::Reaction` ONLY when `!silent`, `notify_reactions()` is true,
    ///   and a genuinely new non-self `(message_id, actor, emoji)` appeared in the union
    ///   (multi-hub dedupe: a second hub reporting the same reaction has empty `added`).
    /// - Removals NEVER emit `Event::Reaction`.
    /// - Returns the deduplicated list of touched chat `peer` keys so the caller
    ///   emits `Event::ChatFilled`.
    pub(super) fn hear_reaction_news(
        &self,
        url: &str,
        news: &ReactionNews,
        silent: bool,
        quiet: bool,
    ) -> Result<Vec<String>> {
        let me = self.me.address();
        let deltas = self.store.apply_hub_reactions(url, &news.changes, &me)?;
        let notify_on = !silent && self.store.notify_reactions();
        let mut peers = BTreeSet::new();
        for d in deltas {
            peers.insert(d.peer.clone());
            if notify_on {
                for rx in d.added {
                    if rx.by == me {
                        continue;
                    }
                    let of = self.accepted_of(&d.peer, &d.message_id);
                    self.host.event(self.reaction_event(
                        d.peer.clone(),
                        d.message_id.clone(),
                        of,
                        rx.by,
                        rx.emoji,
                        quiet,
                    ));
                }
            }
        }
        Ok(peers.into_iter().collect())
    }

    /// Build a `Reaction` event stamped with this engine's immutable owner.
    pub fn reaction_event(
        &self,
        peer: String,
        message_id: String,
        of: String,
        actor: String,
        emoji: String,
        quiet: bool,
    ) -> Event {
        Event::Reaction {
            owner: self.me.address(),
            peer,
            message_id,
            of,
            actor,
            emoji,
            quiet,
        }
    }
}

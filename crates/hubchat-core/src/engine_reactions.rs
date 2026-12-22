//! Reaction sync, outbound queue draining, and opt-in notification emission
//! (Mail hub 2.9.0, feature `reactions`).

use std::collections::BTreeSet;

use super::{unix_ms, Engine, Event, HubState};
use crate::reactions::{ReactionNews, FEATURE};
use crate::{Error, HubClient, Result};

/// Backoff sequence (ms) for retryable 429 / 5xx reaction POST failures.
const RETRY_MS: [i64; 4] = [2_000, 5_000, 15_000, 30_000];

/// True when `version` parses as Mail hub >= 2.9.0 (ignores leading `v` and prerelease suffix).
fn is_hub_version_at_least_290(version: Option<&str>) -> bool {
    let Some(raw) = version else {
        return false;
    };
    let s = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let mut parts = s.split('.');
    let Some(major_s) = parts.next() else {
        return false;
    };
    let Some(minor_s) = parts.next() else {
        return false;
    };
    let Ok(major) = major_s.parse::<u32>() else {
        return false;
    };
    let minor_digits: String = minor_s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(minor) = minor_digits.parse::<u32>() else {
        return false;
    };
    major > 2 || (major == 2 && minor >= 9)
}

fn strip_scheme(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
}

impl Engine {
    fn hub_label(&self, url: &str) -> String {
        if let Some(name) = self
            .hubs
            .lock()
            .unwrap()
            .get(url)
            .map(|h| h.status.name.trim().to_string())
            .filter(|n| !n.is_empty())
        {
            return name;
        }
        if let Ok(saved) = self.store.hubs() {
            if let Some(name) = saved
                .into_iter()
                .find(|h| h.url == url)
                .map(|h| h.name.trim().to_string())
                .filter(|n| !n.is_empty())
            {
                return name;
            }
        }
        let s = strip_scheme(url);
        if s.is_empty() {
            "This hub".into()
        } else {
            s.to_string()
        }
    }

    fn hub_reactions_reason(&self, url: &str) -> String {
        let label = self.hub_label(url);
        if !self.store.hub_enabled(url).unwrap_or(false) {
            return format!("{label} is disabled.");
        }
        let live = self
            .hubs
            .lock()
            .unwrap()
            .get(url)
            .map(|h| (h.status.state.clone(), h.status.version.clone()));
        match live {
            Some((HubState::Disabled, _)) => format!("{label} is disabled."),
            Some((HubState::Connecting, _)) => format!("Connecting to {label}…"),
            Some((HubState::TokenRequired, _)) => format!("{label} needs an access token."),
            Some((HubState::Disconnected | HubState::Refused, _)) | None => {
                format!("{label} is offline.")
            }
            Some((HubState::Connected, version)) => {
                if is_hub_version_at_least_290(version.as_deref()) {
                    format!("Update Hubchat to react on {label}.")
                } else {
                    format!("{label} needs an update for reactions.")
                }
            }
        }
    }

    /// Whether hub `url` advertises Mail hub 2.9.0 `reactions` (from its live
    /// `/healthz` features or persisted `hub.reactions.<url>` when offline).
    pub fn has_reactions(&self, url: &str) -> bool {
        if !self.store.hub_enabled(url).unwrap_or(false) {
            return false;
        }
        let (live, known_live) = {
            let hubs = self.hubs.lock().unwrap();
            match hubs.get(url) {
                Some(h) => (
                    h.status.features.iter().any(|f| f == FEATURE),
                    h.status.state == HubState::Connected || !h.status.features.is_empty(),
                ),
                None => (false, false),
            }
        };
        if live {
            return true;
        }
        // While disconnected/connecting before healthz ran, fall back to the
        // last known persisted feature flag so offline reactions can queue.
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
            if let Some(m) = self.store.message(message_id)? {
                if !matches!(m.state.as_str(), "queued" | "sending" | "failed") {
                    if let Some(pin) = self.store.send_hub(&m.peer)? {
                        return Err(Error::Invalid(format!(
                            "This message isn't on {}.",
                            self.hub_label(&pin)
                        )));
                    }
                    return Err(Error::Invalid("This message isn't on any hub.".into()));
                }
            }
            return Err(Error::Invalid(
                "This message hasn't been sent to a hub yet.".into(),
            ));
        }
        let pinned = match self.store.message(message_id)? {
            Some(m) => self.store.send_hub(&m.peer)?,
            None => None,
        };
        if let Some(pin) = pinned.as_deref() {
            // not on the priority hub: a hub with multi-hub delivery brought it, and takes the reaction
            let there = hubs_holding.iter().any(|u| u == pin);
            hubs_holding.retain(|u| if there { u == pin } else { self.takes_copies(u) });
            if hubs_holding.is_empty() {
                return Err(Error::Invalid(format!(
                    "This message isn't on {}.",
                    self.hub_label(pin)
                )));
            }
        }
        let eligible: Vec<String> = hubs_holding
            .iter()
            .filter(|u| self.has_reactions(u))
            .cloned()
            .collect();
        if eligible.is_empty() {
            let reason = hubs_holding
                .first()
                .map(|u| self.hub_reactions_reason(u))
                .unwrap_or_else(|| "This hub needs an update for reactions.".into());
            return Err(Error::Invalid(reason));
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
        let pending = self.store.drainable_pending_reactions_for_hub(url, now, self.takes_copies(url))?;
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
                        reason: self.hub_reactions_reason(url),
                    });
                }
            }
            return Ok(());
        }
        for (item, peer, _) in pending {
            // Re-check current pin immediately before each network POST (pin may
            // have changed while an earlier item awaited its HTTP round-trip).
            let cur_pin = self.store.send_hub(&peer)?;
            if let Some(p) = cur_pin.as_deref().filter(|p| *p != url) {
                if !self.takes_copies(url) || self.store.message_held_on_hub(&item.message_id, p)? {
                    continue;
                }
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

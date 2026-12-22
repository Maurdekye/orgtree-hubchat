//! Sending one message through several hubs (docs/multi-hub.md). The shared
//! `sender` module knows who can be reached where and picks the hubs; here the
//! chosen legs are written down, sent, retried and closed. A message with a
//! file, or a long one, goes through one hub as before.
use super::*;
use crate::store::{LegTaken, Message, SendLeg, SendRef};
use orgtree_mailhub_routing::sender::{self, Choice, Way};
use orgtree_mailhub_routing::wire::{sha256, Content};
use serde_json::{json, Value};
use std::num::NonZeroU64;

const COPIES: [&str; 3] = [engine_enrollment::DEVICE_ROUTES_V1, "message_copies_v1", "push_ids_v1"];

pub(super) type HubRoute = (String, HubClient, u64);

pub(super) enum Plan {
    /// Through the hub it was going to take.
    Usual,
    /// Through this one alone: the recipient's devices are there.
    Through(HubRoute),
    /// Legs are written.
    Several,
    /// A hub that has just come back isn't recognised yet.
    Wait,
}

/// How long a message waits for that.
const SETTLE_MS: u64 = 30_000;

enum Answer {
    Accepted { received_at: String, fact: Option<Value> },
    Refused,
    /// No certain answer: the same request again later.
    Later,
}

/// One hub this message could take.
struct Found {
    route: HubRoute,
    id: String,
    to_owner: Option<String>,
    thread_ref: Option<String>,
    /// Connected. One that is down can only be owed a copy.
    up: bool,
}

/// A hub this message could take, the thread's id there, and whether it is connected.
type Could = (HubRoute, Option<String>, bool);

impl Engine {
    /// The common day hubs and devices name their answers by.
    pub(super) fn route_day(&self) -> u64 {
        let offsets = self.hubs.lock().unwrap().values().filter_map(|h| h.status.clock_offset_ms).collect();
        sender::day(unix_ms() as i64, offsets)
    }

    pub(super) fn route_now(&self) -> u64 {
        self.born.elapsed().as_millis() as u64
    }

    /// The connection to `url` is over: who was there is remembered for a while (the shared `Book`).
    pub(super) fn hub_lost(&self, url: &str) {
        self.unsettled.lock().unwrap().remove(url);
        if let Ok(Some(id)) = self.store.trusted_hub_id(url) {
            let now = self.route_now();
            self.book.lock().unwrap().lost(&id, now);
        }
    }

    /// It is known again which hub `url` is, or that it isn't one with multi-hub delivery.
    pub(super) fn hub_settled(&self, url: &str) -> Result<()> {
        self.unsettled.lock().unwrap().remove(url);
        self.store.wake_transfer_retries(Some(url))?;
        self.queue_changed.notify_one();
        self.legs_wake.notify_one();
        Ok(())
    }

    /// A hub with multi-hub delivery that is connected but not recognised again yet: a message sent now
    /// would go there as an ordinary one, and miss the devices on the other hubs.
    fn unsettled(&self, url: &str) -> Result<bool> {
        let recent = self.unsettled.lock().unwrap().get(url).is_some_and(|at| self.route_now() < at + SETTLE_MS);
        Ok(recent && !self.takes_copies(url) && self.store.trusted_hub_id(url)?.is_some())
    }

    /// Hubs that are down but took copies when they were last there.
    fn hubs_away(&self) -> Vec<HubRoute> {
        let hubs = self.hubs.lock().unwrap();
        hubs.values()
            .filter(|h| !matches!(h.status.state, HubState::Connected | HubState::Disabled))
            .filter(|h| COPIES.iter().all(|f| h.status.features.iter().any(|x| x == f)))
            .map(|h| (h.status.url.clone(), h.client.clone(), h.status.max_attachment_bytes))
            .collect()
    }

    /// `url` takes copies of a message, and what it says about devices is known.
    pub(super) fn takes_copies(&self, url: &str) -> bool {
        self.hubs.lock().unwrap().get(url).is_some_and(|h| {
            h.read_grant.is_some() && COPIES.iter().all(|f| h.status.features.iter().any(|x| x == f))
        })
    }

    /// `peer` has a priority hub, and `hub` is another one without multi-hub
    /// delivery: nothing of theirs goes there on its own.
    pub(super) fn kept_off(&self, peer: &str, hub: &str) -> bool {
        self.store.send_hub(peer).ok().flatten().is_some_and(|p| p != hub) && !self.takes_copies(hub)
    }

    /// `list` as the planner wants it, and our own owner token on those hubs.
    fn found(&self, contact: &str, list: Vec<Could>) -> Result<(Vec<Found>, Option<String>)> {
        let me = self.me.address();
        let mut from: Option<String> = None;
        let mut found = Vec::new();
        for (route, thread_ref, up) in list {
            let url = route.0.as_str();
            let id = if !up || self.takes_copies(url) { self.store.trusted_hub_id(url)? } else { None };
            let mine = self.store.route_owner(url, &me)?;
            let to_owner = match (&id, mine) {
                (Some(_), Some(mine)) if *from.get_or_insert_with(|| mine.clone()) == mine => self.store.route_owner(url, contact)?,
                _ => None,
            };
            if up || to_owner.is_some() {
                found.push(Found { id: id.unwrap_or_else(|| url.to_owned()), route, to_owner, thread_ref, up });
            }
        }
        Ok((found, from))
    }

    fn choose(&self, found: &[Found], size: u64, from: &str, quoted: &[String], recent: Option<&str>, priority: Option<&str>) -> Choice {
        let ways: Vec<Way<'_>> = found
            .iter()
            .map(|f| Way {
                hub: &f.id,
                endpoint: &f.route.0,
                quoted: quoted.contains(&f.route.0),
                recent: recent == Some(f.route.0.as_str()),
                to_owner: f.to_owner.as_deref(),
                limit: Some(f.route.2),
                usable: f.up,
            })
            .collect();
        let priority = priority.and_then(|p| found.iter().find(|f| f.up && f.route.0 == p)).map(|f| f.id.as_str());
        let (day, now) = (self.route_day(), self.route_now());
        self.book.lock().unwrap().choose(&ways, size, priority, from, day, now)
    }

    /// The hub a chat with a priority hub uses now (user 2026-12-20): that
    /// one, unless it is down or reaches none of the person's devices and
    /// another one is known to reach some. None: wait for it. Also whether
    /// any hub told us about their devices.
    pub(super) fn priority_route(&self, peer: &str, priority: &str, connected: &[HubRoute], reaching: &[(String, bool)]) -> Result<(Option<HubRoute>, bool)> {
        let recent = self.store.last_send_hub(peer)?;
        let first = pick_hub(connected, reaching, recent.as_deref()).map(|r| r.0);
        let mut list: Vec<HubRoute> = connected.iter().filter(|(u, _, _)| reaching.iter().any(|(r, _)| r == u)).cloned().collect();
        list.sort_by_key(|(u, _, _)| (u != priority, Some(u) != first.as_ref(), u.clone()));
        let usable = list.iter().find(|(u, _, _)| u == priority).cloned();
        let (found, from) = self.found(crate::chat::contact(peer), list.into_iter().map(|r| (r, None, true)).collect())?;
        let Some(from) = from else { return Ok((usable, false)) };
        let reaches = |f: &&Found| matches!(self.choose(std::slice::from_ref(*f), 0, &from, &[], None, None), Choice::One { .. });
        let known = found.iter().any(|f| reaches(&f));
        // online there without a device we know of: an older app
        if usable.is_some() && reaching.iter().any(|(u, online)| u == priority && *online) {
            return Ok((usable, known));
        }
        let url = match self.choose(&found, 0, &from, &[], recent.as_deref(), Some(priority)) {
            Choice::One { endpoint, .. } => endpoint,
            Choice::Several { legs, .. } if usable.is_none() => legs[0].endpoint.clone(),
            Choice::Usual if usable.is_none() => match found.iter().find(reaches) {
                Some(f) => f.route.0.clone(),
                None => return Ok((None, known)),
            },
            _ => return Ok((usable, known)),
        };
        Ok((found.into_iter().find(|f| f.route.0 == url).map(|f| f.route), known))
    }

    /// The hub that a message already handed to one stays with: its open
    /// legs, or the one hub that may have it. None: nobody has it yet.
    pub(super) fn begun_route(&self, m: &Message, next: Option<&str>, connected: &[HubRoute]) -> Result<Option<Option<HubRoute>>> {
        let at = |url: &str| connected.iter().find(|(u, _, _)| u == url).cloned();
        if self.store.legs_of(&m.id)?.0 {
            return Ok(Some(self.store.due_legs(&m.id, unix_ms())?.iter().find_map(|l| at(&l.hub))));
        }
        let Some((hub, planned)) = self.store.handed(&m.id)? else { return Ok(None) };
        let stays = planned || next != self.store.send_hub(&m.peer)?.as_deref();
        Ok((stays && next != Some(&hub) && self.hubs.lock().unwrap().contains_key(&hub)).then(|| at(&hub)))
    }

    /// Which hubs `m` takes, `usual` being the one its chat uses now. Written
    /// down when there are several.
    pub(super) fn plan_send(&self, m: &Message, usual: &HubRoute) -> Result<Plan> {
        if !m.attachments.is_empty() || m.body.len() as u64 > BODY_INLINE_MAX || !self.route_enrollment_eligible() {
            return Ok(Plan::Usual);
        }
        let Some(sent_at) = m.sent_at.as_deref() else { return Ok(Plan::Usual) };
        let (contact, thread) = crate::chat::split(&m.peer);
        let connected = self.connected_hubs();
        let reach: Vec<String> = self.reaching(&m.peer)?.into_iter().map(|(u, _)| u).collect();
        // the usual hub first, so it wins a tie
        let (mut list, others): (Vec<HubRoute>, Vec<HubRoute>) = connected.into_iter().partition(|(u, _, _)| *u == usual.0);
        list.extend(others.into_iter().filter(|(u, _, _)| reach.contains(u)));
        for (url, _, _) in &list {
            if self.unsettled(url)? {
                return Ok(Plan::Wait);
            }
        }
        let mut list: Vec<(HubRoute, bool)> = list.into_iter().map(|r| (r, true)).collect();
        list.extend(self.hubs_away().into_iter().map(|r| (r, false)));
        let mut ways = Vec::new();
        for (route, up) in list {
            let thread_ref = match thread {
                None => None,
                Some(_) => match self.store.thread_send_ref(&m.id, &m.peer, &route.0)? {
                    SendRef::As(on) => Some(on),
                    _ if route.0 == usual.0 => return Ok(Plan::Usual),
                    _ => continue,
                },
            };
            ways.push((route, thread_ref, up));
        }
        let (found, from) = self.found(contact, ways)?;
        let Some(from) = from else { return Ok(Plan::Usual) };
        let quoted = match &m.reply_to {
            Some(id) => self.store.message_hubs(id)?,
            None => Vec::new(),
        };
        let recent = self.store.last_send_hub(&m.peer)?;
        let pin = self.store.send_hub(&m.peer)?;
        let (body, meta) = self.wire_body(m, true)?;
        let choice = self.choose(&found, body.len() as u64, &from, &quoted, recent.as_deref(), pin.as_deref());
        let legs = match choice {
            Choice::Usual => return Ok(Plan::Usual),
            Choice::One { endpoint, .. } => {
                return Ok(match found.into_iter().find(|f| f.route.0 == endpoint) {
                    // on its priority hub although no device we know of is there: `priority_route` says why
                    Some(f) if f.route.0 != usual.0 && pin.as_deref() != Some(usual.0.as_str()) => Plan::Through(f.route),
                    _ => Plan::Usual,
                });
            }
            Choice::Several { legs, .. } => legs,
        };
        if body.len() as u64 > BODY_INLINE_MAX {
            return Ok(Plan::Usual);
        }
        let conversation = thread.map_or_else(|| "main".to_owned(), |t| format!("thread:{t}"));
        let digest = Content {
            from_owner: &from,
            to_owner: &legs[0].to_owner,
            conversation: &conversation,
            id: &m.id,
            kind: m.kind.as_deref(),
            sent_at,
            thread_id: None,
            reply_to: m.reply_to.as_deref(),
            meta: meta.as_ref().unwrap_or(&Value::Null),
            body_sha256: &sha256(body.as_bytes()),
            files: &[],
        }
        .digest();
        // something the signed form can't carry
        let Ok(digest) = digest else { return Ok(Plan::Usual) };
        let mut requests = Vec::new();
        for leg in &legs {
            let Some(f) = found.iter().find(|f| f.route.0 == leg.endpoint) else { return Ok(Plan::Usual) };
            let out = Outgoing {
                id: m.id.clone(),
                to: contact.to_owned(),
                body: body.clone(),
                kind: m.kind.clone(),
                thread_id: thread.map(str::to_owned),
                thread_ref: f.thread_ref.clone(),
                reply_to: m.reply_to.clone(),
                sent_at: m.sent_at.clone(),
                meta: meta.clone(),
                ..Default::default()
            };
            let Ok(mut request) = serde_json::to_value(&out) else { return Ok(Plan::Usual) };
            request["from"] = json!(self.me.address());
            request["copy"] = leg.copy(&conversation, &digest, NonZeroU64::MIN, legs.len());
            requests.push(SendLeg { hub: f.route.0.clone(), request, owed: leg.owed });
        }
        Ok(if self.store.save_legs(&m.id, &requests, unix_ms())? { Plan::Several } else { Plan::Usual })
    }

    /// Send the due legs of `m` on the hubs that are connected. True: a hub
    /// has taken it.
    pub(super) async fn send_legs(&self, m: &Message) -> Result<bool> {
        let connected = self.connected_hubs();
        let threaded = crate::chat::thread(&m.peer).is_some();
        let mut sends = futures_util::stream::FuturesUnordered::new();
        for leg in self.store.due_legs(&m.id, unix_ms())? {
            if let Some((_, client, _)) = connected.iter().find(|(u, _, _)| *u == leg.hub) {
                sends.push(self.send_leg(client.clone(), &m.id, threaded, leg));
            }
        }
        let mut taken = false;
        // each answer as it comes: a hub that is slow to fail never keeps a sent message "sending"
        while let Some(answer) = futures_util::StreamExt::next(&mut sends).await {
            let (hub, answer) = answer?;
            match answer {
                Answer::Later => {}
                Answer::Refused => self.store.leg_refused(&m.id, &hub)?,
                Answer::Accepted { received_at, fact } => {
                    taken = true;
                    if self.store.leg_accepted(&m.id, &hub, &received_at, fact.as_ref())? == LegTaken::Gone {
                        // deleted while it was on its way: this copy goes too
                        self.store.queue_deletes(&hub, std::slice::from_ref(&m.id), &now())?;
                        self.send_deletes_now(std::slice::from_ref(&hub)).await;
                    }
                    self.host.event(Event::ChatFilled { peer: m.peer.clone() });
                    self.host.event(Event::Chat { peer: m.peer.clone() });
                }
            }
        }
        if taken {
            self.legs_wake.notify_one();
        }
        Ok(taken)
    }

    fn late_push(&self, id: &str, leg: &SendLeg) -> Result<Option<Value>> {
        let Some(hub) = self.store.trusted_hub_id(&leg.hub)? else { return Ok(None) };
        let mut others = Vec::new();
        for url in self.store.leg_hubs(id)?.iter().filter(|u| **u != leg.hub) {
            others.extend(self.store.trusted_hub_id(url)?);
        }
        let others: Vec<&str> = others.iter().map(String::as_str).collect();
        let copy = &leg.request["copy"];
        let (Some(from), Some(to)) = (copy["from_owner"].as_str(), copy["to_owner"].as_str()) else { return Ok(None) };
        let (day, now) = (self.route_day(), self.route_now());
        let push = self.book.lock().unwrap().late_push(&hub, &others, from, to, day, now);
        Ok(push.and_then(|p| serde_json::to_value(p).ok()))
    }

    async fn send_leg(&self, client: HubClient, id: &str, threaded: bool, mut leg: SendLeg) -> Result<(String, Answer)> {
        if leg.owed {
            // which browsers this hub alerts, as things are now that it is back
            if let Some(push) = self.late_push(id, &leg)? {
                leg.request["copy"]["push_selectors"] = push;
            }
            self.store.leg_ready(id, &leg.hub, &leg.request)?;
        }
        if !self.store.leg_tried(id, &leg.hub, unix_ms())? {
            return Ok((leg.hub, Answer::Later));
        }
        // how old it is by now: a late copy doesn't reopen a thread that was closed since
        if let (true, Some(at)) = (threaded, leg.request["sent_at"].as_str().and_then(crate::store::history_ms)) {
            leg.request["copy"]["age_ms"] = json!((unix_ms() as i64 - at).max(0));
        }
        let path = if threaded { "/api/threads/send" } else { "/api/send" };
        let sent: Result<Value> = client.post_json(&self.me, path, &leg.request, Duration::from_secs(30)).await;
        let answer = match sent {
            Ok(v) => match v["received_at"].as_str() {
                Some(at) => Answer::Accepted { received_at: at.to_owned(), fact: v["route_facts"]["facts"].get(0).cloned() },
                None => Answer::Later,
            },
            Err(e) if e.is_hub_token() => {
                self.note_hub_token_failure(&leg.hub, &e);
                Answer::Later
            }
            Err(e) if matches!(e.status(), Some(403 | 404 | 409 | 413 | 422)) => {
                crate::diag::failure(&format!("a copy was refused by {}", crate::diag::tag("hub", &leg.hub)), &e);
                Answer::Refused
            }
            Err(_) => Answer::Later,
        };
        Ok((leg.hub, answer))
    }

    /// Finish what the send worker left: hubs that were away or didn't answer,
    /// then the final list of holders for each hub that has the message.
    pub(super) async fn legs_loop(self: Arc<Self>) {
        loop {
            tokio::select! {
                _ = self.legs_wake.notified() => {}
                _ = crate::rt::time::sleep(Duration::from_secs(5)) => {}
            }
            if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if *self.suspended.borrow() {
                continue;
            }
            if let Err(e) = self.finish_legs().await {
                crate::diag::failure("finishing a message's other hubs", &e);
            }
        }
    }

    pub(super) async fn finish_legs(&self) -> Result<()> {
        let up: Vec<String> = self.connected_hubs().into_iter().map(|(u, _, _)| u).collect();
        for id in self.store.unfinished_sends(&up, unix_ms())? {
            // an unsend waits for this writer, or this waits for the next round
            let _writer = {
                let mut writers = self.send_writers.lock().unwrap();
                if writers.contains(&id) || self.is_cancelling(&id) {
                    continue;
                }
                writers.insert(id.clone());
                SendWriter { writers: &self.send_writers, done: &self.send_done, id: id.clone() }
            };
            if let Some(m) = self.store.message(&id)? {
                self.send_legs(&m).await?;
            }
        }
        let connected = self.connected_hubs();
        for s in self.store.settled_sends(unix_ms())? {
            let outcomes: Vec<sender::Outcome<'_>> = s.facts.iter().map(sender::Outcome::Accepted).collect();
            let list = sender::manifest(NonZeroU64::MIN, &outcomes).ok().flatten();
            for hub in &s.tell {
                let Some((_, client, _)) = connected.iter().find(|(u, _, _)| u == hub) else { continue };
                let done = match &list {
                    // hubs that contradict each other: nothing true to tell
                    None => true,
                    Some(list) => {
                        let path = format!("/api/messages/{}/routes", s.id);
                        let told: Result<Value> = client.post_json(&self.me, &path, list, Duration::from_secs(20)).await;
                        // one that no longer has it, or keeps another list, isn't asked again
                        told.map_or_else(|e| matches!(e.status(), Some(404 | 409 | 422)), |_| true)
                    }
                };
                self.store.told_hub(&s.id, hub, done, unix_ms())?;
            }
        }
        Ok(())
    }
}

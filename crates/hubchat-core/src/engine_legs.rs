//! Sending one message through several hubs (docs/multi-hub.md). The shared
//! `sender` module knows who can be reached where and picks the hubs; here the
//! chosen legs are written down, sent, retried and closed. Files are uploaded
//! to each of the hubs; text too long to go inline still takes one hub.
use super::*;
use crate::store::{LegTaken, Message, SendLeg, SendRef, ThreadThere};
use orgtree_mailhub_routing::sender::{self, Choice, Leg, Online, Way};
use orgtree_mailhub_routing::wire::{file_name, sha256, Content, FileDigest};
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

/// Files up to this size together go to all the hubs at once. Bigger ones go to one hub first,
/// so the message is there soonest, and to the others after it.
const TOGETHER_MAX: u64 = 8 * 1024 * 1024;
/// How long a hub may take to answer before others are asked to take the message too.
const SILENT_MS: u64 = 10_000;
/// How long the others may still take once a hub has the message. Then they are `finish_hub`'s.
const REST_MS: u64 = 1_000;
/// How long until a hub is looked at again that still owes the thread (`thread_copied` wakes it sooner).
const THREAD_AGAIN_MS: u64 = 30_000;
/// How long until files that didn't get through are tried again.
const FILES_AGAIN_MS: u64 = 15_000;

/// How the files of one leg went.
enum Uploaded {
    /// Their ids on that hub, in order.
    All(Vec<String>),
    Refused,
    Later,
    /// A file can't be read on this device: again later, a few times. `gone`: it isn't there at all.
    Unreadable { gone: bool },
    /// The person stopped it.
    Stopped,
}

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
    /// As this hub shows the contact.
    online: Online,
    /// The contact's own newest message in this chat came through it.
    wrote_here: bool,
}

fn ways<'a>(found: &'a [Found], quoted: &[String], recent: Option<&str>) -> Vec<Way<'a>> {
    found
        .iter()
        .map(|f| Way {
            hub: &f.id,
            endpoint: &f.route.0,
            quoted: quoted.contains(&f.route.0),
            recent: recent == Some(f.route.0.as_str()),
            to_owner: f.to_owner.as_deref(),
            limit: Some(f.route.2),
            usable: f.up,
            wrote_here: f.wrote_here,
            online: f.online,
        })
        .collect()
}

/// One of our hubs as it was when a plan was begun. A plan asks once, for all of them: a hub that
/// connects or is recognised meanwhile would otherwise be in none of its lists, and miss the message.
#[derive(Clone)]
struct HubNow {
    route: HubRoute,
    up: bool,
    /// Switched off here.
    off: bool,
    /// It offers what copies need.
    copies: bool,
    /// What it says about devices can be used.
    grant: bool,
    /// What it offers isn't known: it wasn't connected since the start.
    unsaid: bool,
    /// Being connected to for the first time since the start.
    first: bool,
}

/// A hub this message could take, and the thread's id there.
type Could = (HubNow, Option<String>);

/// The longest a hub has to take a copy.
const LEG_WAIT: Duration = Duration::from_secs(30);

#[cfg(test)]
thread_local! {
    /// What a test lets happen right after the hubs were read.
    pub(super) static MEANWHILE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
fn meanwhile() {
    if let Some(f) = MEANWHILE.with(|m| m.borrow_mut().take()) {
        f();
    }
}

impl Engine {
    /// The common day hubs and devices name their answers by.
    pub(super) fn route_day(&self) -> u64 {
        let offsets = self.hubs.lock().unwrap().values().filter_map(|h| h.status.clock_offset_ms).collect();
        sender::day(unix_ms() as i64, offsets)
    }

    pub(super) fn route_now(&self) -> u64 {
        self.born.elapsed().as_millis() as u64
    }

    pub(super) fn wake_legs(&self) {
        self.legs_wake.notify_one();
        self.file_legs_wake.notify_one();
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
        self.wake_legs();
        Ok(())
    }

    /// A hub with multi-hub delivery that is connected but not recognised again yet: a message sent now
    /// would go there as an ordinary one, and miss the devices on the other hubs.
    fn unsettled(&self, hub: &HubNow) -> Result<bool> {
        let url = hub.route.0.as_str();
        let recent = self.unsettled.lock().unwrap().get(url).is_some_and(|at| self.route_now() < at + SETTLE_MS);
        Ok(recent && !(hub.grant && hub.copies) && self.store.trusted_hub_id(url)?.is_some())
    }

    /// Up to 1.10.0-alpha.5 the marks of a message sent as a signed copy were lost, and a hub tells them
    /// only once: they are read from its history, once per hub.
    pub(super) async fn catch_up_marks(&self, client: &HubClient, url: &str) -> Result<()> {
        let done = format!("marks.caught_up.{url}");
        if self.store.meta(&done)?.is_some() {
            return Ok(());
        }
        let me = self.me.address();
        for (peer, mut ids) in self.store.unread_sends(url)? {
            let Some(scope) = self.scope_on(url, &peer)? else { continue };
            let mut before = crate::hub_v2::Before::Time(unix_ms() as i64 + self.offset(url) + 86_400_000);
            let mut changed = false;
            for _ in 0..20 {
                let page = match client.history_in_with_reactions(&self.me, crate::chat::contact(&peer), scope, &before, 100, false).await {
                    Ok(p) => p,
                    // this hub won't say; the next chat
                    Err(e) if e.status().is_some_and(|s| (400..500).contains(&s) && s != 401 && s != 429) => break,
                    Err(e) => return Err(e),
                };
                for m in page.messages.iter().filter(|m| ids.remove(&m.env.id)) {
                    changed |= self.history_copy(url, &me, m, self.offset(url), self.snapshot_read_grant(url).as_ref())?.accepted;
                }
                match page.before {
                    Some(c) if !ids.is_empty() => before = crate::hub_v2::Before::Cursor(c),
                    _ => break,
                }
            }
            if changed {
                self.host.event(Event::Chat { peer });
            }
        }
        self.store.set_meta(&done, "yes")
    }

    /// Who had a device where, as the hubs last said before this start. Before the first receive.
    pub(super) fn restore_people(&self) -> Result<()> {
        let kept = self.store.kept_people(unix_ms())?;
        let now = self.route_now();
        let mut book = self.book.lock().unwrap();
        let mut hubs = self.kept_hubs.lock().unwrap();
        for (hub, owner, old_app) in kept {
            book.restore(&hub, &owner, old_app, now);
            hubs.insert(hub);
        }
        Ok(())
    }

    /// The hub `id` has answered who is there: kept for the next start. Written when it changed, and
    /// once an hour for its age.
    pub(super) fn keep_people(&self, id: &str) -> Result<()> {
        let (day, now) = (self.route_day(), self.route_now());
        let people = self.book.lock().unwrap().people(id, day, now);
        let mut kept = self.people.lock().unwrap();
        if kept.get(id).is_some_and(|(at, had)| *had == people && now < at + 3_600_000) {
            return Ok(());
        }
        self.store.keep_people(id, &people, unix_ms())?;
        kept.insert(id.to_owned(), (now, people));
        Ok(())
    }

    /// All our hubs, read at one moment.
    fn hubs_now(&self) -> Vec<HubNow> {
        let now = self
            .hubs
            .lock()
            .unwrap()
            .values()
            .map(|h| HubNow {
                route: (h.status.url.clone(), h.client.clone(), h.status.max_attachment_bytes),
                up: h.status.state == HubState::Connected,
                off: h.status.state == HubState::Disabled,
                copies: COPIES.iter().all(|f| h.status.features.iter().any(|x| x == f)),
                grant: h.read_grant.is_some(),
                unsaid: h.status.features.is_empty(),
                first: h.status.state == HubState::Connecting && h.status.features.is_empty() && h.status.error.is_none(),
            })
            .collect();
        #[cfg(test)]
        meanwhile();
        now
    }

    /// Just after a start: a hub that `contact` is on is being connected to for the first time.
    fn starting(&self, hubs: &[HubNow], contact: &str) -> Result<bool> {
        if self.route_now() >= SETTLE_MS {
            return Ok(false);
        }
        for h in hubs.iter().filter(|h| h.first) {
            let url = h.route.0.as_str();
            if self.store.trusted_hub_id(url)?.is_some() && self.store.route_owner(url, contact)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Those that are down but took copies when they were last there.
    fn away(&self, hubs: &[HubNow]) -> Vec<HubNow> {
        let kept = self.kept_hubs.lock().unwrap().clone();
        // not connected yet since the start: what it offers isn't known, but that it did is
        let before = |url: &str| self.store.trusted_hub_id(url).ok().flatten().is_some_and(|id| kept.contains(&id));
        hubs.iter().filter(|h| !h.up && !h.off && (h.copies || (h.unsaid && before(&h.route.0)))).cloned().collect()
    }

    /// The id under which `hub` takes copies of a message. One that is connected takes them without a
    /// read grant too: what it says about devices can't be used then, but who was there is remembered.
    fn copies_as(&self, hub: &HubNow) -> Result<Option<String>> {
        if hub.up && !hub.copies {
            return Ok(None);
        }
        self.store.trusted_hub_id(&hub.route.0)
    }

    /// Our hubs that take copies of a message, those that are down too.
    pub(super) fn copy_hubs(&self) -> Result<Vec<String>> {
        let hubs = self.hubs_now();
        let mut urls = Vec::new();
        for h in hubs.iter().filter(|h| h.up) {
            if self.copies_as(h)?.is_some() {
                urls.push(h.route.0.clone());
            }
        }
        urls.extend(self.away(&hubs).into_iter().map(|h| h.route.0));
        Ok(urls)
    }

    /// `url` takes copies of a message, and what it says about devices is known.
    pub(super) fn takes_copies(&self, url: &str) -> bool {
        self.hubs.lock().unwrap().get(url).is_some_and(|h| {
            h.read_grant.is_some() && COPIES.iter().all(|f| h.status.features.iter().any(|x| x == f))
        })
    }

    /// A session with `url` ended to start again at once: until it is recognised, messages wait
    /// (`unsettled`).
    pub(super) fn hub_restarts(&self, url: &str) {
        self.unsettled.lock().unwrap().insert(url.to_owned(), self.route_now());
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
        for (hub, thread_ref) in list {
            let id = self.copies_as(&hub)?;
            let HubNow { route, up, .. } = hub;
            let url = route.0.as_str();
            let mine = self.store.route_owner(url, &me)?;
            let to_owner = match (&id, mine) {
                (Some(_), Some(mine)) if *from.get_or_insert_with(|| mine.clone()) == mine => self.store.route_owner(url, contact)?,
                _ => None,
            };
            if up || to_owner.is_some() {
                let online = match self.store.online_on(url, contact)? {
                    (false, _) => Online::No,
                    (true, false) => Online::Some,
                    // one device, so it is reached there
                    (true, true) => Online::All,
                };
                found.push(Found { id: id.unwrap_or_else(|| url.to_owned()), route, to_owner, thread_ref, up, online, wrote_here: false });
            }
        }
        Ok((found, from))
    }

    fn choose(&self, found: &[Found], size: u64, from: &str, quoted: &[String], recent: Option<&str>, priority: Option<&str>) -> Choice {
        let ways = ways(found, quoted, recent);
        // One that can't be used counts as none for the contact's devices. Ours still change nothing: no hub has this name.
        let priority = priority.map(|p| found.iter().find(|f| f.up && f.route.0 == p).map_or("", |f| f.id.as_str()));
        let (day, now) = (self.route_day(), self.route_now());
        let mut book = self.book.lock().unwrap();
        if priority.is_none() {
            let known: Vec<(&str, &str)> = found.iter().map(|f| (f.route.0.as_str(), f.id.as_str())).collect();
            if let Err(e) = self.heed_own_devices(&mut book, &known, now) {
                crate::diag::failure("reading where our devices are", &e);
            }
        }
        book.choose(&ways, size, priority, from, day, now)
    }

    /// The connected hubs a short message in chat `peer` would go to now, of those `fits`; `usual` is its usual one.
    pub(super) fn would_take(&self, peer: &str, usual: &str, fits: impl Fn(&str) -> bool) -> Result<Vec<String>> {
        let reach = self.reaching(peer)?;
        let mut list: Vec<HubNow> = self.hubs_now().into_iter().filter(|h| h.up && reach.iter().any(|(u, _)| *u == h.route.0) && fits(&h.route.0)).collect();
        list.sort_by_key(|h| (h.route.0 != usual, h.route.0.clone()));
        let (mut found, from) = self.found(crate::chat::contact(peer), list.into_iter().map(|h| (h, None)).collect())?;
        self.note_wrote_here(&mut found, peer)?;
        let (recent, pin) = (self.store.last_send_hub(peer)?, self.store.send_hub(peer)?);
        Ok(match self.choose(&found, 0, &from.unwrap_or_default(), &[], recent.as_deref(), pin.as_deref()) {
            // on its priority hub, whatever else is known (`plan_among`)
            Choice::One { endpoint, .. } if pin.as_deref() != Some(usual) => vec![endpoint],
            Choice::Several { legs, .. } => legs.into_iter().filter(|l| !l.owed).map(|l| l.endpoint).collect(),
            _ => vec![usual.to_owned()],
        })
    }

    fn note_wrote_here(&self, found: &mut [Found], peer: &str) -> Result<()> {
        let heard = self.store.last_heard_hub(peer)?;
        found.iter_mut().for_each(|f| f.wrote_here = heard.as_deref() == Some(f.route.0.as_str()));
        Ok(())
    }

    /// The hubs of `m` gave no clear answer: write down the others that can take it. False: none
    /// can, or one of its hubs has it by now.
    fn add_stand_in(&self, m: &Message) -> Result<bool> {
        // a file would have to be uploaded again first
        if !m.attachments.is_empty() || !matches!(m.state.as_str(), "queued" | "sending") {
            return Ok(false);
        }
        let Some(mut base) = self.store.first_leg(&m.id)? else { return Ok(false) };
        if let Some(r) = base.as_object_mut() {
            r.remove("thread_of");
        }
        let copy = &base["copy"];
        let (Some(to), Some(conversation), Some(digest)) = (copy["to_owner"].as_str(), copy["conversation"].as_str(), copy["content_digest"].as_str()) else {
            return Ok(false);
        };
        let tried = self.store.leg_hubs(&m.id)?;
        let (contact, thread) = crate::chat::split(&m.peer);
        let reach: Vec<String> = self.reaching(&m.peer)?.into_iter().map(|(u, _)| u).collect();
        let mut list: Vec<Could> = Vec::new();
        let hubs = self.hubs_now();
        for hub in hubs.iter().filter(|h| h.up).cloned().chain(self.away(&hubs)) {
            let url = &hub.route.0;
            let mine = tried.contains(url);
            if !mine && hub.up && !reach.contains(url) {
                continue;
            }
            let thread_ref = match thread {
                Some(_) if !mine => match self.store.thread_send_ref(&m.id, &m.peer, url)? {
                    SendRef::As(on) => Some(on),
                    _ => continue,
                },
                _ => None,
            };
            list.push((hub, thread_ref));
        }
        let (found, from) = self.found(contact, list)?;
        let Some(from) = from.filter(|f| Some(f.as_str()) == copy["from_owner"].as_str()) else { return Ok(false) };
        let mut silent = Vec::new();
        for url in &tried {
            let Some(id) = self.store.trusted_hub_id(url)? else { return Ok(false) };
            silent.push(id);
        }
        let silent: Vec<&str> = silent.iter().map(String::as_str).collect();
        let quoted = match &m.reply_to {
            Some(id) => self.store.message_hubs(id)?,
            None => Vec::new(),
        };
        let recent = self.store.last_send_hub(&m.peer)?;
        let pin = self.store.send_hub(&m.peer)?;
        let priority = pin.and_then(|p| found.iter().find(|f| f.up && f.route.0 == p)).map(|f| f.id.as_str());
        let size = base["body"].as_str().map_or(0, str::len) as u64;
        let (day, now) = (self.route_day(), self.route_now());
        let legs: Vec<Leg> = self.book.lock().unwrap().stand_in(&ways(&found, &quoted, recent.as_deref()), size, &silent, priority, &from, to, day, now);
        let so_far = (tried.len() + legs.len()).max(sender::OPEN_LEGS);
        let mut add = Vec::new();
        for leg in &legs {
            let Some(f) = found.iter().find(|f| f.route.0 == leg.endpoint) else { return Ok(false) };
            let mut request = base.clone();
            if let Some(on) = &f.thread_ref {
                request["thread_ref"] = json!(on);
            }
            request["copy"] = leg.copy(conversation, digest, NonZeroU64::MIN, so_far);
            add.push(SendLeg { hub: f.route.0.clone(), request, owed: leg.owed });
        }
        Ok(!add.is_empty() && self.store.add_legs(&m.id, &add, unix_ms())?)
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
        let hubs = self.hubs_now();
        let list = list.into_iter().filter_map(|r| Some((HubNow { up: true, ..hubs.iter().find(|h| h.route.0 == r.0)?.clone() }, None))).collect();
        let (found, from) = self.found(crate::chat::contact(peer), list)?;
        let Some(from) = from else { return Ok((usable, false)) };
        // our own devices say nothing about the person's: asked as for a priority hub
        let reaches = |f: &&Found| matches!(self.choose(std::slice::from_ref(*f), 0, &from, &[], None, Some("")), Choice::One { .. });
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
            // or the hub that could stand in for them (`add_stand_in`)
            return Ok(Some(self.store.due_legs(&m.id, unix_ms())?.iter().find_map(|l| at(&l.hub)).or_else(|| next.and_then(at))));
        }
        let Some((hub, planned)) = self.store.handed(&m.id)? else { return Ok(None) };
        let stays = planned || next != self.store.send_hub(&m.peer)?.as_deref();
        Ok((stays && next != Some(&hub) && self.hubs.lock().unwrap().contains_key(&hub)).then(|| at(&hub)))
    }

    /// Which hubs `m` takes, `usual` being the one its chat uses now. Written
    /// down when there are several.
    pub(super) fn plan_send(&self, m: &Message, usual: &HubRoute) -> Result<Plan> {
        let hubs = self.hubs_now();
        let plan = self.plan_among(m, usual, &hubs)?;
        let taken = match &plan {
            Plan::Usual => vec![usual.0.clone()],
            Plan::Through(other) => vec![other.0.clone()],
            Plan::Several => self.store.leg_hubs(&m.id)?,
            Plan::Wait => return Ok(plan),
        };
        // the hubs that could take it: those that have the contact, and for a thread the thread
        let (contact, thread) = crate::chat::split(&m.peer);
        let mut could = match thread {
            Some(t) => self.store.thread_owing(contact, t)?,
            None => Vec::new(),
        };
        could.extend(self.reaching(&m.peer)?.into_iter().map(|(u, _)| u));
        let size = m.body.len() as u64 + m.attachments.iter().map(|a| a.bytes).sum::<u64>();
        let away = self.away(&hubs);
        let mut ways = Vec::new();
        for h in hubs.iter().filter(|h| h.up).chain(&away) {
            let url = &h.route.0;
            if taken.contains(url) || could.contains(url) && size <= h.route.2 {
                ways.push((url.clone(), self.copies_as(h)?.unwrap_or_else(|| url.clone()), h.up));
            }
        }
        self.note_own_short(m, &taken, &ways)?;
        Ok(plan)
    }

    fn plan_among(&self, m: &Message, usual: &HubRoute, hubs: &[HubNow]) -> Result<Plan> {
        if m.body.len() as u64 > BODY_INLINE_MAX || !self.route_enrollment_eligible() {
            return Ok(Plan::Usual);
        }
        // a file that is only on a hub, or was never hashed here, goes the way it always did
        let names: Vec<String> = m.attachments.iter().map(|a| file_name(&a.name)).collect();
        let files: Option<Vec<FileDigest<'_>>> = m
            .attachments
            .iter()
            .zip(&names)
            .map(|(a, name)| a.staged_path.as_ref().and(a.source_sha256.as_deref()).map(|sha256| FileDigest { name, bytes: a.bytes, sha256 }))
            .collect();
        let Some(files) = files else { return Ok(Plan::Usual) };
        let bytes: u64 = files.iter().map(|f| f.bytes).sum();
        let Some(sent_at) = m.sent_at.as_deref() else { return Ok(Plan::Usual) };
        let (contact, thread) = crate::chat::split(&m.peer);
        // read in this order: a hub that gets the thread in between is then in both, never in neither
        let owing = match thread {
            Some(t) => self.store.thread_owing(contact, t)?,
            None => Vec::new(),
        };
        let reach: Vec<String> = self.reaching(&m.peer)?.into_iter().map(|(u, _)| u).collect();
        if self.starting(hubs, contact)? {
            return Ok(Plan::Wait);
        }
        // the usual hub first, so it wins a tie
        let (mut list, others): (Vec<HubNow>, Vec<HubNow>) = hubs.iter().filter(|h| h.up).cloned().partition(|h| h.route.0 == usual.0);
        list.extend(others.into_iter().filter(|h| reach.contains(&h.route.0) || owing.contains(&h.route.0)));
        for hub in &list {
            if self.unsettled(hub)? {
                return Ok(Plan::Wait);
            }
        }
        list.extend(self.away(hubs));
        let mut ways = Vec::new();
        for hub in list {
            let url = &hub.route.0;
            let thread_ref = match thread {
                None => None,
                Some(_) => match self.store.thread_send_ref(&m.id, &m.peer, url)? {
                    SendRef::As(on) => Some(on),
                    _ if *url == usual.0 => return Ok(Plan::Usual),
                    // it gets the thread later, and then a copy for the devices only it reaches
                    _ if owing.contains(url) && self.copies_as(&hub)?.is_some() => {
                        ways.push((HubNow { up: false, ..hub }, None));
                        continue;
                    }
                    _ => continue,
                },
            };
            ways.push((hub, thread_ref));
        }
        let (mut found, from) = self.found(contact, ways)?;
        self.note_wrote_here(&mut found, &m.peer)?;
        // no hub that takes copies: then only one of them can be chosen
        let from = from.unwrap_or_default();
        let quoted = match &m.reply_to {
            Some(id) => self.store.message_hubs(id)?,
            None => Vec::new(),
        };
        let recent = self.store.last_send_hub(&m.peer)?;
        let pin = self.store.send_hub(&m.peer)?;
        let (body, meta) = self.wire_body(m, true)?;
        let choice = self.choose(&found, body.len() as u64 + bytes, &from, &quoted, recent.as_deref(), pin.as_deref());
        if let Choice::One { complete: false, .. } | Choice::Several { complete: false, .. } = &choice {
            self.store.note_short(&m.id)?;
        }
        let legs = match choice {
            Choice::Usual => return Ok(Plan::Usual),
            Choice::One { endpoint, open, .. } => {
                // on its priority hub although no device we know of is there: `priority_route` says why
                let other = endpoint != usual.0 && pin.as_deref() != Some(usual.0.as_str());
                match open {
                    // one hub is enough, and another can take over should it go silent
                    Some(leg) if files.is_empty() && (other || endpoint == usual.0) => vec![leg],
                    _ if other => {
                        return Ok(found.into_iter().find(|f| f.route.0 == endpoint).map_or(Plan::Usual, |f| Plan::Through(f.route)));
                    }
                    _ => return Ok(Plan::Usual),
                }
            }
            Choice::Several { legs, .. } => legs,
        };
        let mut legs = legs;
        if !files.is_empty() {
            // uploaded first where it reaches the most
            legs.sort_by_key(|l| (l.owed, std::cmp::Reverse(l.reaches)));
        }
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
            files: &files,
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
            if let (Some(t), None) = (thread, &f.thread_ref) {
                // for `thread_for_leg`; it isn't sent
                request["thread_of"] = json!(self.store.thread_of(contact, t)?);
            }
            request["copy"] = leg.copy(&conversation, &digest, NonZeroU64::MIN, legs.len().max(sender::OPEN_LEGS));
            requests.push(SendLeg { hub: f.route.0.clone(), request, owed: leg.owed });
        }
        Ok(if self.store.save_legs(&m.id, &requests, unix_ms())? { Plan::Several } else { Plan::Usual })
    }

    /// Send the due legs of `m` on the hubs that are connected. True: a hub
    /// has taken it.
    pub(super) async fn send_legs(&self, m: &Message, only: Option<&str>) -> Result<bool> {
        let connected = self.connected_hubs();
        let due: Vec<(HubClient, SendLeg)> = self
            .store
            .due_legs(&m.id, unix_ms())?
            .into_iter()
            .filter(|l| only.is_none_or(|hub| l.hub == hub))
            .filter_map(|l| connected.iter().find(|(u, _, _)| *u == l.hub).map(|(_, c, _)| (c.clone(), l)))
            .collect();
        if m.attachments.is_empty() {
            return self.send_these(m, due, &[]).await;
        }
        // one stop for a file, whichever hubs it is going to
        let stops: Vec<CancelFlag> = m.attachments.iter().map(|_| CancelFlag::default()).collect();
        let first = m.state == "sending" || m.state == "queued";
        {
            let _writers = self.send_writers.lock().unwrap();
            if first {
                for a in &m.attachments {
                    self.store.begin_upload(&a.local_id)?;
                }
            }
            let mut transfers = self.transfers.lock().unwrap();
            for (a, stop) in m.attachments.iter().zip(&stops) {
                transfers.insert(a.local_id.clone(), stop.clone());
            }
        }
        if first {
            self.host.event(Event::Chat { peer: m.peer.clone() });
        }
        let taken = if m.attachments.iter().map(|a| a.bytes).sum::<u64>() <= TOGETHER_MAX {
            self.send_these(m, due, &stops).await
        } else {
            let mut taken = Ok(false);
            for one in due {
                taken = self.send_these(m, vec![one], &stops).await;
                if !matches!(taken, Ok(false)) || stops.iter().any(CancelFlag::is_cancelled) {
                    break;
                }
            }
            taken
        };
        {
            let mut transfers = self.transfers.lock().unwrap();
            for a in &m.attachments {
                transfers.remove(&a.local_id);
            }
        }
        if first {
            for a in &m.attachments {
                self.store.pause_upload(&a.local_id)?;
            }
            self.host.event(Event::Chat { peer: m.peer.clone() });
        }
        taken
    }

    async fn send_these(&self, m: &Message, legs: Vec<(HubClient, SendLeg)>, stops: &[CancelFlag]) -> Result<bool> {
        let mut sends = futures_util::stream::FuturesUnordered::new();
        for (i, (client, leg)) in legs.into_iter().enumerate() {
            // the person sees one of them grow
            sends.push(self.send_leg(client, m, leg, stops, i == 0));
        }
        let mut taken = false;
        // whether others may still be asked to stand in, and when
        let mut may_add = m.attachments.is_empty();
        let mut asked_at = self.route_now();
        let mut taken_at = None;
        // each answer as it comes: a hub that is slow to fail never keeps a sent message "sending"
        loop {
            let left = (asked_at + SILENT_MS).saturating_sub(self.route_now());
            let rest = taken_at.map(|at: u64| (at + REST_MS).saturating_sub(self.route_now()));
            let next = tokio::select! {
                biased;
                next = futures_util::StreamExt::next(&mut sends), if !sends.is_empty() => next,
                // a file on its way isn't broken off for this
                _ = crate::rt::time::sleep(Duration::from_millis(rest.unwrap_or(0))), if rest.is_some() && stops.is_empty() && !sends.is_empty() => break,
                _ = crate::rt::time::sleep(Duration::from_millis(left)), if may_add && !taken && !sends.is_empty() => None,
                else => None,
            };
            // silent for too long, or nobody left to answer
            let unclear = match &next {
                None => true,
                Some(Ok((_, Answer::Later))) => sends.is_empty(),
                _ => false,
            };
            if may_add && !taken && unclear && !self.is_cancelling(&m.id) {
                let before = self.store.leg_hubs(&m.id)?;
                may_add = self.add_stand_in(m)?;
                asked_at = self.route_now();
                if may_add {
                    let connected = self.connected_hubs();
                    for leg in self.store.due_legs(&m.id, unix_ms())?.into_iter().filter(|l| !before.contains(&l.hub)) {
                        if let Some((_, client, _)) = connected.iter().find(|(u, _, _)| *u == leg.hub) {
                            sends.push(self.send_leg(client.clone(), m, leg, stops, false));
                        }
                    }
                }
            }
            let Some(answer) = next else {
                if sends.is_empty() {
                    break;
                }
                continue;
            };
            let (hub, answer) = answer?;
            match answer {
                Answer::Later => {}
                Answer::Refused => {
                    self.store.leg_refused(&m.id, &hub)?;
                    // an open Message info shows it
                    self.host.event(Event::Chat { peer: m.peer.clone() });
                }
                Answer::Accepted { received_at, fact } => {
                    taken = true;
                    taken_at.get_or_insert_with(|| self.route_now());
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
            self.wake_legs();
        }
        Ok(taken)
    }

    fn late_push(&self, id: &str, leg: &SendLeg) -> Result<Option<Value>> {
        let Some(hub) = self.store.trusted_hub_id(&leg.hub)? else { return Ok(None) };
        let mut others = Vec::new();
        for url in self.store.leg_hubs(id)?.iter().take_while(|u| **u != leg.hub) {
            others.extend(self.store.trusted_hub_id(url)?);
        }
        let others: Vec<&str> = others.iter().map(String::as_str).collect();
        let copy = &leg.request["copy"];
        let (Some(from), Some(to)) = (copy["from_owner"].as_str(), copy["to_owner"].as_str()) else { return Ok(None) };
        let (day, now) = (self.route_day(), self.route_now());
        let push = self.book.lock().unwrap().late_push(&hub, &others, from, to, day, now);
        Ok(push.and_then(|p| serde_json::to_value(p).ok()))
    }

    /// The files of `m` on the hub of one of its legs. What is there already isn't sent again.
    async fn leg_files(&self, client: &HubClient, m: &Message, hub: &str, stops: &[CancelFlag], show: bool) -> Result<Uploaded> {
        let resumes = self.hubs.lock().unwrap().get(hub).is_some_and(|h| h.status.features.iter().any(|f| f == "uploads"));
        let first = matches!(m.state.as_str(), "queued" | "sending");
        let mut ids = Vec::new();
        for (a, stop) in m.attachments.iter().zip(stops) {
            let begun = self.store.leg_file(&m.id, hub, &a.local_id)?;
            if let Some((id, true)) = begun {
                ids.push(id);
                continue;
            }
            if self.file_work_paused() {
                return Ok(Uploaded::Later);
            }
            let Some(path) = a.staged_path.as_deref() else { return Ok(Uploaded::Unreadable { gone: true }) };
            let file = match open_source_file(self.host.as_ref(), path).await {
                Ok(file) => file,
                Err(e) => {
                    let gone = e.kind() == std::io::ErrorKind::NotFound;
                    crate::diag::failure("a file to send can't be read", &Error::Io(e));
                    return Ok(Uploaded::Unreadable { gone });
                }
            };
            let (host, lid, mid) = (self.host.clone(), a.local_id.clone(), m.id.clone());
            let show = show && first;
            let progress: crate::hub::Progress = Arc::new(move |done, total| {
                if show {
                    host.event(Event::Transfer { local_id: lid.clone(), message_id: mid.clone(), upload: true, done, total });
                }
            });
            let name = file_name(&a.name);
            let sent = self
                .file_request(async {
                    // while the message is on its way its worker has a slot
                    let _slot = if first { None } else { Some(stop.run(async { Ok(self.file_slots.acquire(hub).await) }).await?) };
                    if resumes && a.bytes >= RESUMABLE_MIN {
                        let begun = begun.map(|(id, _)| id);
                        self.leg_upload(client, m, hub, a, &name, begun, file, progress, stop.clone()).await
                    } else {
                        Ok(client.upload(&self.me, file, &name, Some(progress), stop.clone()).await?.id)
                    }
                })
                .await;
            match &sent {
                Err(e @ Error::Io(_)) if !stop.is_cancelled() && !self.file_work_paused() => {
                    crate::diag::failure("a file to send can't be read", e);
                    return Ok(Uploaded::Unreadable { gone: false });
                }
                _ => {}
            }
            self.store.leg_read(&m.id, hub)?;
            let e = match sent {
                Ok(id) => {
                    self.store.set_leg_file(&m.id, hub, &a.local_id, &id, true)?;
                    ids.push(id);
                    continue;
                }
                Err(e) => e,
            };
            crate::diag::failure(&format!("a file didn't get to {}", crate::diag::tag("hub", hub)), &e);
            if e.is_hub_token() {
                self.note_hub_token_failure(hub, &e);
            }
            let halted = matches!(e, Error::FilePaused) || self.file_work_paused();
            return Ok(match e.status() {
                _ if stop.is_cancelled() && !halted => Uploaded::Stopped,
                // its disk is full, or it doesn't take the file
                Some(507) => Uploaded::Refused,
                Some(401 | 408 | 409 | 429) => Uploaded::Later,
                Some(400..=499) => Uploaded::Refused,
                _ => Uploaded::Later,
            });
        }
        Ok(Uploaded::All(ids))
    }

    /// A big file, continued where that hub's copy ends.
    #[allow(clippy::too_many_arguments)]
    async fn leg_upload(&self, client: &HubClient, m: &Message, hub: &str, a: &crate::store::Attachment, name: &str, begun: Option<String>, file: crate::rt::fs::File, progress: crate::hub::Progress, stop: CancelFlag) -> Result<String> {
        stop.clone()
            .run(async move {
                let begun = match begun {
                    Some(id) => match client.upload_state(&self.me, &id).await {
                        Ok(_) => Some(id),
                        Err(e) if matches!(e.status(), Some(404 | 410)) => None,
                        Err(e) => return Err(e),
                    },
                    None => None,
                };
                let id = match begun {
                    Some(id) => id,
                    None => {
                        let st = client.open_upload_checked(&self.me, name, a.bytes, a.source_sha256.as_deref()).await?;
                        if st.id.is_empty() || st.bytes != a.bytes || st.offset > a.bytes {
                            return Err(Error::Invalid("hub returned inconsistent new upload state".into()));
                        }
                        self.store.set_leg_file(&m.id, hub, &a.local_id, &st.id, false)?;
                        st.id
                    }
                };
                let confirmed: crate::hub_v2::UploadCheckpoint = Arc::new(move |st| {
                    progress(st.offset, st.bytes);
                    Ok(())
                });
                let st = client.resume_upload_confirmed(&self.me, &id, file, None, stop, Some(confirmed)).await?;
                if !st.complete {
                    return Err(Error::Unreachable("upload stopped before the end".into()));
                }
                Ok(st.id)
            })
            .await
    }

    async fn send_leg(&self, client: HubClient, m: &Message, mut leg: SendLeg, stops: &[CancelFlag], show: bool) -> Result<(String, Answer)> {
        let id = m.id.as_str();
        let threaded = crate::chat::thread(&m.peer).is_some();
        // `leg_unreadable`'s count; it isn't sent
        if let Some(request) = leg.request.as_object_mut() {
            request.remove("unreadable");
        }
        // which browsers this hub alerts, as things are now: the names it knows them by last only minutes
        if let Some(push) = self.late_push(id, &leg)? {
            leg.request["copy"]["push_selectors"] = push;
        }
        if threaded && leg.request["thread_ref"].is_null() {
            let word = leg.request.as_object_mut().and_then(|r| r.remove("thread_of"));
            let (contact, thread) = crate::chat::split(&m.peer);
            match self.store.thread_there(contact, thread.unwrap_or_default(), word.as_ref().and_then(Value::as_str).unwrap_or_default(), &leg.hub)? {
                ThreadThere::As(on) => leg.request["thread_ref"] = json!(on),
                ThreadThere::Coming => {
                    self.store.leg_later(id, &leg.hub, unix_ms() + THREAD_AGAIN_MS)?;
                    return Ok((leg.hub, Answer::Later));
                }
                ThreadThere::Never => return Ok((leg.hub, Answer::Refused)),
            }
        }
        if !m.attachments.is_empty() {
            match self.leg_files(&client, m, &leg.hub, stops, show).await? {
                Uploaded::All(ids) => leg.request["attachments"] = json!(ids),
                Uploaded::Refused => return Ok((leg.hub, Answer::Refused)),
                Uploaded::Unreadable { gone } => {
                    let waits = self.store.leg_unreadable(id, &leg.hub, gone, unix_ms())?;
                    return Ok((leg.hub, if waits { Answer::Later } else { Answer::Refused }));
                }
                Uploaded::Stopped => return Ok((leg.hub, Answer::Later)),
                Uploaded::Later => {
                    self.store.leg_later(id, &leg.hub, unix_ms() + FILES_AGAIN_MS)?;
                    return Ok((leg.hub, Answer::Later));
                }
            }
            if self.is_cancelling(id) {
                return Ok((leg.hub, Answer::Later));
            }
        }
        if !self.store.leg_tried(id, &leg.hub, unix_ms())? {
            return Ok((leg.hub, Answer::Later));
        }
        // how old it is by now: a late copy doesn't reopen a thread that was closed since. The hub counts back from
        // when the request arrives, so with a close known here the age covers the longest a request can take
        if let (true, Some(at)) = (threaded, leg.request["sent_at"].as_str().and_then(crate::store::history_ms)) {
            let (contact, thread) = crate::chat::split(&m.peer);
            let closed = self.store.thread_closed_after(contact, thread.unwrap_or_default(), at)?;
            let under_way = if closed { LEG_WAIT.as_millis() as i64 } else { 0 };
            leg.request["copy"]["age_ms"] = json!((unix_ms() as i64 - at).max(0) + under_way);
        }
        let path = if threaded { "/api/threads/send" } else { "/api/send" };
        let sent: Result<Value> = client.post_json(&self.me, path, &leg.request, LEG_WAIT).await;
        let answer = match sent {
            Ok(v) => match v["received_at"].as_str() {
                Some(at) => Answer::Accepted { received_at: at.to_owned(), fact: v["route_facts"]["facts"].get(0).cloned() },
                None => Answer::Later,
            },
            Err(e) if e.is_hub_token() => {
                self.note_hub_token_failure(&leg.hub, &e);
                Answer::Later
            }
            Err(e) if matches!(e.status(), Some(403 | 404 | 409 | 413 | 422 | 507)) => {
                crate::diag::failure(&format!("a copy was refused by {}", crate::diag::tag("hub", &leg.hub)), &e);
                Answer::Refused
            }
            Err(_) => Answer::Later,
        };
        Ok((leg.hub, answer))
    }

    /// Finish what the send worker left: hubs that were away or didn't answer,
    /// then the final list of holders for each hub that has the message.
    /// `files`: only messages with files, so a big one never holds up the others.
    pub(super) async fn legs_loop(self: Arc<Self>, files: bool) {
        let wake = if files { &self.file_legs_wake } else { &self.legs_wake };
        loop {
            tokio::select! {
                _ = wake.notified() => {}
                _ = crate::rt::time::sleep(Duration::from_secs(5)) => {}
            }
            if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if *self.suspended.borrow() {
                continue;
            }
            // each hub on its own: one that never answers holds up nobody else
            for (url, client, _) in self.connected_hubs() {
                let key = (url.clone(), files);
                if !self.finishing.lock().unwrap().insert(key.clone()) {
                    continue;
                }
                let me = self.clone();
                crate::rt::spawn(async move {
                    let again = me.finish_hub(&url, &client, files).await;
                    me.finishing.lock().unwrap().remove(&key);
                    match again {
                        Ok(true) => me.wake_legs(),
                        Ok(false) => {}
                        Err(e) => crate::diag::failure("finishing a message's other hubs", &e),
                    }
                });
            }
        }
    }

    /// What `hub` still owes: its copies, then the final list of holders for each message it has.
    /// It stops at the first one the hub doesn't answer. True: there may be more now.
    async fn finish_hub(&self, hub: &str, client: &HubClient, files: bool) -> Result<bool> {
        let mut done = 0;
        for id in self.store.unfinished_sends(&[hub.to_owned()], files, unix_ms())? {
            if self.stopped.load(std::sync::atomic::Ordering::Relaxed) || *self.suspended.borrow() {
                return Ok(false);
            }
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
                self.send_legs(&m, Some(hub)).await?;
            }
            // still due later: it said nothing, and wouldn't about the next one
            if self.store.leg_waits(&id, hub)? {
                return Ok(false);
            }
            done += 1;
        }
        if files {
            return Ok(done > 0);
        }
        for s in self.store.settled_sends(hub, unix_ms())? {
            let outcomes: Vec<sender::Outcome<'_>> = s.facts.iter().map(sender::Outcome::Accepted).collect();
            let list = sender::manifest(NonZeroU64::MIN, &outcomes).ok().flatten();
            let (said, end) = match &list {
                // hubs that contradict each other: nothing true to tell
                None => (true, false),
                Some(list) => {
                    let path = format!("/api/messages/{}/routes", s.id);
                    let told: Result<Value> = client.post_json(&self.me, &path, list, Duration::from_secs(20)).await;
                    // one that no longer has it, or keeps another list, isn't asked again
                    told.map_or_else(|e| (matches!(e.status(), Some(404 | 409 | 422)), e.status().is_none()), |_| (true, false))
                }
            };
            self.store.told_hub(&s.id, hub, said, unix_ms())?;
            if end {
                return Ok(false);
            }
            done += 1;
        }
        Ok(done > 0)
    }
}

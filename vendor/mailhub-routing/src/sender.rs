//! What every sending app needs around the planner: ask each hub who can be reached there,
//! choose the hubs of one message, word each hub's copy, and say when the list of holders
//! is final. No clock, database or network: the app gives the time, keeps the legs it owes
//! (before it sends any), and retries.
//!
//! ```text
//! each receive:  book.ask(..) -> members of the request;  book.heard(..) <- its answer
//! each loss:     book.lost(..)
//! each message:  book.choose(..) -> Choice;  Leg::copy(..) -> the request's `copy` member
//! each outcome:  manifest(..) -> the body for POST /api/messages/{id}/routes
//! ```
use crate::observations::{Browser, Entry, Observations, Receiver, Selectors};
use crate::{Mode, Planner, Progress, Rank, Route, Safety, Snapshot, Target};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

const DAY_MS: i64 = 86_400_000;
/// What a hub without a limit in its health answer takes (as before `max_message_bytes`).
const OLD_LIMIT: u64 = 25 * 1024 * 1024;
/// A hub whose answer couldn't be used (clocks around midnight) is asked again after this.
const PAUSE_MS: u64 = 60_000;
/// How long a contact's devices count as reached by a hub that can't say so now: as long as
/// a hub goes on naming a device that is closed.
const REMEMBER_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// A hub that restarted knows nobody until each device asks it again. For this long after its
/// first answer on a new connection, a device missing from its answers still counts.
const RETURN_MS: u64 = 5 * 60 * 1000;
/// Older than this, the list of our own devices on a hub that is there counts as missing.
const OWN_LIST_MS: u64 = 60 * 60 * 1000;
/// One of our devices counts on every hub it used within this time of its latest contact.
const OWN_TOGETHER_MS: i64 = 24 * 60 * 60 * 1000;

/// The day both sides name their answers by: this clock, moved by the median of the hubs'
/// clock offsets. Use one day for all hubs of an account.
pub fn day(unix_ms: i64, mut clock_offsets_ms: Vec<i64>) -> u64 {
    clock_offsets_ms.sort_unstable();
    let skew = clock_offsets_ms.get(clock_offsets_ms.len() / 2).copied().unwrap_or(0);
    (unix_ms.saturating_add(skew).max(0) / DAY_MS) as u64
}

/// This installation as one device of the account: the same nonce on every hub, a higher
/// generation for every new session, both stored. Never log the nonce.
#[derive(Clone, Copy)]
pub struct Device<'a> {
    pub nonce: &'a [u8; 16],
    pub generation: NonZeroU64,
}

#[derive(Default)]
struct Seen {
    session: u64,
    /// grows with every loss: an answer asked for before it is dropped
    life: u64,
    routes: Observations<Receiver>,
    /// the last complete answer
    heard_ms: u64,
    /// the first complete answer since the connection was last lost
    first_ms: Option<u64>,
    /// how much of the devices' time to come back was left at that answer: all of it, less
    /// the time the hub said it had been listening for them already (`listening_ms`)
    wait_ms: u64,
    paused_until: u64,
    before: Before,
}

/// What a hub had said when the connection to it was last lost. Losing it tells nothing
/// about who is there.
#[derive(Default)]
struct Before {
    /// per owner, one entry per day that named the devices
    devices: BTreeMap<String, Vec<Named>>,
    browsers: BTreeMap<String, (u64, Vec<Entry>)>,
}

struct Named {
    epoch: u64,
    /// alias: when the hub last named it
    devices: BTreeMap<String, u64>,
    unsafe_live: bool,
    closed: BTreeSet<String>,
    closed_legacy: bool,
    heard_ms: u64,
}

/// What counts as being on a hub.
struct There {
    /// named by the hub's current answer
    live: BTreeSet<String>,
    /// only remembered. They may be somewhere else by now, so they add a copy here and never
    /// make another hub unnecessary.
    old: BTreeSet<String>,
    /// devices under another day's names, which nothing can be compared with
    unmatched: bool,
    unsafe_live: bool,
    /// the account's devices that aren't open here. They may have left this hub for good, so
    /// they too only add a copy.
    closed: BTreeSet<String>,
    /// some have no name here: an old app, or a device not seen since the hub was updated
    closed_legacy: bool,
}

impl Seen {
    /// Nobody is forgotten in the devices' time to come back, or in an answer never given.
    fn returning(&self, now_ms: u64) -> bool {
        self.first_ms.is_none_or(|t| now_ms < t.saturating_add(self.wait_ms))
    }

    fn keep_routes(&mut self, known: &Observations<Receiver>, now_ms: u64) {
        if !self.returning(now_ms) {
            self.before.devices.clear();
        }
        self.first_ms = None;
        let live = |at: u64| now_ms < at.saturating_add(REMEMBER_MS);
        self.before.devices.retain(|_, days| {
            days.iter_mut().for_each(|d| d.devices.retain(|_, at| live(*at)));
            days.retain(|d| live(d.heard_ms));
            !days.is_empty()
        });
        let Some((_, rows)) = known.rows() else { return };
        for (owner, r) in rows {
            let days = self.before.devices.entry(owner.clone()).or_default();
            let i = days.iter().position(|d| d.epoch == r.epoch()).unwrap_or_else(|| {
                days.push(Named { epoch: r.epoch(), devices: BTreeMap::new(), unsafe_live: false, closed: BTreeSet::new(), closed_legacy: false, heard_ms: 0 });
                days.len() - 1
            });
            let day = &mut days[i];
            day.heard_ms = self.heard_ms;
            day.unsafe_live = r.unsafe_live;
            day.closed = r.closed.iter().cloned().collect();
            day.closed_legacy = r.closed_legacy;
            day.devices.extend(r.devices.iter().map(|d| (d.clone(), self.heard_ms)));
        }
    }

    fn keep_browsers(&mut self, known: &Observations<Browser>) {
        if let Some((epoch, rows)) = known.rows() {
            self.before.browsers = rows.iter().map(|(o, b)| (o.clone(), (epoch, b.entries.clone()))).collect();
        }
    }

    fn there(&self, owner: &str, usable: bool, day: u64, now_ms: u64) -> Option<There> {
        let mut known = false;
        let (mut closed, mut closed_legacy) = (BTreeSet::new(), false);
        let (mut live, mut old, mut unsafe_live, mut elsewhen) = (BTreeSet::new(), BTreeSet::new(), false, 0);
        if let Some(r) = self.routes.get(owner, day, now_ms).filter(|_| usable) {
            known = true;
            unsafe_live = r.unsafe_live;
            live.extend(r.devices.iter().cloned());
            closed.extend(r.closed.iter().cloned());
            closed_legacy = r.closed_legacy;
        }
        let mut add = |epoch: u64, named: Vec<&String>, old_app: bool, shut: Vec<&String>, old_shut: bool| {
            known = true;
            unsafe_live |= old_app;
            closed_legacy |= old_shut;
            if epoch == day {
                old.extend(named.into_iter().filter(|d| !live.contains(*d)).cloned());
                closed.extend(shut.into_iter().cloned());
            } else {
                elsewhen = elsewhen.max(named.into_iter().chain(shut).collect::<BTreeSet<_>>().len());
            }
        };
        if let Some((_, rows)) = self.routes.rows() {
            // a row that ran out without a new answer is the last word, not an empty one
            if let Some(r) = rows.get(owner).filter(|_| now_ms < self.heard_ms.saturating_add(REMEMBER_MS)) {
                add(r.epoch(), r.devices.iter().collect(), r.unsafe_live, r.closed.iter().collect(), r.closed_legacy);
            }
        }
        if !usable || self.returning(now_ms) {
            for d in self.before.devices.get(owner).into_iter().flatten().filter(|d| now_ms < d.heard_ms.saturating_add(REMEMBER_MS)) {
                let named = d.devices.iter().filter(|(_, at)| now_ms < at.saturating_add(REMEMBER_MS)).map(|(a, _)| a).collect();
                add(d.epoch, named, d.unsafe_live, d.closed.iter().collect(), d.closed_legacy);
            }
        }
        // as many as before under today's names are the same ones
        closed.retain(|d| !live.contains(d) && !old.contains(d));
        let unmatched = elsewhen > live.len() + old.len() + closed.len();
        known.then_some(There { live, old, unmatched, unsafe_live, closed, closed_legacy })
    }
}

/// One entry of a hub's list of this account's own devices (`GET /api/devices`). Times are how
/// long ago, by that hub's clock.
#[derive(Clone, Copy)]
pub struct OwnDevice<'a> {
    /// `device_id`: the same on every hub
    pub id: &'a str,
    /// `last_seen`
    pub seen_ago_ms: u64,
    /// `signed_out_at`, when it is set
    pub signed_out_ago_ms: Option<u64>,
}

/// The same, on the app's monotonic clock (it may lie before that clock's start).
struct OwnSeen {
    id: String,
    seen: i64,
    signed_out: Option<i64>,
}

struct OwnList {
    heard: i64,
    devices: Vec<OwnSeen>,
}

/// The hubs of a message as they stand while it is planned.
struct Picked {
    /// hub, how many of the recipient's devices it reaches, whether it is owed
    legs: Vec<(Target, usize, bool)>,
    mode: Mode,
    complete: bool,
    names_closed: bool,
    covered: BTreeSet<String>,
    risk: Vec<Safety>,
}

impl Picked {
    fn has(&self, hub: &str) -> bool {
        self.legs.iter().any(|(t, ..)| t.hub == hub)
    }
    /// How many of our own devices (each: the hubs it is on) get the message.
    fn own(&self, own: &[BTreeSet<String>]) -> usize {
        own.iter().filter(|on| on.iter().any(|h| self.has(h))).count()
    }
}

/// What a plan starts from.
struct Base<'a> {
    selected: &'a [Target],
    mode: Mode,
    /// it reaches every device of the recipient that is known to be open
    complete: bool,
}

/// What one account sees of its contacts' devices, per hub. In memory only, except for
/// [`Book::people`]: never store, log or share it between accounts.
#[derive(Default)]
pub struct Book {
    seen: BTreeMap<String, Seen>,
    push: BTreeMap<String, Observations<Browser>>,
    own: BTreeMap<String, OwnList>,
}

/// One request's questions, to read its answer by.
pub struct Asked {
    hub: String,
    session: u64,
    life: u64,
    day: u64,
    at_ms: u64,
    want: bool,
    push: bool,
}

fn question(day: u64, rev: Option<&str>, next: Option<&str>) -> Value {
    let mut v = json!({"want": true, "epoch": day});
    match (next, rev) {
        (Some(n), _) => v["next"] = json!(n),
        (None, Some(r)) => v["rev"] = json!(r),
        _ => {}
    }
    v
}

impl Book {
    /// The members to add to one receive from `hub` (in a poll, under the account's slug).
    /// Only for a hub with `device_routes_v1`; `push` when it also has `push_ids_v1`. Add
    /// them to **every** receive: one without `receiver_dedup_v1` counts as an old client,
    /// and senders then use a single hub. A hub counts this device from its first finished
    /// receive, so don't let that one wait.
    ///
    /// `hub` is the hub's verified id, `session` a number that changes with every new
    /// connection, sign-in or token, `now_ms` a monotonic clock.
    pub fn ask(
        &mut self,
        hub: &str,
        session: u64,
        device: Device<'_>,
        push: bool,
        day: u64,
        now_ms: u64,
    ) -> (Map<String, Value>, Asked) {
        if self.seen.get(hub).is_some_and(|s| s.session != session) {
            self.lost(hub, now_ms);
        }
        let seen = self.seen.entry(hub.into()).or_default();
        let hints = self.push.entry(hub.into()).or_default();
        seen.session = session;
        let want = now_ms >= seen.paused_until;
        let mut routes = if want {
            question(day, seen.routes.revision(), seen.routes.continuation())
        } else {
            json!({})
        };
        routes["advertise"] = json!(URL_SAFE_NO_PAD.encode(device.nonce));
        routes["generation"] = json!(device.generation.to_string());
        let mut members = Map::new();
        members.insert("receiver_dedup_v1".into(), json!(true));
        members.insert("routes".into(), routes);
        let push = push && want;
        if push {
            members.insert("push_dedup".into(), question(day, hints.revision(), hints.continuation()));
        }
        (members, Asked { hub: hub.into(), session, life: seen.life, day, at_ms: now_ms, want, push })
    }

    /// Take the answer's `routes` and `push_dedup` (in a poll, the account's own part). A
    /// section the hub left out is asked again next time. True: the hub has more to say,
    /// so receive again without waiting.
    pub fn heard(&mut self, asked: &Asked, routes: Option<&Value>, push: Option<&Value>, now_ms: u64) -> bool {
        let Some(seen) = self.seen.get_mut(&asked.hub).filter(|s| s.session == asked.session && s.life == asked.life) else {
            return false;
        };
        let (mut failed, mut more) = (false, false);
        if let Some(v) = routes.filter(|_| asked.want) {
            match seen.routes.apply_or_yield(v, asked.day, asked.at_ms, now_ms) {
                Ok(()) if seen.routes.continuation().is_some() => more = true,
                Ok(()) => {
                    seen.heard_ms = now_ms;
                    if seen.first_ms.is_none() {
                        // A hub that has been listening for a while has heard from the devices
                        // that use it; one that doesn't say, or says it badly, started just now.
                        let listening = v.get("listening_ms").and_then(Value::as_u64).unwrap_or(0);
                        seen.first_ms = Some(now_ms);
                        seen.wait_ms = RETURN_MS.saturating_sub(listening);
                    }
                }
                // it said nothing usable, which forgets nobody
                Err(known) => {
                    failed = true;
                    seen.keep_routes(&known, now_ms);
                }
            }
        }
        if let (true, Some(v), Some(hints)) = (asked.push, push, self.push.get_mut(&asked.hub)) {
            match hints.apply_or_yield(v, asked.day, asked.at_ms, now_ms) {
                Ok(()) => more |= hints.continuation().is_some(),
                Err(known) => {
                    failed = true;
                    seen.keep_browsers(&known);
                }
            }
        }
        if failed {
            seen.paused_until = now_ms.saturating_add(PAUSE_MS);
        }
        more && !failed
    }

    /// The connection to this hub ended, or a request to it failed: call this even when the
    /// session number stays the same. Who was there is remembered for 30 days, and beyond
    /// the hub's first answers after it is back.
    pub fn lost(&mut self, hub: &str, now_ms: u64) {
        let Some(seen) = self.seen.get_mut(hub) else { return };
        let known = std::mem::take(&mut seen.routes);
        seen.keep_routes(&known, now_ms);
        if let Some(hints) = self.push.get_mut(hub) {
            seen.keep_browsers(&std::mem::take(hints));
        }
        seen.life += 1;
        seen.paused_until = 0;
    }

    /// Everyone who counts as being on `hub`: their owner, and whether an old app is among
    /// their devices that are open. This account is in the list as well; keep it too. Only this
    /// may be stored, after each answer and in place of the hub's last list, never a device's
    /// name. Call [`Self::restore`] first after a restart, or the stored list is lost.
    pub fn people(&self, hub: &str, day: u64, now_ms: u64) -> Vec<(String, bool)> {
        let Some(seen) = self.seen.get(hub) else { return Vec::new() };
        let mut owners: BTreeSet<&String> = seen.before.devices.keys().collect();
        owners.extend(seen.routes.rows().into_iter().flat_map(|(_, rows)| rows.keys()));
        let on = |o: &String| {
            let t = seen.there(o, true, day, now_ms)?;
            let any = t.unmatched || t.unsafe_live || t.closed_legacy || !(t.live.is_empty() && t.old.is_empty() && t.closed.is_empty());
            any.then(|| (o.clone(), t.unsafe_live))
        };
        owners.into_iter().filter_map(on).collect()
    }

    /// One entry of [`Self::people`] from before a restart, before the first [`Self::ask`]. Their
    /// devices have no names any more, so this hub gets a copy of every message to them, until
    /// it has answered and its devices had time to come back. Leave out what is older than 30
    /// days, and an entry of another hub that now has this address.
    pub fn restore(&mut self, hub: &str, owner: &str, old_app: bool, now_ms: u64) {
        let days = self.seen.entry(hub.into()).or_default().before.devices.entry(owner.into()).or_default();
        // no day has this number
        days.retain(|d| d.epoch != 0);
        days.push(Named { epoch: 0, devices: BTreeMap::new(), unsafe_live: old_app, closed: BTreeSet::new(), closed_legacy: true, heard_ms: now_ms });
    }

    /// The hub was removed or lost the feature: nothing is owed to it any more.
    pub fn forget(&mut self, hub: &str) {
        self.seen.remove(hub);
        self.push.remove(hub);
        self.own.remove(hub);
    }

    /// The account's own devices as `hub` lists them (`GET /api/devices`), in place of its last
    /// list; `this` is the device that sends, which has every message it sends. Any hub can say
    /// this, also one without multi-hub delivery; give an empty list for one that has no such
    /// route. Read it when the hub connects and every few minutes, never for a message:
    /// while a hub that is there has no list, or one older than an hour, [`Self::choose`] leaves
    /// our own devices out. A list may be stored and given again after a restart, with its age.
    pub fn own_devices(&mut self, hub: &str, this: &str, list: &[OwnDevice<'_>], heard_ago_ms: u64, now_ms: u64) {
        let at = |ago: u64| (now_ms as i64).saturating_sub(heard_ago_ms as i64).saturating_sub(i64::try_from(ago).unwrap_or(i64::MAX));
        let devices = list
            .iter()
            .filter(|d| d.id != this)
            .map(|d| OwnSeen { id: d.id.into(), seen: at(d.seen_ago_ms), signed_out: d.signed_out_ago_ms.map(at) })
            .collect();
        self.own.insert(hub.into(), OwnList { heard: at(0), devices });
    }

    /// For each of our other devices of the last 30 days that one of `ways` reaches: the hubs it
    /// is on. Empty when a hub that is there hasn't said lately.
    fn own(&self, ways: &[Way<'_>], now_ms: u64) -> Vec<BTreeSet<String>> {
        let now = now_ms as i64;
        let fresh = |w: &Way<'_>| self.own.get(w.hub).is_some_and(|l| now < l.heard.saturating_add(OWN_LIST_MS as i64));
        if !ways.iter().filter(|w| w.usable).all(fresh) {
            return Vec::new();
        }
        let mut devices: BTreeMap<&str, Vec<(&String, i64)>> = BTreeMap::new();
        let mut signed_out: BTreeMap<&str, i64> = BTreeMap::new();
        for (hub, list) in &self.own {
            for d in &list.devices {
                let on = devices.entry(&d.id).or_default();
                match d.signed_out {
                    None => on.push((hub, d.seen)),
                    // whatever it still asked there afterwards
                    Some(at) => {
                        let last = signed_out.entry(&d.id).or_insert(at);
                        *last = at.max(*last);
                    }
                }
            }
        }
        let on = |(id, mut seen): (&str, Vec<(&String, i64)>)| {
            // signed out on one hub and not back since on another: it is gone, also where a hub
            // couldn't be told
            if let Some(out) = signed_out.get(id) {
                seen.retain(|(_, at)| at > out);
            }
            let last = seen.iter().map(|(_, at)| *at).max().filter(|at| now < at.saturating_add(REMEMBER_MS as i64))?;
            let hubs: BTreeSet<String> = seen.into_iter().filter(|(_, at)| *at >= last - OWN_TOGETHER_MS).map(|(h, _)| h.clone()).collect();
            ways.iter().any(|w| hubs.contains(w.hub)).then_some(hubs)
        };
        devices.into_iter().filter_map(on).collect()
    }

    /// One of our own devices doesn't get a message that goes to `hubs`, though another of
    /// `ways` reaches it. Ask once it is decided, whatever decided it.
    pub fn misses_own(&self, ways: &[Way<'_>], hubs: &[&str], now_ms: u64) -> bool {
        self.own(ways, now_ms).iter().any(|on| !hubs.iter().any(|h| on.contains(*h)))
    }

    /// The browsers a copy alerts, worked out just before each time its hub is asked to take
    /// it: selectors last only minutes, and the hub reads them only when it takes the message.
    /// `others`: the hubs that were in the plan before this one, so each browser has one hub.
    /// `None`: not known; keep what the leg has.
    pub fn late_push(&self, hub: &str, others: &[&str], from_owner: &str, to_owner: &str, day: u64, now_ms: u64) -> Option<Selectors> {
        let mine = |owner: &str| {
            let here = self.push.get(hub)?.get(owner, day, now_ms)?;
            let mut elsewhere = BTreeSet::new();
            for other in others {
                elsewhere.extend(self.browsers(other, owner, day, now_ms)?.iter().map(|e| &e.group));
            }
            Some(here.entries.iter().filter(|e| !elsewhere.contains(&e.group)).map(|e| e.selector.clone()).collect())
        };
        Some(Selectors { to: mine(to_owner)?, from: mine(from_owner)? })
    }

    /// The browsers this hub knows, or last said it knew.
    fn browsers(&self, hub: &str, owner: &str, day: u64, now_ms: u64) -> Option<&[Entry]> {
        let hints = self.push.get(hub);
        if let Some(b) = hints.and_then(|h| h.get(owner, day, now_ms)) {
            return Some(&b.entries);
        }
        if let Some((epoch, rows)) = hints.and_then(Observations::rows) {
            // ran out without a new answer
            return rows.get(owner).filter(|_| epoch == day).map(|b| b.entries.as_slice());
        }
        let (epoch, entries) = self.seen.get(hub)?.before.browsers.get(owner)?;
        (*epoch == day).then_some(entries)
    }

    /// Each browser to the first of these hubs that knows it. False: one of them doesn't say
    /// which browsers it knows.
    fn alerts(&self, hubs: &[&Target], from: &str, to: &str, day: u64, now_ms: u64) -> (Vec<Selectors>, bool) {
        let mut claimed = [BTreeSet::new(), BTreeSet::new()];
        let mut complete = true;
        let legs = hubs.iter().map(|t| {
            let mut take = |role: usize, owner: &str| {
                let known = self.browsers(&t.hub, owner, day, now_ms);
                complete &= known.is_some();
                known.into_iter().flatten().filter(|e| claimed[role].insert(&e.group)).map(|e| e.selector.clone()).collect()
            };
            Selectors { to: take(0, to), from: take(1, from) }
        });
        let legs = legs.collect();
        (legs, complete)
    }

    /// Choose the hubs of one message from `ways`, in the app's usual order. `size` is the
    /// text and the files together, in bytes; a hub that takes less is left out, and the
    /// devices only it reaches make the choice incomplete. Several are
    /// chosen only when all name the same recipient and everyone there shows a message once.
    /// Each browser gets its alert from one of them; a hub that hasn't said which browsers it
    /// knows gives none, and comes after those that have.
    ///
    /// A device that only a hub that is down reached is owed a copy there ([`Leg::owed`]),
    /// as long as a usable hub can take the message now.
    ///
    /// A device that isn't open on any chosen hub gets a copy on every hub that names it as
    /// closed: nobody can say through which it will be back. Those hubs come after the others
    /// and count no device in [`Leg::reaches`]. An old app that is closed may then show the
    /// message twice, which is better than another device missing it. A hub that can't name a
    /// closed device always gets a copy.
    ///
    /// Our own other devices ([`Self::own_devices`]) count after the recipient's: of the choices
    /// that reach the recipient as well as before, the one that reaches the most of them, then
    /// the one with the fewest hubs. With a `priority` they change nothing;
    /// [`Self::misses_own`] says whether one is left out.
    pub fn choose(
        &self,
        ways: &[Way<'_>],
        size: u64,
        priority: Option<&str>,
        from_owner: &str,
        day: u64,
        now_ms: u64,
    ) -> Choice {
        // Their app chose that hub for its own devices, and it can't tell us which are there.
        let back = |w: &&Way<'_>| w.usable && w.to_owner.is_none() && w.wrote_here && w.online == Online::Some && size <= w.limit.unwrap_or(OLD_LIMIT);
        if let Some(w) = ways.iter().find(back).filter(|_| priority.is_none()) {
            return Choice::One { hub: w.hub.into(), endpoint: w.endpoint.into(), complete: true, open: None };
        }
        let own = if priority.is_none() { self.own(ways, now_ms) } else { Vec::new() };
        self.choose_for(ways, size, priority, from_owner, &own, day, now_ms)
    }

    #[allow(clippy::too_many_arguments)]
    fn choose_for(
        &self,
        ways: &[Way<'_>],
        size: u64,
        priority: Option<&str>,
        from_owner: &str,
        own: &[BTreeSet<String>],
        day: u64,
        now_ms: u64,
    ) -> Choice {
        let mut to: Option<&str> = None;
        let mut taken = BTreeSet::new();
        let mut routes = Vec::new();
        // The hubs that are there decide who the contact is.
        for (i, w) in ways.iter().enumerate().filter(|(_, w)| w.usable) {
            // Two addresses of one hub are one way.
            if !taken.insert(w.hub) {
                continue;
            }
            let mut safety = Safety::default();
            let mut snapshot = None;
            if let Some(owner) = w.to_owner {
                // The contact is somebody else on one of the hubs: combine nothing.
                if *to.get_or_insert(owner) != owner {
                    return Choice::Usual;
                }
                if self.seen.contains_key(w.hub) {
                    let there = self.there(w, owner, day, now_ms);
                    safety = self.safety(w, there.as_ref(), from_owner, day, now_ms);
                    let answered = self.seen.get(w.hub).is_some_and(|s| s.routes.get(owner, day, now_ms).is_some());
                    snapshot = there.filter(|_| answered).map(|t| Snapshot { devices: t.live.into_iter().collect(), epoch: day, expires_ms: u64::MAX });
                }
            }
            routes.push(Route {
                hub: w.hub.into(),
                endpoint: w.endpoint.into(),
                rank: Rank { quoted: w.quoted, recent: w.recent, automatic: i as u32 },
                eligible: size <= w.limit.unwrap_or(OLD_LIMIT),
                safety,
                snapshot,
            });
        }
        if to.is_none() && own.is_empty() {
            return Choice::Usual;
        }
        let ready = |routes: &[Route]| match Planner::new(routes, priority, day, now_ms).step(50_000) {
            Progress::Ready(plan) if !plan.selected.is_empty() => Some(plan),
            // Far more hubs than anyone has, or none that can carry it.
            _ => None,
        };
        let Some(plan) = ready(&routes) else { return Choice::Usual };
        let whole = BTreeSet::new();
        let extend = |base: Base<'_>, routes: &[Route], whole: &BTreeSet<&str>, own: &[BTreeSet<String>]| {
            self.extend(base, routes, whole, ways, to, size, from_owner, own, day, now_ms)
        };
        let base = || Base { selected: &plan.selected, mode: plan.mode, complete: plan.uncovered.is_empty() && plan.mode != Mode::Limited };
        let mut best = extend(base(), &routes, &whole, &[]);
        // Nobody is known to be anywhere: the app's usual hub takes it, whatever the plan says.
        let mut usual = to.is_none() || best.legs.len() == 1 && best.mode == Mode::Store && !best.names_closed;
        if !own.is_empty() {
            let first = routes.first().filter(|r| usual && r.eligible).map(|r| [Target { hub: r.hub.clone(), endpoint: r.endpoint.clone() }]);
            usual = first.is_some();
            let start = match &first {
                Some(first) => Base { selected: first, mode: Mode::Store, complete: true },
                None => base(),
            };
            best = extend(start, &routes, &whole, own);
            let before = best.legs.clone();
            best = self.with_own(best, routes, ways, to, own, day, now_ms, &ready, &extend);
            usual &= best.legs == before && before.len() == 1;
        }
        if usual {
            return Choice::Usual;
        }
        let Picked { mut legs, mode, complete, names_closed, covered, risk } = best;
        if let ([(only, reaches, _)], true) = (legs.as_slice(), mode != Mode::Store || names_closed || !own.is_empty()) {
            // Another hub could take over: everyone shows it once, and names a device this one reaches.
            let other = |w: &Way<'_>| {
                w.hub != only.hub
                    && to.is_some_and(|to| {
                        w.to_owner == Some(to)
                            && size <= w.limit.unwrap_or(OLD_LIMIT)
                            && self.there(w, to, day, now_ms).is_some_and(|t| {
                                t.live.iter().chain(&t.old).any(|d| covered.contains(d))
                                    && risk.iter().all(|r| !twice(r, &self.safety(w, Some(&t), from_owner, day, now_ms)))
                            })
                    })
            };
            let open = to.filter(|_| mode == Mode::Cover && ways.iter().any(other)).and_then(|to| {
                let (push, known) = self.alerts(&[only], from_owner, to, day, now_ms);
                known.then(|| Leg {
                    hub: only.hub.clone(),
                    endpoint: only.endpoint.clone(),
                    from_owner: from_owner.into(),
                    to_owner: to.into(),
                    reaches: *reaches,
                    push: push.into_iter().next().unwrap_or_default(),
                    owed: false,
                })
            });
            return Choice::One { hub: only.hub.clone(), endpoint: only.endpoint.clone(), complete, open };
        }
        let Some(to) = to.filter(|_| legs.len() > 1) else { return Choice::Usual };
        // A hub that hasn't said which browsers it knows alerts none of them: a missed alert is
        // better than a missed message. It comes after those that have, so that a browser one
        // of them alerts isn't given to it as well when it says so later (`late_push`).
        let quiet = |t: &Target| [to, from_owner].iter().any(|o| self.browsers(&t.hub, o, day, now_ms).is_none());
        legs.sort_by_key(|(t, _, owed)| (*owed, quiet(t)));
        let hubs: Vec<_> = legs.iter().map(|(t, ..)| t).collect();
        let (push, _) = self.alerts(&hubs, from_owner, to, day, now_ms);
        let leg = |((t, reaches, owed), push): ((Target, usize, bool), Selectors)| Leg {
            hub: t.hub,
            endpoint: t.endpoint,
            from_owner: from_owner.into(),
            to_owner: to.into(),
            reaches,
            push,
            owed,
        };
        Choice::Several { complete, legs: legs.into_iter().zip(push).map(leg).collect() }
    }

    /// The hubs a plan starts from, and those that owe or keep a copy for a device they miss.
    #[allow(clippy::too_many_arguments)]
    fn extend(
        &self,
        base: Base<'_>,
        routes: &[Route],
        whole: &BTreeSet<&str>,
        ways: &[Way<'_>],
        to: Option<&str>,
        size: u64,
        from_owner: &str,
        own: &[BTreeSet<String>],
        day: u64,
        now_ms: u64,
    ) -> Picked {
        let devices = |hub: &str| routes.iter().find(|r| r.hub == hub).and_then(|r| r.snapshot.as_ref()).map_or(0, |s| s.devices.len());
        let mut p = Picked {
            legs: base.selected.iter().map(|t| (t.clone(), devices(&t.hub), false)).collect(),
            mode: base.mode,
            complete: base.complete,
            names_closed: false,
            covered: BTreeSet::new(),
            risk: Vec::new(),
        };
        for r in routes.iter().filter(|r| base.selected.iter().any(|t| t.hub == r.hub)) {
            p.covered.extend(r.snapshot.iter().flat_map(|s| s.devices.iter().cloned()));
            p.risk.push(r.safety);
            if let Some(t) = to.and_then(|to| ways.iter().find(|w| w.hub == r.hub).and_then(|w| self.there(w, to, day, now_ms))) {
                p.names_closed |= t.closed_legacy || !t.closed.is_empty();
            }
        }
        // the recipient's one device is on this hub: none is missed elsewhere
        let all = base.selected.iter().any(|t| whole.contains(t.hub.as_str()));
        // First who else is remembered to have a device of the recipient that no chosen hub names
        // now, then who reaches one of ours: never at the cost of theirs. Each time the hubs that
        // are there come before those that are down.
        for for_us in [false, true] {
            let mut taken = BTreeSet::new();
            for w in [true, false].into_iter().flat_map(|usable| ways.iter().filter(move |w| w.usable == usable)) {
                // two addresses of one hub are one way, the one that is there
                if !taken.insert(w.hub) || p.has(w.hub) || to.is_none() || w.to_owner != to {
                    continue;
                }
                let there = to.and_then(|to| self.there(w, to, day, now_ms));
                let missed = |devices: &BTreeSet<String>| devices.iter().any(|d| !p.covered.contains(d));
                let needed = if for_us {
                    own.iter().any(|on| on.contains(w.hub) && !on.iter().any(|h| p.has(h)))
                } else {
                    !all && there.as_ref().is_some_and(|t| t.unmatched || missed(&t.old) || missed(&t.closed) || t.closed_legacy)
                };
                if !needed {
                    continue;
                }
                let s = self.safety(w, there.as_ref(), from_owner, day, now_ms);
                if p.risk.iter().any(|r| twice(r, &s)) || size > w.limit.unwrap_or(OLD_LIMIT) {
                    p.complete &= for_us;
                    continue;
                }
                p.risk.push(s);
                let reaches = there.map_or(0, |t| t.live.len() + t.old.len());
                p.legs.push((Target { hub: w.hub.into(), endpoint: w.endpoint.into() }, reaches, !w.usable));
            }
        }
        p
    }

    /// The choice that also reaches the most of our own devices, `today` being the one without
    /// them. It never reaches less of the recipient.
    #[allow(clippy::too_many_arguments)]
    fn with_own(
        &self,
        today: Picked,
        mut routes: Vec<Route>,
        ways: &[Way<'_>],
        to: Option<&str>,
        own: &[BTreeSet<String>],
        day: u64,
        now_ms: u64,
        ready: &dyn Fn(&[Route]) -> Option<crate::Plan>,
        extend: &dyn Fn(Base<'_>, &[Route], &BTreeSet<&str>, &[BTreeSet<String>]) -> Picked,
    ) -> Picked {
        let way = |hub: &str| ways.iter().find(|w| w.usable && w.hub == hub);
        let mut names: BTreeSet<String> = routes.iter().flat_map(|r| r.snapshot.iter().flat_map(|s| s.devices.iter().cloned())).collect();
        // An organization is one device. A hub that names none, but shows it online, has it.
        let mut whole = BTreeSet::new();
        if names.len() < 2 {
            for w in ways.iter().filter(|w| w.usable && w.to_owner.is_none() && w.online == Online::All) {
                whole.insert(w.hub);
            }
            if !whole.is_empty() && names.is_empty() {
                names.insert("\0".into());
            }
            for r in routes.iter_mut().filter(|r| whole.contains(r.hub.as_str())) {
                r.snapshot = Some(Snapshot { devices: names.iter().cloned().collect(), epoch: day, expires_ms: u64::MAX });
            }
        }
        let old_app = |hub: &str| to.is_some_and(|to| way(hub).and_then(|w| self.there(w, to, day, now_ms)).is_some_and(|t| t.unsafe_live));
        // Nobody can be named: then only a hub that shows the recipient online, if any does.
        let online = |hub: &str| old_app(hub) || way(hub).is_some_and(|w| w.online != Online::No);
        let somewhere = names.is_empty() && routes.iter().any(|r| r.eligible && online(&r.hub));
        for r in &mut routes {
            r.eligible &= !somewhere || online(&r.hub);
        }
        let mut found = vec![];
        // the fewest hubs that reach both, if there are any
        let mut both = routes.clone();
        for r in &mut both {
            let ours: Vec<String> = own.iter().enumerate().filter(|(_, on)| on.contains(&r.hub)).map(|(i, _)| format!("\0{i}")).collect();
            if !ours.is_empty() {
                r.snapshot.get_or_insert_with(|| Snapshot { devices: Vec::new(), epoch: day, expires_ms: u64::MAX }).devices.extend(ours);
            }
        }
        let reached = |hubs: &[Target]| -> BTreeSet<&String> {
            let on = routes.iter().filter(|r| hubs.iter().any(|t| t.hub == r.hub));
            on.flat_map(|r| r.snapshot.iter().flat_map(|s| s.devices.iter())).collect()
        };
        let mut attempt = |hubs: &[Target]| {
            let devices = reached(hubs);
            let complete = devices.len() == names.len();
            let mode = if devices.is_empty() { Mode::Store } else { Mode::Cover };
            let p = extend(Base { selected: hubs, mode, complete }, &routes, &whole, own);
            let all = hubs.iter().any(|t| whole.contains(t.hub.as_str()));
            // each hub of today's choice is in this one too, or adds nobody to it
            let spared = |hub: &str| {
                let Some(t) = to.and_then(|to| ways.iter().find(|w| w.hub == hub).and_then(|w| self.there(w, to, day, now_ms))) else { return true };
                let theirs = t.live.iter().chain(t.old.iter()).chain(t.closed.iter());
                !t.unsafe_live && (all || !t.unmatched && !t.closed_legacy && theirs.into_iter().all(|d| p.covered.contains(d)))
            };
            let no_less = p.complete >= today.complete && today.legs.iter().all(|(t, ..)| p.has(&t.hub) || spared(&t.hub));
            if no_less {
                found.push(p);
            }
        };
        if let Some(plan) = ready(&both).filter(|p| p.mode == Mode::Cover) {
            attempt(&plan.selected);
        }
        for r in routes.iter().filter(|r| r.eligible) {
            attempt(&[Target { hub: r.hub.clone(), endpoint: r.endpoint.clone() }]);
        }
        let worth = |p: &Picked| (p.complete, p.own(own), std::cmp::Reverse(p.legs.len()));
        // on a tie the first: as today, then the plan
        found.into_iter().fold(today, |best, p| if worth(&p) > worth(&best) { p } else { best })
    }

    /// The hubs to add to a message whose hubs, `tried`, gave no clear answer: the smallest set
    /// of the others that reaches the recipient. `ways` as for [`Self::choose`], the tried ones
    /// too. Empty: none can, or somebody could see the message twice; it waits.
    ///
    /// Add them only while the message isn't settled, in one step with that check, and store
    /// them before sending. The tried hubs keep their copies, and the browsers they were given.
    #[allow(clippy::too_many_arguments)]
    pub fn stand_in(
        &self,
        ways: &[Way<'_>],
        size: u64,
        tried: &[&str],
        priority: Option<&str>,
        from_owner: &str,
        to_owner: &str,
        day: u64,
        now_ms: u64,
    ) -> Vec<Leg> {
        let left: Vec<Way<'_>> = ways.iter().filter(|w| !tried.contains(&w.hub) && w.to_owner == Some(to_owner)).copied().collect();
        // our own devices have their copy on the tried hubs, sooner or later
        let mut legs = match self.choose_for(&left, size, priority, from_owner, &[], day, now_ms) {
            Choice::Usual => return Vec::new(),
            Choice::One { hub, endpoint, open, .. } => vec![open.unwrap_or_else(|| Leg {
                reaches: 0,
                hub,
                endpoint,
                from_owner: from_owner.into(),
                to_owner: to_owner.into(),
                push: Selectors::default(),
                owed: false,
            })],
            Choice::Several { legs, .. } => legs,
        };
        let risk = |hub: &str| {
            let w = ways.iter().find(|w| w.hub == hub && w.to_owner == Some(to_owner))?;
            Some(self.safety(w, self.there(w, to_owner, day, now_ms).as_ref(), from_owner, day, now_ms))
        };
        let safe = |t: &str, l: &Leg| risk(t).zip(risk(&l.hub)).is_some_and(|(t, l)| !twice(&t, &l));
        if !tried.iter().all(|t| legs.iter().all(|l| safe(t, l))) {
            return Vec::new();
        }
        for i in 0..legs.len() {
            let before: Vec<&str> = tried.iter().copied().chain(legs[..i].iter().map(|l| l.hub.as_str())).collect();
            // not known who alerts whom: rather no alert than two
            let push = self.late_push(&legs[i].hub, &before, from_owner, to_owner, day, now_ms).unwrap_or_default();
            legs[i].push = push;
        }
        legs
    }

    fn there(&self, w: &Way<'_>, owner: &str, day: u64, now_ms: u64) -> Option<There> {
        self.seen.get(w.hub)?.there(owner, w.usable, day, now_ms)
    }

    fn safety(&self, w: &Way<'_>, there: Option<&There>, from_owner: &str, day: u64, now_ms: u64) -> Safety {
        Safety {
            single_only: false,
            unsafe_to: there.is_none_or(|t| t.unsafe_live),
            unsafe_from: self.there(w, from_owner, day, now_ms).is_none_or(|t| t.unsafe_live),
        }
    }
}

/// Copies through both hubs could show the message twice to somebody.
fn twice(a: &Safety, b: &Safety) -> bool {
    a.single_only || b.single_only || a.unsafe_to && b.unsafe_to || a.unsafe_from && b.unsafe_from
}

/// Whether a hub's list of addresses shows the contact online there. It names no devices, so
/// it only counts on a hub that can't name them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Online {
    #[default]
    No,
    /// With at least one device.
    Some,
    /// It is an organization, whose one device that is.
    All,
}

/// One hub this message may take: allowed to carry it, and (for a thread or a
/// forward) actually holding what it refers to.
#[derive(Clone, Copy)]
pub struct Way<'a> {
    /// The hub's verified id; the address on a hub without one.
    pub hub: &'a str,
    pub endpoint: &'a str,
    /// Connected now. Pass a hub that is down too, when the message could go there: devices
    /// only it reaches are owed a copy.
    pub usable: bool,
    /// The message this one quotes came through this hub.
    pub quoted: bool,
    /// The contact's latest message in this conversation came through this hub.
    pub recent: bool,
    /// The same, but only for a message the contact wrote, never for one of ours.
    pub wrote_here: bool,
    pub online: Online,
    /// The recipient's `picture_owner` there, when the hub takes copies
    /// (`message_copies_v1` and `push_ids_v1`) and its key is trusted. `None`: this hub can
    /// only carry the message alone.
    pub to_owner: Option<&'a str>,
    /// `max_message_bytes` of the hub's health answer. 0 for a hub that has just said its
    /// disk is full.
    pub limit: Option<u64>,
}

pub enum Choice {
    /// Nothing is known that changes how this message goes today.
    Usual,
    /// Send through this hub alone, as an ordinary message. `complete: false`: some device
    /// is out of its reach, because the message can't safely go to several or is too big for
    /// the hub that device is on.
    ///
    /// `open`: send this copy instead, with [`OPEN_LEGS`] as its number of legs, when the
    /// message shouldn't wait for this hub if it gives no clear answer ([`Book::stand_in`]).
    /// Settle it like any other once the hub has it.
    One { hub: String, endpoint: String, complete: bool, open: Option<Leg> },
    /// Send a copy through each, in this order. Store all of them before sending any.
    /// `complete` as above.
    Several { legs: Vec<Leg>, complete: bool },
}

/// The number of legs a message through one hub gives, so that its plan stays open: that hub
/// and room for another. Hubs added later give the number so far, at least this many.
pub const OPEN_LEGS: usize = 2;

/// One hub's part of a message that goes to several.
#[derive(Clone)]
pub struct Leg {
    pub hub: String,
    pub endpoint: String,
    pub from_owner: String,
    pub to_owner: String,
    /// How many of the recipient's devices this hub reaches. Upload large files to the hub
    /// that reaches the most first.
    pub reaches: usize,
    /// The browsers this hub alerts. Worked out again at each attempt ([`Book::late_push`]).
    pub push: Selectors,
    /// The hub is down: send this copy when it is back. The message is sent without it.
    pub owed: bool,
}

impl Leg {
    /// The `copy` member for this hub. `digest` is [`crate::wire::Content::digest`], once
    /// for the message; `conversation` as there; `legs` all hubs so far, the same number on a retry.
    pub fn copy(&self, conversation: &str, digest: &str, generation: NonZeroU64, legs: usize) -> Value {
        json!({
            "v": 1,
            "from_owner": self.from_owner,
            "to_owner": self.to_owner,
            "conversation": conversation,
            "content_digest": digest,
            "generation": generation.to_string(),
            "intended_legs": legs,
            "push_selectors": self.push,
        })
    }
}

/// How one hub's leg stands.
pub enum Outcome<'a> {
    /// Not sent, or sent without a certain answer: ask that hub again with the same id.
    Open,
    /// The hub's own fact, `route_facts.facts[..]` of its answer.
    Accepted(&'a Value),
    /// The hub said no. Never use this for a timeout.
    Refused,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BadFacts {
    /// A fact without its hub, or two that differ from one hub.
    Conflict,
}

/// What every hub that has the message should be told now
/// (`POST /api/messages/{id}/routes`), or `None` while no hub has it. `settled` is true
/// once no leg is open. Then this id must never be sent again, so store that first.
pub fn manifest(generation: NonZeroU64, legs: &[Outcome<'_>]) -> Result<Option<Value>, BadFacts> {
    let mut facts = BTreeMap::new();
    for l in legs {
        if let Outcome::Accepted(f) = l {
            let hub = f["hub_id"].as_str().ok_or(BadFacts::Conflict)?;
            if facts.insert(hub, *f).is_some_and(|old| old != *f) {
                return Err(BadFacts::Conflict);
            }
        }
    }
    if facts.is_empty() {
        return Ok(None);
    }
    let settled = !legs.iter().any(|l| matches!(l, Outcome::Open));
    let facts: Vec<_> = facts.into_values().collect();
    Ok(Some(json!({"generation": generation.to_string(), "settled": settled, "facts": facts})))
}

//! What every sending app needs around the planner: ask each hub who can be reached there,
//! choose the hubs of one message, word each hub's copy, and say when the list of holders
//! is final. No clock, database or network: the app gives the time, keeps the legs it owes
//! (before it sends any), and retries.
//!
//! ```text
//! each receive:  book.ask(..) -> members of the request;  book.heard(..) <- its answer
//! each message:  book.choose(..) -> Choice;  Leg::copy(..) -> the request's `copy` member
//! each outcome:  manifest(..) -> the body for POST /api/messages/{id}/routes
//! ```
use crate::observations::{assign_browser_push, Browser, Observations, Receiver, Selectors};
use crate::{Mode, Planner, Progress, Rank, Route, Safety};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

const DAY_MS: i64 = 86_400_000;
/// A hub whose answer couldn't be used (clocks around midnight) is asked again after this.
const PAUSE_MS: u64 = 60_000;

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
    routes: Observations<Receiver>,
    paused_until: u64,
}

/// What one account sees of its contacts' devices, per hub. In memory only: never store,
/// log or share it between accounts.
#[derive(Default)]
pub struct Book {
    seen: BTreeMap<String, Seen>,
    push: BTreeMap<String, Observations<Browser>>,
}

/// One request's questions, to read its answer by.
pub struct Asked {
    hub: String,
    session: u64,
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
        let seen = self.seen.entry(hub.into()).or_default();
        let hints = self.push.entry(hub.into()).or_default();
        if seen.session != session {
            *seen = Seen { session, ..Default::default() };
            hints.invalidate();
        }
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
        (members, Asked { hub: hub.into(), session, day, at_ms: now_ms, want, push })
    }

    /// Take the answer's `routes` and `push_dedup` (in a poll, the account's own part). A
    /// section the hub left out is asked again next time. True: the hub has more to say,
    /// so receive again without waiting.
    pub fn heard(&mut self, asked: &Asked, routes: Option<&Value>, push: Option<&Value>, now_ms: u64) -> bool {
        let Some(seen) = self.seen.get_mut(&asked.hub).filter(|s| s.session == asked.session) else {
            return false;
        };
        let (mut failed, mut more) = (false, false);
        if let Some(v) = routes.filter(|_| asked.want) {
            failed |= seen.routes.apply(v, asked.day, asked.at_ms, now_ms).is_err();
            more |= seen.routes.continuation().is_some();
        }
        if let (true, Some(v), Some(hints)) = (asked.push, push, self.push.get_mut(&asked.hub)) {
            failed |= hints.apply(v, asked.day, asked.at_ms, now_ms).is_err();
            more |= hints.continuation().is_some();
        }
        if failed {
            seen.paused_until = now_ms.saturating_add(PAUSE_MS);
        }
        more && !failed
    }

    /// The connection ended, the hub was removed or lost the feature.
    pub fn forget(&mut self, hub: &str) {
        self.seen.remove(hub);
        self.push.remove(hub);
    }

    /// Choose the hubs of one message from `ways`, in the app's usual order. Several are
    /// chosen only when all name the same recipient, everyone there shows a message once,
    /// and each browser gets its alert from exactly one of them.
    pub fn choose(
        &self,
        ways: &[Way<'_>],
        priority: Option<&str>,
        from_owner: &str,
        day: u64,
        now_ms: u64,
    ) -> Choice {
        let mut to: Option<&str> = None;
        let mut taken = BTreeSet::new();
        let mut routes = Vec::new();
        for (i, w) in ways.iter().enumerate() {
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
                if let Some(seen) = self.seen.get(w.hub) {
                    let there = seen.routes.get(owner, day, now_ms);
                    let mine = seen.routes.get(from_owner, day, now_ms);
                    snapshot = there.map(Receiver::snapshot);
                    safety = Safety {
                        single_only: false,
                        unsafe_to: there.is_none_or(|r| r.unsafe_live),
                        unsafe_from: mine.is_none_or(|r| r.unsafe_live),
                    };
                }
            }
            routes.push(Route {
                hub: w.hub.into(),
                endpoint: w.endpoint.into(),
                rank: Rank { quoted: w.quoted, recent: w.recent, automatic: i as u32 },
                eligible: true,
                safety,
                snapshot,
            });
        }
        let Some(to) = to else { return Choice::Usual };
        let Progress::Ready(plan) = Planner::new(&routes, priority, day, now_ms).step(50_000) else {
            // Far more hubs than anyone has.
            return Choice::Usual;
        };
        match (plan.mode, plan.selected.as_slice()) {
            (Mode::Cover, [only]) => Choice::One { hub: only.hub.clone(), endpoint: only.endpoint.clone(), complete: true },
            (Mode::Limited, [only]) => Choice::One { hub: only.hub.clone(), endpoint: only.endpoint.clone(), complete: false },
            (Mode::Cover, several) => {
                // Unless every browser is known, one could be left without its alert.
                let Some(mut push) = assign_browser_push(&plan, &self.push, from_owner, to, day, now_ms)
                    .filter(|a| a.complete)
                    .map(|a| a.legs)
                else {
                    return Choice::Usual;
                };
                Choice::Several(
                    several
                        .iter()
                        .map(|t| Leg {
                            hub: t.hub.clone(),
                            endpoint: t.endpoint.clone(),
                            from_owner: from_owner.into(),
                            to_owner: to.into(),
                            push: push.remove(&t.hub).unwrap_or_default(),
                        })
                        .collect(),
                )
            }
            _ => Choice::Usual,
        }
    }
}

/// One hub this message may take: connected, allowed to carry it, and (for a thread or a
/// forward) actually holding what it refers to.
pub struct Way<'a> {
    /// The hub's verified id; the address on a hub without one.
    pub hub: &'a str,
    pub endpoint: &'a str,
    /// The message this one quotes came through this hub.
    pub quoted: bool,
    /// The contact's latest message in this conversation came through this hub.
    pub recent: bool,
    /// The recipient's `picture_owner` there, when the hub takes copies
    /// (`message_copies_v1` and `push_ids_v1`) and its key is trusted. `None`: this hub can
    /// only carry the message alone.
    pub to_owner: Option<&'a str>,
}

pub enum Choice {
    /// Nothing is known that changes how this message goes today.
    Usual,
    /// Send through this hub alone, as an ordinary message. `complete: false`: some device
    /// is out of its reach, and the message can't safely go to several.
    One { hub: String, endpoint: String, complete: bool },
    /// Send a copy through each, in rank order. Store all of them before sending any.
    Several(Vec<Leg>),
}

/// One hub's part of a message that goes to several.
#[derive(Clone)]
pub struct Leg {
    pub hub: String,
    pub endpoint: String,
    pub from_owner: String,
    pub to_owner: String,
    /// The browsers this hub alerts. Store with the leg; a retry never changes it.
    pub push: Selectors,
}

impl Leg {
    /// The `copy` member for this hub. `digest` is [`crate::wire::Content::digest`], once
    /// for the message; `conversation` as there; `legs` all hubs chosen, also on a retry.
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

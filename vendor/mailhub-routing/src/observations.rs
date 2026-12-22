//! One in-memory cache per (verified hub, viewer, section, connection generation).
//! Feed it serial, authenticated responses for the last requested cursor.
//! Discard it on a generation, policy, owner or authorization change. No Debug
//! or serialization of observations, aliases or push selectors.
use super::{Plan, Snapshot};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub struct Receiver {
    epoch: u64,
    pub devices: Vec<String>,
    pub unsafe_live: bool,
    /// devices of the account that aren't shown as open: closed or Invisible, never which
    pub(crate) closed: Vec<String>,
    /// an old app is among them
    pub(crate) closed_legacy: bool,
    pub expires_ms: u64,
}

impl Receiver {
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            devices: self.devices.clone(),
            epoch: self.epoch,
            expires_ms: self.expires_ms,
        }
    }
}

#[derive(Clone)]
pub struct Browser {
    pub(crate) entries: Vec<Entry>,
    expires_ms: u64,
}

#[derive(Deserialize, Clone)]
pub(crate) struct Entry {
    pub(crate) group: String,
    pub(crate) selector: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Clock,
    Scope,
    Page,
    Revision,
}

fn valid_owner(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn token(s: &str) -> bool {
    s.len() == 22 && URL_SAFE_NO_PAD.decode(s).is_ok_and(|b| b.len() == 16)
}

fn deadline(start: u64, ttl: u64) -> Result<u64, Invalid> {
    if ttl > 90_000 {
        return Err(Invalid::Page);
    }
    start.checked_add(ttl).ok_or(Invalid::Clock)
}

#[derive(Deserialize)]
struct Page {
    rev: String,
    epoch: u64,
    reset: bool,
    base: Option<String>,
    next: Option<String>,
    peers: Vec<Value>,
    #[serde(default)]
    removed: Vec<String>,
    #[serde(default)]
    renew: Vec<Renew>,
}
#[derive(Deserialize)]
struct Renew {
    owner: String,
    ttl_ms: u64,
}
#[derive(Deserialize)]
struct Device {
    alias: String,
    ttl_ms: u64,
}
#[derive(Deserialize)]
struct ReceiverRow {
    devices: Vec<Device>,
    legacy_present: bool,
    all_duplicate_safe: bool,
    #[serde(default)]
    closed: Vec<String>,
    #[serde(default)]
    closed_legacy: bool,
}
#[derive(Deserialize)]
struct BrowserRow {
    entries: Vec<Entry>,
}

/// The two section types are private-wire parsers, not user-visible presence.
pub trait Section: Clone {
    #[doc(hidden)]
    fn parse(value: Value, epoch: u64, start: u64, expires_ms: u64) -> Result<Self, Invalid>;
    #[doc(hidden)]
    fn deadline_ms(&self) -> u64;
    #[doc(hidden)]
    fn renew(&mut self, expiry: u64);
}

impl Section for Receiver {
    fn parse(value: Value, epoch: u64, start: u64, mut expires_ms: u64) -> Result<Self, Invalid> {
        let row: ReceiverRow = serde_json::from_value(value).map_err(|_| Invalid::Page)?;
        if row.devices.len() > 100 || row.closed.len() > 100 || !row.closed.iter().all(|a| token(a)) {
            return Err(Invalid::Page);
        }
        let mut devices = vec![];
        for d in row.devices {
            if !token(&d.alias) || devices.contains(&d.alias) {
                return Err(Invalid::Page);
            }
            expires_ms = expires_ms.min(deadline(start, d.ttl_ms)?);
            devices.push(d.alias);
        }
        Ok(Receiver {
            epoch,
            devices,
            expires_ms,
            unsafe_live: row.legacy_present && !row.all_duplicate_safe,
            closed: row.closed,
            closed_legacy: row.closed_legacy,
        })
    }
    fn deadline_ms(&self) -> u64 {
        self.expires_ms
    }
    fn renew(&mut self, expiry: u64) {
        self.expires_ms = expiry;
    }
}
impl Section for Browser {
    fn parse(value: Value, _: u64, _: u64, expires_ms: u64) -> Result<Self, Invalid> {
        let row: BrowserRow = serde_json::from_value(value).map_err(|_| Invalid::Page)?;
        let mut groups = BTreeSet::new();
        let mut selectors = BTreeSet::new();
        for e in &row.entries {
            if !token(&e.group)
                || !token(&e.selector)
                || !groups.insert(&e.group)
                || !selectors.insert(&e.selector)
            {
                return Err(Invalid::Page);
            }
        }
        Ok(Browser {
            entries: row.entries,
            expires_ms,
        })
    }
    fn deadline_ms(&self) -> u64 {
        self.expires_ms
    }
    fn renew(&mut self, expiry: u64) {
        self.expires_ms = expiry;
    }
}

struct Staging<T> {
    epoch: u64,
    rev: String,
    reset: bool,
    base: Option<String>,
    next: Option<String>,
    rows: BTreeMap<String, T>,
    touched: BTreeSet<String>,
}

/// Only completed revisions are visible. Never share between viewers or hubs.
pub struct Observations<T> {
    current: Option<Staging<T>>,
    pending: Option<Staging<T>>,
}

impl<T> Default for Observations<T> {
    fn default() -> Self {
        Self {
            current: None,
            pending: None,
        }
    }
}

impl<T: Section> Observations<T> {
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }
    pub fn revision(&self) -> Option<&str> {
        self.current.as_ref().map(|s| s.rev.as_str())
    }
    pub fn continuation(&self) -> Option<&str> {
        self.pending.as_ref()?.next.as_deref()
    }
    pub fn get(&self, owner: &str, epoch: u64, now_ms: u64) -> Option<&T> {
        let state = self.current.as_ref()?;
        let row = state.rows.get(owner)?;
        (state.epoch == epoch && now_ms < row.deadline_ms()).then_some(row)
    }

    /// The last complete answer and its epoch, rows that ran out included.
    pub(crate) fn rows(&self) -> Option<(u64, &BTreeMap<String, T>)> {
        self.current.as_ref().map(|s| (s.epoch, &s.rows))
    }

    /// [`Self::apply`], but a bad answer hands back what was known before it.
    pub(crate) fn apply_or_yield(&mut self, value: &Value, epoch: u64, sent_ms: u64, now_ms: u64) -> Result<(), Self> {
        if self.try_apply(value, epoch, sent_ms, now_ms).is_ok() {
            return Ok(());
        }
        // a failed answer never replaces `current`
        let known = Self { current: self.current.take(), pending: None };
        self.invalidate();
        Err(known)
    }

    /// Both timestamps are monotonic milliseconds. Fail closed on malformed
    /// data or gaps while leaving all mail and feed cursors to their owner.
    pub fn apply(
        &mut self,
        value: &Value,
        epoch: u64,
        sent_ms: u64,
        now_ms: u64,
    ) -> Result<(), Invalid> {
        let result = self.try_apply(value, epoch, sent_ms, now_ms);
        if result.is_err() {
            self.invalidate();
        }
        result
    }

    fn try_apply(
        &mut self,
        value: &Value,
        epoch: u64,
        start: u64,
        now: u64,
    ) -> Result<(), Invalid> {
        if start > now {
            return Err(Invalid::Clock);
        }
        if value.get("next").is_none() || value["incomplete"].as_bool() == Some(true) {
            return Err(Invalid::Page);
        }
        let p: Page = serde_json::from_value(value.clone()).map_err(|_| Invalid::Page)?;
        if p.epoch != epoch {
            return Err(Invalid::Scope);
        }
        if p.rev.is_empty() || p.next.as_deref() == Some("") {
            return Err(Invalid::Revision);
        }
        let mut stage = if let Some(s) = self.pending.take() {
            if s.epoch != epoch
                || s.rev != p.rev
                || s.reset != p.reset
                || s.base != p.base
                || p.next == s.next
            {
                return Err(Invalid::Revision);
            }
            s
        } else {
            let rows = if p.reset {
                if p.base.is_some() {
                    return Err(Invalid::Revision);
                }
                BTreeMap::new()
            } else {
                let old = self.current.as_ref().ok_or(Invalid::Revision)?;
                if old.epoch != epoch || Some(old.rev.as_str()) != p.base.as_deref() {
                    return Err(Invalid::Revision);
                }
                old.rows.clone()
            };
            Staging {
                epoch,
                rev: p.rev,
                reset: p.reset,
                base: p.base,
                next: None,
                rows,
                touched: BTreeSet::new(),
            }
        };
        for owner in p.removed {
            if !valid_owner(&owner) || !stage.touched.insert(owner.clone()) {
                return Err(Invalid::Page);
            }
            stage.rows.remove(&owner);
        }
        for item in p.renew {
            if !stage.touched.insert(item.owner.clone()) {
                return Err(Invalid::Page);
            }
            let row = stage.rows.get_mut(&item.owner).ok_or(Invalid::Revision)?;
            row.renew(deadline(start, item.ttl_ms)?);
        }
        for v in p.peers {
            let owner = v["owner"]
                .as_str()
                .filter(|s| valid_owner(s))
                .ok_or(Invalid::Scope)?
                .to_owned();
            if !stage.touched.insert(owner.clone()) {
                return Err(Invalid::Page);
            }
            let end = deadline(start, v["ttl_ms"].as_u64().ok_or(Invalid::Page)?)?;
            stage.rows.insert(owner, T::parse(v, epoch, start, end)?);
        }
        stage.next = p.next;
        if stage.next.is_some() {
            self.pending = Some(stage);
        } else {
            stage.touched.clear();
            self.current = Some(stage);
        }
        Ok(())
    }
}

#[derive(Clone, Default, Serialize)]
pub struct Selectors {
    pub to: Vec<String>,
    pub from: Vec<String>,
}

pub struct Assignments {
    pub legs: BTreeMap<String, Selectors>,
    pub complete: bool,
}

/// For the initial multi-copy plan only. Freeze with the attempt before any
/// I/O. After an ambiguous dispatch, hubs are added only by `Book::stand_in`,
/// which leaves the first one its browsers.
/// A singleton uses ordinary push behavior and needs no extension.
pub fn assign_browser_push(
    plan: &Plan,
    hints: &BTreeMap<String, Observations<Browser>>,
    from: &str,
    to: &str,
    epoch: u64,
    now_ms: u64,
) -> Option<Assignments> {
    if plan.selected.len() < 2 {
        return None;
    }
    let mut complete = true;
    let mut claimed = [BTreeSet::new(), BTreeSet::new()];
    let mut legs = BTreeMap::new();
    for target in &plan.selected {
        let mut selectors = Selectors::default();
        for (role, (owner, out)) in [(to, &mut selectors.to), (from, &mut selectors.from)]
            .into_iter()
            .enumerate()
        {
            if let Some(row) = hints
                .get(&target.hub)
                .and_then(|cache| cache.get(owner, epoch, now_ms))
            {
                for e in &row.entries {
                    if claimed[role].insert(&e.group) {
                        out.push(e.selector.clone());
                    }
                }
            } else {
                complete = false;
            }
        }
        legs.insert(target.hub.clone(), selectors);
    }
    Some(Assignments { legs, complete })
}

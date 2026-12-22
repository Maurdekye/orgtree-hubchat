//! Transport-free multi-hub routing v1 (docs/multi-hub-v1.md).
//!
//! The caller provides a frozen, authorized view of **one** owner pair,
//! reconciles endpoint aliases against verified hub identities, and checks
//! that connections, policy and deadlines still hold before dispatch.
//! Do not persist or log snapshots, plans or in-progress searches.
pub mod observations;
pub mod sender;
pub mod settlement;
pub mod threads;
pub mod wire;
use std::collections::BTreeSet;

/// Application order is ascending. A quote, then recent ingress, wins a tie.
#[derive(Clone, Copy, Default)]
pub struct Rank {
    pub quoted: bool,
    pub recent: bool,
    pub automatic: u32,
}

/// Require positive evidence for each false field. Unknown live sessions on
/// two hubs may overlap. Sender echoes and recipient sync are independent.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Safety {
    pub single_only: bool,
    pub unsafe_to: bool,
    pub unsafe_from: bool,
}

impl Default for Safety {
    fn default() -> Self {
        Self {
            single_only: true,
            unsafe_to: true,
            unsafe_from: true,
        }
    }
}

/// A complete in-memory observation. Rebuild at the earliest lease deadline.
/// An empty observation and a missing observation have different meanings.
#[derive(Clone)]
pub struct Snapshot {
    pub devices: Vec<String>,
    pub epoch: u64,
    pub expires_ms: u64,
}

/// Only pass connected, authenticated paths to this contact. A path may
/// observe devices even if it cannot carry this message (e.g. thread scope).
#[derive(Clone)]
pub struct Route {
    pub hub: String,
    pub endpoint: String,
    pub rank: Rank,
    pub eligible: bool,
    pub safety: Safety,
    pub snapshot: Option<Snapshot>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub hub: String,
    pub endpoint: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Minimum compatible priority-constrained cover of *reachable* aliases.
    Cover,
    /// Incompatible copies. Use one route and disclose the limitation.
    Limited,
    /// One eligible route, no known reachable aliases.
    Store,
    /// No eligible path.
    Queued,
}

#[derive(Clone)]
pub struct Plan {
    pub mode: Mode,
    pub selected: Vec<Target>,
    /// Fresh visible aliases left out, including on excluded paths.
    pub uncovered: Vec<String>,
    /// At least one route lacks a complete current observation.
    pub unknown: bool,
}

#[must_use]
pub enum Progress {
    Ready(Plan),
    /// Keep the queued intention. Continue the same search in another slice.
    Pending {
        visited: u64,
        solver_capped: bool,
    },
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Bits(Vec<u64>);

impl Bits {
    fn empty(size: usize) -> Self {
        Self(vec![0; size.div_ceil(64)])
    }
    fn add(&mut self, n: usize) {
        self.0[n / 64] |= 1 << (n % 64);
    }
    fn contains(&self, n: usize) -> bool {
        self.0[n / 64] & (1 << (n % 64)) != 0
    }
    fn union(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a |= *b;
        }
    }
    fn intersection(&self, other: &Self) -> Self {
        Self(self.0.iter().zip(&other.0).map(|(a, b)| a & b).collect())
    }
    fn overlap(&self, other: &Self) -> usize {
        self.0
            .iter()
            .zip(&other.0)
            .map(|(a, b)| (a & b).count_ones() as usize)
            .sum()
    }
    fn minus(&self, other: &Self) -> Self {
        Self(self.0.iter().zip(&other.0).map(|(a, b)| a & !b).collect())
    }
    fn count(&self) -> usize {
        self.0.iter().map(|v| v.count_ones() as usize).sum()
    }
}

struct Candidate {
    target: Target,
    safety: Safety,
    devices: Bits,
}

#[derive(Clone, Default)]
struct Choice {
    selected: Vec<usize>,
    unsafe_to: bool,
    unsafe_from: bool,
}

impl Choice {
    // Single-only candidates are handled by the one-hub fast path.
    fn accepts(&self, s: Safety) -> bool {
        !s.single_only && !(self.unsafe_to && s.unsafe_to || self.unsafe_from && s.unsafe_from)
    }
    fn include(&mut self, i: usize, s: Safety) {
        self.selected.push(i);
        self.unsafe_to |= s.unsafe_to;
        self.unsafe_from |= s.unsafe_from;
    }
}

struct Frame {
    next: usize,
    choice: Choice,
    remaining: Bits,
}

struct Search {
    base: Choice,
    need: Bits,
    optional: Vec<usize>,
    size: usize,
    stack: Vec<Frame>,
}

/// Resumable exact search. No clock, I/O, async runtime or recursion.
pub struct Planner {
    candidates: Vec<Candidate>,
    names: Vec<String>,
    unknown: bool,
    fallback: Plan,
    search: Option<Search>,
    visited: u64,
}

impl Planner {
    /// Both times are in the caller's monotonic millisecond domain. Only
    /// snapshots from the common epoch can be combined. Equivalent endpoints
    /// must use the same verified, reconciled observation for their hub.
    pub fn new(routes: &[Route], priority: Option<&str>, epoch: u64, now_ms: u64) -> Self {
        let mut ordered: Vec<_> = routes.iter().collect();
        ordered.sort_by_key(|r| {
            (
                !r.rank.quoted,
                !r.rank.recent,
                r.rank.automatic,
                &r.hub,
                &r.endpoint,
            )
        });
        let fresh = |r: &&Route| {
            r.snapshot
                .as_ref()
                .is_some_and(|s| s.epoch == epoch && now_ms < s.expires_ms)
        };
        let unknown = ordered.iter().any(|r| !fresh(r));
        let names: Vec<_> = ordered
            .iter()
            .copied()
            .filter(fresh)
            .flat_map(|r| r.snapshot.iter().flat_map(|s| s.devices.iter().cloned()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut seen = BTreeSet::new();
        let mut reachable = Bits::empty(names.len());
        let mut candidates = Vec::new();
        for r in ordered {
            if !r.eligible || !seen.insert(&r.hub) {
                continue;
            }
            let mut devices = Bits::empty(names.len());
            if let Some(s) = r.snapshot.as_ref().filter(|_| fresh(&r)) {
                for alias in &s.devices {
                    devices.add(names.binary_search(alias).unwrap());
                }
            }
            reachable.union(&devices);
            candidates.push(Candidate {
                target: Target {
                    hub: r.hub.clone(),
                    endpoint: r.endpoint.clone(),
                },
                safety: r.safety,
                devices,
            });
        }
        let priority = candidates
            .iter()
            .position(|c| Some(c.target.hub.as_str()) == priority);
        let mut p = Self {
            candidates,
            names,
            unknown,
            fallback: Plan {
                mode: Mode::Queued,
                selected: vec![],
                uncovered: vec![],
                unknown,
            },
            search: None,
            visited: 0,
        };
        if p.candidates.is_empty() {
            p.fallback = p.result(Mode::Queued, &[]);
        } else if reachable.count() == 0 {
            p.fallback = p.result(Mode::Store, &[priority.unwrap_or(0)]);
        } else {
            let lock = priority.filter(|&i| p.candidates[i].devices.count() > 0);
            let full = p.candidates.iter().position(|c| c.devices == reachable);
            let first = p
                .candidates
                .iter()
                .position(|c| c.devices.count() > 0)
                .unwrap();
            if let Some(i) = lock
                .filter(|&i| p.candidates[i].devices == reachable)
                .or_else(|| full.filter(|_| lock.is_none()))
            {
                p.fallback = p.result(Mode::Cover, &[i]);
            } else {
                p.fallback = p.result(Mode::Limited, &[full.or(lock).unwrap_or(first)]);
                p.search = Search::start(&p.candidates, reachable, lock);
            }
        }
        p
    }

    fn result(&self, mode: Mode, selected: &[usize]) -> Plan {
        let mut indices = selected.to_vec();
        indices.sort_unstable();
        let mut covered = Bits::empty(self.names.len());
        let selected = indices
            .iter()
            .map(|&i| {
                covered.union(&self.candidates[i].devices);
                self.candidates[i].target.clone()
            })
            .collect();
        let uncovered = self
            .names
            .iter()
            .enumerate()
            .filter(|(i, _)| !covered.contains(*i))
            .map(|(_, name)| name.clone())
            .collect();
        Plan {
            mode,
            selected,
            uncovered,
            unknown: self.unknown,
        }
    }

    /// Advance by at most 50,000 nodes. At one million, show the pending
    /// state and keep working at lower priority. Never dispatch a partial proof.
    pub fn step(&mut self, budget: usize) -> Progress {
        if let Some(s) = &mut self.search {
            for _ in 0..budget.min(50_000) {
                if s.size > s.optional.len() {
                    self.search = None;
                    break;
                }
                self.visited = self.visited.saturating_add(1);
                if let Some(answer) = s.visit(&self.candidates) {
                    self.fallback = self.result(Mode::Cover, &answer);
                    self.search = None;
                    break;
                }
            }
        }
        if self.search.is_none() {
            Progress::Ready(self.fallback.clone())
        } else {
            Progress::Pending {
                visited: self.visited,
                solver_capped: self.visited >= 1_000_000,
            }
        }
    }
}

impl Search {
    fn start(hubs: &[Candidate], mut need: Bits, lock: Option<usize>) -> Option<Self> {
        let mut base = Choice::default();
        if let Some(i) = lock {
            if !base.accepts(hubs[i].safety) {
                return None;
            }
            base.include(i, hubs[i].safety);
            need = need.minus(&hubs[i].devices);
        }
        let mut optional: Vec<usize> = (0..hubs.len()).collect();
        // Preserve the best representative in rank order. Two equal masks
        // with different overlap risks are NOT interchangeable.
        while need.count() != 0 {
            let mut unique = BTreeSet::new();
            optional.retain(|&i| {
                let h = &hubs[i];
                let gain = need.intersection(&h.devices);
                base.accepts(h.safety) && gain.count() != 0 && unique.insert((h.safety, gain))
            });
            let mut forced = BTreeSet::new();
            for n in 0..need.0.len() * 64 {
                if !need.contains(n) {
                    continue;
                }
                let mut providers = optional
                    .iter()
                    .copied()
                    .filter(|&i| hubs[i].devices.contains(n));
                let first = providers.next()?;
                if providers.next().is_none() {
                    forced.insert(first);
                }
            }
            if forced.is_empty() {
                break;
            }
            for i in forced {
                if !base.accepts(hubs[i].safety) {
                    return None;
                }
                base.include(i, hubs[i].safety);
                need = need.minus(&hubs[i].devices);
            }
        }
        let largest = optional
            .iter()
            .map(|&i| hubs[i].devices.count())
            .max()
            .unwrap_or(1);
        let size = need.count().div_ceil(largest);
        Some(Self {
            base,
            need,
            optional,
            size,
            stack: vec![],
        })
    }

    // Iterative deepening in rank order. A frame represents a fixed prefix.
    // Skip a branch only if even all compatible remaining candidates cannot
    // cover it, or their best possible individual gain requires more slots.
    fn visit(&mut self, hubs: &[Candidate]) -> Option<Vec<usize>> {
        if self.stack.is_empty() {
            self.stack.push(Frame {
                next: 0,
                choice: self.base.clone(),
                remaining: self.need.clone(),
            });
        }
        let frame = self.stack.last_mut().unwrap();
        let missing = frame.remaining.count();
        if missing == 0 {
            return Some(frame.choice.selected.clone());
        }
        let slots = self.size - (frame.choice.selected.len() - self.base.selected.len());
        let tail = &self.optional[frame.next..];
        let mut possible = Bits::empty(frame.remaining.0.len() * 64);
        let mut max_gain = 0;
        for &i in tail {
            if frame.choice.accepts(hubs[i].safety) {
                possible.union(&hubs[i].devices);
                max_gain = max_gain.max(frame.remaining.overlap(&hubs[i].devices));
            }
        }
        if slots == 0
            || tail.len() < slots
            || max_gain == 0
            || missing.div_ceil(max_gain) > slots
            || frame.remaining.minus(&possible).count() != 0
        {
            self.stack.pop();
            if self.stack.is_empty() {
                self.size += 1;
            }
            return None;
        }
        let i = tail[0];
        frame.next += 1;
        if frame.choice.accepts(hubs[i].safety) {
            let remaining = frame.remaining.minus(&hubs[i].devices);
            if remaining.count() < missing {
                let mut choice = frame.choice.clone();
                choice.include(i, hubs[i].safety);
                let next = frame.next;
                self.stack.push(Frame {
                    next,
                    choice,
                    remaining,
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capped_search_stays_pending_then_resumes_exactly() {
        let routes: Vec<_> = (0..3)
            .map(|i| Route {
                hub: i.to_string(),
                endpoint: i.to_string(),
                rank: Rank::default(),
                eligible: true,
                safety: Safety {
                    single_only: false,
                    unsafe_to: false,
                    unsafe_from: false,
                },
                snapshot: Some(Snapshot {
                    epoch: 1,
                    expires_ms: 2,
                    devices: (0..3).filter(|&d| d != i).map(|d| d.to_string()).collect(),
                }),
            })
            .collect();
        let mut p = Planner::new(&routes, None, 1, 0);
        // Inject just the counter. Use the real frontier and real transitions.
        p.visited = 999_998;
        assert!(matches!(
            p.step(1),
            Progress::Pending {
                visited: 999_999,
                solver_capped: false
            }
        ));
        assert!(matches!(
            p.step(1),
            Progress::Pending {
                visited: 1_000_000,
                solver_capped: true
            }
        ));
        let Progress::Ready(plan) = p.step(50_000) else {
            panic!("lost frontier")
        };
        assert_eq!(plan.mode, Mode::Cover);
        assert_eq!(
            plan.selected
                .iter()
                .map(|t| t.hub.as_str())
                .collect::<Vec<_>>(),
            ["0", "1"]
        );
    }
}

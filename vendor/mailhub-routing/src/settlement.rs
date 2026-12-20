//! Pure guard for the durable sender/outcome transaction. Call under the
//! message lock after owner, origin, signature and tuple validation. Facts
//! must contain all immutable acceptance fields and be keyed by hub UUID.
//! Per-holder cancellation reports live separately and are never send legs.
use std::collections::BTreeMap;
use std::num::NonZeroU64;

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    StaleGeneration,
    CopyConflict,
    Unresolved,
}

/// The caller reconstructs this from durable state, including after restart.
/// A singleton acceptance already has a seal. None denotes an open plan.
pub struct Manifest<'a, F> {
    pub generation: NonZeroU64,
    pub sealed: Option<&'a BTreeMap<String, F>>,
}

impl<F: Eq> Manifest<'_, F> {
    /// Check before reserving, adding or retrying *any* leg.
    pub fn dispatch(&self, next: NonZeroU64) -> Result<(), Rejection> {
        if next < self.generation {
            return Err(Rejection::StaleGeneration);
        }
        if self.sealed.is_some() {
            return Err(Rejection::CopyConflict);
        }
        Ok(())
    }

    /// Check the full merged facts before publishing or storing a seal.
    /// An outcome-only change carries the current set unchanged. A successful
    /// check never replaces per-outcome validation or clears an existing seal.
    pub fn publish(
        &self,
        next: NonZeroU64,
        facts: &BTreeMap<String, F>,
        settled: bool,
        unresolved: bool,
    ) -> Result<(), Rejection> {
        if next < self.generation {
            return Err(Rejection::StaleGeneration);
        }
        if self.sealed.is_some_and(|old| !settled || old != facts) {
            return Err(Rejection::CopyConflict);
        }
        if settled && (unresolved || facts.is_empty()) {
            return Err(Rejection::Unresolved);
        }
        Ok(())
    }
}

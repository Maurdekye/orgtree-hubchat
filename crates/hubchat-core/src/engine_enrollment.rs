//! Read grants for multi-hub copies, and local, single-use key comparisons.
//! Grants follow the hub: one that advertises multi-hub delivery is used for
//! it, with no setting here (@coordinator-opus me5213e7631a8). No comparison
//! surface is shown: a hub's key is remembered on first connection.
use super::*;
use crate::rt::Instant;
use crate::store::{Comparison, Offer, PinState};

pub(crate) const RETAINED_COPY_READS_V1: &str = "retained_copy_reads_v1";
/// The hub's `/healthz` says this device may announce itself for copies.
pub(crate) const DEVICE_ROUTES_V1: &str = "device_routes_v1";
pub(crate) const CORE_ROUTE_ENROLLMENT_COMPILED: bool = true;
const TTL: Duration = Duration::from_secs(120);

pub(crate) const fn route_enrollment_conjunction(
    core_compiled: bool,
    shell_opted_in: bool,
) -> bool {
    core_compiled && shell_opted_in
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReadGrantFeatures {
    pub(super) unread_membership: bool,
    pub(super) private_read: bool,
    pub(super) delete: bool,
}

#[derive(Clone)]
pub(super) struct ReadGrant {
    pub(super) grant_seq: u64,
    pub(super) url: String,
    pub(super) hub_id: String,
    pub(super) account: String,
    pub(super) device: String,
    pub(super) binding: (u64, u64),
    pub(super) stop: CancelFlag,
    pub(super) secure: bool,
    pub(super) member_token_id: Option<String>,
    pub(super) features: ReadGrantFeatures,
}

/// What asking a hub for a read grant came to.
pub(super) enum Mint {
    Granted(ReadGrant),
    /// The hub doesn't offer it, or its key is refused. Only another
    /// `/healthz` answer changes that.
    No,
    /// The request failed, or the connection changed meanwhile: worth asking again.
    Later,
}

/// Seconds until a hub is asked again after such a failure; the last repeats.
const ASK_AGAIN_SECS: [u64; 6] = [1, 5, 15, 60, 300, 900];

#[derive(Default)]
pub(super) struct AskAgain {
    at: Option<Instant>,
    tries: usize,
}
impl AskAgain {
    /// Takes in what asking came to: the grant, if there is one.
    pub(super) fn hear(&mut self, mint: Mint) -> Option<ReadGrant> {
        self.at = None;
        match mint {
            Mint::Granted(g) => {
                self.tries = 0;
                return Some(g);
            }
            Mint::No => self.tries = 0,
            Mint::Later => {
                let secs = ASK_AGAIN_SECS[self.tries.min(ASK_AGAIN_SECS.len() - 1)];
                self.tries += 1;
                self.at = Some(Instant::now() + Duration::from_secs(secs));
            }
        }
        None
    }
    /// How long until the hub is to be asked again; None: not at all.
    pub(super) fn wait(&self) -> Option<Duration> {
        self.at.map(|at| at.saturating_duration_since(Instant::now()))
    }
}

#[derive(Serialize)]
pub struct Verification {
    pub status: &'static str,
    pub confirmed_ms: Option<u64>,
}
#[derive(Clone)]
enum Step {
    Ready,
    Probing,
    Compared(Offer),
    Confirming,
}
#[derive(Clone)]
pub(super) struct Attempt {
    token: String,
    url: String,
    account: String,
    device: String,
    admission: u64,
    binding: (u64, u64),
    stop: CancelFlag,
    secure: bool,
    expected: PinState,
    expires: Instant,
    step: Step,
}
#[derive(Default)]
pub(super) struct Gate {
    pub(super) pending: Option<Attempt>,
    admission: u64,
}
impl Gate {
    #[cfg(test)]
    pub(super) fn expire(&mut self) {
        self.pending.as_mut().unwrap().expires = Instant::now();
    }
    pub(super) fn credentials_changed(&mut self) {
        self.admission = self.admission.wrapping_add(1);
        self.pending = None;
    }
}
fn stale() -> Error {
    Error::Refused("Verification expired or the connection changed. Start again.".into())
}

impl Engine {
    /// On for every shell (`Engine::new`); tests can build an engine without.
    /// What is used on a hub then depends on what that hub advertises.
    pub(crate) fn route_enrollment_eligible(&self) -> bool {
        route_enrollment_conjunction(CORE_ROUTE_ENROLLMENT_COMPILED, self.shell_route_enrollment)
    }

    fn allow_open_comparison(&self) -> bool {
        #[cfg(test)]
        {
            self.allow_open_comparison_fixture
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    pub(super) fn clear_read_grant(&self, url: &str, grant_seq: u64) {
        let mut hubs = self.hubs.lock().unwrap();
        if let Some(rt) = hubs.get_mut(url) {
            if rt
                .read_grant
                .as_ref()
                .is_some_and(|g| g.grant_seq == grant_seq)
            {
                rt.read_grant = None;
            }
        }
    }

    pub(super) fn clear_read_grant_for_stop(&self, url: &str, stop: &CancelFlag) {
        let mut hubs = self.hubs.lock().unwrap();
        if let Some(rt) = hubs.get_mut(url).filter(|h| h.stop.same(stop)) {
            rt.read_grant = None;
        }
    }

    pub(super) fn clear_read_grants_for_uuid(&self, url: &str, uuid: Option<&str>) {
        let mut hubs = self.hubs.lock().unwrap();
        for (hub_url, rt) in hubs.iter_mut() {
            if hub_url == url
                || uuid.is_some_and(|u| {
                    !u.is_empty()
                        && (rt.status.hub_id.as_deref() == Some(u)
                            || rt.read_grant.as_ref().is_some_and(|g| g.hub_id == u))
                })
            {
                rt.read_grant = None;
            }
        }
    }

    pub(super) fn snapshot_read_grant(&self, url: &str) -> Option<ReadGrant> {
        self.hubs
            .lock()
            .unwrap()
            .get(url)
            .and_then(|rt| rt.read_grant.clone())
    }

    pub(super) async fn probe_strict_health(
        &self,
        client: &HubClient,
    ) -> Result<crate::hub::Health> {
        #[cfg(test)]
        if self.allow_open_comparison_fixture {
            return client.comparison_health_open_fixture_for_test().await;
        }
        client.comparison_health().await
    }

    /// Verify all runtime/credential/connection invariants of `grant` under
    /// `self.hubs` (canonical lock order — NEVER acquires `self.enrollment`).
    fn read_grant_guard_locked<'a>(
        &self,
        grant: &ReadGrant,
        hubs: &'a HashMap<String, HubRuntime>,
    ) -> Option<(&'a HubRuntime, crate::hub::ComparisonGuard<'a>)> {
        if !self.route_enrollment_eligible()
            || self.stopped.load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let rt = hubs.get(&grant.url)?;
        if !rt.stop.same(&grant.stop)
            || rt.stop.is_cancelled()
            || rt.status.state != HubState::Connected
            || rt.status.secure != grant.secure
            || rt.status.hub_id.as_deref() != Some(grant.hub_id.as_str())
            || !rt
                .status
                .features
                .iter()
                .any(|f| f == RETAINED_COPY_READS_V1)
            || rt.read_grant.as_ref().map(|g| g.grant_seq) != Some(grant.grant_seq)
            || self.me.address() != grant.account
            || self.device().0 != grant.device
        {
            return None;
        }
        let guard = self.read_guard(&grant.url, rt).ok()?;
        if guard.stamp() != grant.binding {
            return None;
        }
        Some((rt, guard))
    }

    /// Read-only runtime + DB-backed freshness check for `grant`.
    /// Canonical lock order: `hubs -> (device dropped) -> (tokens dropped) ->
    /// access_token -> carrier.connection -> rt.stop.while_active -> Store.con`.
    /// Never acquires `self.enrollment` and never awaits or emits events.
    pub(super) fn grant_still_valid(&self, grant: &ReadGrant) -> Result<bool> {
        let hubs = self.hubs.lock().unwrap();
        let Some((rt, _guard)) = self.read_grant_guard_locked(grant, &hubs) else {
            return Ok(false);
        };
        match rt.stop.while_active(|| {
            self.store
                .read_grant_db_valid(&grant.url, &grant.hub_id, &grant.account)
        }) {
            Some(res) => res,
            None => Ok(false),
        }
    }

    /// Execute one SQLite write transaction iff `grant` is still valid across
    /// runtime, credential, connection, stop-flag, and SQLite pin invariants.
    /// Never acquires `self.enrollment` and never awaits or emits events.
    pub(super) fn commit_authorized_read<T>(
        &self,
        grant: &ReadGrant,
        f: impl FnOnce(&mut rusqlite::Transaction<'_>) -> rusqlite::Result<T>,
    ) -> Result<Option<T>> {
        let hubs = self.hubs.lock().unwrap();
        let Some((rt, _guard)) = self.read_grant_guard_locked(grant, &hubs) else {
            return Ok(None);
        };
        match rt.stop.while_active(|| {
            self.store
                .commit_authorized_tx(&grant.url, &grant.hub_id, &grant.account, f)
        }) {
            Some(res) => res,
            None => Ok(None),
        }
    }

    /// Observe `/healthz` route signing keys unconditionally (passive
    /// anti-downgrade latch + existing-pin suspension), then mint a fresh
    /// per-hub `ReadGrant` via one bounded strict `/healthz` probe only when
    /// eligible and R1-capable. This session is registered, so that probe is
    /// also where a hub's key is remembered on its first connection, or
    /// accepted again. Without a grant ordinary sync goes on; a hub whose key
    /// changed unsigned continues as a single hub.
    pub(super) async fn mint_read_grant(
        &self,
        url: &str,
        stop: &CancelFlag,
        health: &crate::hub::Health,
    ) -> Result<Mint> {
        self.clear_read_grant_for_stop(url, stop);
        let key_obs = self.store.observe_route_keys_status(url, health)?;
        if !key_obs.verified {
            self.clear_read_grants_for_uuid(
                url,
                key_obs
                    .suspended_uuid
                    .as_deref()
                    .or(health.hub_id.as_deref()),
            );
        }
        if key_obs.trust_changed {
            self.host.event(Event::Hub { url: url.to_owned() });
        }
        if !self.route_enrollment_eligible() || !health.supports(RETAINED_COPY_READS_V1) {
            return Ok(Mint::No);
        }
        let learn = !key_obs.verified;
        if learn && health.route_keys.is_null() {
            return Ok(Mint::No);
        }
        let Some(health_hub_id) = health.hub_id.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(Mint::No);
        };
        let pre = {
            let hubs = self.hubs.lock().unwrap();
            let Some(rt) = hubs.get(url) else {
                return Ok(Mint::Later);
            };
            if !self.route_enrollment_eligible()
                || self.stopped.load(std::sync::atomic::Ordering::Relaxed)
                || !rt.stop.same(stop)
                || stop.is_cancelled()
                || rt.status.state != HubState::Connected
                || rt.status.hub_id.as_deref() != Some(health_hub_id)
                || !rt
                    .status
                    .features
                    .iter()
                    .any(|f| f == RETAINED_COPY_READS_V1)
            {
                return Ok(Mint::Later);
            }
            let account = self.me.address();
            let device = self.device().0;
            if device.is_empty() {
                return Ok(Mint::No);
            }
            let Ok(guard) = self.read_guard(url, rt) else {
                return Ok(Mint::Later);
            };
            let binding = guard.stamp();
            let db_ok = rt
                .stop
                .while_active(|| self.store.read_grant_db_valid(url, health_hub_id, &account))
                .transpose()?
                .unwrap_or(false);
            if !db_ok && !learn {
                return Ok(Mint::No);
            }
            (rt.client.clone(), rt.status.secure, account, device, binding)
        };
        let (client, pre_secure, account, device, pre_binding) = pre;
        let Ok(strict_health) = stop.run(client.signed_in_health()).await else {
            return Ok(Mint::Later);
        };
        if strict_health.secure != pre_secure
            || strict_health.hub_id.as_deref() != Some(health_hub_id)
            || !strict_health.supports(RETAINED_COPY_READS_V1)
        {
            return Ok(Mint::Later);
        }
        let (grant, trust_changed) = {
            let mut hubs = self.hubs.lock().unwrap();
            let db_check = {
                let Some(rt) = hubs.get(url) else {
                    return Ok(Mint::Later);
                };
                if !self.route_enrollment_eligible()
                    || self.stopped.load(std::sync::atomic::Ordering::Relaxed)
                    || !rt.stop.same(stop)
                    || stop.is_cancelled()
                    || rt.status.state != HubState::Connected
                    || rt.status.secure != strict_health.secure
                    || rt.status.hub_id.as_deref() != Some(health_hub_id)
                    || !rt
                        .status
                        .features
                        .iter()
                        .any(|f| f == RETAINED_COPY_READS_V1)
                    || self.me.address() != account
                    || self.device().0 != device
                {
                    return Ok(Mint::Later);
                }
                let Ok(guard) = self.read_guard(url, rt) else {
                    return Ok(Mint::Later);
                };
                if guard.stamp() != pre_binding {
                    return Ok(Mint::Later);
                }
                rt.stop.while_active(|| {
                    if learn {
                        let known = self.store.learn_route_key(
                            url,
                            health_hub_id,
                            &account,
                            &strict_health,
                            unix_ms(),
                        )?;
                        return Ok((
                            crate::store::RouteKeyObservation {
                                verified: known,
                                trust_changed: known,
                                suspended_uuid: None,
                            },
                            known,
                        ));
                    }
                    self.store.observe_and_verify_read_grant(
                        url,
                        health_hub_id,
                        &account,
                        &strict_health,
                    )
                })
            };
            let Some(db_res) = db_check else {
                return Ok(Mint::Later);
            };
            let (obs2, db_valid) = db_res?;
            if !db_valid {
                let target_uuid = obs2.suspended_uuid.as_deref().or(Some(health_hub_id));
                for (hub_url, hrt) in hubs.iter_mut() {
                    if hub_url == url
                        || target_uuid.is_some_and(|u| {
                            !u.is_empty()
                                && (hrt.status.hub_id.as_deref() == Some(u)
                                    || hrt.read_grant.as_ref().is_some_and(|g| g.hub_id == u))
                        })
                    {
                        hrt.read_grant = None;
                    }
                }
                (None, obs2.trust_changed)
            } else {
                let grant_seq = self
                    .next_read_grant_seq
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let grant = ReadGrant {
                    grant_seq,
                    url: url.to_owned(),
                    hub_id: health_hub_id.to_owned(),
                    account,
                    device,
                    binding: pre_binding,
                    stop: stop.clone(),
                    secure: strict_health.secure,
                    member_token_id: strict_health.token.as_ref().and_then(|t| t.id.clone()),
                    features: ReadGrantFeatures {
                        unread_membership: strict_health.supports("unread_membership_v1"),
                        private_read: strict_health.supports(crate::hub_v2::PRIVATE_READ),
                        delete: strict_health.supports("delete"),
                    },
                };
                if let Some(rt) = hubs.get_mut(url) {
                    rt.read_grant = Some(grant.clone());
                }
                (Some(grant), obs2.trust_changed)
            }
        };
        if trust_changed {
            self.host.event(Event::Hub { url: url.to_owned() });
        }
        Ok(grant.map_or(Mint::No, Mint::Granted))
    }

    #[cfg(test)]
    pub(super) async fn try_mint_read_grant(
        &self,
        url: &str,
        stop: &CancelFlag,
        health: &crate::hub::Health,
    ) -> Result<Option<ReadGrant>> {
        Ok(match self.mint_read_grant(url, stop, health).await? {
            Mint::Granted(g) => Some(g),
            Mint::No | Mint::Later => None,
        })
    }

    pub(super) fn invalidate_comparison(&self, url: &str) {
        let mut gate = self.enrollment.lock().unwrap();
        if gate.pending.as_ref().is_some_and(|p| p.url == url) {
            gate.pending = None;
        }
    }

    pub fn cancel_comparison(&self, token: &str) {
        let mut gate = self.enrollment.lock().unwrap();
        if gate.pending.as_ref().is_some_and(|p| p.token == token) {
            gate.pending = None;
        }
    }

    pub fn route_verification(&self, url: &str) -> Result<Verification> {
        if !self.route_enrollment_eligible() {
            return Ok(Verification {
                status: "inactive",
                confirmed_ms: None,
            });
        }
        let saved = self.store.enrollment_state(url, &self.me.address())?;
        let hubs = self.hubs.lock().unwrap();
        let status = match hubs.get(url) {
            Some(rt) if rt.status.state == HubState::TokenRequired => "admission_required",
            Some(rt) if rt.status.state == HubState::Connected => match saved.as_ref() {
                Some(pin) => match pin.status() {
                    // Preserve persisted pin status even when R1 read capability
                    // or strict secure-member comparison eligibility is absent.
                    s @ ("verified" | "suspended") => s,
                    s if (rt.status.secure || self.allow_open_comparison())
                        && rt
                            .status
                            .features
                            .iter()
                            .any(|f| f == RETAINED_COPY_READS_V1) =>
                    {
                        s
                    }
                    _ => "unavailable",
                },
                None => "unavailable",
            },
            _ => "unavailable",
        };
        Ok(Verification {
            status,
            confirmed_ms: saved.and_then(|s| s.confirmed_ms),
        })
    }

    // Allocate before the first await so dismissal can also cancel that probe.
    pub fn begin_comparison(&self, url: &str) -> Result<String> {
        if !self.route_enrollment_eligible() {
            return Err(Error::Cancelled);
        }
        let mut gate = self.enrollment.lock().unwrap();
        gate.pending = None;
        let hubs = self.hubs.lock().unwrap();
        let rt = hubs
            .get(url)
            .filter(|h| {
                h.status.state == HubState::Connected
                    && !h.stop.is_cancelled()
                    && (h.status.secure || self.allow_open_comparison())
                    && h.status
                        .features
                        .iter()
                        .any(|f| f == RETAINED_COPY_READS_V1)
            })
            .ok_or_else(stale)?;
        let account = self.me.address();
        let device = self.device().0;
        let expected = self
            .store
            .enrollment_state(url, &account)?
            .ok_or_else(stale)?;
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed)
            || device.is_empty()
            || rt.status.hub_id.as_deref() != Some(expected.uuid.as_str())
        {
            return Err(stale());
        }
        let token = uuid::Uuid::new_v4().to_string();
        gate.pending = Some(Attempt {
            token: token.clone(),
            url: url.to_owned(),
            account,
            device,
            admission: gate.admission,
            binding: self.comparison_guard(url, rt)?.stamp(),
            stop: rt.stop.clone(),
            secure: rt.status.secure,
            expected,
            expires: Instant::now() + TTL,
            step: Step::Ready,
        });
        Ok(token)
    }

    fn read_guard<'a>(
        &self,
        url: &str,
        rt: &'a HubRuntime,
    ) -> Result<crate::hub::ComparisonGuard<'a>> {
        let tokens = self.tokens.lock().unwrap();
        rt.client
            .read_guard(tokens.get(url), rt.status.secure)
            .ok_or_else(stale)
    }

    // Called under the enrollment and hub locks. A clone cannot substitute
    // its credential for the one saved by this engine.
    fn comparison_guard<'a>(
        &self,
        url: &str,
        rt: &'a HubRuntime,
    ) -> Result<crate::hub::ComparisonGuard<'a>> {
        let tokens = self.tokens.lock().unwrap();
        #[cfg(test)]
        let guard = if self.allow_open_comparison_fixture {
            rt.client
                .comparison_guard_open_fixture_for_test(tokens.get(url), rt.status.secure)
        } else {
            rt.client.comparison_guard(tokens.get(url))
        };
        #[cfg(not(test))]
        let guard = rt.client.comparison_guard(tokens.get(url));
        guard.ok_or_else(stale)
    }

    fn comparison_bound(&self, p: &Attempt, rt: &HubRuntime) -> bool {
        !self.stopped.load(std::sync::atomic::Ordering::Relaxed)
            && !p.stop.is_cancelled()
            && p.stop.same(&rt.stop)
            && rt.status.state == HubState::Connected
            && (rt.status.secure || self.allow_open_comparison())
            && rt.status.secure == p.secure
            && rt
                .status
                .features
                .iter()
                .any(|f| f == RETAINED_COPY_READS_V1)
            && rt.status.hub_id.as_deref() == Some(p.expected.uuid.as_str())
            && self.device().0 == p.device
            && self.me.address() == p.account
            && Instant::now() < p.expires
    }

    fn claim_comparison(
        &self,
        token: &str,
        choice: Option<&Comparison>,
    ) -> Result<(Attempt, HubClient)> {
        if !self.route_enrollment_eligible() {
            return Err(Error::Cancelled);
        }
        let mut gate = self.enrollment.lock().unwrap();
        let p = gate
            .pending
            .as_mut()
            .filter(|p| p.token == token)
            .ok_or_else(stale)?;
        let old = p.clone();
        p.step = match (&p.step, choice) {
            (Step::Ready, None) => Step::Probing,
            (Step::Compared(offer), Some(c)) if offer.choices.contains(c) => Step::Confirming,
            _ => {
                gate.pending = None;
                return Err(stale());
            }
        };
        let hubs = self.hubs.lock().unwrap();
        let rt = hubs
            .get(&old.url)
            .filter(|rt| self.comparison_bound(&old, rt))
            .ok_or_else(stale)?;
        if self.comparison_guard(&old.url, rt)?.stamp() != old.binding {
            return Err(stale());
        }
        Ok((old, rt.client.clone()))
    }

    pub async fn comparison_choices(&self, token: &str) -> Result<Vec<Comparison>> {
        let r = self.comparison_probe(token, None).await;
        if r.is_err() {
            self.cancel_comparison(token)
        }
        r
    }

    pub async fn confirm_comparison(&self, token: &str, choice: Comparison) -> Result<()> {
        let r = self.comparison_probe(token, Some(choice)).await;
        self.cancel_comparison(token);
        r.map(|_| ())
    }

    async fn comparison_probe(
        &self,
        token: &str,
        choice: Option<Comparison>,
    ) -> Result<Vec<Comparison>> {
        if !self.route_enrollment_eligible() {
            return Err(Error::Cancelled);
        }
        let (p, client) = self.claim_comparison(token, choice.as_ref())?;
        let h = self.probe_strict_health(&client).await.map_err(|_| stale())?;
        if (!self.allow_open_comparison() && !h.secure)
            || h.secure != p.secure
            || !h.supports(RETAINED_COPY_READS_V1)
        {
            return Err(stale());
        }
        #[cfg(test)]
        let offer = if self.allow_open_comparison_fixture {
            p.expected
                .offer_open_fixture_for_test(&h, client.has_access_token())
        } else {
            p.expected.offer(&h, client.has_access_token())
        };
        #[cfg(not(test))]
        let offer = p.expected.offer(&h, client.has_access_token());
        let offer = offer.ok_or_else(|| {
            Error::Refused(
                "The hub did not confirm the saved membership and key history.".into(),
            )
        })?;
        let kick = {
            // No network or event callback under these locks. Connection
            // replacement and admission edits serialize with the pin write.
            let mut gate = self.enrollment.lock().unwrap();
            if !self.route_enrollment_eligible() {
                gate.pending = None;
                return Err(Error::Cancelled);
            }
            if gate.admission != p.admission
                || !gate
                    .pending
                    .as_ref()
                    .is_some_and(|a| a.token == token && Instant::now() < a.expires)
            {
                return Err(stale());
            }
            let hubs = self.hubs.lock().unwrap();
            let rt = hubs
                .get(&p.url)
                .filter(|rt| self.comparison_bound(&p, rt))
                .ok_or_else(stale)?;
            // Keep this guard alive across both the generation check and
            // SQLite commit. Do not reacquire client locks inside the store.
            let binding = self.comparison_guard(&p.url, rt)?;
            if binding.stamp() != p.binding {
                return Err(stale());
            }
            if let Some(selected) = choice {
                gate.pending = None;
                if !matches!(&p.step,Step::Compared(original) if original==&offer)
                    || !self.store.confirm_enrollment(
                        &p.url,
                        &p.account,
                        &p.expected,
                        &offer,
                        &selected,
                        unix_ms(),
                        || Instant::now() < p.expires,
                    )?
                {
                    return Err(stale());
                }
                rt.kick.clone()
            } else {
                if self.store.enrollment_state(&p.url, &p.account)?.as_ref() != Some(&p.expected)
                    || Instant::now() >= p.expires
                {
                    return Err(stale());
                }
                let choices = offer.choices.clone();
                gate.pending.as_mut().ok_or_else(stale)?.step = Step::Compared(offer);
                return Ok(choices);
            }
        };
        kick.notify_one();
        self.body_changed.notify_one();
        self.host.event(Event::Hub { url: p.url });
        Ok(Vec::new())
    }
}

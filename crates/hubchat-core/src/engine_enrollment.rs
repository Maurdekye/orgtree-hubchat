//! Local, single-use comparisons. No surface is enabled in a shipped
//! build until operator public history and runtime verification are ready.
use super::*;
use crate::rt::Instant;
use crate::store::{Comparison, Offer, PinState};

pub(crate) const RETAINED_COPY_READS_V1: &str = "retained_copy_reads_v1";
pub(crate) const CORE_ROUTE_ENROLLMENT_COMPILED: bool =
    cfg!(any(test, feature = "route-enrollment"));
const TTL: Duration = Duration::from_secs(120);

pub(crate) const fn route_enrollment_conjunction(
    core_compiled: bool,
    shell_opted_in: bool,
) -> bool {
    core_compiled && shell_opted_in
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
    /// Both the core crate's opt-in build gate AND this Engine instance's
    /// explicit shell opt-in must be enabled. `Engine::new` defaults shell
    /// opt-in to `false`, so Cargo feature unification alone can never enable
    /// enrollment, confirmation, existing pins, automatic grants, or retries on
    /// a non-opted-in shell.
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
        #[cfg(test)]
        let h = if self.allow_open_comparison_fixture {
            client.comparison_health_open_fixture_for_test().await
        } else {
            client.comparison_health().await
        }
        .map_err(|_| stale())?;
        #[cfg(not(test))]
        let h = client.comparison_health().await.map_err(|_| stale())?;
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

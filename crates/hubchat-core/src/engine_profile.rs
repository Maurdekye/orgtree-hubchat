//! Our profile on every device (Orgtree docket
//! hubchat-contacts-display-names-keep-resetting-to; user 2026-11-29 16:05Z:
//! "people's names seem to get reset often on hubchat. ill see them set their
//! name, and then itll return to just mimicking their id"; 16:08Z: "the most
//! recently set name for a given identity propogates to all other devices
//! hosting it over the mailhub"; 16:10Z: "same for all profile changes, incl.
//! picture, bio, and language").
//!
//! **The bug**: every hub session starts by registering again, carrying this
//! device's profile; the name and about line were written here only when the
//! person edited them here, so another of their devices, with an old or empty
//! name, put it back on its next reconnect.
//!
//! **Times**: each field keeps when it was set (`profile.name_at`,
//! `profile.about_at`, unix ms by this device's clock), stamped when the
//! person changes it here. Registers and profile changes carry them; a hub
//! with the feature `profile_at` (Mail hub 2.6.1) keeps the newest value of
//! each field and says it, with its time, on our own roster entry.
//!
//! **Heard**: our own roster entry with a newer time than ours is a change
//! made on another of our devices: this device takes it as its own (kept,
//! shown, carried on its next register). On a hub without times this device
//! takes what the hub has unless it owes the hub a change made here; before
//! registering there, it reads its own entry first (the directory), so it
//! never puts an old name back.
//!
//! **Told**: a change here is owed to every saved hub (`profile.owed.<url>`)
//! and told at once to each connected one, and by each hub's sync before its
//! next request (`tell_profile`) until a hub takes it.

use super::{unix_ms, Engine, Event};
use crate::hub::RosterEntry;
use crate::{HubClient, Result};

const NAME: &str = "profile.name";
const ABOUT: &str = "profile.about";
const NAME_AT: &str = "profile.name_at";
const ABOUT_AT: &str = "profile.about_at";

pub(crate) fn profile_owed_key(url: &str) -> String {
    format!("profile.owed.{url}")
}

impl Engine {
    fn meta_ms(&self, key: &str) -> Option<i64> {
        self.store.meta(key).ok().flatten().and_then(|v| v.parse().ok())
    }

    /// When our name and our about line were set, as this device knows.
    pub fn profile_times(&self) -> (Option<i64>, Option<i64>) {
        (self.meta_ms(NAME_AT), self.meta_ms(ABOUT_AT))
    }

    /// The person changed their profile here: each field that changed gets
    /// this moment as its time, and every saved hub is owed it. A field left
    /// as it was keeps its time, or none: an unchanged empty field is no
    /// clear, and an unchanged old value is not made new (@rig-sol-b
    /// mc97d93eba410).
    pub(super) fn stamp_profile(&self, name: &str, about: &str) -> Result<()> {
        let now = unix_ms() as i64;
        {
            let mut p = self.profile.lock().unwrap();
            if p.org_name != name {
                self.store.set_meta(NAME_AT, &now.to_string())?;
            }
            if p.blurb != about {
                self.store.set_meta(ABOUT_AT, &now.to_string())?;
            }
            p.org_name = name.to_owned();
            p.blurb = about.to_owned();
        }
        self.store.set_meta(NAME, name)?;
        self.store.set_meta(ABOUT, about)?;
        for h in self.store.hubs()? {
            self.store.set_meta(&profile_owed_key(&h.url), "1")?;
        }
        Ok(())
    }

    /// Our own roster entry as a hub says it (a register answer, a roster, a
    /// sync): a newer field is a change made on another of our devices, and
    /// becomes ours. Entries of others are not ours to hear.
    pub(crate) fn heard_own_entry(&self, url: &str, e: &RosterEntry) -> Result<()> {
        if e.slug != self.me.address() {
            return Ok(());
        }
        let owed = self.store.meta(&profile_owed_key(url))?.is_some();
        let (name_at, about_at) = self.profile_times();
        let (mut changed, mut owe) = (false, false);
        {
            let mut guard = self.profile.lock().unwrap();
            let p = &mut *guard;
            for (mine, mine_at, theirs, theirs_at, at_key) in [
                (&mut p.org_name, name_at, &e.org_name, e.name_at, NAME_AT),
                (&mut p.blurb, about_at, &e.blurb, e.about_at, ABOUT_AT),
            ] {
                let h = hear_field(mine, mine_at, theirs, theirs_at, owed);
                if let Some(v) = h.take {
                    *mine = v;
                    changed = true;
                }
                if let Some(t) = h.time {
                    self.store.set_meta(at_key, &t.to_string())?;
                }
                owe |= h.owe;
            }
            if changed {
                self.store.set_meta(NAME, &p.org_name)?;
                self.store.set_meta(ABOUT, &p.blurb)?;
            }
        }
        if owe && !owed {
            self.store.set_meta(&profile_owed_key(url), "1")?;
            self.status_wake.notify_waiters();
        }
        if changed {
            self.host.event(Event::Profile);
        }
        Ok(())
    }

    /// Before registering on a hub without times: our own entry there, read
    /// first, so a register never puts an old name back (unless a change made
    /// here is owed to it). A hub that does not know us yet says nothing.
    pub(super) async fn read_own_entry(&self, client: &HubClient, url: &str, features: &[String]) -> Result<()> {
        let has = |f: &str| features.iter().any(|x| x == f);
        if has("profile_at") || !has("directory") || self.store.meta(&profile_owed_key(url))?.is_some() {
            return Ok(());
        }
        match client.own_entry(&self.me).await {
            Ok(Some(e)) => self.heard_own_entry(url, &e),
            Ok(None) => Ok(()),
            Err(e) if e.status().is_some() => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// A register on this hub carried our profile: it owes us nothing more,
    /// unless a field is a clearing (empty, with a time). A register never
    /// blanks a field on the hub (Mail hub 2.6.1), so a clear made here
    /// offline stays owed and the profile change after it (`tell_profile`)
    /// carries it.
    pub(super) fn profile_registered(&self, url: &str) -> Result<()> {
        let (name_at, about_at) = self.profile_times();
        let p = self.profile();
        let clears = (p.org_name.is_empty() && name_at.is_some()) || (p.blurb.is_empty() && about_at.is_some());
        if clears {
            return Ok(());
        }
        self.store.delete_meta(&profile_owed_key(url))
    }

    /// Tell the hub our profile when it is owed (each sync calls this before
    /// its request, and a change here calls it for each connected hub). Taken
    /// or refused (a 4xx): owed no longer, and the hub's answer (its winners)
    /// is heard. A server error waits for the next turn; a network failure
    /// ends the session.
    pub(super) async fn tell_profile(&self, client: &HubClient, url: &str, features: &[String]) -> Result<()> {
        let owed_key = profile_owed_key(url);
        if self.store.meta(&owed_key)?.is_none() {
            return Ok(());
        }
        let has = |f: &str| features.iter().any(|x| x == f);
        let profile = self.profile();
        let (name_at, about_at) = self.profile_times();
        let r = if has("profile") {
            // on a hub with times a field without one is not sent: it was
            // never changed here, and an untimed value counts there as made now
            let timed = has("profile_at");
            let name = (!timed || name_at.is_some()).then_some(profile.org_name.as_str());
            let about = (!timed || about_at.is_some()).then_some(profile.blurb.as_str());
            client.set_profile_timed(&self.me, name, about, name_at, about_at).await
        } else {
            // older hubs refresh the fields on registering again
            let mut p = profile.clone();
            if p.kind == "person" && !has("person") {
                p.kind = "chat".into();
            }
            client.register_timed(&self.me, &p, name_at, about_at).await.map(|_| None)
        };
        match r {
            Ok(winner) => {
                self.store.delete_meta(&owed_key)?;
                if let Some(e) = winner {
                    self.heard_own_entry(url, &e)?;
                }
                Ok(())
            }
            Err(e) => match e.status() {
                Some(400..=499) => self.store.delete_meta(&owed_key),
                Some(_) => Ok(()),
                None => Err(e),
            },
        }
    }
}

/// What hearing one field of our own entry does.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Heard {
    /// The hub's value becomes ours.
    pub take: Option<String>,
    /// This becomes the field's time here.
    pub time: Option<i64>,
    /// Ours is newer: the hub is owed it.
    pub owe: bool,
}

/// One field of our own entry against ours. `theirs_at`: `None` from a hub
/// without times, `Some(None)` from one that has no time for it, `Some(t)`.
/// `owed`: a change made here is on its way to this hub.
pub(crate) fn hear_field(mine: &str, mine_at: Option<i64>, theirs: &str, theirs_at: Option<Option<i64>>, owed: bool) -> Heard {
    let differs = mine != theirs;
    match theirs_at {
        // the newer value wins, an empty one too: a hub never stores an empty
        // value with a time from a register, so it is a clearing made on
        // another device (@rig-sol-b m876cdd47112b)
        Some(Some(t)) if mine_at.is_none_or(|m| t > m) => Heard {
            take: differs.then(|| theirs.to_owned()),
            time: (mine_at != Some(t)).then_some(t),
            owe: false,
        },
        Some(Some(t)) => Heard { owe: differs && mine_at.is_some_and(|m| m > t), ..Heard::default() },
        // a hub with times that has none for this field: a time of ours is newer
        Some(None) if mine_at.is_some() => Heard { owe: differs, ..Heard::default() },
        // no times to compare: what the hub has, unless a change made here is on its way
        _ if !owed && !theirs.is_empty() && differs => Heard { take: Some(theirs.to_owned()), ..Heard::default() },
        _ => Heard::default(),
    }
}

//! Which hubs still need a thread (docs/multi-hub-v1.md, "One thread on several hubs").
//! The app keeps what it owes each hub, makes the thread with `POST /api/threads` and
//! retries; this only decides.

/// What the app knows about one hub, for one contact and thread name.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub hub: &'a str,
    /// The hub has `threads` and `message_copies_v1`; `None` while it hasn't answered.
    pub able: Option<bool>,
    /// The contact's owner token there (`picture_owner`, or `peer_owner` of the thread);
    /// `None`: the hub doesn't list the contact.
    pub owner: Option<&'a str>,
    /// The hub's copy of the thread, if it holds one.
    pub copy: Option<Kept>,
}

#[derive(Clone, Copy, Debug)]
pub struct Kept {
    pub open: bool,
    /// The hub's `state_at`, moved to one common clock. `None` counts as older than any.
    pub state_at_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Make the thread there now.
    Make,
    /// Not now: the hub hasn't answered, or the thread is closed. Ask again later.
    Wait,
    /// The hub has it, can't have it, or it would be another person's thread there.
    /// Forget what is owed to that hub.
    Nothing,
}

/// Whether `hub` needs the thread that the other `places` hold.
///
/// A hub that dropped its copy counts as one that never had it: forget the copy, and ask
/// again when someone writes in the thread.
pub fn need(hub: &str, places: &[Place<'_>]) -> Need {
    let Some(target) = places.iter().find(|p| p.hub == hub && p.copy.is_none()) else { return Need::Nothing };
    let holders: Vec<_> = places.iter().filter_map(|p| Some((p, p.copy?))).collect();
    let mut owners = holders.iter().filter_map(|(p, _)| p.owner);
    let Some(owner) = owners.next() else { return Need::Nothing };
    if owners.any(|o| o != owner) || target.able == Some(false) {
        return Need::Nothing;
    }
    if target.able.is_none() {
        return Need::Wait;
    }
    if target.owner != Some(owner) {
        return Need::Nothing;
    }
    let newest = holders.iter().map(|(_, c)| c.state_at_ms).max().flatten();
    // open wins a tie
    if holders.iter().any(|(_, c)| c.open && c.state_at_ms == newest) {
        Need::Make
    } else {
        Need::Wait
    }
}

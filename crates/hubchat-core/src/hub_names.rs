//! A hub's short name in feed mentions (contract-clarifications K18 as replaced on 2026-12-29;
//! docs/feeds.md): `@feed:star-hub/shop-app`, with digits of the hub's id only when two of the
//! writer's hubs share the name (`star-hub_c4d1e2`). A hub that announces none, and every mention
//! written before, has the id form (`96f6f426`). Which hub a mention in someone else's text names
//! is `engine_feeds.rs` `mention_hubs`. Pinned by the feeds team's shared fixture
//! (tools/feed-mention-fixture.json); the window's twin is src/lib/feedkey.ts.

use serde::{Deserialize, Serialize};

/// The longest short name.
const NAME_MAX: usize = 32;
/// The most earlier names a hub tells.
const FORMER_MAX: usize = 10;

fn hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A hub id as mentions compare it: lowercase, without hyphens.
pub(crate) fn id_digits(hub_id: &str) -> String {
    hub_id.to_ascii_lowercase().replace('-', "")
}

/// Whether `s` can be a hub's short name. Never 8 or more characters that are all hex digits:
/// that is the start of an id.
pub fn valid_hub_slug(s: &str) -> bool {
    s.len() <= NAME_MAX && crate::chat::valid_thread(s) && !(s.len() >= 8 && hex(s))
}

/// The names a hub announces in `/healthz`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubNames {
    pub slug: Option<String>,
    /// Its earlier ones, the latest first; mentions written with them keep working.
    #[serde(default)]
    pub former: Vec<String>,
    /// The hub never told this device: it may have any name. (One that told none is an older hub.)
    #[serde(skip)]
    pub unknown: bool,
}

impl HubNames {
    pub fn unknown() -> Self {
        Self { unknown: true, ..Self::default() }
    }
    /// What a hub said, without anything that isn't a short name.
    pub fn heard(slug: Option<&str>, former: &[String]) -> Self {
        let Some(slug) = slug.filter(|s| valid_hub_slug(s)) else { return Self::default() };
        Self {
            slug: Some(slug.to_owned()),
            former: former.iter().filter(|s| valid_hub_slug(s)).take(FORMER_MAX).cloned().collect(),
            unknown: false,
        }
    }
    pub(crate) fn has(&self, name: &str) -> bool {
        self.slug.as_deref() == Some(name) || self.former.iter().any(|f| f == name)
    }
}

/// The hub part of a mention, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HubPart {
    /// Digits of the hub's id, alone or after a name: the id decides, the name is for people.
    Id(String),
    /// The short name alone.
    Name(String),
}

impl HubPart {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        if (8..=32).contains(&s.len()) && hex(s) {
            return Some(Self::Id(s.into()));
        }
        match s.split_once('_') {
            Some((name, id)) => (valid_hub_slug(name) && (6..=32).contains(&id.len()) && hex(id)).then(|| Self::Id(id.into())),
            None => valid_hub_slug(s).then(|| Self::Name(s.into())),
        }
    }
}

/// The hub part a writer puts in a mention of a feed on `hub_id`. `mine`: the writer's hubs, one
/// entry per saved address (the id is empty while it isn't known).
pub fn mention_hub(hub_id: &str, mine: &[(String, HubNames)]) -> String {
    let own = id_digits(hub_id);
    // one hub saved under two addresses and known through one is known
    let unknown = |id: &str| !mine.iter().any(|(i, n)| !id.is_empty() && id_digits(i) == id_digits(id) && !n.unknown);
    let digits = |from: usize, others: &[String]| {
        let mut n = from;
        while n < 32 && n < own.len() && others.iter().any(|o| o.get(..n) == own.get(..n)) {
            n += 4;
        }
        own.chars().take(n.min(32)).collect::<String>()
    };
    let is_own = |id: &str| id_digits(id) == own;
    let others = |fits: &dyn Fn(&str, &HubNames) -> bool| -> Vec<String> {
        mine.iter().filter(|(id, n)| !is_own(id) && fits(id, n)).map(|(id, _)| id_digits(id)).collect()
    };
    match mine.iter().filter(|(id, _)| is_own(id)).find_map(|(_, n)| n.slug.as_deref()) {
        None => digits(8, &others(&|_, _| true)),
        Some(name) => match others(&|id, n| n.has(name) || unknown(id)) {
            same if same.is_empty() => name.to_owned(),
            same => format!("{name}_{}", digits(6, &same)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_fixtures_short_names() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../tools/feed-mention-fixture.json")).unwrap();
        for (s, ok) in fx["hub_slug"].as_object().unwrap() {
            assert_eq!(valid_hub_slug(s), ok.as_bool().unwrap(), "{s:?}");
        }
    }

    #[test]
    fn what_a_hub_announces_is_checked_before_it_is_kept() {
        let many: Vec<String> = (0..12).map(|i| format!("old-{i}")).chain(["Bad name".into(), "deadbeef".into()]).collect();
        let n = HubNames::heard(Some("star-hub"), &many);
        assert_eq!((n.slug.as_deref(), n.former.len()), (Some("star-hub"), 10));
        assert_eq!(HubNames::heard(Some("deadbeef"), &["office".into()]), HubNames::default());
    }
}

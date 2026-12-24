//! Our own other devices: where they are, and whether one of them misses a message
//! (docs/multi-hub.md, "Our own devices"). The shared `Book` weighs them when it chooses hubs.
use super::engine_legs::HubRoute;
use super::*;
use crate::store::OwnDeviceSeen;
use orgtree_mailhub_routing::sender::{Book, OwnDevice, Way};

/// How often a hub is asked for our devices. The `Book` stops counting them after an hour without
/// a list from a connected hub.
const ASK_EVERY: Duration = Duration::from_secs(5 * 60);
const ASK_AGAIN: Duration = Duration::from_secs(60);

impl Engine {
    /// Keep `url`'s list of our devices current for as long as its session runs beside this. Never ends.
    pub(super) async fn follow_own_devices(&self, client: &HubClient, url: &str, features: &[String]) {
        loop {
            let again = match self.read_own_devices(client, url, features).await {
                Ok(()) => ASK_EVERY,
                // the last list stands
                Err(e) => {
                    crate::diag::failure(&format!("reading our devices on {}", crate::diag::tag("hub", url)), &e);
                    ASK_AGAIN
                }
            };
            crate::rt::time::sleep(again).await;
        }
    }

    async fn read_own_devices(&self, client: &HubClient, url: &str, features: &[String]) -> Result<()> {
        let listed = if features.iter().any(|f| f == "devices") {
            match client.devices(&self.me).await {
                Err(e) if e.status() == Some(404) => Vec::new(),
                r => r?,
            }
        } else {
            Vec::new()
        };
        let heard = unix_ms();
        let hub_now = heard as i64 + self.offset(url);
        let ago = |at: &str| crate::store::history_ms(at).map(|at| hub_now.saturating_sub(at).max(0) as u64);
        let list: Vec<OwnDeviceSeen> = listed
            .into_iter()
            .filter_map(|d| {
                let signed_out_ago_ms = match &d.signed_out_at {
                    Some(at) => Some(ago(at)?),
                    None => None,
                };
                Some(OwnDeviceSeen { seen_ago_ms: ago(d.last_seen.as_deref()?)?, signed_out_ago_ms, id: d.device_id })
            })
            .collect();
        self.store.keep_own_devices(url, &list, heard)
    }

    /// Tell the `Book` every hub's last list. `known`: the hubs of this choice, as (address, the name
    /// it goes by there).
    pub(super) fn heed_own_devices(&self, book: &mut Book, known: &[(&str, &str)], now: u64) -> Result<()> {
        let (this, _) = self.device();
        let mut told = self.own_told.lock().unwrap();
        let mut before = std::mem::take(&mut *told);
        for (url, heard, list) in self.store.own_devices()? {
            let hub = match known.iter().find(|(u, _)| *u == url) {
                Some((_, id)) => (*id).to_owned(),
                None => self.store.trusted_hub_id(&url)?.unwrap_or(url),
            };
            let list: Vec<OwnDevice<'_>> =
                list.iter().map(|d| OwnDevice { id: &d.id, seen_ago_ms: d.seen_ago_ms, signed_out_ago_ms: d.signed_out_ago_ms }).collect();
            book.own_devices(&hub, &this, &list, unix_ms().saturating_sub(heard), now);
            before.remove(&hub);
            told.insert(hub);
        }
        // removed since, or it goes by another name now
        for hub in before {
            book.own_devices(&hub, &this, &[], 0, now);
        }
        Ok(())
    }

    /// `m` goes to `hubs`: note whether one of our devices misses it though another hub that could
    /// take it reaches that device. Shown in Message info (`own_short`).
    pub(super) fn note_own_short(&self, m: &Message, hubs: &[String], ways: &[(String, String, bool)]) -> Result<()> {
        let now = self.route_now();
        let known: Vec<(&str, &str)> = ways.iter().map(|(url, id, _)| (url.as_str(), id.as_str())).collect();
        let list: Vec<Way<'_>> = ways
            .iter()
            .map(|(url, id, up)| Way {
                hub: id,
                endpoint: url,
                usable: *up,
                quoted: false,
                recent: false,
                wrote_here: false,
                online: Default::default(),
                to_owner: None,
                limit: None,
            })
            .collect();
        let taken: Vec<&str> = known.iter().filter(|(url, _)| hubs.iter().any(|h| h == url)).map(|(_, id)| *id).collect();
        let short = {
            let mut book = self.book.lock().unwrap();
            self.heed_own_devices(&mut book, &known, now)?;
            book.misses_own(&list, &taken, now)
        };
        self.store.note_own_short(&m.id, short)
    }

    /// The hub a new thread with `contact` is made on: the one a message would go to first. None: the
    /// usual one, as for a contact with a priority hub.
    pub(super) fn thread_first_on(&self, contact: &str, usual: Option<&HubRoute>) -> Result<Option<String>> {
        if self.store.send_hub(contact)?.is_some() {
            return Ok(None);
        }
        let Some((usual, ..)) = usual else { return Ok(None) };
        Ok(self.would_take(contact, usual, |url| self.has_threads(url))?.into_iter().next())
    }
}

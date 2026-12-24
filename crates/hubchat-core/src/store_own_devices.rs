//! Where this account's other devices are, as each hub last said, and the messages one of them
//! misses (docs/multi-hub.md, "Our own devices").
use super::*;

/// One of the account's devices on one hub. Times are how long before the list was read, by that
/// hub's clock.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct OwnDeviceSeen {
    pub id: String,
    pub seen_ago_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_out_ago_ms: Option<u64>,
}

impl Store {
    /// `hub`'s list of this account's devices, read at `heard_ms` (Unix), in place of its last one.
    pub(crate) fn keep_own_devices(&self, hub: &str, list: &[OwnDeviceSeen], heard_ms: u64) -> Result<()> {
        let list = serde_json::to_string(list).map_err(|e| Error::Store(e.to_string()))?;
        // a hub that was removed meanwhile keeps nothing
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO own_devices(hub,heard_ms,list) SELECT url,?2,?3 FROM hubs WHERE url=?1",
                params![hub, heard_ms, list],
            )
            .map(|_| ())
        })
    }

    /// Each hub's last list, with when it was read.
    pub(crate) fn own_devices(&self) -> Result<Vec<(String, u64, Vec<OwnDeviceSeen>)>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT hub,heard_ms,list FROM own_devices ORDER BY hub")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
            rows.map(|r| r.map(|(hub, at, list)| (hub, at, serde_json::from_str(&list).unwrap_or_default()))).collect()
        })
    }

    /// Whether one of our own devices misses `id`, though another hub would reach it.
    pub(crate) fn note_own_short(&self, id: &str, short: bool) -> Result<()> {
        let sql = if short { "INSERT OR IGNORE INTO send_own_short(id) VALUES(?)" } else { "DELETE FROM send_own_short WHERE id=?" };
        self.with(|c| c.execute(sql, [id]).map(|_| ()))
    }

    /// The hub that brought the contact's own newest message in this chat (`last_send_hub` counts ours too).
    pub(crate) fn last_heard_hub(&self, peer: &str) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT hub FROM messages WHERE peer=? AND outgoing=0 AND hub IS NOT NULL ORDER BY created_at DESC, id DESC LIMIT 1",
                [peer],
                |r| r.get(0),
            )
            .optional()
        })
    }

    /// Whether `hub` shows `address` online, and whether it is an organization.
    pub(crate) fn online_on(&self, hub: &str, address: &str) -> Result<(bool, bool)> {
        self.with(|c| {
            c.query_row("SELECT online, kind FROM roster WHERE hub=? AND address=?", [hub, address], |r| {
                Ok((r.get(0)?, crate::kinds::base_kind(&r.get::<_, String>(1)?) == "org"))
            })
            .optional()
            .map(Option::unwrap_or_default)
        })
    }
}

//! Deferred copies are not visible or acknowledged. A capped queue holds
//! the original live/history and privacy decisions across cursor advances.
//! A full queue fails admission so the hub retains the previous cursor.
use super::*;

pub(crate) struct PendingCopy {
    pub token: String,
    pub message: SyncedMessage,
    pub offset: i64,
    pub live: bool,
    pub at: Option<String>,
    pub public_reads: bool,
    pub latch: bool,
    pub notify: bool,
    pub quiet: bool,
}

pub(super) fn defer(
    tx: &Connection,
    hub: &str,
    me: &str,
    m: &SyncedMessage,
    offset: i64,
    live: bool,
    delivery: Option<&Delivery<'_>>,
) -> rusqlite::Result<()> {
    let raw = serde_json::to_string(m).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let token = uuid::Uuid::new_v4().to_string();
    let d = delivery;
    let key = store_feeds::hub_id_key(hub);
    let incarnation = match m.thread.as_deref() {
        Some(name) => {
            let peer = if me == m.env.from {
                &m.env.to
            } else {
                &m.env.from
            };
            store_threads::of(tx, peer, name)?
        }
        None => None,
    };
    tx.execute("INSERT INTO route_pending(hub,id,uuid,token,digest,envelope,received_offset,live,
        ack_at,public_reads,latch,notify,quiet,long_body,thread_of) VALUES(?1,?2,COALESCE((SELECT value FROM meta WHERE key=?3),''),
        ?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
        ON CONFLICT(hub,id) DO UPDATE SET token=excluded.token,envelope=excluded.envelope,long_body=excluded.long_body,
        live=MAX(live,excluded.live),ack_at=COALESCE(ack_at,excluded.ack_at),
        public_reads=CASE WHEN ack_at IS NULL THEN excluded.public_reads ELSE public_reads END,
        latch=MAX(latch,excluded.latch)
        WHERE route_pending.digest=excluded.digest AND (route_pending.uuid='' OR route_pending.uuid=excluded.uuid)",
        params![hub,m.env.id,key,token,m.content_digest,raw,offset,live,d.map(|d|d.at),
            d.is_some_and(|d|d.public_reads),d.is_some_and(|d|d.latch_unread),
            d.is_some_and(|d|d.notify),d.is_some_and(|d|d.quiet),m.body_bytes.is_some(),incarnation])?;
    let full: bool = tx.query_row(
        "SELECT count(*)>256 OR coalesce(sum(length(CAST(envelope AS BLOB))),0)>16777216
        FROM route_pending WHERE hub=?",
        [hub],
        |r| r.get(0),
    )?;
    if full {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
            Some("Deferred message capacity reached".into()),
        ));
    }
    Ok(())
}

impl Store {
    pub(crate) fn routed_or_pending(&self, id: &str) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1
            UNION ALL SELECT 1 FROM route_pending WHERE id=?1)",
                [id],
                |r| r.get(0),
            )
        })
    }

    pub(crate) fn pending_copies(&self, hub: &str, now: u64) -> Result<Vec<PendingCopy>> {
        self.due_copies(hub, now, false)
    }

    pub(crate) fn due_copies(&self, hub: &str, now: u64, long: bool) -> Result<Vec<PendingCopy>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT token,envelope,received_offset,live,ack_at,public_reads,latch,notify,quiet
                FROM route_pending p JOIN meta u ON u.key='hub.hub_id.'||p.hub
                WHERE p.hub=? AND (p.uuid='' OR p.uuid=u.value) AND retry_at<=? AND long_body=?
                ORDER BY retry_at,id LIMIT 8",
            )?;
            let rows = st.query_map(params![hub, now, long], |r| {
                Ok(PendingCopy {
                    token: r.get(0)?,
                    message: serde_json::from_str(&r.get::<_, String>(1)?)
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                    offset: r.get(2)?,
                    live: r.get(3)?,
                    at: r.get(4)?,
                    public_reads: r.get(5)?,
                    latch: r.get(6)?,
                    notify: r.get(7)?,
                    quiet: r.get(8)?,
                })
            })?;
            rows.collect()
        })
    }

    pub(crate) fn body_candidate(&self, hub: &str, me: &str, p: &PendingCopy) -> Result<bool> {
        self.with(|c| store_routes::body_candidate(c, hub, me, p))
    }

    pub(crate) fn postpone_copy(&self, token: &str, until: u64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE route_pending SET retry_at=? WHERE token=?",
                params![until, token],
            )
            .map(|_| ())
        })
    }

    pub(crate) fn retry_copy(&self, hub: &str, me: &str, p: &PendingCopy) -> Result<UpsertOutcome> {
        let delivery = p.at.as_deref().map(|at| Delivery {
            at,
            public_reads: p.public_reads,
            latch_unread: p.latch,
            notify: p.notify,
            quiet: p.quiet,
        });
        self.upsert_synced_with_visibility_outcome(
            hub,
            me,
            &p.message,
            p.offset,
            p.live,
            delivery,
            Some(&p.token),
        )
    }
}

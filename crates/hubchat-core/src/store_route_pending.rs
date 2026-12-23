//! Deferred copies are not visible or acknowledged. A capped queue holds
//! the original live/history and privacy decisions across cursor advances.
//! A full queue takes no more: the engine notes where, and hears it again.
use super::*;

pub(crate) const WAITING_FULL: &str = "Deferred message capacity reached";
/// How many due copies one look brings.
pub(crate) const DUE_AT_ONCE: usize = 8;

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

fn pending_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PendingCopy> {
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
}

pub(super) fn defer(
    tx: &Connection,
    hub: &str,
    me: &str,
    m: &SyncedMessage,
    offset: i64,
    live: bool,
    delivery: Option<&Delivery<'_>>,
) -> rusqlite::Result<bool> {
    let raw = serde_json::to_string(m).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let full: bool = tx.query_row(
        "SELECT count(*)>=256 OR coalesce(sum(length(CAST(envelope AS BLOB))),0)+?3>16777216
        FROM route_pending WHERE hub=?1 AND id<>?2",
        params![hub, m.env.id, raw.len() as i64],
        |r| r.get(0),
    )?;
    if full {
        return Ok(false);
    }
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
        notify=CASE WHEN ack_at IS NULL THEN excluded.notify ELSE notify END,
        quiet=CASE WHEN ack_at IS NULL THEN excluded.quiet ELSE quiet END,
        thread_of=COALESCE(thread_of,excluded.thread_of),
        uuid=CASE WHEN uuid='' THEN excluded.uuid ELSE uuid END,
        latch=MAX(latch,excluded.latch)
        WHERE route_pending.digest=excluded.digest AND (route_pending.uuid='' OR route_pending.uuid=excluded.uuid)",
        params![hub,m.env.id,key,token,m.content_digest,raw,offset,live,d.map(|d|d.at),
            d.is_some_and(|d|d.public_reads),d.is_some_and(|d|d.latch_unread),
            d.is_some_and(|d|d.notify),d.is_some_and(|d|d.quiet),m.body_bytes.is_some(),incarnation])?;
    Ok(true)
}

/// What a full queue says where nothing would bring the message again.
pub(super) fn full() -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
        Some(WAITING_FULL.into()),
    )
}

/// Retire only proved mismatches. Absence of catalog data remains retryable.
/// The compact ID fence cannot confer authority over any other holder.
pub(super) fn terminal(
    c: &Connection,
    hub: &str,
    me: &str,
    m: &SyncedMessage,
) -> rusqlite::Result<bool> {
    if m.body_bytes
        .is_some_and(|n| n > crate::engine::LONG_BODY_FETCH_MAX)
    {
        return Ok(true);
    }
    let Some(name) = m.thread.as_deref() else {
        return Ok(false);
    };
    let Some(reference) = m.thread_ref.as_deref() else {
        return Ok(false);
    };
    let peer = if m.env.from == me {
        &m.env.to
    } else {
        &m.env.from
    };
    let Some(of) = store_threads::of(c, peer, name)?.filter(|x| !x.is_empty()) else {
        return Ok(false);
    };
    let mismatched:bool=c.query_row(
        "SELECT EXISTS(SELECT 1 FROM threads WHERE contact=?1 AND thread=?2 AND hub=?3 AND stale=0 AND id<>?4)
         OR EXISTS(SELECT 1 FROM route_pending WHERE hub=?3 AND id=?5 AND thread_of IS NOT NULL AND thread_of<>'' AND thread_of<>?6)",
        params![peer,name,hub,reference,m.env.id,of],|r|r.get(0))?;
    if mismatched {
        return Ok(true);
    }
    let saved:Option<(String,String,Option<String>)>=c.query_row(
        "SELECT thread_of,holder_refs,(SELECT value FROM meta WHERE key='hub.hub_id.'||?2) FROM routed_mail WHERE id=?1",
        params![m.env.id,hub],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    if let Some((original, refs, uuid)) = saved {
        if original != of {
            return Ok(true);
        }
        if let Some(uuid) = uuid {
            let refs: serde_json::Value = serde_json::from_str(&refs).unwrap_or_default();
            if refs[uuid].as_str().is_some_and(|r| r != reference) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(super) fn retire(
    c: &Connection,
    hub: &str,
    id: &str,
    token: Option<&str>,
) -> rusqlite::Result<()> {
    if let Some(token) = token {
        if c.execute(
            "DELETE FROM route_pending WHERE hub=? AND id=? AND token=?",
            params![hub, id, token],
        )? == 0
        {
            return Ok(());
        }
    }
    // Never poison an existing ordinary non-routed message ID into route_retired.
    c.execute(
        "INSERT OR IGNORE INTO route_retired(id)
         SELECT ?1 WHERE NOT EXISTS(
             SELECT 1 FROM messages WHERE id=?1
               AND NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1)
         )",
        [id],
    )?;
    Ok(())
}

/// Recheck the original token and occurrence under the upsert transaction.
/// A verified history replacement inherits the first live privacy decision.
pub(super) struct Waiting {
    pub token: String,
    pub digest: String,
    pub uuid: String,
    pub thread_ref: Option<String>,
    pub live: bool,
    pub at: Option<String>,
    pub public_reads: bool,
    pub latch: bool,
    pub notify: bool,
    pub quiet: bool,
    pub long: bool,
    pub preview_seen: bool,
}
pub(super) fn waiting(c: &Connection, hub: &str, id: &str) -> rusqlite::Result<Option<Waiting>> {
    c.query_row("SELECT token,digest,uuid,json_extract(envelope,'$.thread_ref'),live,ack_at,public_reads,latch,notify,quiet,long_body,preview_seen
        FROM route_pending WHERE hub=? AND id=?",[hub,id],|r|Ok(Waiting{
            token:r.get(0)?,digest:r.get(1)?,uuid:r.get(2)?,thread_ref:r.get(3)?,live:r.get(4)?,
            at:r.get(5)?,public_reads:r.get(6)?,latch:r.get(7)?,notify:r.get(8)?,quiet:r.get(9)?,long:r.get(10)?,preview_seen:r.get(11)?,
        })).optional()
}

pub(super) fn is_any_route_table_id_tx(c: &Connection, id: &str) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1
            UNION ALL SELECT 1 FROM route_pending WHERE id=?1
            UNION ALL SELECT 1 FROM route_retired WHERE id=?1
            UNION ALL SELECT 1 FROM route_removed WHERE id=?1)",
        [id],
        |r| r.get(0),
    )
}

impl Store {
    pub(crate) fn is_any_route_table_id(&self, id: &str) -> Result<bool> {
        self.with(|c| is_any_route_table_id_tx(c, id))
    }

    pub(crate) fn routed_or_pending(&self, id: &str) -> Result<bool> {
        self.is_any_route_table_id(id)
    }

    pub(crate) fn due_copies_tx(
        tx: &rusqlite::Transaction<'_>,
        hub: &str,
        now: u64,
        long: bool,
        auth: store_routes::RouteReadAuth<'_>,
    ) -> rusqlite::Result<Vec<PendingCopy>> {
        let store_routes::RouteReadAuth::Authorized { uuid } = auth else {
            return Ok(Vec::new());
        };
        if store_routes::local_uuid(tx, hub)?.as_deref() != Some(uuid)
            || !store_routes::trust::enrolled(tx, hub, uuid)?
        {
            return Ok(Vec::new());
        }
        // A replacement UUID cannot process the former instance's jobs.
        // Never retire an existing ordinary non-routed message ID.
        let gone = "SELECT id FROM route_pending WHERE hub=?1 AND uuid<>'' AND uuid<>
            (SELECT value FROM meta WHERE key='hub.hub_id.'||?1)";
        tx.execute(
            &format!(
                "INSERT OR IGNORE INTO route_retired(id)
                 SELECT id FROM ({gone}) g
                 WHERE NOT EXISTS(
                     SELECT 1 FROM messages WHERE id=g.id
                       AND NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=g.id)
                 )"
            ),
            [hub],
        )?;
        tx.execute(
            &format!("DELETE FROM route_pending WHERE hub=?1 AND id IN ({gone})"),
            [hub],
        )?;
        let mut st = tx.prepare(
            "SELECT token,envelope,received_offset,live,ack_at,public_reads,latch,notify,quiet
            FROM route_pending p JOIN meta u ON u.key='hub.hub_id.'||p.hub
            WHERE p.hub=? AND (p.uuid='' OR p.uuid=u.value) AND retry_at<=? AND long_body=?
            ORDER BY retry_at,p.rowid LIMIT ?",
        )?;
        let rows = st.query_map(params![hub, now, long, DUE_AT_ONCE as i64], pending_row)?;
        rows.collect()
    }

    #[cfg(test)]
    pub(crate) fn pending_copies(&self, hub: &str, now: u64) -> Result<Vec<PendingCopy>> {
        self.due_copies(hub, now, false)
    }

    #[cfg(test)]
    pub(crate) fn due_copies(&self, hub: &str, now: u64, long: bool) -> Result<Vec<PendingCopy>> {
        self.with(|c| {
            let tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => store_routes::RouteReadAuth::Authorized { uuid: u },
                None => store_routes::RouteReadAuth::Unauthorized,
            };
            let rows = Self::due_copies_tx(&tx, hub, now, long, auth)?;
            tx.commit()?;
            Ok(rows)
        })
    }

    pub(crate) fn body_candidate_tx(
        tx: &rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        p: &PendingCopy,
        auth: store_routes::RouteReadAuth<'_>,
    ) -> rusqlite::Result<bool> {
        let store_routes::RouteReadAuth::Authorized { uuid } = auth else {
            return Ok(false);
        };
        if store_routes::local_uuid(tx, hub)?.as_deref() != Some(uuid)
            || !store_routes::trust::enrolled(tx, hub, uuid)?
        {
            return Ok(false);
        }
        let ordinary_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1)
                AND NOT EXISTS(SELECT 1 FROM routed_mail WHERE id=?1)",
            [&p.message.env.id],
            |r| r.get(0),
        )?;
        if ordinary_exists {
            return Ok(false);
        }
        if terminal(tx, hub, me, &p.message)? {
            retire(tx, hub, &p.message.env.id, Some(&p.token))?;
            return Ok(false);
        }
        if store_unsend::taken_back(tx, hub, me, &p.message)? {
            return Ok(false);
        }
        store_routes::body_candidate(tx, hub, me, p, auth)
    }

    #[cfg(test)]
    pub(crate) fn body_candidate(&self, hub: &str, me: &str, p: &PendingCopy) -> Result<bool> {
        self.with(|c| {
            let tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => store_routes::RouteReadAuth::Authorized { uuid: u },
                None => store_routes::RouteReadAuth::Unauthorized,
            };
            let ok = Self::body_candidate_tx(&tx, hub, me, p, auth)?;
            tx.commit()?;
            Ok(ok)
        })
    }

    pub(crate) fn postpone_copy_tx(
        tx: &rusqlite::Transaction<'_>,
        token: &str,
        until: u64,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "UPDATE route_pending SET retry_at=? WHERE token=?",
            params![until, token],
        )
        .map(|_| ())
    }

    pub(crate) fn retry_copy_tx(
        tx: &mut rusqlite::Transaction<'_>,
        hub: &str,
        me: &str,
        p: &PendingCopy,
        auth: store_routes::RouteReadAuth<'_>,
    ) -> rusqlite::Result<UpsertOutcome> {
        let delivery = p.at.as_deref().map(|at| Delivery {
            at,
            public_reads: p.public_reads,
            latch_unread: p.latch,
            notify: p.notify,
            quiet: p.quiet,
        });
        Self::upsert_synced_with_visibility_outcome_tx(
            tx,
            hub,
            me,
            &p.message,
            p.offset,
            p.live,
            delivery,
            Some(&p.token),
            auth,
        )
    }

    /// Every copy held for `hub`, admitted as ordinary single-hub mail (its
    /// key is refused: `trust::single_hub`). A copy whose message is already
    /// here, or was removed, is dropped.
    pub(crate) fn release_single_hub(&self, hub: &str, me: &str) -> Result<Vec<(PendingCopy, UpsertOutcome)>> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            if !store_routes::trust::single_hub(&tx, hub)? {
                return Ok(Vec::new());
            }
            let rows = {
                let mut st = tx.prepare(
                    "SELECT token,envelope,received_offset,live,ack_at,public_reads,latch,notify,quiet
                     FROM route_pending p JOIN meta u ON u.key='hub.hub_id.'||p.hub
                     WHERE p.hub=? AND (p.uuid='' OR p.uuid=u.value) ORDER BY p.rowid",
                )?;
                let rows = st.query_map([hub], pending_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            let mut out = Vec::new();
            for mut p in rows {
                tx.execute("DELETE FROM route_pending WHERE hub=? AND token=?", params![hub, p.token])?;
                p.message = store_routes::as_single_hub(p.message);
                let delivery = p.at.as_deref().map(|at| Delivery {
                    at,
                    public_reads: p.public_reads,
                    latch_unread: p.latch,
                    notify: p.notify,
                    quiet: p.quiet,
                });
                let done = Self::upsert_synced_with_visibility_outcome_tx(
                    &mut tx,
                    hub,
                    me,
                    &p.message,
                    p.offset,
                    p.live,
                    delivery,
                    None,
                    store_routes::RouteReadAuth::Unauthorized,
                )?;
                out.push((p, done));
            }
            tx.commit()?;
            Ok(out)
        })
    }

    #[cfg(test)]
    pub(crate) fn retry_copy(&self, hub: &str, me: &str, p: &PendingCopy) -> Result<UpsertOutcome> {
        self.with(|c| {
            let mut tx = c.transaction()?;
            let uuid = store_routes::local_uuid(&tx, hub)?;
            let auth = match uuid.as_deref() {
                Some(u) => store_routes::RouteReadAuth::Authorized { uuid: u },
                None => store_routes::RouteReadAuth::Unauthorized,
            };
            let out = Self::retry_copy_tx(&mut tx, hub, me, p, auth)?;
            tx.commit()?;
            Ok(out)
        })
    }
}

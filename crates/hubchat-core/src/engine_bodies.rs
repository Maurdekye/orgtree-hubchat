//! Reading long messages has its own bounded lane, independent of files and
//! previews. Durable admission happens in the same transaction as sync/history.
use super::*;

impl Engine {
    pub(super) async fn body_loop(self: Arc<Self>) {
        let mut workers = crate::rt::task::JoinSet::new();
        let mut active = HashMap::<crate::rt::task::Id, Option<String>>::new();
        let mut cursor = String::new();
        let mut suspended = self.suspended.subscribe();
        loop {
            while let Some(result) = workers.try_join_next_with_id() {
                self.reap_body(&mut active, result);
            }
            if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
                while let Some(result) = workers.join_next_with_id().await {
                    self.reap_body(&mut active, result);
                }
                return;
            }
            let mut more = false;
            if !*suspended.borrow_and_update() && workers.len() < 2 {
                // Use at most one of the existing two body workers for
                // deferred copies. No additional task or download pool.
                if !active.values().any(Option::is_none) {
                    if let Some((hub, client, stop, grant, pending)) = self.next_route_body() {
                        let engine = self.clone();
                        let task = workers.spawn(async move {
                            engine
                                .fetch_route_body(&hub, client, stop, grant, pending)
                                .await;
                        });
                        active.insert(task.id(), None);
                    }
                }
                if let Ok(rows) = self.store.pending_bodies(&cursor, unix_ms()) {
                    more = rows.len() == 64;
                    for row in &rows {
                        if workers.len() >= 2 {
                            break;
                        }
                        cursor = row.id.clone();
                        if active.values().flatten().any(|id| id == &row.id) {
                            continue;
                        }
                        // A message can exist on several hubs; a disconnected
                        // first route must not hide a currently connected copy,
                        // and for routed messages an unauthorized first route
                        // must not hide an authorized sibling holder.
                        let Ok(routes) = self.store.body_routes(&row.id) else {
                            continue;
                        };
                        let routed = self.store.routed(&row.id).unwrap_or(true);
                        let route = if routed {
                            if !self.route_enrollment_eligible() {
                                None
                            } else {
                                let candidates: Vec<(
                                    String,
                                    HubClient,
                                    CancelFlag,
                                    super::engine_enrollment::ReadGrant,
                                )> = {
                                    let hubs = self.hubs.lock().unwrap();
                                    routes
                                        .iter()
                                        .filter_map(|url| {
                                            let h = hubs.get(url)?;
                                            if !matches!(h.status.state, HubState::Connected) {
                                                return None;
                                            }
                                            let g = h.read_grant.clone()?;
                                            Some((url.clone(), h.client.clone(), h.stop.clone(), g))
                                        })
                                        .collect()
                                };
                                candidates.into_iter().find_map(|(url, client, stop, g)| {
                                    self.grant_still_valid(&g)
                                        .ok()
                                        .filter(|ok| *ok)
                                        .map(|_| (url, client, stop, Some(g)))
                                })
                            }
                        } else {
                            let hubs = self.hubs.lock().unwrap();
                            routes.iter().find_map(|url| {
                                hubs.get(url)
                                    .filter(|h| matches!(h.status.state, HubState::Connected))
                                    .map(|h| (url.clone(), h.client.clone(), h.stop.clone(), None))
                            })
                        };
                        let Some((hub, client, stop, grant)) = route else {
                            continue;
                        };
                        let e = self.clone();
                        let fetch = row.clone();
                        let task = workers.spawn(async move {
                            e.fetch_body(&fetch, &hub, client, stop, routed, grant)
                                .await;
                        });
                        active.insert(task.id(), Some(row.id.clone()));
                    }
                    if rows.len() < 64 {
                        cursor.clear();
                    }
                }
            }
            tokio::select! {
                result=workers.join_next_with_id(),if !workers.is_empty()=>{
                    if let Some(result)=result {self.reap_body(&mut active,result);}
                },
                _=self.body_changed.notified()=>{},
                _=suspended.changed()=>{},
                _=crate::rt::time::sleep(if more {Duration::from_millis(1)} else {Duration::from_secs(2)})=>{},
            }
        }
    }

    pub(super) fn next_route_body(
        &self,
    ) -> Option<(
        String,
        HubClient,
        CancelFlag,
        super::engine_enrollment::ReadGrant,
        crate::store::PendingCopy,
    )> {
        if !self.route_enrollment_eligible() {
            return None;
        }
        let clients: Vec<_> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(u, h)| {
                (h.status.state == HubState::Connected)
                    .then(|| h.read_grant.clone())
                    .flatten()
                    .map(|g| (u.clone(), h.client.clone(), h.stop.clone(), g))
            })
            .collect();
        let now = unix_ms();
        let me = self.me.address();
        for (url, client, stop, grant) in clients {
            if !self.grant_still_valid(&grant).unwrap_or(false) {
                continue;
            }
            let Ok(Some(rows)) = self.commit_authorized_read(&grant, |tx| {
                crate::store::Store::due_copies_tx(
                    tx,
                    &url,
                    now,
                    true,
                    crate::store::RouteReadAuth::Authorized {
                        uuid: &grant.hub_id,
                    },
                )
            }) else {
                continue;
            };
            for p in rows {
                let Ok(Some(candidate)) = self.commit_authorized_read(&grant, |tx| {
                    crate::store::Store::postpone_copy_tx(tx, &p.token, now + 30_000)?;
                    crate::store::Store::body_candidate_tx(
                        tx,
                        &url,
                        &me,
                        &p,
                        crate::store::RouteReadAuth::Authorized {
                            uuid: &grant.hub_id,
                        },
                    )
                }) else {
                    break;
                };
                if candidate {
                    return Some((url, client, stop, grant, p));
                }
            }
        }
        None
    }

    pub(super) async fn fetch_route_body(
        &self,
        url: &str,
        client: HubClient,
        stop: CancelFlag,
        grant: super::engine_enrollment::ReadGrant,
        mut p: crate::store::PendingCopy,
    ) {
        if !self.route_enrollment_eligible() || !self.grant_still_valid(&grant).unwrap_or(false) {
            return;
        }
        let mut suspended = self.suspended.subscribe();
        if *suspended.borrow_and_update() || self.stopped.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let Some(total) = p.message.body_bytes.filter(|n| *n <= LONG_BODY_FETCH_MAX) else {
            return;
        };
        let response = tokio::select! {
            biased;
            _=suspended.changed()=>return,
            r=stop.run(client.message_body(&self.me,&p.message.env.id,total))=>r,
        };
        let body = match response {
            Ok(body) => body,
            Err(e) => {
                if e.is_hub_token() {
                    self.note_hub_token_failure(url, &e);
                }
                return;
            }
        };
        if body.len() as u64 != total
            || !body.starts_with(&p.message.env.body)
            || body.starts_with(crate::link::LINK_MESSAGE_PREFIX)
            || stop.is_cancelled()
        {
            return;
        }
        p.message.env.body = body;
        p.message.body_bytes = None;
        // Recompute the immutable digest on raw UTF-8 before storing any
        // presentation transforms. Recheck token, thread and cancellation
        // under the same pre-await ReadGrant in the transaction that grants custody.
        if self.finish_pending_copy(url, &grant, &p).unwrap_or(false) {
            self.status_wake.notify_waiters();
        }
    }

    fn reap_body(
        &self,
        active: &mut HashMap<crate::rt::task::Id, Option<String>>,
        result: std::result::Result<(crate::rt::task::Id, ()), crate::rt::task::JoinError>,
    ) {
        let id = match &result {
            Ok((id, _)) => *id,
            Err(e) => e.id(),
        };
        if let Some(Some(id)) = active.remove(&id) {
            if result.is_err() {
                let _ = self.store.defer_body(&id, unix_ms());
            }
        }
    }

    async fn fetch_body(
        &self,
        row: &crate::store::BodyFetch,
        hub: &str,
        client: HubClient,
        stop: CancelFlag,
        routed: bool,
        grant: Option<super::engine_enrollment::ReadGrant>,
    ) {
        let (id, peer) = (row.id.as_str(), row.peer.as_str());
        if routed {
            let Some(g) = grant.as_ref() else {
                return;
            };
            if !self.grant_still_valid(g).unwrap_or(false) {
                return;
            }
        }
        let mut suspended = self.suspended.subscribe();
        if *suspended.borrow_and_update() || self.stopped.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let result = tokio::select! {
            biased;
            _=suspended.changed()=>Err(Error::Cancelled),
            result=stop.run(client.message_body(&self.me,id,LONG_BODY_FETCH_MAX))=>result,
        };
        match result {
            Ok(body) => {
                // without the reply's quote line, or the plain-text part its meta names
                let body = crate::questions::shown(
                    &body,
                    row.reply_to.as_deref(),
                    &crate::questions::Meta::load(row.meta.as_deref()),
                );
                let updated = if let Some(g) = grant.as_ref().filter(|_| routed) {
                    self.commit_authorized_read(g, |tx| {
                        crate::store::Store::finish_body_tx(tx, id, &body)
                    })
                    .ok()
                    .flatten()
                    .unwrap_or(false)
                } else if !routed {
                    self.store.finish_body(id, &body).unwrap_or(false)
                } else {
                    false
                };
                if updated {
                    self.host.event(Event::Chat { peer: peer.into() });
                }
            }
            Err(Error::Cancelled) => {}
            Err(e) if e.is_hub_token() => {
                self.note_hub_token_failure(hub, &e);
                let _ = self.store.defer_body(id, unix_ms());
            }
            Err(Error::Hub {
                status: 404 | 410, ..
            }) => {
                let updated = if let Some(g) = grant.as_ref().filter(|_| routed) {
                    self.commit_authorized_read(g, |tx| {
                        crate::store::Store::body_copy_missing_tx(tx, id, hub)
                    })
                    .ok()
                    .flatten()
                    .unwrap_or(false)
                } else if !routed {
                    self.store.body_copy_missing(id, hub).unwrap_or(false)
                } else {
                    false
                };
                if updated {
                    self.host.event(Event::Chat { peer: peer.into() });
                }
                self.body_changed.notify_one();
            }
            Err(error) => {
                let reason = match error {
                    Error::BodyTooLarge(_) => {
                        Some("The rest of this message is too large to load.")
                    }
                    _ => None,
                };
                if let Some(reason) = reason {
                    let updated = if let Some(g) = grant.as_ref().filter(|_| routed) {
                        self.commit_authorized_read(g, |tx| {
                            crate::store::Store::stop_body_tx(tx, id, reason)
                        })
                        .ok()
                        .flatten()
                        .unwrap_or(false)
                    } else if !routed {
                        self.store.stop_body(id, reason).unwrap_or(false)
                    } else {
                        false
                    };
                    if updated {
                        self.host.event(Event::Chat { peer: peer.into() });
                    }
                } else {
                    let _ = self.store.defer_body(id, unix_ms());
                }
            }
        }
    }
}

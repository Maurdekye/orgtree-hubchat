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
                    if let Some((hub, client, stop, pending)) = self.next_route_body() {
                        let engine = self.clone();
                        let task = workers.spawn(async move {
                            engine.fetch_route_body(&hub, client, stop, pending).await;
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
                        // first route must not hide a currently connected copy.
                        let Ok(routes) = self.store.body_routes(&row.id) else {
                            continue;
                        };
                        let route = {
                            let hubs = self.hubs.lock().unwrap();
                            routes.iter().find_map(|url| {
                                hubs.get(url)
                                    .filter(|h| matches!(h.status.state, HubState::Connected))
                                    .map(|h| (url.clone(), h.client.clone(), h.stop.clone()))
                            })
                        };
                        let Some((hub, client, stop)) = route else {
                            continue;
                        };
                        let e = self.clone();
                        let fetch = row.clone();
                        let task = workers.spawn(async move {
                            e.fetch_body(&fetch, &hub, client, stop).await;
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
    ) -> Option<(String, HubClient, CancelFlag, crate::store::PendingCopy)> {
        if !self.route_enrollment_eligible() {
            return None;
        }
        let clients: Vec<_> = self
            .hubs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, h)| h.status.state == HubState::Connected)
            .map(|(u, h)| (u.clone(), h.client.clone(), h.stop.clone()))
            .collect();
        let now = unix_ms();
        for (url, client, stop) in clients {
            let Ok(rows) = self.store.due_copies(&url, now, true) else {
                continue;
            };
            for p in rows {
                if self.store.postpone_copy(&p.token, now + 30_000).is_err() {
                    continue;
                }
                if self
                    .store
                    .body_candidate(&url, &self.me.address(), &p)
                    .unwrap_or(false)
                {
                    return Some((url, client, stop, p));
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
        mut p: crate::store::PendingCopy,
    ) {
        if !self.route_enrollment_eligible() {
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
        let Ok(body) = response else { return };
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
        // in the same transaction that grants custody.
        if self.finish_pending_copy(&client, url, &p).is_ok() {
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
    ) {
        let (id, peer) = (row.id.as_str(), row.peer.as_str());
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
                if self.store.finish_body(id, &body).unwrap_or(false) {
                    self.host.event(Event::Chat { peer: peer.into() });
                }
            }
            Err(Error::Cancelled) => {}
            Err(Error::Hub {
                status: 404 | 410, ..
            }) => {
                if self.store.body_copy_missing(id, hub).unwrap_or(false) {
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
                    if self.store.stop_body(id, reason).unwrap_or(false) {
                        self.host.event(Event::Chat { peer: peer.into() });
                    }
                } else {
                    let _ = self.store.defer_body(id, unix_ms());
                }
            }
        }
    }
}

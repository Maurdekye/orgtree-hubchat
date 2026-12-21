//! Refresh at most one lazy conversation per ordinary answered sync.
//! A failed scan never blocks the mail cursor or produces any receipt.
use super::*;
use futures_util::StreamExt;

impl Engine {
    async fn membership_scan(
        &self,
        client: &HubClient,
        url: &str,
        grant: &super::engine_enrollment::ReadGrant,
        scan: &mut crate::store::Membership,
    ) -> Result<bool> {
        let me = self.me.address();
        for _ in 0..25 {
            if !self.grant_still_valid(grant)? {
                return Ok(false);
            }
            if !self
                .store
                .membership_current(url, &me, &grant.device, scan)?
            {
                return Ok(false);
            }
            let request = scan.request();
            if request.to_string().len() > 8192 {
                return Ok(false);
            }
            let response = client
                .apply_hub_token(
                    client
                        .http
                        .post(client.address().join("/api/unread-membership"))
                        .header("X-Org-Auth", self.me.auth_header())
                        .json(&request)
                        .timeout(Duration::from_secs(8)),
                )
                .send()
                .await?;
            if response.status() != reqwest::StatusCode::OK {
                if let Err(e) = crate::hub::check(response).await {
                    if e.is_hub_token() {
                        return Err(e);
                    }
                }
                return Ok(false);
            }
            let mut stream = response.bytes_stream();
            let mut raw = Vec::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                if raw.len() + chunk.len() > 65536 {
                    return Ok(false);
                }
                raw.extend_from_slice(&chunk);
            }
            let Ok(page) = orgtree_mailhub_routing::wire::parse_unique(&raw) else {
                return Ok(false);
            };
            match scan.push(page) {
                Some(true) => {
                    let published = self
                        .commit_authorized_read(grant, |tx| {
                            crate::store::Store::publish_membership_tx(
                                tx,
                                url,
                                &me,
                                &grant.device,
                                scan,
                                &grant.hub_id,
                            )
                        })?
                        .unwrap_or(false);
                    return Ok(published);
                }
                Some(false) => {}
                None => return Ok(false),
            }
        }
        Ok(false)
    }

    pub(super) async fn refresh_membership(
        &self,
        client: &HubClient,
        url: &str,
        grant: Option<&super::engine_enrollment::ReadGrant>,
    ) -> Result<()> {
        let Some(grant) = grant.filter(|g| g.features.unread_membership) else {
            return Ok(());
        };
        if !self.route_enrollment_eligible() {
            return Ok(());
        }
        let me = self.me.address();
        let Some(Some(mut scan)) = self.commit_authorized_read(grant, |tx| {
            crate::store::Store::begin_membership_tx(tx, url, &me, &grant.device, unix_ms())
        })?
        else {
            return Ok(());
        };
        // Keep all pages within one budget. On a reset or timeout, let
        // ordinary sync refresh scope and cursor before a later pass.
        match crate::rt::time::timeout(
            Duration::from_secs(8),
            client.session_work(self.membership_scan(client, url, grant, &mut scan)),
        )
        .await
        {
            Ok(Ok(true)) => {
                self.host.event(Event::Chat { peer: scan.peer });
                Ok(())
            }
            Ok(Err(e)) if e.is_hub_token() => {
                self.note_hub_token_failure(url, &e);
                Err(e)
            }
            _ => Ok(()),
        }
    }
}

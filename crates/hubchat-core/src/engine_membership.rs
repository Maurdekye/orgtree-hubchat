//! Refresh at most one lazy conversation per ordinary answered sync.
//! A failed scan never blocks the mail cursor or produces any receipt.
use super::*;
use futures_util::StreamExt;

impl Engine {
    async fn membership_scan(
        &self,
        client: &HubClient,
        url: &str,
        scan: &mut crate::store::Membership,
    ) -> Result<bool> {
        let me = self.me.address();
        for _ in 0..25 {
            if !self
                .store
                .membership_current(url, &me, &self.device().0, scan)?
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
                    return self
                        .store
                        .publish_membership(url, &me, &self.device().0, scan)
                }
                Some(false) => {}
                None => return Ok(false),
            }
        }
        Ok(false)
    }

    pub(super) async fn refresh_membership(&self, client: &HubClient, url: &str, device: &str) {
        if !self.route_enrollment_eligible() {
            return;
        }
        let Ok(Some(mut scan)) =
            self.store
                .begin_membership(url, &self.me.address(), device, unix_ms())
        else {
            return;
        };
        // Keep all pages within one budget. On a reset or timeout, let
        // ordinary sync refresh scope and cursor before a later pass.
        let _ = crate::rt::time::timeout(
            Duration::from_secs(8),
            client.session_work(self.membership_scan(client, url, &mut scan)),
        )
        .await;
        self.host.event(Event::Chat { peer: scan.peer });
    }
}

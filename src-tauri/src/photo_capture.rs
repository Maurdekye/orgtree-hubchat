//! Pending request broker for Android's asynchronous camera capture
//! (`hc_take_photo` <-> `PhotoCapture.kt` via `ConnectionService`).
//! Compiled on Android and under `cfg(test)` so host tests exercise every
//! result, cancellation, superseding, and drop transition.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use tokio::sync::oneshot;

pub type PhotoResult = Result<Option<String>, String>;

pub struct PhotoBroker {
    next_id: AtomicU64,
    pending: Mutex<Option<(u64, oneshot::Sender<PhotoResult>)>>,
}

pub struct PhotoGuard<'a> {
    broker: &'a PhotoBroker,
    id: u64,
}

impl Drop for PhotoGuard<'_> {
    fn drop(&mut self) {
        self.broker.clear(self.id);
    }
}

impl PhotoBroker {
    pub const fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            pending: Mutex::new(None),
        }
    }

    /// Register a new in-flight photo request. Supersedes any stale waiter with
    /// `Ok(None)` so an abandoned call can never leave a caller wedged.
    pub fn begin(&self) -> (u64, PhotoGuard<'_>, oneshot::Receiver<PhotoResult>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let prev = {
            let mut slot = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            slot.replace((id, tx))
        };
        if let Some((_, old_tx)) = prev {
            let _ = old_tx.send(Ok(None));
        }
        (id, PhotoGuard { broker: self, id }, rx)
    }

    /// Clear `id` if it is still the active waiter (used on synchronous launch
    /// error or future drop).
    pub fn clear(&self, id: u64) {
        let mut slot = self.pending.lock().unwrap_or_else(|p| p.into_inner());
        if slot.as_ref().is_some_and(|(cur, _)| *cur == id) {
            slot.take();
        }
    }

    /// Deliver Kotlin's callback outcome for `id`. Stale or unknown ids are ignored.
    pub fn finish(&self, id: u64, status: &str, payload: String) {
        let tx = {
            let mut slot = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            if slot.as_ref().is_some_and(|(cur, _)| *cur == id) {
                slot.take().map(|(_, tx)| tx)
            } else {
                None
            }
        };
        let Some(tx) = tx else { return };
        let outcome = match status {
            "ok" if !payload.is_empty() => Ok(Some(payload)),
            "ok" | "cancel" => Ok(None),
            "error" => Err(if payload.is_empty() {
                "Could not take a photo. Try again.".into()
            } else {
                payload
            }),
            _ => Err("Could not take a photo. Try again.".into()),
        };
        let _ = tx.send(outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn success_delivers_content_uri() {
        let broker = PhotoBroker::new();
        let (id, _guard, rx) = broker.begin();
        broker.finish(
            id,
            "ok",
            "content://dev.orgtree.hubchat.test.fileprovider/camera/1/photo-20261207-120000.jpg".into(),
        );
        assert_eq!(
            rx.await.unwrap(),
            Ok(Some(
                "content://dev.orgtree.hubchat.test.fileprovider/camera/1/photo-20261207-120000.jpg".into()
            ))
        );
    }

    #[tokio::test]
    async fn cancel_and_empty_ok_resolve_none() {
        let broker = PhotoBroker::new();
        let (id1, _g1, rx1) = broker.begin();
        broker.finish(id1, "cancel", String::new());
        assert_eq!(rx1.await.unwrap(), Ok(None));

        let (id2, _g2, rx2) = broker.begin();
        broker.finish(id2, "ok", String::new());
        assert_eq!(rx2.await.unwrap(), Ok(None));
    }

    #[tokio::test]
    async fn denied_error_propagates_exact_message() {
        let broker = PhotoBroker::new();
        let (id, _guard, rx) = broker.begin();
        broker.finish(
            id,
            "error",
            "Camera access is off. Allow it in Android settings to take photos.".into(),
        );
        assert_eq!(
            rx.await.unwrap(),
            Err("Camera access is off. Allow it in Android settings to take photos.".into())
        );
    }

    #[tokio::test]
    async fn stale_id_ignored_and_new_request_supersedes_old() {
        let broker = PhotoBroker::new();
        let (id1, _g1, rx1) = broker.begin();
        let (id2, _g2, rx2) = broker.begin();
        assert_eq!(rx1.await.unwrap(), Ok(None));

        // Stale finish for id1 must not resolve id2
        broker.finish(id1, "error", "stale".into());
        broker.finish(id2, "ok", "content://dev.orgtree.hubchat.fileprovider/camera/2/photo-20261207-120001.jpg".into());
        assert_eq!(
            rx2.await.unwrap(),
            Ok(Some(
                "content://dev.orgtree.hubchat.fileprovider/camera/2/photo-20261207-120001.jpg".into()
            ))
        );
    }

    #[test]
    fn dropping_guard_clears_pending_slot() {
        let broker = PhotoBroker::new();
        let (id, guard, _rx) = broker.begin();
        drop(guard);
        assert!(broker.pending.lock().unwrap().is_none());
        // Late callback after drop is safely ignored
        broker.finish(id, "ok", "content://late".into());
    }
}

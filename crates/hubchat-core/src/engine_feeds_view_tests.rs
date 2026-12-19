//! The viewing room (K66; feed-view-addendum.md V5 to V7).

use super::*;
use crate::engine::{Event, Host};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const HUB_ID: &str = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";

struct Capture(Mutex<Vec<Event>>);
impl Host for Capture {
    fn event(&self, ev: Event) {
        self.0.lock().unwrap().push(ev);
    }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
        Err(std::io::ErrorKind::NotFound.into())
    }
    fn download_dir(&self) -> std::path::PathBuf {
        std::path::PathBuf::new()
    }
}

fn engine() -> (Arc<Engine>, Arc<Capture>) {
    let s = Arc::new(crate::store::Store::open_in_memory().unwrap());
    let me = crate::Identity::generate("alice").unwrap();
    s.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new())));
    (Engine::new(s, me, crate::hub::Profile { kind: "person".into(), ..Default::default() }, cap.clone()), cap)
}

fn key(slug: &str) -> String {
    crate::store::feed_key(HUB_ID, slug)
}

/// V7: `feedViewing(key | null)` keeps the feed whose window is on screen,
/// one at a time; null says none; it answers nothing and sends no event.
#[tokio::test]
async fn feed_viewing_keeps_the_feed_on_screen_one_at_a_time_and_null_clears_it() {
    let (e, cap) = engine();
    assert_eq!(e.feed_viewed(), None, "none at the start");
    assert_eq!(e.feed_call("hc_feed_viewing", &json!({ "key": key("build") })).await.unwrap(), Value::Null);
    assert_eq!(e.feed_viewed(), Some(key("build")));
    e.feed_call("hc_feed_viewing", &json!({ "key": key("ops") })).await.unwrap();
    assert_eq!(e.feed_viewed(), Some(key("ops")), "another feed takes its place");
    e.feed_call("hc_feed_viewing", &json!({ "key": null })).await.unwrap();
    assert_eq!(e.feed_viewed(), None, "null: no feed on screen");
    e.feed_call("hc_feed_viewing", &json!({ "key": key("ops") })).await.unwrap();
    e.feed_call("hc_feed_viewing", &json!({})).await.unwrap();
    assert_eq!(e.feed_viewed(), None, "a missing key is none too");
    assert!(cap.0.lock().unwrap().is_empty(), "no event");
}

/// V7: a key that isn't a feed's is the view's bug and is refused; the kept
/// feed stays.
#[tokio::test]
async fn feed_viewing_refuses_a_key_that_isnt_a_feeds() {
    let (e, _cap) = engine();
    e.feed_call("hc_feed_viewing", &json!({ "key": key("build") })).await.unwrap();
    let err = e.feed_call("hc_feed_viewing", &json!({ "key": "alice.123abc" })).await.unwrap_err().to_string();
    assert!(err.contains("not a feed key"), "{err}");
    assert_eq!(e.feed_viewed(), Some(key("build")));
}

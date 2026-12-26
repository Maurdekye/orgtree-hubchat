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

// ---------------------------------------------------------------- the whole path on a scripted hub

/// What the scripted hub holds: the feed's change log (position 17 + n after
/// n changes), how it answers, and every request it heard.
#[derive(Default)]
struct World {
    /// The changes after position 17, in order (position = 17 + len).
    log: Vec<Value>,
    /// `/healthz` lists `feed_view`.
    view: bool,
    /// The status the view fetch answers with instead of a page (0: pages).
    view_fail: u16,
    /// How long the view fetch takes (ms).
    view_delay_ms: u64,
    /// The status a sync that carries `feeds_view` answers with (0: as the hub would).
    view_sync_fail: u16,
    /// The hint a parked sync answers for a named feed that moved ("" is dirty).
    hint: &'static str,
    /// The view fetch moves nothing: no changes, the cursor it was given (a hub that breaks V3).
    stuck: bool,
    /// Every change is filtered out for the reader: no changes, the later cursor (V3).
    filtered: bool,
    /// At most this many changes a view page (0: all, `more: false`).
    page_size: usize,
    /// Answer a parked sync now (once).
    kick: bool,
    /// What a parked sync answers now (once), over the usual fields.
    say: Option<Value>,
    /// Every request: (ms since the start, path, body).
    seen: Vec<(u64, String, Value)>,
    /// Every view fetch: (start ms, end ms).
    fetches: Vec<(u64, u64)>,
    /// When each sync answer that carried hints went (ms).
    hints_at: Vec<u64>,
    /// How long `resolve` (an opening's load) takes (ms).
    resolve_delay_ms: u64,
    /// When each `resolve` answered (ms).
    resolved_at: Vec<u64>,
}

impl World {
    fn pos(&self) -> u64 {
        17 + self.log.len() as u64
    }
}

struct Hub {
    url: String,
    w: Arc<Mutex<World>>,
    t0: std::time::Instant,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Hub {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Hub {
    fn syncs(&self) -> Vec<(u64, Value)> {
        self.w.lock().unwrap().seen.iter().filter(|(_, p, _)| p == "/api/sync").map(|(t, _, b)| (*t, b.clone())).collect()
    }
    /// The syncs that named the feed, with the cursor each named.
    fn named(&self) -> Vec<(u64, String)> {
        self.syncs().iter().filter_map(|(t, b)| b["feeds_view"]["build"].as_str().map(|c| (*t, c.to_owned()))).collect()
    }
    fn paths(&self, path: &str) -> Vec<Value> {
        self.w.lock().unwrap().seen.iter().filter(|(_, p, _)| p == path).map(|(_, _, b)| b.clone()).collect()
    }
    fn change(&self, c: Value) {
        self.w.lock().unwrap().log.push(c);
    }
    fn ms(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }
    async fn until(&self, what: &str, mut f: impl FnMut(&Hub) -> bool) {
        let t = std::time::Instant::now();
        while !f(self) {
            assert!(t.elapsed() < std::time::Duration::from_secs(8), "{what}: {:?}", self.w.lock().unwrap().seen.iter().map(|(t, p, b)| format!("{t} {p} {b}")).collect::<Vec<_>>());
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }
}

fn hub_post(seq: u64, from: &str) -> Value {
    json!({ "id": format!("p{seq}"), "feed_id": "build", "seq": seq.to_string(), "from": from, "author_ref": "u2",
            "at": format!("2026-12-19T09:{:02}:00Z", seq % 60), "body": format!("post {seq}"), "reply_to": null, "files": [], "reactions": [], "read": false })
}

async fn scripted_hub(world: World) -> Hub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let w = Arc::new(Mutex::new(world));
    let t0 = std::time::Instant::now();
    let shared = w.clone();
    let task = tokio::spawn(async move {
        let syncs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        while let Ok((mut stream, _)) = listener.accept().await {
            let (w, syncs) = (shared.clone(), syncs.clone());
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
                let (head, body) = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(at) = buf.windows(4).position(|x| x == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&buf[..at]).to_string();
                    let len = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    while buf.len() < at + 4 + len {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    break (head, String::from_utf8_lossy(&buf[at + 4..at + 4 + len]).to_string());
                };
                let path = head.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let ms = || t0.elapsed().as_millis() as u64;
                w.lock().unwrap().seen.push((ms(), path.clone(), body.clone()));
                let now = crate::engine::unix_ms();
                let sync_answer = |hints: Option<Value>| {
                    let mut a = json!({ "name": "room", "cursor": "1-0-0000000000000000", "changes": [], "roster": [], "more": false, "now": now });
                    if let Some(h) = hints {
                        a["feeds_view"] = h;
                    }
                    (200, a)
                };
                let (code, answer) = match path.as_str() {
                    "/healthz" => {
                        let view = w.lock().unwrap().view;
                        let mut features = vec!["sync", "feeds"];
                        if view {
                            features.push("feed_view");
                        }
                        (200, json!({ "ok": true, "name": "room", "version": "2.11.0", "features": features, "now": now, "hub_id": HUB_ID, "max_feed_history": 256 }))
                    }
                    "/api/register" => (200, json!({ "name": "room" })),
                    "/api/sync" => {
                        let first = syncs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
                        let named = body["feeds_view"]["build"].as_str().map(str::to_owned);
                        let fail = w.lock().unwrap().view_sync_fail;
                        if named.is_some() && fail != 0 {
                            (fail, json!({ "detail": "feeds_view is not known here" }))
                        } else if first {
                            sync_answer(None)
                        } else {
                            // parked: answered when the named feed's position isn't the one named (checked by position), or kicked
                            loop {
                                {
                                    let mut g = w.lock().unwrap();
                                    if let Some(c) = &named {
                                        if *c != format!("M{}", g.pos()) {
                                            let kind = if g.hint.is_empty() { "dirty" } else { g.hint };
                                            g.hints_at.push(ms());
                                            break sync_answer(Some(json!([{ "feed_id": "build", "type": kind }])));
                                        }
                                    }
                                    if let Some(Value::Object(more)) = g.say.take() {
                                        let mut a = sync_answer(None);
                                        a.1.as_object_mut().unwrap().extend(more);
                                        break a;
                                    }
                                    if std::mem::take(&mut g.kick) {
                                        break sync_answer(None);
                                    }
                                }
                                tokio::select! {
                                    n = stream.read(&mut chunk) => if n.unwrap_or(0) == 0 { return },
                                    _ = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
                                }
                            }
                        }
                    }
                    "/api/feeds/delivery" if body["view"] == json!(true) => {
                        let start = ms();
                        let (delay, fail) = {
                            let g = w.lock().unwrap();
                            (g.view_delay_ms, g.view_fail)
                        };
                        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                        let a = if fail != 0 {
                            (fail, json!({ "code": "busy", "detail": "busy" }))
                        } else if w.lock().unwrap().filtered {
                            let to = format!("M{}", w.lock().unwrap().pos());
                            (200, json!({ "changes": [], "cursor": to, "more": false, "reset": false, "truncated": false }))
                        } else if w.lock().unwrap().stuck {
                            (200, json!({ "changes": [], "cursor": body["cursor"].clone(), "more": false, "reset": false, "truncated": false }))
                        } else {
                            let g = w.lock().unwrap();
                            let from: u64 = body["cursor"].as_str().unwrap_or("").trim_start_matches('M').parse().unwrap_or(0);
                            let mut changes: Vec<Value> = g.log.iter().skip(from.saturating_sub(17) as usize).cloned().collect();
                            let more = g.page_size > 0 && changes.len() > g.page_size;
                            if more {
                                changes.truncate(g.page_size);
                            }
                            let to = if more { from + changes.len() as u64 } else { g.pos() };
                            (200, json!({ "changes": changes, "cursor": format!("M{to}"), "more": more, "reset": false, "truncated": false }))
                        };
                        w.lock().unwrap().fetches.push((start, ms()));
                        a
                    }
                    "/api/feeds/resolve" => {
                        let delay = w.lock().unwrap().resolve_delay_ms;
                        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                        let mut g = w.lock().unwrap();
                        let pos = g.pos();
                        g.resolved_at.push(ms());
                        (200, json!({ "feed": { "id": "build", "name": "Build updates", "name_at": "2026-12-17T11:00:00Z", "name_by": "dev.11abcd", "picture_at": null,
                            "state": { "mode": "off", "listed": true, "rev": "1", "read_rev": "0", "last_inspected_at": "2026-12-19T09:00:00Z", "last_seen_post": "p17" } },
                            "head": pos.to_string(), "changes": format!("M{pos}"), "now": "2026-12-19T09:20:00Z" }))
                    }
                    "/api/feeds/read" => {
                        let g = w.lock().unwrap();
                        let mut posts = vec![hub_post(17, "dev.11abcd")];
                        posts.extend(g.log.iter().filter(|c| c["type"] == "post").map(|c| c["post"].clone()));
                        posts.reverse();
                        (200, json!({ "posts": posts, "more": 0, "more_unread": 0, "before_cursor": null }))
                    }
                    "/api/feeds/mark_read" => (200, json!({ "feed_id": "build", "read_rev": "3", "last_inspected_at": "2026-12-19T09:30:00Z", "last_seen_post": body["ids"][0].clone(), "duplicate": false })),
                    _ => (404, json!({ "detail": "not found" })),
                };
                let text = answer.to_string();
                let resp = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });
    Hub { url, w, t0, task }
}

/// An engine with `hub` saved and "build" held as `mode`, listed, its change
/// position M17 kept (the opening's load, K45), and a cached post p17.
fn room_engine(hub: &Hub, mode: &str) -> (Arc<Engine>, Arc<Capture>) {
    let (e, cap) = engine();
    e.store.add_hub(&hub.url, "Office").unwrap();
    e.store.set_hub_feeds(&hub.url, Some(HUB_ID), true, Some(256)).unwrap();
    let f: crate::hub_feeds::HubFeed = serde_json::from_value(json!({ "id": "build", "name": "Build updates",
        "state": { "mode": mode, "listed": true, "rev": "1", "read_rev": "0", "last_inspected_at": "2026-12-19T09:00:00Z", "last_seen_post": "p17" } }))
    .unwrap();
    e.store.hear_feed(&hub.url, HUB_ID, &f).unwrap();
    let page: crate::hub_feeds::FeedReadPage = serde_json::from_value(json!({ "posts": [hub_post(17, "dev.11abcd")], "before_cursor": null, "more": 0 })).unwrap();
    e.store.put_newest_page(HUB_ID, "build", &page, &e.me().address()).unwrap();
    e.store.set_read_changes(HUB_ID, "build", Some("M17")).unwrap();
    (e, cap)
}

fn start(e: &Arc<Engine>, hub: &Hub) {
    e.spawn_hub(crate::HubAddress::parse(&hub.url).unwrap(), "Office".into(), None);
}

fn row(e: &Engine) -> (u64, Option<String>, Option<String>) {
    let r = e.feed_row_of(&key("build")).unwrap().unwrap();
    (r.unread, r.sort_at, r.last.map(|l| l.post_id))
}

fn incoming(cap: &Capture) -> usize {
    cap.0.lock().unwrap().iter().filter(|ev| matches!(ev, Event::FeedIncoming { .. })).count()
}

fn stale_events(cap: &Capture) -> usize {
    cap.0.lock().unwrap().iter().filter(|ev| serde_json::to_value(ev).unwrap()["stale"] == json!(true)).count()
}

/// V6 core: an inspected feed reported open gets another sender's post, its
/// withdrawal and a reaction, with no `read` sent to the hub; the post is
/// unread in the cache until `feedShown`, which marks it by id with the
/// visit; no notification and no unread number; the row doesn't move until
/// then. The joining request names the held position at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_an_open_inspected_feed_gets_another_senders_post_withdrawal_and_reaction_without_a_read() {
    let hub = scripted_hub(World { view: true, ..Default::default() }).await;
    let (e, cap) = room_engine(&hub, "off");
    let before = row(&e);
    start(&e, &hub);
    hub.until("a sync parked", |h| h.syncs().len() >= 2).await;
    assert!(hub.named().is_empty(), "nothing on screen: nothing named");
    e.feed_viewing(Some(&key("build"))).unwrap();
    hub.until("the joining sync names the held position", |h| h.named().iter().any(|(_, c)| c == "M17")).await;

    // another sender posts
    hub.change(json!({ "type": "post", "post": hub_post(18, "dev.11abcd") }));
    hub.until("fetched and named again at M18", |h| h.named().iter().any(|(_, c)| c == "M18")).await;
    let t = e.feed_timeline(&key("build")).unwrap();
    let p18 = t.posts.iter().find(|p| p.id == "p18").expect("p18 in the window");
    assert!(p18.unread, "unread until it is shown");
    assert_eq!(row(&e), before, "the row doesn't move: no unread number, same place and last post");
    assert_eq!(incoming(&cap), 0, "no notification");

    // a reaction, then the withdrawal
    hub.change(json!({ "type": "reactions", "post_id": "p17", "reactions": [{ "emoji": "👍", "count": 1, "actors": ["dev.11abcd"] }] }));
    hub.until("named again at M19", |h| h.named().iter().any(|(_, c)| c == "M19")).await;
    hub.change(json!({ "type": "removed", "post": { "id": "p18", "feed_id": "build", "seq": "18", "removed": true } }));
    hub.until("named again at M20", |h| h.named().iter().any(|(_, c)| c == "M20")).await;
    let t = e.feed_timeline(&key("build")).unwrap();
    assert_eq!(t.posts.iter().find(|p| p.id == "p17").unwrap().reactions.len(), 1, "the reaction");
    assert!(t.posts.iter().find(|p| p.id == "p18").unwrap().removed, "the withdrawal's line");
    assert!(hub.paths("/api/feeds/read").is_empty(), "no read went to the hub");
    assert!(hub.paths("/api/feeds/mark_read").is_empty(), "nothing marked before it is shown");
    assert_eq!(row(&e), before);
    assert_eq!(incoming(&cap), 0);
    e.shutdown();
}

/// V5.9: a post the room brought is marked when it is shown, by id with the
/// visit, and the row then shows that post and takes the hub's time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_post_the_room_brought_is_marked_by_id_when_shown_and_the_row_shows_it() {
    let hub = scripted_hub(World { view: true, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("named at M17", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    hub.change(json!({ "type": "post", "post": hub_post(18, "dev.11abcd") }));
    hub.until("named again at M18", |h| h.named().iter().any(|(_, c)| c == "M18")).await;
    e.feed_shown(&key("build"), &["p18".into()]).await.unwrap();
    let marks = hub.paths("/api/feeds/mark_read");
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!((marks[0]["ids"].clone(), marks[0]["inspected"].as_bool()), (json!(["p18"]), Some(true)));
    let (_, sort_at, last) = row(&e);
    assert_eq!((sort_at.as_deref(), last.as_deref()), (Some("2026-12-19T09:18:00Z"), Some("p18")), "the row shows that post and takes its time");
    assert!(!e.feed_timeline(&key("build")).unwrap().posts.iter().find(|p| p.id == "p18").unwrap().unread);
    e.shutdown();
}

/// V5.5, V5.2: a feed that changes all the time. Early requests are at
/// least 2 s apart, and the feed is never named while its fetch runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_feed_that_changes_all_the_time_is_named_at_most_once_in_2_s_and_never_while_its_fetch_runs() {
    let hub = scripted_hub(World { view: true, view_delay_ms: 150, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("named at M17", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    let from = hub.ms();
    let mut seq = 18;
    while hub.ms() < from + 7_000 {
        hub.change(json!({ "type": "post", "post": hub_post(seq, "dev.11abcd") }));
        seq += 1;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let named: Vec<u64> = hub.named().iter().map(|(t, _)| *t).filter(|t| *t >= from).collect();
    let syncs = hub.syncs().iter().filter(|(t, _)| *t >= from && *t < from + 7_000).count();
    assert!(named.len() >= 2, "it was followed: {named:?}");
    for pair in named.windows(2) {
        assert!(pair[1] - pair[0] >= 1_900, "named again {} ms after the last: {named:?}", pair[1] - pair[0]);
    }
    assert!(syncs <= 10, "{syncs} syncs in 7 s (each change costs two)");
    let fetches = hub.w.lock().unwrap().fetches.clone();
    for (t, _) in hub.named() {
        assert!(!fetches.iter().any(|(a, b)| t > *a && t < *b), "named at {t} while a fetch ran: {fetches:?}");
    }
    e.shutdown();
}

/// V5.4: a view fetch that fails waits 2 s, then 4 s, before the feed is
/// named again; it is never named while its fetch runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_failing_view_fetch_backs_off_before_the_feed_is_named_again() {
    let hub = scripted_hub(World { view: true, view_fail: 503, view_delay_ms: 100, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("named at M17", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    let from = hub.ms();
    hub.change(json!({ "type": "post", "post": hub_post(18, "dev.11abcd") }));
    tokio::time::sleep(std::time::Duration::from_millis(7_500)).await;
    let named: Vec<u64> = hub.named().iter().map(|(t, _)| *t).filter(|t| *t >= from).collect();
    let fetches = hub.w.lock().unwrap().fetches.clone();
    assert!(named.len() >= 2 && named.len() <= 3, "named {named:?}, fetched {fetches:?}");
    assert!(named[1] - fetches[0].1 >= 1_900, "2 s after the first failure: {named:?} {fetches:?}");
    if named.len() == 3 {
        assert!(named[2] - fetches[1].1 >= 3_900, "4 s after the second: {named:?} {fetches:?}");
    }
    for t in &named {
        assert!(!fetches.iter().any(|(a, b)| t > a && t < b), "named at {t} while a fetch ran: {fetches:?}");
    }
    assert!(hub.syncs().iter().filter(|(t, _)| *t >= from).count() <= 8);
    e.shutdown();
}

/// V5.10, V5.1: a hub without `feed_view` hears no `feeds_view`; a
/// subscribed feed is never named.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_no_feeds_view_to_a_hub_without_the_feature_nor_for_a_subscribed_feed() {
    for (view, mode) in [(false, "off"), (true, "subscribe")] {
        let hub = scripted_hub(World { view, ..Default::default() }).await;
        let (e, _cap) = room_engine(&hub, mode);
        e.feed_viewing(Some(&key("build"))).unwrap();
        start(&e, &hub);
        hub.until("a sync parked", |h| h.syncs().len() >= 2).await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(hub.syncs().iter().all(|(_, b)| b.get("feeds_view").is_none()), "view={view} mode={mode}: {:?}", hub.syncs());
        e.shutdown();
    }
}

/// V5.5, V7: a feed that is closed or hidden isn't named in the next
/// request, and leaving restarts nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_closed_feed_isnt_named_in_the_next_request_and_leaving_restarts_nothing() {
    let hub = scripted_hub(World { view: true, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    // the session's first sync is answered at once: wait for the one that parks
    hub.until("named at M17 and parked", |h| h.syncs().len() >= 2 && h.named().len() >= 2).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let n = hub.syncs().len();
    e.feed_viewing(None).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(hub.syncs().len(), n, "leaving restarts nothing");
    hub.w.lock().unwrap().kick = true;
    hub.until("the next request", |h| h.syncs().len() > n).await;
    assert!(hub.syncs()[n].1.get("feeds_view").is_none(), "the closed feed isn't named: {:?}", hub.syncs()[n].1);
    e.shutdown();
}

/// V5.6: a 422 to a request with `feeds_view`: asked again without it, and
/// left out for that hub; mail goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_hub_that_refuses_feeds_view_is_asked_without_it() {
    let hub = scripted_hub(World { view: true, view_sync_fail: 422, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("a request without it after the refusal", |h| {
        let s = h.syncs();
        s.iter().position(|(_, b)| b.get("feeds_view").is_some()).is_some_and(|i| s[i + 1..].iter().any(|(_, b)| b.get("feeds_view").is_none()))
    })
    .await;
    let n = hub.named().len();
    e.feed_viewing(None).unwrap();
    e.feed_viewing(Some(&key("build"))).unwrap();
    hub.w.lock().unwrap().kick = true;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(hub.named().len(), n, "left out for that hub");
    e.shutdown();
}

/// V5.3: a `scope` hint is a hole: the held position is forgotten (the next
/// `feedOpen` reads the newest page, K45), the feed isn't named, nothing is
/// fetched, and the view is told once (`stale`); a second hole inside 10 s
/// says nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_scope_hint_is_a_hole_told_once_and_never_bridged() {
    let hub = scripted_hub(World { view: true, hint: "scope", ..Default::default() }).await;
    let (e, cap) = room_engine(&hub, "off");
    hub.change(json!({ "type": "post", "post": hub_post(18, "dev.11abcd") }));
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("the view is told", |_| stale_events(&cap) == 1).await;
    assert_eq!(e.store.feed_window(HUB_ID, "build", &e.me().address()).unwrap().unwrap().read_changes, None, "the position is forgotten");
    assert!(hub.paths("/api/feeds/delivery").is_empty(), "nothing fetched across the hole");
    // a position again (as an opening's load keeps one), then a second hole
    let n = hub.named().len();
    e.store.set_read_changes(HUB_ID, "build", Some("M17")).unwrap();
    e.feed_viewing(None).unwrap();
    e.feed_viewing(Some(&key("build"))).unwrap();
    // named again once the 2 s after the first hint are over (V5.5, rev 4), and answered `scope` again
    hub.until("named again", |h| h.named().len() > n).await;
    let t = std::time::Instant::now();
    while e.store.feed_window(HUB_ID, "build", &e.me().address()).unwrap().unwrap().read_changes.is_some() {
        assert!(t.elapsed() < std::time::Duration::from_secs(3), "the second hole forgets the position");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(stale_events(&cap), 1, "a second hole inside 10 s says nothing");
    e.shutdown();
}

/// A hub's first word on blocks, that there are none, keeps the position of the feed on screen (a feed opened right after
/// a hub's first connection wasn't followed until it was opened again). A block that changes forgets it, and the view is told.
#[tokio::test]
async fn an_empty_first_list_of_blocks_keeps_the_feed_followed_and_a_changed_one_tells_the_view() {
    let hub = scripted_hub(World { view: true, ..Default::default() }).await;
    let (e, cap) = room_engine(&hub, "off");
    let held = || e.store.feed_window(HUB_ID, "build", &e.me().address()).unwrap().unwrap().read_changes;
    e.feed_viewing(Some(&key("build"))).unwrap();
    e.hub_said_blocks(&hub.url, Some(&[]), Some(&[])).unwrap();
    assert_eq!(held().as_deref(), Some("M17"));
    assert_eq!(stale_events(&cap), 0);
    e.hub_said_blocks(&hub.url, Some(&["blocked.000001".to_string()]), Some(&[])).unwrap();
    assert_eq!(held(), None);
    assert_eq!(stale_events(&cap), 1, "the window reads the feed again");
    // unblocked a moment later, with a position again: told again, however soon
    e.store.set_read_changes(HUB_ID, "build", Some("M17")).unwrap();
    e.hub_said_blocks(&hub.url, Some(&[]), Some(&[])).unwrap();
    assert_eq!(held(), None);
    assert_eq!(stale_events(&cap), 2);
    // no feed of this hub on screen: nobody to tell
    e.store.set_read_changes(HUB_ID, "build", Some("M17")).unwrap();
    e.feed_viewing(None).unwrap();
    e.hub_said_blocks(&hub.url, Some(&["blocked.000001".to_string()]), Some(&[])).unwrap();
    assert_eq!(held(), None);
    assert_eq!(stale_events(&cap), 2);
}

/// Our own lockdown on the hub forgets the position too, and the view is told; somebody else's tells it nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn our_own_lockdown_tells_the_view_of_the_feed_on_screen() {
    let hub = scripted_hub(World { view: true, ..Default::default() }).await;
    let (e, cap) = room_engine(&hub, "off");
    let held = || e.store.feed_window(HUB_ID, "build", &e.me().address()).unwrap().unwrap().read_changes;
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("followed", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    hub.w.lock().unwrap().say = Some(json!({ "online": [], "locked": { "dev.11abcd": "closed" } }));
    hub.until("somebody else's lockdown is heard", |h| h.w.lock().unwrap().say.is_none()).await;
    hub.until("named again", |h| h.named().len() >= 2).await;
    assert_eq!((held().as_deref(), stale_events(&cap)), (Some("M17"), 0));
    hub.w.lock().unwrap().say = Some(json!({ "online": [], "locked": { "dev.11abcd": "closed" }, "lockdown": { "on": true } }));
    hub.until("the view is told", |_| stale_events(&cap) == 1).await;
    assert_eq!(held(), None);
    e.shutdown();
}

/// V5.3: more than 4 pages is a hole: the 4 pages are kept, the position
/// is forgotten (never continued across the hole), the view is told, and the
/// feed isn't named.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_more_than_four_view_pages_is_a_hole() {
    let mut world = World { view: true, page_size: 1, ..Default::default() };
    for seq in 18..24 {
        world.log.push(json!({ "type": "post", "post": hub_post(seq, "dev.11abcd") }));
    }
    let hub = scripted_hub(world).await;
    let (e, cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("the view is told", |_| stale_events(&cap) == 1).await;
    let fetched: Vec<Value> = hub.paths("/api/feeds/delivery");
    assert_eq!(fetched.iter().map(|b| b["cursor"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["M17", "M18", "M19", "M20"], "4 pages, no 5th");
    let t = e.feed_timeline(&key("build")).unwrap();
    assert!(t.posts.iter().any(|p| p.id == "p21") && !t.posts.iter().any(|p| p.id == "p22"), "the 4 pages are kept, nothing past them");
    assert_eq!(e.store.feed_window(HUB_ID, "build", &e.me().address()).unwrap().unwrap().read_changes, None, "the position is forgotten");
    let n = hub.syncs().len();
    hub.w.lock().unwrap().kick = true;
    hub.until("the next request", |h| h.syncs().len() > n).await;
    assert!(hub.syncs()[n..].iter().all(|(_, b)| b.get("feeds_view").is_none()), "not named after the hole");
    e.shutdown();
}

/// V5.4 (addendum revision 3): a view fetch that moves nothing (it ends with
/// `more: false` at the cursor it started from) counts as a failed fetch: the
/// feed is named again after 2 s, then 4 s, not every 2 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_view_fetch_that_moves_nothing_backs_off_as_a_failure() {
    let hub = scripted_hub(World { view: true, stuck: true, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("named at M17", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    let from = hub.ms();
    hub.change(json!({ "type": "post", "post": hub_post(18, "dev.11abcd") }));
    tokio::time::sleep(std::time::Duration::from_millis(7_500)).await;
    let named: Vec<u64> = hub.named().iter().map(|(t, _)| *t).filter(|t| *t >= from).collect();
    let fetches = hub.w.lock().unwrap().fetches.clone();
    assert!(named.len() >= 2 && named.len() <= 3, "named {named:?}, fetched {fetches:?}");
    assert!(named.len() <= 3 && named[named.len() - 1] - named[named.len() - 2] >= 3_900, "named again 4 s after the second empty fetch, not 2 s: {named:?} {fetches:?}");
    assert!(fetches.len() <= 3, "{fetches:?}");
    e.shutdown();
}

/// V5.4 (rev 3), the other side: a page with no changes and a later cursor
/// (every change filtered out for the reader, V3) is a success: the feed is
/// named again at the later cursor with no back-off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_view_page_filtered_empty_with_a_later_cursor_is_a_success() {
    let hub = scripted_hub(World { view: true, filtered: true, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("named at M17", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    hub.change(json!({ "type": "post", "post": hub_post(18, "blocked.123abc") }));
    let t = hub.ms();
    hub.until("named again at M18", |h| h.named().iter().any(|(_, c)| c == "M18")).await;
    assert!(hub.ms() - t < 3_000, "no back-off (only the 2 s after a hint, V5.5 rev 4): {:?}", hub.named());
    assert!(!e.feed_timeline(&key("build")).unwrap().posts.iter().any(|p| p.id == "p18"));
    e.shutdown();
}

/// V5.2 (addendum revision 4): the feed changed since the last visit and the
/// window opens. While the opening's load runs (its `resolve` held 1.5 s) the
/// feed is not named; after it, it is named from the position the load kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_a_reopened_feed_isnt_named_while_its_opening_load_runs() {
    let hub = scripted_hub(World { view: true, resolve_delay_ms: 1_500, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    hub.change(json!({ "type": "post", "post": hub_post(18, "dev.11abcd") }));
    start(&e, &hub);
    hub.until("a sync parked", |h| h.syncs().len() >= 2).await;
    // the window opens: the view calls feedOpen, then feedViewing
    e.feed_open(&key("build")).unwrap();
    e.feed_viewing(Some(&key("build"))).unwrap();
    hub.until("named after the load", |h| h.named().iter().any(|(_, c)| c == "M18")).await;
    let loaded = *hub.w.lock().unwrap().resolved_at.first().expect("the load resolved");
    let named = hub.named();
    assert!(named.iter().all(|(t, c)| c == "M18" && *t >= loaded), "not named while the load ran, then from its position: {named:?} (load resolved at {loaded})");
    assert!(hub.syncs().len() <= 6, "no spin: {} syncs", hub.syncs().len());
    e.shutdown();
}

/// V5.5 (addendum revision 4): after a hint the feed isn't named for 2 s by
/// any request. A feed that changes all the time, on a connection the hub
/// also answers for other reasons five times a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k66_after_a_hint_the_feed_isnt_named_for_2_s_by_any_request() {
    let hub = scripted_hub(World { view: true, ..Default::default() }).await;
    let (e, _cap) = room_engine(&hub, "off");
    e.feed_viewing(Some(&key("build"))).unwrap();
    start(&e, &hub);
    hub.until("named at M17", |h| h.named().iter().any(|(_, c)| c == "M17")).await;
    let from = hub.ms();
    let mut seq = 18;
    while hub.ms() < from + 6_000 {
        hub.change(json!({ "type": "post", "post": hub_post(seq, "dev.11abcd") }));
        seq += 1;
        for _ in 0..2 {
            hub.w.lock().unwrap().kick = true;
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    let hints = hub.w.lock().unwrap().hints_at.clone();
    let named: Vec<u64> = hub.named().iter().map(|(t, _)| *t).filter(|t| *t >= from).collect();
    assert!(hints.len() >= 2, "it was followed: {hints:?}");
    for t in &named {
        if let Some(h) = hints.iter().rev().find(|h| *h < t) {
            assert!(t - h >= 1_900, "named {} ms after a hint: named {named:?}, hints {hints:?}", t - h);
        }
    }
    e.shutdown();
}

/// User 2026-12-19 14:23:38Z (ticket hubchat-opening-an-unsubscribed-feed-moves-it-to): a feed row's sort time
/// follows its newest post's time as the app knows it, for every state; the visit an open records, and a name or
/// picture refresh, move nothing. An inspected feed's row moves when it is shown a newer post (its last seen post).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn row_order_an_open_moves_a_feed_row_only_for_a_post_it_hadnt_seen() {
    for mode in ["off", "subscribe"] {
        let hub = scripted_hub(World::default()).await;
        let (e, _cap) = room_engine(&hub, mode);
        let p17 = Some("2026-12-19T09:17:00Z".to_owned());
        assert_eq!(row(&e).1, p17, "{mode}: the row takes its newest post's time, not the last visit (09:00)");

        // an open with nothing new: the hub records the visit at a later time
        let m: crate::hub_feeds::FeedMarked =
            serde_json::from_value(json!({ "read_rev": "2", "last_inspected_at": "2026-12-19T14:00:00Z", "last_seen_post": "p17" })).unwrap();
        e.store.heard_visit(HUB_ID, "build", &m).unwrap();
        let f: crate::hub_feeds::HubFeed = serde_json::from_value(json!({ "id": "build", "name": "Build news", "name_at": "2026-12-19T14:00:01Z",
            "picture_at": "2026-12-19T14:00:02Z",
            "state": { "mode": mode, "listed": true, "rev": "2", "read_rev": "2", "last_inspected_at": "2026-12-19T14:00:00Z", "last_seen_post": "p17" } }))
        .unwrap();
        e.store.hear_feed(&hub.url, HUB_ID, &f).unwrap();
        assert_eq!(row(&e).1, p17, "{mode}: the visit and a name or picture refresh don't move the row");

        // an open that brings another sender's post, shown
        let page: crate::hub_feeds::FeedReadPage =
            serde_json::from_value(json!({ "posts": [hub_post(17, "dev.11abcd"), hub_post(18, "dev.11abcd")], "before_cursor": null, "more": 0 })).unwrap();
        e.store.put_newest_page(HUB_ID, "build", &page, &e.me().address()).unwrap();
        let m: crate::hub_feeds::FeedMarked =
            serde_json::from_value(json!({ "read_rev": "3", "last_inspected_at": "2026-12-19T14:05:00Z", "last_seen_post": "p18" })).unwrap();
        e.store.heard_visit(HUB_ID, "build", &m).unwrap();
        assert_eq!(row(&e).1.as_deref(), Some("2026-12-19T09:18:00Z"), "{mode}: the row goes where its new post's time puts it");
        e.shutdown();
    }
}

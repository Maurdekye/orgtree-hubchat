//! The write path's send and retry key (B4; contract A1, A3; model rev 4).
//! A loopback fake hub: no real hub, account or network.
use super::*;
use crate::hub::{HubAddress, Profile};
use crate::hub_feeds::HubFeed;
use crate::hub_feeds_write::FeedSent;
use crate::store::{Store, FEED_NO_ANSWER, FEED_RETRY_HORIZON_MS};
use crate::engine::Host;
use crate::Identity;
use serde_json::json;
use sha2::{Digest, Sha256};
use crate::store::NewAttachment;
use std::path::PathBuf;
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const HUB_ID: &str = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
const URL: &str = "http://hub-a:7370";

/// The test's platform: events kept, files opened from a temporary folder.
struct Capture(Mutex<Vec<Event>>, tempfile::TempDir);
impl Host for Capture {
    fn event(&self, ev: Event) {
        self.0.lock().unwrap().push(ev);
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.1.path().to_path_buf()
    }
}

/// A file to post, written in the test's folder.
fn picked(cap: &Capture, name: &str, bytes: &[u8]) -> NewAttachment {
    let path = cap.1.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    NewAttachment { name: name.into(), bytes: bytes.len() as u64, source: path.to_string_lossy().into_owned() }
}

fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

fn setup() -> (Arc<Engine>, Arc<Store>, Arc<Capture>, String) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    let addr = me.address();
    store.set_meta("identity.address", &addr).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let eng = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    store.add_hub(URL, "2026-12-17T10:00:00Z").unwrap();
    store.set_hub_feeds(URL, Some(HUB_ID), true, Some(256)).unwrap();
    let f: HubFeed = serde_json::from_value(json!({"id": "build"})).unwrap();
    store.hear_feed(URL, HUB_ID, &f).unwrap();
    (eng, store, cap, addr)
}

fn key() -> String {
    feed_key(HUB_ID, "build")
}

fn post(id: &str, body: &str) -> NewFeedPost {
    NewFeedPost { id: id.into(), key: key(), body: body.into(), reply_to: None, attachments: vec![] }
}

fn valid_op(op: &str) -> bool {
    (1..=64).contains(&op.len()) && op.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What the fake hub does with one request: answer it (JSON, or a head and
/// body as written), or hang up without answering.
enum Answer {
    Json(u16, Value),
    Raw(String, Vec<u8>),
    HangUp,
    /// Tell the first `Notify` the request is in, wait for the second, then answer.
    Gated(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>, Box<Answer>),
}

/// A fake hub on a loopback port: one connection per answer, in order. It
/// returns each request's request line, its body as JSON (null when it isn't),
/// its raw body and its header lines.
async fn fake_hub(answers: Vec<Answer>) -> (HubClient, tokio::task::JoinHandle<Vec<(String, Value, Vec<u8>, Vec<String>)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
    let task = tokio::spawn(async move {
        let mut seen = Vec::new();
        for a in answers {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut b = [0u8];
                s.read_exact(&mut b).await.unwrap();
                head.push(b[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let len = head
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                .unwrap_or(0);
            let mut body = vec![0u8; len];
            s.read_exact(&mut body).await.unwrap();
            let headers: Vec<String> = head.lines().skip(1).filter(|l| !l.is_empty()).map(str::to_owned).collect();
            seen.push((head.lines().next().unwrap().to_owned(), serde_json::from_slice(&body).unwrap_or(Value::Null), body, headers));
            let a = match a {
                Answer::Gated(arrived, go, inner) => {
                    arrived.notify_one();
                    go.notified().await;
                    *inner
                }
                a => a,
            };
            match a {
                Answer::Gated(..) => unreachable!("one gate per answer"),
                Answer::HangUp => drop(s),
                Answer::Raw(head, body) => {
                    s.write_all(head.as_bytes()).await.unwrap();
                    s.write_all(&body).await.unwrap();
                }
                Answer::Json(status, v) => {
                    let b = v.to_string();
                    let msg = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
                    s.write_all(msg.as_bytes()).await.unwrap();
                }
            }
        }
        seen
    });
    (client, task)
}

fn route(c: HubClient) -> (String, HubClient, u64) {
    (URL.to_owned(), c, 0)
}

fn receipt(created: bool) -> Value {
    json!({"feed_id": "build", "post_id": "p9", "seq": "9", "at": "2026-12-17T11:10:00.000Z", "created": created, "duplicate": false, "unread": 3})
}

#[tokio::test]
async fn a_post_is_stored_with_its_key_before_anything_goes_and_shows_as_pending() {
    let (e, s, cap, me) = setup();
    e.feed_send(post("c1", "Ready")).await.unwrap();
    let o = s.feed_outbox_post("c1").unwrap().expect("queued");
    assert!(valid_op(&o.op), "a stored retry key: {}", o.op);
    assert_eq!((o.state.as_str(), o.create_if_missing, o.name.as_deref()), ("queued", false, None));
    // a second press is the same post, with the same key
    e.feed_send(post("c1", "Ready")).await.unwrap();
    assert_eq!(s.feed_outbox_post("c1").unwrap().unwrap().op, o.op);
    let shown = s.feed_outbox_posts(HUB_ID, "build", &me).unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].state.as_deref(), shown[0].outgoing, shown[0].body.as_str()), (Some("queued"), true, "Ready"));
    assert!(cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Feed { key: k, .. } if *k == key())));
}

#[tokio::test]
async fn a_lost_answer_is_resent_with_the_same_key_and_arguments() {
    let (e, s, _cap, me) = setup();
    let (client, hub) = fake_hub(vec![Answer::HangUp, Answer::Json(200, receipt(false))]).await;
    e.feed_send(NewFeedPost { reply_to: Some("p8".into()), ..post("c1", "Ready") }).await.unwrap();
    let op = s.feed_outbox_post("c1").unwrap().unwrap().op;
    e.send_feed_post("c1", route(client.clone())).await.unwrap();
    let o = s.feed_outbox_post("c1").unwrap().expect("still queued after a lost answer");
    assert_eq!((o.state.as_str(), o.op.as_str(), o.tries), ("queued", op.as_str(), 1));
    assert!(o.next_at > 0, "it waits before the next try");
    e.send_feed_post("c1", route(client)).await.unwrap();
    assert!(s.feed_outbox_post("c1").unwrap().is_none(), "the hub took it");
    let seen = hub.await.unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].0.starts_with("POST /api/feeds/send "), "{}", seen[0].0);
    assert_eq!(seen[0].1, seen[1].1, "the retry is the same request");
    assert_eq!(seen[0].1, json!({"hub_id": HUB_ID, "feed_id": "build", "op": op, "body": "Ready", "reply_to": "p8"}));
    let cached = s.feed_posts(HUB_ID, "build", &me).unwrap();
    let p = cached.iter().find(|p| p.id == "p9").expect("the accepted post is cached under the hub's id");
    assert_eq!((p.seq.as_str(), p.outgoing, p.unread, p.state.as_deref()), ("9", true, false, None));
}

#[tokio::test]
async fn an_operation_conflict_fails_the_post_and_its_retry_keeps_the_key() {
    let (e, s, _cap, _me) = setup();
    let conflict = json!({"code": "feed_conflict", "reason": "operation", "detail": "this op was already used for a different request"});
    let (client, hub) = fake_hub(vec![Answer::Json(409, conflict), Answer::Json(200, receipt(false))]).await;
    e.feed_send(post("c1", "Ready")).await.unwrap();
    let op = s.feed_outbox_post("c1").unwrap().unwrap().op;
    e.send_feed_post("c1", route(client.clone())).await.unwrap();
    let o = s.feed_outbox_post("c1").unwrap().unwrap();
    assert_eq!((o.state.as_str(), o.op.as_str()), ("failed", op.as_str()));
    assert!(o.error.as_deref().is_some_and(|w| w.contains("key")), "{:?}", o.error);
    // only the user's retry sends it again, with the same key
    assert!(s.feed_send_heads(i64::MAX).unwrap().is_empty(), "a failed post is not sent by itself");
    e.feed_retry(&key(), "c1").unwrap();
    let o = s.feed_outbox_post("c1").unwrap().unwrap();
    assert_eq!((o.state.as_str(), o.op.as_str(), o.error.as_deref()), ("queued", op.as_str(), None));
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert_eq!(seen[0].1["op"], seen[1].1["op"]);
    assert_eq!(seen[1].1["op"], json!(op));
}

#[tokio::test]
async fn a_refusal_fails_the_post_with_the_hubs_words() {
    let (e, s, _cap, _me) = setup();
    let (client, _hub) = fake_hub(vec![Answer::Json(404, json!({"code": "feed_not_found", "detail": "reply_to names no post of this feed you can see"}))]).await;
    e.feed_send(post("c1", "Ready")).await.unwrap();
    e.send_feed_post("c1", route(client)).await.unwrap();
    let o = s.feed_outbox_post("c1").unwrap().unwrap();
    assert_eq!((o.state.as_str(), o.error.as_deref()), ("failed", Some("reply_to names no post of this feed you can see")));
    assert!(e.feed_retry(&key(), "nope").is_err(), "only a failed post of ours");
}

#[tokio::test]
async fn a_pending_feeds_post_creates_it_with_the_name_and_the_receipt_clears_pending() {
    let (e, s, _cap, _me) = setup();
    s.feed_test_pending(HUB_ID, "build", Some("Build updates")).unwrap();
    let (client, hub) = fake_hub(vec![Answer::Json(200, receipt(true))]).await;
    e.feed_send(post("c1", "Starting")).await.unwrap();
    let o = s.feed_outbox_post("c1").unwrap().unwrap();
    assert_eq!((o.create_if_missing, o.name.as_deref()), (true, Some("Build updates")));
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert_eq!(seen[0].1["create_if_missing"], json!(true));
    assert_eq!(seen[0].1["name"], json!("Build updates"));
    assert_eq!(s.feed_test_pending_flags(HUB_ID, "build").unwrap(), (false, None));
}

#[tokio::test]
async fn a_hub_without_feeds_refuses_the_post_here_and_stores_nothing() {
    let (e, s, _cap, _me) = setup();
    s.set_hub_feeds(URL, Some(HUB_ID), false, None).unwrap();
    assert!(e.feed_send(post("c1", "Ready")).await.is_err());
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
}

#[tokio::test]
async fn the_bridge_sends_and_retries() {
    let (e, s, _cap, _me) = setup();
    e.feed_call("hc_feed_send", &json!({"post": {"id": "c1", "key": key(), "body": "Ready", "reply_to": null, "attachments": []}}))
        .await
        .unwrap();
    assert!(s.feed_outbox_post("c1").unwrap().is_some());
    s.feed_post_failed("c1", "x").unwrap();
    e.feed_call("hc_feed_retry", &json!({"key": key(), "id": "c1"})).await.unwrap();
    assert_eq!(s.feed_outbox_post("c1").unwrap().unwrap().state, "queued");
}

#[test]
fn one_feeds_posts_go_in_order_and_an_answer_that_never_came_ends_after_seven_days() {
    let (_e, s, _cap, _me) = setup();
    s.queue_feed_post(HUB_ID, "build", "c1", "one", None, "2026-12-17T10:00:00.000Z").unwrap();
    s.queue_feed_post(HUB_ID, "build", "c2", "two", None, "2026-12-17T10:00:01.000Z").unwrap();
    let heads: Vec<String> = s.feed_send_heads(i64::MAX).unwrap().into_iter().map(|o| o.id).collect();
    assert_eq!(heads, ["c1"], "the second waits for the first");
    let t0 = humantime::parse_rfc3339("2026-12-17T10:00:00Z").unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    s.feed_post_later("c1", t0 + 1000).unwrap();
    assert!(s.feed_send_heads(t0 + 1000).unwrap().is_empty(), "c1 waits, and c2 behind it");
    s.feed_post_later("c1", t0 + FEED_RETRY_HORIZON_MS).unwrap();
    let o = s.feed_outbox_post("c1").unwrap().unwrap();
    assert_eq!((o.state.as_str(), o.error.as_deref()), ("failed", Some(FEED_NO_ANSWER)));
    let heads: Vec<String> = s.feed_send_heads(i64::MAX).unwrap().into_iter().map(|o| o.id).collect();
    assert_eq!(heads, ["c2"]);
}

#[test]
fn a_receipt_delivery_already_brought_keeps_delivery_s_copy() {
    let (_e, s, _cap, me) = setup();
    let o = s.queue_feed_post(HUB_ID, "build", "c1", "Ready", None, "2026-12-17T10:00:00.000Z").unwrap();
    let sent: FeedSent = serde_json::from_value(receipt(false)).unwrap();
    s.feed_post_sent(&o, &sent, &me).unwrap();
    s.feed_post_sent(&o, &sent, &me).unwrap();
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
    assert_eq!(s.feed_posts(HUB_ID, "build", &me).unwrap().iter().filter(|p| p.id == "p9").count(), 1);
}

// ------------------------------------------------------------ files and long posts

fn uploaded(id: &str, name: &str, bytes: &[u8]) -> Answer {
    Answer::Json(
        200,
        json!({"file": {"id": id, "name": name, "bytes": bytes.len().to_string(), "mime": null, "sha256": sha(bytes)},
               "expires_at": "2099-12-24T11:00:00.000Z", "duplicate": false}),
    )
}

/// A request line's query, as pairs.
fn query(line: &str) -> Vec<(String, String)> {
    let target = line.split(' ').nth(1).unwrap();
    let url = url::Url::parse(&format!("http://x{target}")).unwrap();
    url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

fn q<'a>(pairs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    pairs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

#[tokio::test]
async fn a_posts_files_go_up_for_the_feed_and_the_post_names_them_in_order() {
    let (e, s, cap, me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    let b = picked(&cap, "b.png", b"0123456789");
    let (client, hub) = fake_hub(vec![uploaded("f1", "a.txt", b"abc"), uploaded("f2", "b.png", b"0123456789"), Answer::Json(200, receipt(false))]).await;
    e.feed_send(NewFeedPost { attachments: vec![a.clone(), b], ..post("c1", "two files") }).await.unwrap();
    let pending = s.feed_outbox_posts(HUB_ID, "build", &me).unwrap();
    assert_eq!(pending[0].files.iter().map(|f| (f.name.as_str(), f.state.as_str())).collect::<Vec<_>>(), [("a.txt", "pending"), ("b.png", "pending")]);
    assert_eq!(pending[0].files[0].source.as_deref(), Some(a.source.as_str()), "shown from where it was picked");
    // the source can change now: what goes up is the private copy
    std::fs::write(&a.source, b"XYZ").unwrap();
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[0].0.starts_with("POST /api/feeds/files?"), "{}", seen[0].0);
    let q0 = query(&seen[0].0);
    assert_eq!(
        (q(&q0, "hub_id"), q(&q0, "feed_id"), q(&q0, "name"), q(&q0, "bytes"), q(&q0, "sha256"), q(&q0, "create_if_missing")),
        (Some(HUB_ID), Some("build"), Some("a.txt"), Some("3"), Some(sha(b"abc").as_str()), None)
    );
    assert!(q(&q0, "op").is_some_and(valid_op));
    assert_ne!(q(&q0, "op"), q(&query(&seen[1].0), "op"), "each upload has its own key");
    assert_eq!(seen[0].2, b"abc", "the raw bytes of the copy made at Send");
    assert_eq!(seen[2].1["files"], json!(["f1", "f2"]));
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
    let p = s.feed_posts(HUB_ID, "build", &me).unwrap().into_iter().find(|p| p.id == "p9").unwrap();
    assert_eq!(p.files.iter().map(|f| f.id.as_deref()).collect::<Vec<_>>(), [Some("f1"), Some("f2")]);
    assert!(cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::FeedTransfer { upload: true, feed, .. } if *feed == key())));
}

#[tokio::test]
async fn a_lost_upload_answer_is_resent_with_the_same_upload_key() {
    let (e, s, cap, _me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    let (client, hub) = fake_hub(vec![Answer::HangUp, uploaded("f1", "a.txt", b"abc"), Answer::Json(200, receipt(false))]).await;
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "") }).await.unwrap();
    e.send_feed_post("c1", route(client.clone())).await.unwrap();
    assert_eq!(s.feed_outbox_post("c1").unwrap().unwrap().state, "queued");
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert_eq!(seen[0].0, seen[1].0, "the same upload again: the same query, the same key");
    assert_eq!(seen[2].1["files"], json!(["f1"]));
    assert!(seen[2].1.get("body").is_none(), "a file-only post sends no text");
}

#[tokio::test]
async fn a_long_text_goes_up_as_the_body_part() {
    let (e, _s, _cap, _me) = setup();
    let long = "x".repeat(70 * 1024);
    let (client, hub) = fake_hub(vec![uploaded("t1", "post.txt", long.as_bytes()), Answer::Json(200, receipt(false))]).await;
    e.feed_send(post("c1", &long)).await.unwrap();
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    let q0 = query(&seen[0].0);
    assert_eq!((q(&q0, "bytes"), q(&q0, "sha256")), (Some("71680"), Some(sha(long.as_bytes()).as_str())));
    assert_eq!(seen[0].2.len(), long.len());
    assert_eq!(seen[1].1["body_part"], json!("t1"));
    assert!(seen[1].1.get("body").is_none(), "body or body_part, never both");
}

#[tokio::test]
async fn a_first_posts_files_are_staged_for_the_feed_it_creates() {
    let (e, s, cap, _me) = setup();
    s.feed_test_pending(HUB_ID, "build", None).unwrap();
    let a = picked(&cap, "a.txt", b"abc");
    let (client, hub) = fake_hub(vec![uploaded("f1", "a.txt", b"abc"), Answer::Json(200, receipt(true))]).await;
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "first") }).await.unwrap();
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert_eq!(q(&query(&seen[0].0), "create_if_missing"), Some("true"));
    assert_eq!(seen[1].1["create_if_missing"], json!(true));
}

#[tokio::test]
async fn an_upload_the_hub_dropped_goes_up_again_and_the_post_keeps_its_key() {
    let (e, s, cap, _me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    let gone = json!({"code": "feed_gone", "detail": "the staged upload expired"});
    let (client, hub) = fake_hub(vec![
        uploaded("f1", "a.txt", b"abc"),
        Answer::Json(410, gone),
        uploaded("f2", "a.txt", b"abc"),
        Answer::Json(200, receipt(false)),
    ])
    .await;
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "x") }).await.unwrap();
    e.send_feed_post("c1", route(client.clone())).await.unwrap();
    assert_eq!(s.feed_outbox_post("c1").unwrap().unwrap().state, "queued", "not failed: the file goes up again");
    e.send_feed_post("c1", route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert_ne!(q(&query(&seen[0].0), "op"), q(&query(&seen[2].0), "op"), "a new upload, a new key");
    assert_eq!(seen[1].1["op"], seen[3].1["op"], "the post keeps its key");
    assert_eq!((seen[1].1["files"].clone(), seen[3].1["files"].clone()), (json!(["f1"]), json!(["f2"])));
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
}

#[tokio::test]
async fn a_post_larger_than_the_hubs_limit_fails_here() {
    let (e, s, cap, _me) = setup();
    let a = picked(&cap, "a.txt", b"abcdef");
    let (client, hub) = fake_hub(vec![]).await;
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "") }).await.unwrap();
    e.send_feed_post("c1", (URL.to_owned(), client, 4)).await.unwrap();
    let o = s.feed_outbox_post("c1").unwrap().unwrap();
    assert_eq!(o.state, "failed");
    assert!(o.error.unwrap().contains("limit of 4 bytes"));
    assert!(hub.await.unwrap().is_empty(), "nothing went to the hub");
}

#[tokio::test]
async fn cancelling_an_upload_fails_the_post_and_retry_sends_it_again() {
    let (e, s, cap, me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "x") }).await.unwrap();
    let lid = s.feed_outbox_posts(HUB_ID, "build", &me).unwrap()[0].files[0].local_id.clone();
    e.feed_call("hc_feed_cancel_transfer", &json!({"key": key(), "id": "c1", "file": lid})).await.unwrap();
    let p = &s.feed_outbox_posts(HUB_ID, "build", &me).unwrap()[0];
    assert_eq!((p.state.as_deref(), p.files[0].state.as_str()), (Some("failed"), "cancelled"));
    e.feed_retry(&key(), "c1").unwrap();
    let p = &s.feed_outbox_posts(HUB_ID, "build", &me).unwrap()[0];
    assert_eq!((p.state.as_deref(), p.files[0].state.as_str()), (Some("queued"), "pending"));
}

#[tokio::test]
async fn a_queued_posts_private_copies_are_kept_until_the_hub_has_the_post() {
    let (e, s, cap, _me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "x") }).await.unwrap();
    let staged = {
        let root = cap.1.path().join(".hubchat-outbox");
        let dir = std::fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
        std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path().to_string_lossy().into_owned()
    };
    assert!(s.staging_in_use(&staged).unwrap(), "the chat's sweeper leaves a queued feed post's copy alone");
    let dir = std::path::Path::new(&staged).parent().unwrap();
    assert!(s.staging_directory_referenced(&format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR)).unwrap());
    let (client, hub) = fake_hub(vec![uploaded("f1", "a.txt", b"abc"), Answer::Json(200, receipt(false))]).await;
    e.send_feed_post("c1", route(client)).await.unwrap();
    hub.await.unwrap();
    assert!(!s.staging_in_use(&staged).unwrap());
    assert!(s.staging_due(i64::MAX).unwrap().contains(&staged), "the copy is collected once the post is on the hub");
}

// ------------------------------------------------------------ reactions, removal, name, picture

/// A post of the feed, cached here as delivery brings it.
fn cached(s: &Store, me: &str, id: &str, seq: u64, from: &str, reactions: Value) {
    let p: crate::hub_feeds::HubFeedPost = serde_json::from_value(json!({
        "id": id, "feed_id": "build", "seq": seq.to_string(), "from": from, "author_ref": "u1",
        "at": "2026-12-17T11:10:00.000Z", "body": "Ready", "files": [], "reactions": reactions
    }))
    .unwrap();
    s.put_posts(HUB_ID, "build", &[p], crate::store::Came::Delivery, me).unwrap();
}

/// Make the fake hub a connected saved hub that reports our hub id with feeds,
/// so `feed_route` picks it (as engine_pictures.rs's tests do).
fn attach(e: &Engine, base: HubClient) -> HubClient {
    let stop = CancelFlag::default();
    let client = base.bind_stop(stop.clone());
    let url = client.address().to_string();
    e.store.add_hub(&url, "2026-12-17T10:00:00Z").unwrap();
    e.store.set_hub_feeds(&url, Some(HUB_ID), true, Some(256)).unwrap();
    e.hubs.lock().unwrap().insert(
        url.clone(),
        super::super::HubRuntime {
            client: client.clone(),
            stop,
            read_grant: None,
            retry_now: Arc::new(tokio::sync::Notify::new()),
            kick: Arc::new(tokio::sync::Notify::new()),
            fill: Arc::new(tokio::sync::Notify::new()),
            status: super::super::HubStatus { hub_id: None, slug: None, max_feed_history: None,
                url,
                name: "feed-proof".into(),
                state: super::super::HubState::Connected,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: 1_000_000,
                features: vec!["feeds".into()],
                version: None,
                answered_ms: None,
                waiting_since_ms: None,
                translation: None,
                clock_offset_ms: None,
                supports_reactions_cached: false,
                secure: false,
                has_token: false,
                token_hint: None,
                token_error: None,
            },
        },
    );
    client
}

#[tokio::test]
async fn a_reaction_is_pending_until_the_hub_takes_it_and_its_answer_is_kept() {
    let (e, s, _cap, me) = setup();
    cached(&s, &me, "p9", 9, "bob.222222", json!([]));
    e.feed_react(&key(), "p9", "👍", "add").unwrap();
    assert_eq!(s.feed_pending_reactions(HUB_ID, "build").unwrap().len(), 1);
    let theirs = json!([{"emoji": "👍", "count": 1, "actors": [me.clone()]}]);
    let (client, hub) = fake_hub(vec![Answer::HangUp, Answer::Json(200, json!({"post_id": "p9", "changed": true, "reactions": theirs, "duplicate": false}))]).await;
    e.drain_feed_controls(HUB_ID, route(client.clone())).await.unwrap();
    assert_eq!(s.feed_pending_reactions(HUB_ID, "build").unwrap().len(), 1, "no answer: still pending");
    s.feed_test_due_now().unwrap();
    e.drain_feed_controls(HUB_ID, route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert!(seen[0].0.starts_with("POST /api/feeds/reactions "));
    assert_eq!(seen[0].1, seen[1].1, "resent with the same key");
    assert_eq!((seen[0].1["action"].clone(), seen[0].1["emoji"].clone(), seen[0].1["post_id"].clone()), (json!("add"), json!("👍"), json!("p9")));
    assert!(seen[0].1["op"].as_str().is_some_and(valid_op));
    assert!(s.feed_pending_reactions(HUB_ID, "build").unwrap().is_empty());
    let p = s.feed_posts(HUB_ID, "build", &me).unwrap().into_iter().find(|p| p.id == "p9").unwrap();
    assert!(p.reactions[0].mine && p.reactions[0].count == 1);
}

#[tokio::test]
async fn undoing_a_reaction_never_sent_cancels_it_and_one_maybe_sent_is_replaced_with_a_new_key() {
    let (e, s, _cap, me) = setup();
    cached(&s, &me, "p9", 9, "bob.222222", json!([]));
    e.feed_react(&key(), "p9", "👍", "add").unwrap();
    e.feed_react(&key(), "p9", "👍", "remove").unwrap();
    assert!(s.feed_pending_reactions(HUB_ID, "build").unwrap().is_empty(), "never sent: nothing to undo");
    e.feed_react(&key(), "p9", "👍", "add").unwrap();
    let first = s.feed_reactions_due(HUB_ID, i64::MAX).unwrap().remove(0);
    s.feed_reaction_attempt(&first).unwrap();
    e.feed_react(&key(), "p9", "👍", "remove").unwrap();
    let now = s.feed_reactions_due(HUB_ID, i64::MAX).unwrap().remove(0);
    assert_eq!(now.op, "remove");
    assert_ne!(now.op_key, first.op_key, "another request, another key");
    assert!(e.feed_react(&key(), "p9", "not an emoji", "add").is_err());
}

fn removed(s: &Store, me: &str, id: &str) -> bool {
    s.feed_posts(HUB_ID, "build", me).unwrap().into_iter().find(|p| p.id == id).unwrap().removed
}

#[tokio::test]
async fn removing_an_own_post_settles_when_the_hub_takes_it_and_the_removal_keeps_its_key() {
    let (e, s, _cap, me) = setup();
    cached(&s, &me, "p9", 9, &me, json!([]));
    cached(&s, &me, "p10", 10, "bob.222222", json!([]));
    assert!(e.feed_remove_post(&key(), "p10").await.is_err(), "only your own posts");
    let (base, hub) = fake_hub(vec![
        Answer::Json(503, json!({"code": "feed_unavailable", "detail": "busy"})),
        Answer::Json(200, json!({"feed_id": "build", "post_id": "p9", "removed": true, "duplicate": false})),
    ])
    .await;
    let client = attach(&e, base);
    // no answer yet: the post stays while its key goes again
    e.feed_remove_post(&key(), "p9").await.unwrap();
    assert!(!removed(&s, &me, "p9"), "kept until the hub takes it");
    s.feed_test_due_now().unwrap();
    e.drain_feed_controls(HUB_ID, route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert!(seen[0].0.starts_with("POST /api/feeds/remove "));
    assert_eq!(seen[0].1, seen[1].1, "the same key and arguments");
    assert_eq!(seen[1].1["post_id"], json!("p9"));
    assert!(s.feed_ops_due(HUB_ID, "remove", i64::MAX).unwrap().is_empty());
    let p = s.feed_posts(HUB_ID, "build", &me).unwrap().into_iter().find(|p| p.id == "p9").unwrap();
    assert!(p.removed && p.body.is_empty(), "\"Post removed\" once the hub took it");
}

#[tokio::test]
async fn a_refused_removal_keeps_the_post_with_the_hubs_words_and_a_post_the_hub_lost_is_gone() {
    let (e, s, _cap, me) = setup();
    cached(&s, &me, "p9", 9, &me, json!([]));
    cached(&s, &me, "p11", 11, &me, json!([]));
    let (base, _hub) = fake_hub(vec![
        Answer::Json(403, json!({"code": "feed_forbidden", "detail": "this hub doesn't let you remove posts here"})),
        Answer::Json(404, json!({"code": "feed_not_found", "detail": "no such post"})),
    ])
    .await;
    attach(&e, base);
    let err = e.feed_remove_post(&key(), "p9").await.unwrap_err().to_string();
    assert!(err.contains("doesn't let you remove"), "{err}");
    assert!(!removed(&s, &me, "p9"), "the text is still here");
    assert!(s.feed_ops_due(HUB_ID, "remove", i64::MAX).unwrap().is_empty(), "nothing more to send");
    e.feed_remove_post(&key(), "p11").await.unwrap();
    assert!(removed(&s, &me, "p11"), "404: the post is gone on the hub, so here too");
}

#[tokio::test]
async fn removing_a_post_not_on_the_hub_yet_takes_it_out_of_the_queue() {
    let (e, s, _cap, me) = setup();
    e.feed_send(post("c1", "oops")).await.unwrap();
    e.feed_remove_post(&key(), "c1").await.unwrap();
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
    assert!(s.feed_outbox_posts(HUB_ID, "build", &me).unwrap().is_empty());
    assert!(s.feed_ops_due(HUB_ID, "remove", i64::MAX).unwrap().is_empty(), "nothing to tell the hub");
}

#[tokio::test]
async fn a_failed_or_queued_post_is_discarded_with_its_files_and_nothing_else_is() {
    let (e, s, cap, me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "oops") }).await.unwrap();
    e.feed_send(post("c2", "in flight")).await.unwrap();
    assert!(s.feed_post_start("c2").unwrap());
    assert!(e.feed_write_call("hc_feed_discard_post", &json!({"key": key(), "id": "c2"})).await.is_err(), "being sent: wait for its answer");
    assert!(e.feed_discard_post(&key(), "p9").is_err(), "not in the queue: nothing is touched");
    assert!(s.staging_due(i64::MAX).unwrap().is_empty());
    assert_eq!(e.feed_write_call("hc_feed_discard_post", &json!({"key": key(), "id": "c1"})).await.unwrap(), Value::Null, "never tried: no sentence");
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
    assert_eq!(s.feed_outbox_posts(HUB_ID, "build", &me).unwrap().len(), 1, "c2 stays");
    assert_eq!(s.staging_due(i64::MAX).unwrap().len(), 1, "its private copy goes to the staging sweep");
    assert!(s.feed_ops_due(HUB_ID, "remove", i64::MAX).unwrap().is_empty(), "nothing to tell the hub");
}

#[tokio::test]
async fn a_name_is_set_and_cleared_with_who_and_when_and_an_unanswered_try_keeps_its_key() {
    let (e, s, _cap, me) = setup();
    let (base, hub) = fake_hub(vec![
        Answer::HangUp,
        Answer::Json(200, json!({"feed_id": "build", "name": "Build updates", "by": me.clone(), "at": "2026-12-17T11:00:00.000Z", "duplicate": false})),
        Answer::Json(200, json!({"feed_id": "build", "name": null, "by": me.clone(), "at": "2026-12-17T11:05:00.000Z", "duplicate": false})),
    ])
    .await;
    attach(&e, base);
    assert!(e.feed_set_name(&key(), Some("Build updates")).await.is_err(), "no answer: the window hears it");
    e.feed_set_name(&key(), Some("  Build updates ")).await.unwrap();
    let f = s.feed_test_name(HUB_ID, "build").unwrap();
    assert_eq!((f.0.as_deref(), f.1.as_deref(), f.2.as_deref()), (Some("Build updates"), Some(me.as_str()), Some("2026-12-17T11:00:00.000Z")));
    e.feed_set_name(&key(), None).await.unwrap();
    let seen = hub.await.unwrap();
    assert!(seen[0].0.starts_with("POST /api/feeds/name "));
    assert_eq!(seen[0].1, seen[1].1, "the same name again: the same key");
    assert_eq!(seen[1].1["name"], json!("Build updates"));
    assert_eq!(seen[2].1["name"], Value::Null, "a clear is an explicit null (K10)");
    assert!(seen[2].1.as_object().unwrap().contains_key("name"));
    assert_ne!(seen[2].1["op"], seen[1].1["op"]);
    let f = s.feed_test_name(HUB_ID, "build").unwrap();
    assert_eq!((f.0, f.1.as_deref()), (None, Some(me.as_str())), "a clear keeps who made it (K29 as corrected)");
}

#[tokio::test]
async fn a_pending_feeds_name_changes_here_and_its_picture_waits_for_the_first_post() {
    let (e, s, _cap, _me) = setup();
    s.feed_test_pending(HUB_ID, "build", Some("Build")).unwrap();
    e.feed_set_name(&key(), Some("Build updates")).await.unwrap();
    assert_eq!(s.feed_test_pending_flags(HUB_ID, "build").unwrap(), (true, Some("Build updates".into())));
    assert!(e.feed_set_picture(&key(), None, None).await.is_err());
}

#[tokio::test]
async fn a_picture_is_set_as_a_png_and_cleared_with_a_revision() {
    use base64::Engine as _;
    let (e, _s, _cap, me) = setup();
    let mut png = Vec::new();
    {
        let mut p = png::Encoder::new(&mut png, 2, 2);
        p.set_color(png::ColorType::Rgba);
        p.set_depth(png::BitDepth::Eight);
        p.write_header().unwrap().write_image_data(&[200; 16]).unwrap();
    }
    let input = base64::engine::general_purpose::STANDARD.encode(&png);
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let rev2 = "00000000000000000002-1234567890abcdef1234567890abcdef";
    let (base, hub) = fake_hub(vec![
        Answer::Json(200, json!({"feed_id": "build", "revision": rev1, "at": "2026-12-17T11:30:00.000Z", "by": me.clone(), "duplicate": false})),
        Answer::Json(200, json!({"feed_id": "build", "revision": rev2, "at": "2026-12-17T11:31:00.000Z", "by": me.clone(), "duplicate": false})),
    ])
    .await;
    attach(&e, base);
    let set = e.feed_set_picture(&key(), Some(input), None).await.unwrap();
    assert_eq!(set.meta.revision, rev1);
    assert!(set.meta.sha256.is_some() && set.data.is_some());
    let cleared = e.feed_set_picture(&key(), None, None).await.unwrap();
    assert_eq!((cleared.meta.revision.as_str(), cleared.data.is_none()), (rev2, true));
    let seen = hub.await.unwrap();
    assert!(seen[0].0.starts_with("POST /api/feeds/picture "));
    let sent = base64::engine::general_purpose::STANDARD.decode(seen[0].1["data"].as_str().unwrap()).unwrap();
    assert!(sent.starts_with(b"\x89PNG"), "the hub gets a PNG");
    assert_eq!(seen[1].1["data"], Value::Null);
    assert!(seen[1].1.as_object().unwrap().contains_key("data"), "a clear is an explicit null (K10)");
}

// ------------------------------------------------------------ bodies, downloads, previews, media, notices

/// A file answer as the hub gives it (A5): the size and digest headers, a
/// whole body (200) or a range of it (206).
fn file_answer(all: &[u8], from: usize) -> Answer {
    let part = &all[from..];
    let mut head = if from == 0 {
        "HTTP/1.1 200 OK\r\n".to_string()
    } else {
        format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\n", all.len() - 1, all.len())
    };
    head.push_str(&format!(
        "Content-Type: application/octet-stream\r\nX-Feed-File-Size: {}\r\nX-Feed-File-SHA256: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        all.len(),
        sha(all),
        part.len()
    ));
    Answer::Raw(head, part.to_vec())
}

/// A post with one file, cached as delivery brings it.
fn cached_with_file(s: &Store, me: &str, id: &str, from: &str, name: &str, bytes: &[u8]) -> String {
    let p: crate::hub_feeds::HubFeedPost = serde_json::from_value(json!({
        "id": id, "feed_id": "build", "seq": "9", "from": from, "author_ref": "u1", "at": "2026-12-17T11:10:00.000Z",
        "body": "", "files": [{"id": "f1", "name": name, "bytes": bytes.len().to_string(), "mime": null, "sha256": sha(bytes)}], "reactions": []
    }))
    .unwrap();
    s.put_posts(HUB_ID, "build", &[p], crate::store::Came::Delivery, me).unwrap();
    s.feed_posts(HUB_ID, "build", me).unwrap().into_iter().find(|p| p.id == id).unwrap().files[0].local_id.clone()
}

#[tokio::test]
async fn a_long_posts_whole_text_is_fetched_once_and_kept() {
    let (e, s, _cap, me) = setup();
    let long = "é".repeat(40_000);
    let p: crate::hub_feeds::HubFeedPost = serde_json::from_value(json!({
        "id": "p9", "feed_id": "build", "seq": "9", "from": "bob.222222", "author_ref": "u1", "at": "2026-12-17T11:10:00.000Z",
        "body": "é".repeat(20_000), "body_bytes": long.len().to_string(), "files": [], "reactions": []
    }))
    .unwrap();
    s.put_posts(HUB_ID, "build", &[p], crate::store::Came::Delivery, &me).unwrap();
    cached(&s, &me, "p10", 10, "bob.222222", json!([]));
    assert_eq!(e.feed_body(&key(), "p10").await.unwrap(), "Ready", "a short post's text is here already");
    let (base, hub) = fake_hub(vec![file_answer(long.as_bytes(), 0)]).await;
    attach(&e, base);
    assert_eq!(e.feed_body(&key(), "p9").await.unwrap(), long);
    assert_eq!(e.feed_body(&key(), "p9").await.unwrap(), long, "kept: asked once");
    let seen = hub.await.unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].0.starts_with("GET /api/feeds/body?"));
    let q0 = query(&seen[0].0);
    assert_eq!((q(&q0, "hub_id"), q(&q0, "feed_id"), q(&q0, "post_id")), (Some(HUB_ID), Some("build"), Some("p9")));
}

#[tokio::test]
async fn a_download_resumes_with_a_range_checks_the_digest_and_saves_the_file() {
    let (e, s, cap, me) = setup();
    let data: Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
    let lid = cached_with_file(&s, &me, "p9", "bob.222222", "plan.pdf", &data);
    e.feed_download(&key(), "p9", &lid, false).unwrap();
    let job = s.feed_downloads_due(i64::MAX).unwrap().remove(0);
    // 100 bytes were saved by an earlier try
    std::fs::create_dir_all(std::path::Path::new(&job.partial).parent().unwrap()).unwrap();
    std::fs::write(&job.partial, &data[..100]).unwrap();
    s.feed_test_download_saved(&lid, 100).unwrap();
    let job = s.feed_downloads_due(i64::MAX).unwrap().remove(0);
    let (client, hub) = fake_hub(vec![file_answer(&data, 100)]).await;
    e.run_feed_download(job, route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert!(seen[0].0.starts_with("GET /api/feeds/files/f1?"));
    assert!(seen[0].3.iter().any(|h| h.eq_ignore_ascii_case("range: bytes=100-")), "{:?}", seen[0].3);
    let f = s.feed_posts(HUB_ID, "build", &me).unwrap().into_iter().find(|p| p.id == "p9").unwrap().files.remove(0);
    assert_eq!(f.state, "done");
    let saved = f.local_path.unwrap();
    assert!(saved.starts_with(&cap.1.path().to_string_lossy().into_owned()));
    assert_eq!(std::fs::read(&saved).unwrap(), data);
}

#[tokio::test]
async fn a_download_that_arrives_damaged_is_never_saved() {
    let (e, s, _cap, me) = setup();
    let data = b"the real bytes".to_vec();
    let lid = cached_with_file(&s, &me, "p9", "bob.222222", "a.bin", &data);
    e.feed_download(&key(), "p9", &lid, false).unwrap();
    let job = s.feed_downloads_due(i64::MAX).unwrap().remove(0);
    // the headers say one file, the bytes are another
    let mut head = String::from("HTTP/1.1 200 OK\r\n");
    head.push_str(&format!("X-Feed-File-Size: {}\r\nX-Feed-File-SHA256: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len(), sha(&data), data.len()));
    let (client, _hub) = fake_hub(vec![Answer::Raw(head, b"the fake bytes".to_vec())]).await;
    let (partial, dest) = (job.partial.clone(), job.destination.clone());
    e.run_feed_download(job, route(client)).await.unwrap();
    let f = s.feed_posts(HUB_ID, "build", &me).unwrap().into_iter().find(|p| p.id == "p9").unwrap().files.remove(0);
    assert_ne!(f.state, "done");
    assert!(f.local_path.is_none());
    // a file of the right size with another digest is refused before the final rename
    assert!(!std::path::Path::new(&dest).exists(), "nothing where downloads go");
    assert!(!std::path::Path::new(&partial).exists(), "the damaged bytes are gone");
    let j = s.feed_download_job(&lid).unwrap().unwrap();
    assert_eq!((j.state.as_str(), f.error.as_deref()), ("failed", Some("The downloaded file was damaged. Download it again.")), "the chat's words; not fetched again by itself");
    assert!(s.feed_downloads_due(i64::MAX).unwrap().is_empty());
}

#[tokio::test]
async fn the_download_sweepers_leave_a_live_feed_partial_alone() {
    let (e, s, _cap, me) = setup();
    let lid = cached_with_file(&s, &me, "p9", "bob.222222", "a.bin", b"abc");
    e.feed_download(&key(), "p9", &lid, false).unwrap();
    let partial = s.feed_download_job(&lid).unwrap().unwrap().partial;
    s.queue_orphan_partial(&partial).unwrap();
    assert!(!s.download_gc_due(i64::MAX as u64).unwrap().iter().any(|(p, _)| *p == partial), "a day-old scan does not queue it");
    assert!(s.download_partial_referenced(&partial).unwrap());
}

#[tokio::test]
async fn a_file_is_opened_from_where_it_is_and_a_made_up_one_is_nothing() {
    let (e, s, cap, me) = setup();
    let a = picked(&cap, "clip.mp4", b"0123456789");
    e.feed_send(NewFeedPost { attachments: vec![a.clone()], ..post("c1", "x") }).await.unwrap();
    let lid = s.feed_outbox_posts(HUB_ID, "build", &me).unwrap()[0].files[0].local_id.clone();
    assert_eq!(e.feed_file_source(&key(), "c1", &lid).unwrap(), (a.source.clone(), "clip.mp4".into()), "our own file where it was picked");
    let info = e.feed_preview_info(&key(), "c1", &lid).unwrap();
    assert!(info.own && info.sources[0] == a.source);
    // a player's range comes from this device's copy: no hub is asked
    let got = e.feed_media_range(&key(), "c1", &lid, Some("bytes=2-4"), None).await.unwrap();
    assert!(matches!(got, crate::media::MediaAnswer::Part { ref body, .. } if body == b"234"));
    // someone else's file not downloaded: nothing to open; a made-up one: no such file
    let theirs = cached_with_file(&s, &me, "p9", "bob.222222", "b.png", b"png");
    assert!(e.feed_file_source(&key(), "p9", &theirs).is_err());
    assert!(e.feed_preview_info(&key(), "p9", "made-up").is_err());
    assert!(e.feed_media_range(&key(), "p9", "made-up", None, None).await.is_err());
    assert!(e.feed_preview_info(&key(), "p404", &theirs).is_err(), "a file is named by its own post");
    assert!(e.feed_post_kept(&key(), "p9").unwrap() && e.feed_post_kept(&key(), "c1").unwrap());
    assert!(!e.feed_post_kept(&key(), "p404").unwrap());
}

#[tokio::test]
async fn a_failed_upload_owes_the_chats_failed_file_notice_naming_the_feed() {
    let (e, s, cap, _me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    let (client, _hub) = fake_hub(vec![Answer::Json(413, json!({"code": "feed_too_large", "detail": "the file exceeds the hub's limit"}))]).await;
    e.feed_send(NewFeedPost { attachments: vec![a], ..post("c1", "x") }).await.unwrap();
    e.send_feed_post("c1", route(client)).await.unwrap();
    let due = s.feed_failures_due(i64::MAX).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!((due[0].0.peer.as_str(), due[0].0.message_id.as_str(), due[0].0.download), (key().as_str(), "c1", false));
    e.deliver_feed_transfer_failures(u64::MAX / 2).await;
    assert!(s.feed_failures_due(i64::MAX).unwrap().is_empty(), "said once");
    // a retry is a new episode: a new failure may say so again
    e.feed_retry(&key(), "c1").unwrap();
    s.feed_post_failed("c1", "again").unwrap();
    assert_eq!(s.feed_failures_due(i64::MAX).unwrap().len(), 1);
}

// ------------------------------------------------------------ review round 1

#[tokio::test]
async fn a_download_left_running_by_a_worker_that_died_runs_again() {
    let (e, s, _cap, me) = setup();
    let data = b"abcdef".to_vec();
    let lid = cached_with_file(&s, &me, "p9", "bob.222222", "a.bin", &data);
    e.feed_download(&key(), "p9", &lid, false).unwrap();
    // a worker took it and died (the process ended, or the task panicked)
    assert!(s.feed_download_begin(&lid).unwrap().is_some());
    assert_eq!(s.feed_download_job(&lid).unwrap().unwrap().state, "running");
    let job = s.feed_downloads_due(i64::MAX).unwrap().into_iter().find(|j| j.local_id == lid).expect("a job left running is launched again");
    let (client, _hub) = fake_hub(vec![file_answer(&data, 0)]).await;
    e.run_feed_download(job, route(client)).await.unwrap();
    assert_eq!(s.feed_download_job(&lid).unwrap().unwrap().state, "done");
}

#[tokio::test]
async fn a_download_whose_progress_is_over_a_day_old_starts_over_and_gives_the_disk_back() {
    let (e, s, _cap, me) = setup();
    let data: Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
    let lid = cached_with_file(&s, &me, "p9", "bob.222222", "plan.pdf", &data);
    e.feed_download(&key(), "p9", &lid, false).unwrap();
    let job = s.feed_downloads_due(i64::MAX).unwrap().remove(0);
    std::fs::create_dir_all(std::path::Path::new(&job.partial).parent().unwrap()).unwrap();
    std::fs::write(&job.partial, &data[..100]).unwrap();
    s.feed_test_download_saved(&lid, 100).unwrap();
    s.feed_test_download_age(&lid, unix_ms() as i64 - 2 * 86_400_000).unwrap();
    let old = job.partial.clone();
    let job = s.feed_downloads_due(i64::MAX).unwrap().remove(0);
    let (client, hub) = fake_hub(vec![file_answer(&data, 0)]).await;
    e.run_feed_download(job, route(client)).await.unwrap();
    let seen = hub.await.unwrap();
    assert!(!seen[0].3.iter().any(|h| h.to_ascii_lowercase().starts_with("range:")), "mail's rule: from zero, {:?}", seen[0].3);
    assert_eq!(s.feed_download_job(&lid).unwrap().unwrap().state, "done");
    assert!(s.download_gc_due(i64::MAX as u64).unwrap().iter().any(|(p, _)| *p == old), "the old partial goes to the sweeper");
}

#[tokio::test]
async fn delivery_brings_an_own_post_with_its_files_before_the_receipt_and_the_receipt_still_settles() {
    let (e, s, cap, me) = setup();
    let a = picked(&cap, "a.txt", b"abc");
    e.feed_send(NewFeedPost { attachments: vec![a.clone()], ..post("c1", "Ready") }).await.unwrap();
    // the upload is answered, the send's answer is lost
    let (client, _hub) = fake_hub(vec![uploaded("f1", "a.txt", b"abc"), Answer::HangUp]).await;
    e.send_feed_post("c1", route(client)).await.unwrap();
    assert!(s.feed_outbox_post("c1").unwrap().is_some());
    // delivery brings the post the hub stored, with its file
    let p: crate::hub_feeds::HubFeedPost = serde_json::from_value(json!({
        "id": "p9", "feed_id": "build", "seq": "9", "from": me.clone(), "author_ref": "u0", "at": "2026-12-17T11:10:00.000Z",
        "body": "Ready", "files": [{"id": "f1", "name": "a.txt", "bytes": "3", "mime": null, "sha256": sha(b"abc")}], "reactions": []
    }))
    .unwrap();
    s.put_posts(HUB_ID, "build", &[p], crate::store::Came::Delivery, &me).unwrap();
    // the retry's receipt: the same post
    let (client, _hub) = fake_hub(vec![Answer::Json(200, receipt(false))]).await;
    s.feed_test_due_now().unwrap();
    e.send_feed_post("c1", route(client)).await.unwrap();
    assert!(s.feed_outbox_post("c1").unwrap().is_none(), "settled");
    let posts = s.feed_posts(HUB_ID, "build", &me).unwrap();
    assert_eq!(posts.iter().filter(|p| p.id == "p9").count(), 1, "one post");
    let p = posts.into_iter().find(|p| p.id == "p9").unwrap();
    assert_eq!(p.files.len(), 1, "one file, not two");
    assert_eq!(p.files[0].id.as_deref(), Some("f1"));
    assert_eq!(e.feed_file_source(&key(), "p9", &p.files[0].local_id).unwrap().0, a.source, "our own row, opened where it was picked");
}

#[tokio::test]
async fn discarding_a_post_whose_try_got_no_answer_says_it_may_be_on_the_hub() {
    let (e, s, _cap, _me) = setup();
    e.feed_send(post("c1", "Ready")).await.unwrap();
    let (client, _hub) = fake_hub(vec![Answer::HangUp]).await;
    e.send_feed_post("c1", route(client)).await.unwrap();
    assert_eq!(s.feed_outbox_post("c1").unwrap().unwrap().tries, 1);
    let said = e.feed_write_call("hc_feed_discard_post", &json!({"key": key(), "id": "c1"})).await.unwrap();
    assert_eq!(said, json!("It may already be on the hub; if it shows up, remove it for everyone."));
    assert!(s.feed_outbox_post("c1").unwrap().is_none());
}

#[tokio::test]
async fn a_download_whose_hub_stops_sending_ends_on_the_idle_bound_and_keeps_what_came() {
    let (_e, _s, cap, _me) = setup();
    let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
    let head = format!(
        "HTTP/1.1 200 OK\r\nX-Feed-File-Size: {}\r\nX-Feed-File-SHA256: {}\r\nContent-Length: {}\r\n\r\n",
        data.len(),
        sha(&data),
        data.len()
    );
    let first = data[..300].to_vec();
    let hub = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = s.read(&mut buf).await.unwrap();
        s.write_all(head.as_bytes()).await.unwrap();
        s.write_all(&first).await.unwrap();
        s.flush().await.unwrap();
        // then silence, with the connection open
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        drop(s);
    });
    let req = crate::hub_feeds_write::FeedDownloadRequest { hub_id: HUB_ID.into(), feed_id: "build".into(), post_id: "p9".into(), file_id: "f1".into() };
    let partial = cap.1.path().join("stall.part");
    let saved = Arc::new(Mutex::new(0u64));
    let keep = saved.clone();
    let save = move |n: u64| {
        *keep.lock().unwrap() = n;
        Ok(())
    };
    let me = Identity::generate("idle-proof").unwrap();
    let started = std::time::Instant::now();
    let got = client
        .feed_download_idle(&me, &req, &partial, data.len() as u64, 0, &save, None, CancelFlag::default(), std::time::Duration::from_millis(400))
        .await;
    assert!(matches!(&got, Err(FeedFail::Later(_))), "{:?}", got.as_ref().err().map(|f| match f { FeedFail::Later(e) => e.to_string(), FeedFail::Refused(f) => f.detail.clone() }));
    assert!(started.elapsed() < std::time::Duration::from_secs(4), "it ended on the idle bound, not the hub's hang-up");
    assert_eq!(*saved.lock().unwrap(), 300, "what came is kept for the resume");
    assert_eq!(std::fs::read(&partial).unwrap(), data[..300]);
    hub.abort();
}


// ------------------------------------------------------------ the picture's bytes (feedPicture)

fn one_px_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, 1, 1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&[42, 128, 220, 255]).unwrap();
    bytes
}

/// The hub's `GET /api/feeds/picture` answer (A2 FeedPicture; K29).
fn picture_answer(revision: &str, at: &str, by: Option<&str>, png: Option<&[u8]>) -> Answer {
    use base64::Engine as _;
    Answer::Json(
        200,
        json!({
            "revision": revision, "at": at, "by": by,
            "sha256": png.map(sha), "width": if png.is_some() { 1 } else { 0 }, "height": if png.is_some() { 1 } else { 0 },
            "bytes": png.map_or("0".to_string(), |p| p.len().to_string()),
            "data": png.map(|p| base64::engine::general_purpose::STANDARD.encode(p)),
        }),
    )
}

/// The list's word on the feed: listed, and when its picture last changed.
fn listed_with_picture_at(s: &Store, at: &str) {
    let f: HubFeed = serde_json::from_value(json!({"id": "build", "picture_at": at, "state": {"mode": "off", "listed": true, "rev": "1"}})).unwrap();
    s.hear_feed(URL, HUB_ID, &f).unwrap();
}

#[tokio::test]
async fn a_feed_picture_is_fetched_once_and_kept_until_the_feed_says_it_changed() {
    let (e, s, _cap, me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let rev2 = "00000000000000000002-1234567890abcdef1234567890abcdef";
    listed_with_picture_at(&s, "2026-12-17T11:30:00.000Z");
    let (base, hub) = fake_hub(vec![
        picture_answer(rev1, "2026-12-17T11:30:00.000Z", Some("team.123abc"), Some(&png)),
        picture_answer(rev2, "2026-12-17T11:40:00.000Z", Some("team.123abc"), None),
    ])
    .await;
    attach(&e, base);
    let got = e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.unwrap();
    assert_eq!((got["revision"].as_str(), got["sha256"].as_str()), (Some(rev1), Some(sha(&png).as_str())));
    assert!(got["data"].is_string(), "the bytes");
    let row = s.feeds(&me).unwrap().into_iter().find(|f| f.key == key()).unwrap();
    assert_eq!(row.picture.as_ref().map(|p| p.revision.as_str()), Some(rev1), "the feed carries what was fetched, so the window asks for it");
    assert_eq!((row.picture_by.as_deref(), row.picture_at.as_deref()), (Some("team.123abc"), Some("2026-12-17T11:30:00.000Z")));
    let again = e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.unwrap();
    assert_eq!(again, got, "served from the cache, no second request");
    // the list says the picture changed since: it is asked again (a clear)
    listed_with_picture_at(&s, "2026-12-17T11:40:00.000Z");
    let cleared = e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.unwrap();
    assert_eq!(cleared, Value::Null, "a clear: no picture");
    let row = s.feeds(&me).unwrap().into_iter().find(|f| f.key == key()).unwrap();
    assert_eq!(row.picture.as_ref().map(|p| (p.revision.as_str(), p.sha256.is_none())), Some((rev2, true)), "the clear's record (K29)");
    assert_eq!(e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.unwrap(), Value::Null, "kept: no third request");
    let seen = hub.await.unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].0.starts_with("GET /api/feeds/picture?"), "{}", seen[0].0);
    assert!(seen[0].0.contains("feed_id=build") && seen[0].0.contains(&format!("hub_id={HUB_ID}")), "{}", seen[0].0);
}

#[tokio::test]
async fn a_feed_picture_whose_bytes_dont_match_is_refused_and_not_kept() {
    let (e, s, _cap, _me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    listed_with_picture_at(&s, "2026-12-17T11:30:00.000Z");
    let mut bad = picture_answer(rev1, "2026-12-17T11:30:00.000Z", Some("team.123abc"), Some(&png));
    if let Answer::Json(_, v) = &mut bad {
        v["sha256"] = json!(sha(b"something else"));
    }
    let (base, hub) = fake_hub(vec![bad, picture_answer(rev1, "2026-12-17T11:30:00.000Z", Some("team.123abc"), Some(&png))]).await;
    attach(&e, base);
    assert!(e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.is_err(), "bytes that don't match their digest");
    let got = e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.unwrap();
    assert_eq!(got["sha256"].as_str(), Some(sha(&png).as_str()), "asked again, nothing was kept");
    assert_eq!(hub.await.unwrap().len(), 2);
}

/// E2E fault 2: the hub's head carries only `picture_at`; a resolve that
/// hears it fetches the picture itself, with no `feedPicture` from the window.
#[tokio::test]
async fn a_resolve_that_hears_a_pictured_head_fetches_the_picture_into_the_row() {
    let (e, s, _cap, me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let at = "2026-12-17T11:30:00.000Z";
    let head = json!({ "feed": { "id": "build", "name": "Build updates", "name_at": at, "name_by": "team.123abc", "picture_at": at,
                                  "state": { "mode": "off", "listed": false, "rev": "0", "read_rev": "0", "last_inspected_at": null, "last_seen_post": null } },
                       "head": "0", "changes": "M1", "now": at });
    let (base, hub) = fake_hub(vec![Answer::Json(200, head), picture_answer(rev1, at, Some("team.123abc"), Some(&png))]).await;
    let url = attach(&e, base).address().to_string();
    let r = e.feed_call("hc_resolve_feed", &json!({"hub": url, "slug": "build"})).await.unwrap();
    assert_eq!(r["result"], "opened", "{r}");
    // resolve keeps the feed's row unlisted: read it as feedPicture does
    let t0 = std::time::Instant::now();
    let row = loop {
        let row = s.feed_picture_kept(&me, HUB_ID, "build").unwrap().row.expect("resolve keeps the feed's row");
        if row.0.is_some() || t0.elapsed() > std::time::Duration::from_secs(5) {
            break row;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(
        row.0.as_ref().map(|p| (p.revision.as_str(), p.sha256.clone())),
        Some((rev1, Some(sha(&png)))),
        "the row names the picture the window can ask for"
    );
    assert_eq!(row.1.as_deref(), Some(at));
    let seen = hub.await.unwrap();
    assert!(seen[1].0.starts_with("GET /api/feeds/picture?"), "{}", seen[1].0);
}

/// Owed is state, not an edge: a row with `picture_at` and no record, or a
/// kept record from earlier, is owed; a kept one as new as the row is not.
#[tokio::test]
async fn the_owed_pictures_pass_asks_only_for_rows_whose_kept_picture_is_older() {
    let (e, s, _cap, me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let rev2 = "00000000000000000002-1234567890abcdef1234567890abcdef";
    listed_with_picture_at(&s, "2026-12-17T11:30:00.000Z");
    let (base, hub) = fake_hub(vec![
        picture_answer(rev1, "2026-12-17T11:30:00.000Z", Some("team.123abc"), Some(&png)),
        picture_answer(rev2, "2026-12-17T11:40:00.000Z", Some("team.123abc"), None),
    ])
    .await;
    attach(&e, base);
    let build = vec!["build".to_owned()];
    let revision = || s.feeds(&me).unwrap().into_iter().find(|f| f.key == key()).unwrap().picture.map(|p| (p.revision, p.sha256.is_some()));
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    assert_eq!(revision(), Some((rev1.to_owned(), true)), "no record: owed");
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    assert_eq!(revision(), Some((rev1.to_owned(), true)), "kept as new as the row: not asked");
    listed_with_picture_at(&s, "2026-12-17T11:40:00.000Z");
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    assert_eq!(revision(), Some((rev2.to_owned(), false)), "the row says later: asked, the clear's record (K29)");
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    assert_eq!(hub.await.unwrap().len(), 2, "a clear kept is not owed again");
}

/// The picture changes again while the pass's request is unanswered, and that
/// request answers the earlier record: the pass that holds the key sees the
/// row still owed and asks once more (lead mf231ce72f774).
#[tokio::test]
async fn a_picture_that_changes_again_while_its_fetch_is_in_flight_is_asked_once_more() {
    let (e, s, _cap, me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let rev2 = "00000000000000000002-1234567890abcdef1234567890abcdef";
    let (t1, t2) = ("2026-12-17T11:30:00.000Z", "2026-12-17T11:40:00.000Z");
    listed_with_picture_at(&s, t1);
    let (arrived, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (base, hub) = fake_hub(vec![
        Answer::Gated(arrived.clone(), go.clone(), Box::new(picture_answer(rev1, t1, Some("team.123abc"), Some(&png)))),
        picture_answer(rev2, t2, Some("team.123abc"), Some(&png)),
    ])
    .await;
    attach(&e, base);
    let e2 = e.clone();
    let pass = tokio::spawn(async move { e2.fetch_owed_feed_pictures(HUB_ID, &["build".to_owned()]).await });
    arrived.notified().await;
    // the row hears T2 while the first request is unanswered
    listed_with_picture_at(&s, t2);
    go.notify_one();
    pass.await.unwrap();
    let row = s.feeds(&me).unwrap().into_iter().find(|f| f.key == key()).unwrap();
    assert_eq!(
        (row.picture.as_ref().map(|p| p.revision.as_str()), row.picture_at.as_deref()),
        (Some(rev2), Some(t2)),
        "the row ends with the later picture"
    );
    let seen = tokio::time::timeout(std::time::Duration::from_secs(2), hub).await.expect("the picture route asked twice").unwrap();
    assert_eq!(seen.len(), 2);
}

/// A hub that keeps answering an older `at` than the row's: the first ask
/// keeps a record (none to T1 is progress), the second leaves it at T1 (no
/// progress), and the pass ends after two asks (lead m82e1bd3468d6).
#[tokio::test]
async fn a_hub_that_keeps_answering_an_older_picture_is_asked_until_an_ask_makes_no_progress() {
    let (e, s, _cap, _me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let (t1, t2) = ("2026-12-17T11:30:00.000Z", "2026-12-17T11:40:00.000Z");
    listed_with_picture_at(&s, t2);
    let gate = || (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (second, go2) = gate();
    let (third, go3) = gate();
    go2.notify_one();
    go3.notify_one();
    let old = || picture_answer(rev1, t1, Some("team.123abc"), Some(&png));
    let (base, _hub) = fake_hub(vec![
        old(),
        Answer::Gated(second.clone(), go2, Box::new(old())),
        Answer::Gated(third.clone(), go3, Box::new(old())),
    ])
    .await;
    attach(&e, base);
    tokio::time::timeout(std::time::Duration::from_secs(5), e.fetch_owed_feed_pictures(HUB_ID, &["build".to_owned()]))
        .await
        .expect("the pass ends");
    tokio::time::timeout(std::time::Duration::from_millis(500), second.notified()).await.expect("asked a second time");
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(300), third.notified()).await.is_err(),
        "never a third time: the second ask made no progress"
    );
}

/// The hub can't be asked and a record is kept: `feed_picture` serves the
/// kept one, which is no progress, so the owed row is asked once and the
/// pass ends (lead m82e1bd3468d6).
#[tokio::test]
async fn an_owed_picture_whose_hub_doesnt_answer_is_asked_once_and_the_pass_ends() {
    let (e, s, _cap, _me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let (t1, t2) = ("2026-12-17T11:30:00.000Z", "2026-12-17T11:40:00.000Z");
    listed_with_picture_at(&s, t1);
    let gate = || (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (first, go1) = gate();
    let (again, go2) = gate();
    go1.notify_one();
    go2.notify_one();
    let (base, _hub) = fake_hub(vec![
        picture_answer(rev1, t1, Some("team.123abc"), Some(&png)),
        Answer::Gated(first.clone(), go1, Box::new(Answer::HangUp)),
        Answer::Gated(again.clone(), go2, Box::new(Answer::HangUp)),
    ])
    .await;
    attach(&e, base);
    let build = vec!["build".to_owned()];
    // a record kept at T1, then the row hears T2: owed
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    listed_with_picture_at(&s, t2);
    tokio::time::timeout(std::time::Duration::from_secs(10), e.fetch_owed_feed_pictures(HUB_ID, &build))
        .await
        .expect("the pass ends");
    tokio::time::timeout(std::time::Duration::from_millis(500), first.notified()).await.expect("the owed row is asked");
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(300), again.notified()).await.is_err(),
        "asked once: the kept record served is no progress"
    );
}

/// A row made again (its hub removed and added back, `forget_hub`, or the
/// feed taken out of the list and opened again, `forget_feed`: both delete the
/// row and leave the kept picture) names no picture while this device keeps
/// one as new as its `picture_at`. The kept record must not be served without
/// moving the row: the hub is asked, and the row names the revision with its
/// `by` (lead m01d31148f986). `Store::wipe` at sign-out deletes all of `meta`,
/// the kept pictures with it, so that path makes no such row.
#[tokio::test]
async fn a_row_made_again_with_a_kept_picture_is_moved_to_it_through_the_hub() {
    let (e, s, _cap, me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let t1 = "2026-12-17T11:30:00.000Z";
    let gate = || (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (second, go2) = gate();
    let (third, go3) = gate();
    go2.notify_one();
    go3.notify_one();
    let answer = || picture_answer(rev1, t1, Some("team.123abc"), Some(&png));
    let (base, _hub) = fake_hub(vec![
        answer(),
        Answer::Gated(second.clone(), go2, Box::new(answer())),
        Answer::Gated(third.clone(), go3, Box::new(answer())),
    ])
    .await;
    attach(&e, base);
    let build = vec!["build".to_owned()];
    listed_with_picture_at(&s, t1);
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    let named = || s.feeds(&me).unwrap().into_iter().find(|f| f.key == key()).and_then(|f| f.picture.map(|p| (p.revision, f.picture_by)));
    assert_eq!(named(), Some((rev1.to_owned(), Some("team.123abc".to_owned()))), "kept, and the row names it");
    // the row goes; the kept picture stays; the row comes back naming nothing
    s.forget_feed(HUB_ID, "build").unwrap();
    listed_with_picture_at(&s, t1);
    assert_eq!(named(), None, "the row made again names no picture");
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    tokio::time::timeout(std::time::Duration::from_millis(500), second.notified()).await.expect("the hub is asked");
    assert_eq!(named(), Some((rev1.to_owned(), Some("team.123abc".to_owned()))), "the row names the kept revision with its by");
    e.fetch_owed_feed_pictures(HUB_ID, &build).await;
    assert!(tokio::time::timeout(std::time::Duration::from_millis(300), third.notified()).await.is_err(), "then nothing is owed");
}

#[tokio::test]
async fn a_feed_not_in_the_list_has_its_picture_fetched() {
    let (e, _s, _cap, _me) = setup();
    let png = one_px_png();
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let (base, hub) = fake_hub(vec![picture_answer(rev1, "2026-12-17T11:30:00.000Z", None, Some(&png))]).await;
    attach(&e, base);
    let other = feed_key(HUB_ID, "other");
    let got = e.feed_write_call("hc_feed_picture", &json!({"key": other})).await.unwrap();
    assert_eq!(got["revision"].as_str(), Some(rev1));
    let seen = hub.await.unwrap();
    assert!(seen[0].0.contains("feed_id=other"), "{}", seen[0].0);
}

#[tokio::test]
async fn a_picture_set_here_is_served_without_asking_the_hub() {
    use base64::Engine as _;
    let (e, s, _cap, me) = setup();
    listed_with_picture_at(&s, "2026-12-17T11:00:00.000Z");
    let rev1 = "00000000000000000001-1234567890abcdef1234567890abcdef";
    let (base, hub) = fake_hub(vec![Answer::Json(
        200,
        json!({"feed_id": "build", "revision": rev1, "at": "2026-12-17T11:30:00.000Z", "by": me.clone(), "duplicate": false}),
    )])
    .await;
    attach(&e, base);
    let input = base64::engine::general_purpose::STANDARD.encode(one_px_png());
    let set = e.feed_set_picture(&key(), Some(input), None).await.unwrap();
    let got = e.feed_write_call("hc_feed_picture", &json!({"key": key()})).await.unwrap();
    assert_eq!((got["revision"].as_str(), got["data"].as_str()), (Some(rev1), set.data.as_deref()));
    assert_eq!(hub.await.unwrap().len(), 1, "only the set went to the hub");
}

/// What `resolve` answers for "build" (A3), as the core's tests write it.
fn resolved(listed: bool, mode: &str, rev: &str, head: &str) -> Value {
    json!({ "feed": { "id": "build", "name": "Build updates", "name_at": "2026-12-17T11:00:00Z", "name_by": "team.123abc", "picture_at": null,
                      "state": { "mode": mode, "listed": listed, "rev": rev, "read_rev": "0", "last_inspected_at": null, "last_seen_post": null } },
            "head": head, "changes": "M9", "now": "2026-12-17T11:15:00Z" })
}

type Seen = Vec<(String, Value, Vec<u8>, Vec<String>)>;

/// The fake hub's requests, once all `n` it answers have come. The calls
/// under test have returned by then, so a short wait is enough: a request
/// that never comes fails the test instead of hanging it.
async fn heard(hub: tokio::task::JoinHandle<Seen>, n: usize) -> Seen {
    match tokio::time::timeout(std::time::Duration::from_secs(2), hub).await {
        Ok(seen) => seen.unwrap(),
        Err(_) => panic!("the hub did not get the {n} requests it answers"),
    }
}

/// A request line's method and path, without its query and HTTP version.
fn path_of(line: &str) -> String {
    let mut w = line.split(' ');
    let method = w.next().unwrap_or_default();
    let path = w.next().unwrap_or_default().split('?').next().unwrap_or_default();
    format!("{method} {path}")
}

/// K52 (replaces the 19:11Z ruling): a first post's receipt, also with
/// `created: false`, lists the feed through the core's `list_created_feed`
/// (its key owed before anything can fail), THEN resolves it by hub id for
/// the hub's name and state; the hub's name wins over the one typed here.
/// K63: then the own post's mark goes (the feed is only inspected).
#[tokio::test]
async fn a_first_posts_receipt_lists_the_feed_then_resolves_it_also_when_the_hub_says_it_existed() {
    for created in [true, false] {
        let (e, s, _cap, _me) = setup();
        s.feed_test_pending(HUB_ID, "build", Some("Typed here")).unwrap();
        let (base, hub) = fake_hub(vec![
            Answer::Json(200, receipt(created)),
            Answer::Json(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
            Answer::Json(200, resolved(true, "off", "1", "9")),
            Answer::Json(200, k63_marked()),
        ])
        .await;
        let client = attach(&e, base);
        e.feed_send(post("c1", "Starting")).await.unwrap();
        e.send_feed_post("c1", (client.address().to_string(), client, 0)).await.unwrap();
        let seen = heard(hub, 4).await;
        let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
        assert_eq!(lines, ["POST /api/feeds/send", "POST /api/feeds/state", "GET /api/feeds/resolve", "POST /api/feeds/mark_read"], "created: {created}");
        let b = &seen[1].1;
        assert_eq!((b["feed_id"].as_str(), b["listed"].as_bool(), b["if_rev"].as_str()), (Some("build"), Some(true), Some("0")));
        assert!(b["op"].as_str().is_some_and(valid_op), "a stored retry key (A1)");
        let row = e.feeds().unwrap().into_iter().find(|f| f.slug == "build").expect("the feed stays in the list");
        assert_eq!((row.listed, row.pending_create, row.state.as_str(), row.name.as_deref()), (true, false, "inspecting", Some("Build updates")), "created: {created}");
        assert_eq!(s.feed_ops_held().unwrap(), 0, "the answer came: the key goes");
    }
}

/// K52: when `state` and `resolve` both fail right after a creating
/// receipt, the feed stays in the list with its `list` key owed, for the
/// next connect to send again (A1).
#[tokio::test]
async fn a_creating_receipt_whose_state_and_resolve_fail_leaves_the_feed_listed_with_its_key_owed() {
    let (e, s, _cap, _me) = setup();
    s.feed_test_pending(HUB_ID, "build", Some("Typed here")).unwrap();
    let busy = || Answer::Json(503, json!({ "code": "hub_busy", "detail": "busy" }));
    let (base, hub) = fake_hub(vec![Answer::Json(200, receipt(true)), busy(), busy()]).await;
    let client = attach(&e, base);
    e.feed_send(post("c1", "Starting")).await.unwrap();
    e.send_feed_post("c1", (client.address().to_string(), client, 0)).await.unwrap();
    let seen = heard(hub, 3).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(lines, ["POST /api/feeds/send", "POST /api/feeds/state", "GET /api/feeds/resolve"]);
    assert!(s.feed_outbox_post("c1").unwrap().is_none(), "the post itself is settled");
    assert_eq!(s.owed_lists(HUB_ID).unwrap(), [("build".to_owned(), "0".to_owned())], "the list request is owed");
    assert!(e.feeds().unwrap().iter().any(|f| f.slug == "build"), "the feed stays in the list");
}

/// K52: the receipt reads nothing, in any feed. In a feed that delivery
/// doesn't bring, the post moves into the cache under the hub's id and the
/// window hears of it; no `read`, no `resolve` goes. K63 (2026-12-19): the
/// only other request is the own post's `mark_read` (its id, with the
/// visit), which reads no other post.
#[tokio::test]
async fn a_receipt_in_a_feed_that_isnt_delivered_reads_nothing_and_the_window_hears_of_it() {
    let (e, s, cap, _me) = setup();
    let (base, hub) = fake_hub(vec![
        Answer::Json(200, receipt(false)),
        Answer::Json(200, k63_marked()),
        Answer::Json(200, resolved(true, "off", "1", "9")),
    ])
    .await;
    let client = attach(&e, base);
    e.feed_send(post("c1", "Starting")).await.unwrap();
    cap.0.lock().unwrap().clear();
    e.send_feed_post("c1", (client.address().to_string(), client, 0)).await.unwrap();
    // anything more would have gone before send_feed_post returned
    assert!(tokio::time::timeout(std::time::Duration::from_millis(300), hub).await.is_err(), "only the send and the own post's mark went to the hub");
    assert!(s.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty(), "the hub took the own post's mark (K63)");
    assert!(s.feed_outbox_post("c1").unwrap().is_none(), "the receipt settled it");
    let t = e.feed_timeline(&key()).unwrap();
    assert!(t.posts.iter().any(|p| p.id == "p9" && p.seq == "9" && p.outgoing), "our post, under the hub's id and number");
    assert!(cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Feed { key: k, .. } if *k == key())), "the window hears of it");
}

/// K52: a creating receipt owes the `list` request in the receipt's own
/// transaction (the core's `owe_list_in`), so a crash between the receipt
/// and the listing can't lose it; a post that didn't carry the create step
/// owes nothing.
#[tokio::test]
async fn a_creating_receipt_owes_the_list_request_in_its_own_transaction() {
    let (e, s, _cap, me) = setup();
    let sent: FeedSent = serde_json::from_value(receipt(false)).unwrap();
    e.feed_send(post("c0", "Ordinary")).await.unwrap();
    s.feed_post_sent(&s.feed_outbox_post("c0").unwrap().unwrap(), &sent, &me).unwrap();
    assert!(s.owed_lists(HUB_ID).unwrap().is_empty(), "no create step, nothing owed");
    s.feed_test_pending(HUB_ID, "build", Some("Typed here")).unwrap();
    e.feed_send(post("c1", "Starting")).await.unwrap();
    let out = s.feed_outbox_post("c1").unwrap().unwrap();
    assert!(out.create_if_missing);
    let sent: FeedSent = serde_json::from_value(json!({"feed_id": "build", "post_id": "p10", "seq": "10", "at": "2026-12-17T11:11:00.000Z", "created": true, "duplicate": false, "unread": 0})).unwrap();
    s.feed_post_sent(&out, &sent, &me).unwrap();
    assert_eq!(s.owed_lists(HUB_ID).unwrap(), [("build".to_owned(), "0".to_owned())], "owed with the receipt, before any request");
    assert_eq!(s.feed_ops_held().unwrap(), 1);
}

/// The user's alpha.3 bug (lead m6f9250c0ffa8): a feed confirmed in the
/// create step isn't in the list until a post is queued (K20), so the
/// window takes its row from `feedRow`. That row is `openFeed`'s (name from
/// the create step, `pending_create`), and every call the view makes when it
/// mounts (feedRow, feedTimeline, feedOpen, the composer's draft and its
/// answers) answers without an error and asks the hub nothing. After the
/// first post is queued the list holds it too; after the receipt it is
/// listed and pending no more.
#[tokio::test]
async fn a_feed_confirmed_in_the_create_step_has_its_row_before_the_list_holds_it() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    let (base, hub) = fake_hub(vec![
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
        Answer::Json(200, receipt(true)),
        Answer::Json(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        Answer::Json(200, resolved(true, "off", "1", "9")),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    let k = key();

    let answered = match e.open_feed(&url, "build", true, Some("Build updates")).await.unwrap() {
        crate::engine::engine_feeds::FeedOpened::Opened { feed } => *feed,
        other => panic!("not opened: {other:?}"),
    };
    assert!(e.feeds().unwrap().is_empty(), "the list doesn't hold it before a post is queued (K20)");
    let row = e.feed_row_of(&k).unwrap().expect("the create step's feed has its row");
    assert_eq!(row, answered, "the row openFeed answered with");
    assert_eq!(
        (row.key.as_str(), row.hub.as_str(), row.slug.as_str(), row.name.as_deref(), row.pending_create, row.listed, row.unavailable.as_deref()),
        (k.as_str(), url.as_str(), "build", Some("Build updates"), true, false, None)
    );
    assert_eq!(e.feed_call("hc_feed_row", &json!({ "key": k })).await.unwrap(), json!(row), "the bridge answers the same row");

    // what the view asks when it mounts: no error, nothing to the hub (the hub's next answer is the send's)
    let t = e.feed_timeline(&k).unwrap();
    assert_eq!((t.posts.len(), t.loading, t.error.as_deref()), (0, false, None));
    let t = e.feed_open(&k).unwrap();
    assert_eq!((t.posts.len(), t.loading, t.error.as_deref()), (0, false, None));
    for cmd in ["hc_feed_timeline", "hc_feed_open"] {
        assert!(e.feed_call(cmd, &json!({ "key": k })).await.is_ok(), "{cmd}");
    }
    assert_eq!(store.draft(&k).unwrap(), None, "the composer's draft");
    assert!(store.draft_answers(&k).unwrap().is_none(), "the composer's answers");

    // a key with no row is none; one that isn't a feed key is an error
    let none = feed_key(HUB_ID, "nothing");
    assert_eq!(e.feed_row_of(&none).unwrap(), None);
    assert_eq!(e.feed_call("hc_feed_row", &json!({ "key": none })).await.unwrap(), Value::Null);
    assert!(e.feed_row_of("build").is_err());
    assert!(e.feed_call("hc_feed_row", &json!({ "key": "build" })).await.is_err());
    assert!(e.feed_call("hc_feed_row", &json!({})).await.is_err(), "no key");

    // the first post is queued: the list holds it, still pending, and so does feedRow
    e.feed_send(post("c1", "Starting")).await.unwrap();
    let listed = e.feeds().unwrap().into_iter().find(|f| f.key == k).expect("the list holds it once a post is queued");
    assert!(listed.pending_create && !listed.listed, "{listed:?}");
    assert_eq!(e.feed_row_of(&k).unwrap().as_ref(), Some(&listed), "both hold the same row");

    // the receipt: listed, pending no more, in both
    e.send_feed_post("c1", (url.clone(), client, 0)).await.unwrap();
    let seen = heard(hub, 4).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(lines, ["GET /api/feeds/resolve", "POST /api/feeds/send", "POST /api/feeds/state", "GET /api/feeds/resolve"], "the view's calls asked the hub nothing");
    let listed = e.feeds().unwrap().into_iter().find(|f| f.key == k).expect("the created feed stays in the list");
    assert!(listed.listed && !listed.pending_create, "{listed:?}");
    assert_eq!(e.feed_row_of(&k).unwrap(), Some(listed));
    e.shutdown();
}

/// K60 (lead mf1cd151939c7): a feed confirmed in the create step says it is
/// empty and has no sort time until a post waits in it. Queueing its first
/// post puts it in the list and sends `feeds` at once, sorted by that post's
/// queue time; discarding it sends `feeds` and the list lets go. After the
/// receipt everything is as before (K52).
#[tokio::test]
async fn k60_a_pending_feed_is_empty_and_the_list_hears_of_its_waiting_post_at_once() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    let (base, hub) = fake_hub(vec![
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
        Answer::Json(200, receipt(true)),
        Answer::Json(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        Answer::Json(200, resolved(true, "off", "1", "9")),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    let k = key();
    let feeds_sent = |cap: &Capture| cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Feeds));

    e.open_feed(&url, "build", true, Some("Build updates")).await.unwrap();
    let row = e.feed_row_of(&k).unwrap().unwrap();
    assert_eq!((row.pending_create, row.empty, row.sort_at.as_deref(), row.last.is_none()), (true, true, None, true), "before a post waits");

    cap.0.lock().unwrap().clear();
    e.feed_send(post("c1", "Starting")).await.unwrap();
    assert!(feeds_sent(&cap), "queueing the first post tells the list at once");
    let queued = store.feed_outbox_post("c1").unwrap().unwrap().created_at;
    let row = e.feeds().unwrap().into_iter().find(|f| f.key == k).expect("the list holds it while a post waits");
    assert_eq!((row.pending_create, row.empty, row.sort_at.as_deref(), row.last.is_none()), (true, true, Some(queued.as_str()), true));
    assert_eq!(e.feed_row_of(&k).unwrap(), Some(row), "the window's row is the list's");

    cap.0.lock().unwrap().clear();
    assert_eq!(e.feed_discard_post(&k, "c1").unwrap(), None);
    assert!(feeds_sent(&cap), "discarding it tells the list");
    assert!(!e.feeds().unwrap().iter().any(|f| f.key == k), "the list lets go");
    let row = e.feed_row_of(&k).unwrap().unwrap();
    assert_eq!((row.pending_create, row.empty, row.sort_at.as_deref()), (true, true, None), "the window keeps its row");

    // the receipt: as before (K52), listed and no longer pending or empty
    e.feed_send(post("c2", "Starting again")).await.unwrap();
    e.send_feed_post("c2", (url.clone(), client, 0)).await.unwrap();
    heard(hub, 4).await;
    let row = e.feeds().unwrap().into_iter().find(|f| f.key == k).expect("the created feed stays in the list");
    assert!(row.listed && !row.pending_create && !row.empty, "{row:?}");
    e.shutdown();
}

/// K60 (lead mb70ff9fe3bcb, option a): a feed that isn't created yet is in
/// the chat list while a post waits in it, but not in the tray's recent list,
/// the Jump List or Android's shortcuts: their entry's link can't open it
/// (K20). After the receipt it is in all three.
#[tokio::test]
async fn k60_a_pending_feed_is_in_the_list_but_not_in_the_tray_the_jump_list_or_the_shortcuts() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    let addr = me.address();
    store.set_meta("identity.address", &addr).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    let (base, hub) = fake_hub(vec![
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
        Answer::Json(200, receipt(true)),
        Answer::Json(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        Answer::Json(200, resolved(true, "off", "1", "9")),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    let k = key();
    let where_is = |store: &Store| {
        (
            store.feeds(&addr).unwrap().iter().any(|f| f.key == k),
            store.recent_feeds(&addr).unwrap().iter().any(|f| f.key == k),
            store.shortcut_rows(false, None, &addr).unwrap().iter().any(|r| r.peer == k),
        )
    };

    e.open_feed(&url, "build", true, Some("Build updates")).await.unwrap();
    e.feed_send(post("c1", "Starting")).await.unwrap();
    assert!(e.feed_row_of(&k).unwrap().unwrap().pending_create, "still pending while the post waits");
    assert_eq!(where_is(&store), (true, false, false), "in the list; not in the tray, the Jump List or the shortcuts");

    e.send_feed_post("c1", (url.clone(), client, 0)).await.unwrap();
    heard(hub, 4).await;
    assert!(!e.feed_row_of(&k).unwrap().unwrap().pending_create, "created");
    assert_eq!(where_is(&store), (true, true, true), "after the receipt: in all three");
    e.shutdown();
}

/// K61 (the user, 2026-12-19): Subscribe on a feed that isn't created yet
/// answers at once with "Send the first post to create this feed, then
/// subscribe." and asks the hub nothing (before: the hub's 404, "This feed
/// isn't on its hub.").
#[tokio::test]
async fn k61_subscribe_on_a_feed_that_isnt_created_yet_answers_at_once_and_asks_the_hub_nothing() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    let (base, hub) = fake_hub(vec![
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
        // what the hub would answer a subscribe to a feed it doesn't have
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    let k = key();
    e.open_feed(&url, "build", true, Some("Build updates")).await.unwrap();
    let err = e.feed_subscribe(&k).await.unwrap_err().to_string();
    assert!(err.contains("Send the first post to create this feed, then subscribe."), "{err}");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!hub.is_finished(), "the hub heard only the create step's look, no subscribe");
    hub.abort();
    assert!(e.feed_row_of(&k).unwrap().unwrap().pending_create, "still waiting for its first post");
    e.shutdown();
}

// ---------------------------------------------------------------- K63: an own post the hub takes counts as seen

/// The hub's answer to the own post's mark (K63): its visit time and position.
fn k63_marked() -> Value {
    json!({ "feed_id": "build", "read_rev": "2", "last_inspected_at": "2026-12-17T11:20:00Z", "last_seen_post": "p9", "duplicate": false })
}

/// An engine with the fake hub attached and "build" heard in `mode`, listed,
/// last visited at 09:00 with no post seen.
async fn k63_world(mode: &str, answers: Vec<Answer>) -> (Arc<Engine>, Arc<Store>, HubClient, tokio::task::JoinHandle<Seen>, String) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap);
    let (base, hub) = fake_hub(answers).await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    let f: HubFeed = serde_json::from_value(json!({ "id": "build", "name": "Build updates",
        "state": { "mode": mode, "listed": true, "rev": "1", "read_rev": "0", "last_inspected_at": "2026-12-17T09:00:00Z", "last_seen_post": null } }))
    .unwrap();
    store.hear_feed(&url, HUB_ID, &f).unwrap();
    (e, store, client, hub, url)
}

/// The row's last post (id, outgoing) and its sort time.
fn k63_row(e: &Engine) -> (Option<(String, bool)>, Option<String>) {
    let row = e.feed_row_of(&key()).unwrap().unwrap();
    (row.last.map(|l| (l.post_id, l.outgoing)), row.sort_at)
}

/// K63: a first post taken while no window is open. Right after the receipt
/// (the hub's `resolve` still to answer) the row shows the post as its last
/// and takes the receipt's time; the resolve (no visit on the hub yet) keeps
/// both; the mark goes after the list with the post's id and the visit, and
/// the hub's answer replaces both.
#[tokio::test]
async fn k63_a_first_post_taken_with_no_window_open_is_the_rows_last_with_a_time_and_is_marked_after_the_list() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    let (resolve_in, resolve_go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (mark_in, mark_go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (base, hub) = fake_hub(vec![
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
        Answer::Json(200, receipt(true)),
        Answer::Json(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        Answer::Gated(resolve_in.clone(), resolve_go.clone(), Box::new(Answer::Json(200, resolved(true, "off", "1", "9")))),
        Answer::Gated(mark_in.clone(), mark_go.clone(), Box::new(Answer::Json(200, k63_marked()))),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    e.open_feed(&url, "build", true, Some("Build updates")).await.unwrap();
    e.feed_send(post("c1", "Starting")).await.unwrap();
    let queued = store.feed_outbox_post("c1").unwrap().unwrap().created_at;
    assert_eq!(k63_row(&e), (None, Some(queued)), "K60: before the receipt it sorts by its waiting post");

    let mine = Some(("p9".to_owned(), true));
    let receipt_at = Some("2026-12-17T11:10:00.000Z".to_owned());
    let watch = async {
        tokio::time::timeout(std::time::Duration::from_secs(2), resolve_in.notified()).await.expect("the receipt lists, then resolves");
        assert_eq!(k63_row(&e), (mine.clone(), receipt_at.clone()), "right after the receipt: its post and its time");
        resolve_go.notify_one();
        tokio::time::timeout(std::time::Duration::from_secs(2), mark_in.notified()).await.expect("the own post's mark goes after the list");
        assert_eq!(k63_row(&e), (mine.clone(), receipt_at.clone()), "the resolve (no visit on the hub yet) keeps both");
        mark_go.notify_one();
    };
    let (sent, ()) = tokio::join!(e.send_feed_post("c1", (url.clone(), client, 0)), watch);
    sent.unwrap();
    let seen = heard(hub, 5).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(lines, ["GET /api/feeds/resolve", "POST /api/feeds/send", "POST /api/feeds/state", "GET /api/feeds/resolve", "POST /api/feeds/mark_read"]);
    let b = &seen[4].1;
    assert_eq!((b["ids"].clone(), b["inspected"].as_bool()), (json!(["p9"]), Some(true)), "the post's id with the visit");
    assert!(b["op"].as_str().is_some_and(valid_op), "a stored retry key (A1)");
    assert_eq!(k63_row(&e), (mine, Some("2026-12-17T11:10:00.000Z".to_owned())), "the row takes its post's time, not the hub's visit (user 2026-12-19)");
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty(), "nothing owed after the answer");
    e.shutdown();
}

/// K63: an own post in a feed that exists and is only inspected (not a first
/// post): the receipt makes it the row's last; the mark goes at once.
#[tokio::test]
async fn k63_an_own_post_in_an_inspected_feed_is_the_rows_last_and_is_marked_with_the_visit() {
    let (e, store, client, hub, url) = k63_world("off", vec![Answer::Json(200, receipt(false)), Answer::Json(200, k63_marked())]).await;
    e.feed_send(post("c1", "Ready")).await.unwrap();
    e.send_feed_post("c1", (url, client, 0)).await.unwrap();
    assert_eq!(k63_row(&e), (Some(("p9".to_owned(), true)), Some("2026-12-17T11:10:00.000Z".to_owned())), "its post, and its time");
    let seen = heard(hub, 2).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(lines, ["POST /api/feeds/send", "POST /api/feeds/mark_read"]);
    assert_eq!((seen[1].1["ids"].clone(), seen[1].1["inspected"].as_bool()), (json!(["p9"]), Some(true)));
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty());
    e.shutdown();
}

/// K63: a mark the hub didn't take stays owed, the row keeps what the receipt
/// set, and the mark goes on the next connect.
#[tokio::test]
async fn k63_an_own_posts_mark_the_hub_didnt_take_stays_owed_and_goes_on_the_next_connect() {
    let (e, store, client, hub, url) =
        k63_world("off", vec![Answer::Json(200, receipt(false)), Answer::HangUp, Answer::Json(200, k63_marked())]).await;
    e.feed_send(post("c1", "Ready")).await.unwrap();
    e.send_feed_post("c1", (url.clone(), client, 0)).await.unwrap();
    assert_eq!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap(), ["p9"], "owed after the failed mark");
    assert_eq!(k63_row(&e), (Some(("p9".to_owned(), true)), Some("2026-12-17T11:10:00.000Z".to_owned())), "the receipt's post and time");
    e.feeds_on_connect(&url).await;
    let seen = heard(hub, 3).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(lines, ["POST /api/feeds/send", "POST /api/feeds/mark_read", "POST /api/feeds/mark_read"]);
    assert_eq!(seen[2].1["ids"], json!(["p9"]));
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty(), "taken on the connect");
    assert_eq!(k63_row(&e).1.as_deref(), Some("2026-12-17T11:10:00.000Z"), "its post's time");
    e.shutdown();
}

/// K63 leaves a subscribed feed as it was: its row follows its newest post,
/// and the receipt owes no mark and sends none.
#[tokio::test]
async fn k63_an_own_post_in_a_subscribed_feed_is_not_marked() {
    let (e, store, client, hub, url) = k63_world("subscribe", vec![Answer::Json(200, receipt(false)), Answer::Json(200, k63_marked())]).await;
    e.feed_send(post("c1", "Ready")).await.unwrap();
    e.send_feed_post("c1", (url, client, 0)).await.unwrap();
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty(), "no mark owed");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!hub.is_finished(), "only the send reached the hub");
    hub.abort();
    assert_eq!(k63_row(&e), (Some(("p9".to_owned(), true)), Some("2026-12-17T11:10:00.000Z".to_owned())), "its newest post, as before");
    e.shutdown();
}

/// K63: a post the hub refuses marks nothing and leaves the row as it was.
#[tokio::test]
async fn k63_a_refused_own_post_marks_nothing() {
    let (e, store, client, hub, url) = k63_world(
        "off",
        vec![Answer::Json(403, json!({ "code": "feed_forbidden", "detail": "you may not post here" })), Answer::Json(200, k63_marked())],
    )
    .await;
    e.feed_send(post("c1", "Ready")).await.unwrap();
    e.send_feed_post("c1", (url, client, 0)).await.unwrap();
    assert_eq!(store.feed_outbox_post("c1").unwrap().unwrap().state, "failed");
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty(), "no mark owed");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!hub.is_finished(), "only the send reached the hub");
    hub.abort();
    assert_eq!(k63_row(&e), (None, Some("2026-12-17T09:00:00Z".to_owned())), "the row as it was");
    e.shutdown();
}

/// K63, review addition 1 (lead m952e3ef40ee7): in a feed that exists and is
/// only inspected, the window hears of the taken post before the own post's
/// mark is answered (a mark may take up to 30 s): when the `mark_read`
/// request reaches the hub, the capture already holds a `Feed` event for the
/// key after the receipt's `Feeds`.
#[tokio::test]
async fn k63_the_window_hears_of_a_taken_post_before_its_mark_is_answered() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    let (mark_in, mark_go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
    let (base, hub) = fake_hub(vec![
        Answer::Json(200, receipt(false)),
        Answer::Gated(mark_in.clone(), mark_go.clone(), Box::new(Answer::Json(200, k63_marked()))),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    let f: HubFeed = serde_json::from_value(json!({ "id": "build", "name": "Build updates",
        "state": { "mode": "off", "listed": true, "rev": "1", "read_rev": "0", "last_inspected_at": "2026-12-17T09:00:00Z", "last_seen_post": null } }))
    .unwrap();
    store.hear_feed(&url, HUB_ID, &f).unwrap();
    e.feed_send(post("c1", "Ready")).await.unwrap();
    cap.0.lock().unwrap().clear();
    let watch = async {
        tokio::time::timeout(std::time::Duration::from_secs(2), mark_in.notified()).await.expect("the own post's mark goes");
        {
            let evs = cap.0.lock().unwrap();
            let feeds_at = evs.iter().rposition(|ev| matches!(ev, Event::Feeds)).expect("the receipt's Feeds event");
            assert!(
                evs[feeds_at..].iter().any(|ev| matches!(ev, Event::Feed { key: k, .. } if *k == key())),
                "the window heard of the taken post before the mark's answer: {:?}",
                evs.iter().map(|ev| format!("{ev:?}").chars().take(40).collect::<String>()).collect::<Vec<_>>()
            );
        }
        mark_go.notify_one();
    };
    let (sent, ()) = tokio::join!(e.send_feed_post("c1", (url, client, 0)), watch);
    sent.unwrap();
    let seen = heard(hub, 2).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(lines, ["POST /api/feeds/send", "POST /api/feeds/mark_read"]);
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty());
    e.shutdown();
}

/// K63, review addition 2 (lead m952e3ef40ee7): a first post whose `list`
/// (`state`) request fails: the own post's mark waits with it. No
/// `mark_read` goes after the receipt, the mark stays owed and the row has
/// the receipt's post and time; the next connect sends the list, then the
/// mark, and nothing is owed after.
#[tokio::test]
async fn k63_a_first_posts_mark_waits_while_its_list_is_owed_and_goes_after_it_on_the_next_connect() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new()), tempfile::tempdir().unwrap()));
    let e = Engine::new(store.clone(), me, Profile::default(), cap);
    let (base, hub) = fake_hub(vec![
        Answer::Json(404, json!({ "code": "feed_missing", "detail": "no such feed" })),
        Answer::Json(200, receipt(true)),
        Answer::Json(503, json!({ "code": "hub_busy", "detail": "busy" })),
        Answer::Json(200, resolved(true, "off", "1", "9")),
        // the next connect: the owed list, then the owed mark (a mark sent
        // after the receipt would take the list's answer and change the order)
        Answer::Json(200, json!({ "feed_id": "build", "mode": "off", "listed": true, "rev": "1", "duplicate": false })),
        Answer::Json(200, k63_marked()),
    ])
    .await;
    let client = attach(&e, base);
    let url = client.address().to_string();
    e.open_feed(&url, "build", true, Some("Build updates")).await.unwrap();
    e.feed_send(post("c1", "Starting")).await.unwrap();
    e.send_feed_post("c1", (url.clone(), client, 0)).await.unwrap();
    assert_eq!(store.owed_lists(HUB_ID).unwrap().len(), 1, "the list is owed");
    assert_eq!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap(), ["p9"], "the mark is owed with it");
    assert_eq!(k63_row(&e), (Some(("p9".to_owned(), true)), Some("2026-12-17T11:10:00.000Z".to_owned())), "the receipt's post and time");
    e.feeds_on_connect(&url).await;
    let seen = heard(hub, 6).await;
    let lines: Vec<String> = seen.iter().map(|x| path_of(&x.0)).collect();
    assert_eq!(
        lines,
        ["GET /api/feeds/resolve", "POST /api/feeds/send", "POST /api/feeds/state", "GET /api/feeds/resolve", "POST /api/feeds/state", "POST /api/feeds/mark_read"],
        "no mark_read before the list; on the connect the list, then the mark"
    );
    assert_eq!((seen[5].1["ids"].clone(), seen[5].1["inspected"].as_bool()), (json!(["p9"]), Some(true)));
    assert!(store.owed_lists(HUB_ID).unwrap().is_empty(), "the list was taken");
    assert!(store.owed_feed_marks(HUB_ID, "build", 100).unwrap().is_empty(), "the mark was taken");
    assert_eq!(k63_row(&e).1.as_deref(), Some("2026-12-17T11:10:00.000Z"), "its post's time, not the hub's visit");
    e.shutdown();
}

// ------------------------------------------------------------ K68: the picture of a feed that isn't in your list

/// A hub that answers every request: the list (`GET /api/feeds`), a resolve
/// and the picture, each feed's picture by `pic(feed_id, nth request of it)`.
/// Each picture answer is held `hold_ms`; it counts what is on its way at
/// once and the most there ever were.
struct PicHub {
    asked: Mutex<Vec<String>>,
    now: std::sync::atomic::AtomicUsize,
    most: std::sync::atomic::AtomicUsize,
}

impl PicHub {
    fn pictures_of(&self, feed: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|f| *f == feed).count()
    }
    fn pictures(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

async fn pic_hub(
    list: Value,
    head: Value,
    hold_ms: u64,
    pic: impl Fn(&str, usize) -> Answer + Send + Sync + 'static,
) -> (HubClient, Arc<PicHub>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
    let hub = Arc::new(PicHub { asked: Mutex::new(vec![]), now: 0.into(), most: 0.into() });
    let (h, pic) = (hub.clone(), Arc::new(pic));
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let (h, pic, list, head) = (h.clone(), pic.clone(), list.clone(), head.clone());
            tokio::spawn(async move {
                use std::sync::atomic::Ordering::SeqCst;
                let mut buf = Vec::new();
                while !buf.ends_with(b"\r\n\r\n") {
                    let mut b = [0u8];
                    if s.read_exact(&mut b).await.is_err() {
                        return;
                    }
                    buf.push(b[0]);
                }
                let line = String::from_utf8_lossy(&buf).lines().next().unwrap_or_default().to_owned();
                let target = line.split(' ').nth(1).unwrap_or_default().to_owned();
                let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
                let feed = qs.split('&').find_map(|kv| kv.strip_prefix("feed_id=")).unwrap_or_default().to_owned();
                let answer = match path {
                    "/api/feeds" => Answer::Json(200, list),
                    "/api/feeds/resolve" => Answer::Json(200, head),
                    "/api/feeds/picture" => {
                        let nth = {
                            let mut a = h.asked.lock().unwrap();
                            a.push(feed.clone());
                            a.iter().filter(|f| **f == feed).count()
                        };
                        let on = h.now.fetch_add(1, SeqCst) + 1;
                        h.most.fetch_max(on, SeqCst);
                        tokio::time::sleep(std::time::Duration::from_millis(hold_ms)).await;
                        h.now.fetch_sub(1, SeqCst);
                        pic(&feed, nth)
                    }
                    _ => Answer::Json(404, json!({"detail": "not found"})),
                };
                if let Answer::Json(status, v) = answer {
                    let b = v.to_string();
                    let msg = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
                    let _ = s.write_all(msg.as_bytes()).await;
                }
            });
        }
    });
    (client, hub)
}

const P1: &str = "2026-12-19T10:00:00.000Z";
const P2: &str = "2026-12-19T11:00:00.000Z";
const REV1: &str = "00000000000000000001-1234567890abcdef1234567890abcdef";
const REV2: &str = "00000000000000000002-1234567890abcdef1234567890abcdef";

fn feed_events(cap: &Capture) -> usize {
    cap.0.lock().unwrap().iter().filter(|e| matches!(e, Event::Feeds | Event::Feed { .. })).count()
}

/// K68 proof 1: found feeds and chips carry `picture_at`, listed or not; null
/// when the hub names none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k68_found_feeds_and_chips_carry_picture_at_listed_or_not() {
    let (e, s, _cap, _me) = setup();
    // build is in this device's list (a row); ops and plain are not
    let row: HubFeed = serde_json::from_value(json!({ "id": "build", "name": "Build", "state": { "mode": "off", "listed": true, "rev": "1" } })).unwrap();
    s.hear_feed(URL, HUB_ID, &row).unwrap();
    let list = json!({ "items": [
        { "id": "build", "name": "Build", "picture_at": P1, "state": { "mode": "off", "listed": true, "rev": "1" } },
        { "id": "ops", "name": "Ops", "picture_at": P2 },
        { "id": "plain", "name": "Plain", "picture_at": null },
    ], "next": null });
    let head = json!({ "feed": { "id": "ops", "name": "Ops", "picture_at": P2 }, "head": "4" });
    let (client, _hub) = pic_hub(list, head, 0, |_, _| Answer::Json(404, json!({}))).await;
    attach(&e, client);
    let found = e.find_feeds("").await.unwrap();
    let at = |slug: &str| found.hits.iter().find(|h| h.slug == slug).map(|h| (h.listed, h.picture_at.clone()));
    assert_eq!(at("build"), Some((true, Some(P1.to_owned()))), "{found:?}");
    assert_eq!(at("ops"), Some((false, Some(P2.to_owned()))));
    assert_eq!(at("plain"), Some((false, None)));
    let refs = e.feed_refs(&[super::super::engine_feeds::RefAsk { mention: format!("@feed:{}/ops", &HUB_ID.replace('-', "")[..8]), ..Default::default() }]).await.unwrap();
    assert_eq!((refs[0].status.as_str(), refs[0].picture_at.as_deref(), refs[0].picture.is_none()), ("found", Some(P2), true), "{refs:?}");
}

/// K68 proof 2 and 5: a feed this device holds no row for. The first call asks
/// once and keeps; the same or an earlier `picture_at` asks nothing; a later
/// one asks once more; a clear is kept and not asked again. Nothing of it
/// fires a `feeds` or `feed` event.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k68_a_feed_without_a_row_is_asked_once_per_picture_at_and_kept_quietly() {
    let (e, s, cap, me) = setup();
    let png = one_px_png();
    let p = png.clone();
    let (client, hub) = pic_hub(json!({}), json!({}), 0, move |_, nth| match nth {
        1 => picture_answer(REV1, P1, Some("team.123abc"), Some(&p)),
        _ => picture_answer(REV2, P2, Some("team.123abc"), None),
    })
    .await;
    attach(&e, client);
    let ops = feed_key(HUB_ID, "ops");
    let call = |at: &str| {
        let (e, ops, at) = (e.clone(), ops.clone(), at.to_owned());
        async move { e.feed_write_call("hc_feed_picture", &json!({ "key": ops, "pictureAt": at })).await.unwrap() }
    };
    let got = call(P1).await;
    assert_eq!((got["revision"].as_str(), got["sha256"].as_str()), (Some(REV1), Some(sha(&png).as_str())));
    assert_eq!(hub.pictures_of("ops"), 1);
    assert_eq!(call(P1).await, got, "the same picture_at: served from what was kept");
    assert_eq!(call("2026-12-19T09:00:00.000Z").await, got, "an earlier one too");
    assert_eq!(hub.pictures_of("ops"), 1, "no second request");
    assert_eq!(call(P2).await, Value::Null, "a later picture_at asks again: a clear");
    assert_eq!(hub.pictures_of("ops"), 2);
    assert_eq!(call(P2).await, Value::Null, "the clear is kept");
    assert_eq!(hub.pictures_of("ops"), 2, "and not asked again");
    assert!(s.feeds(&me).unwrap().iter().all(|f| f.slug != "ops"), "no row was made");
    assert_eq!(feed_events(&cap), 0, "no feeds or feed event for a feed without a row");
}

/// K68 proof 6: without `picture_at` a feed without a row is asked as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k68_without_picture_at_a_feed_without_a_row_is_asked_as_before() {
    let (e, _s, _cap, _me) = setup();
    let png = one_px_png();
    let (client, hub) = pic_hub(json!({}), json!({}), 0, move |_, _| picture_answer(REV1, P1, None, Some(&png))).await;
    attach(&e, client);
    let ops = feed_key(HUB_ID, "ops");
    e.feed_write_call("hc_feed_picture", &json!({ "key": ops })).await.unwrap();
    e.feed_write_call("hc_feed_picture", &json!({ "key": ops, "picture_at": null })).await.unwrap();
    assert_eq!(hub.pictures_of("ops"), 2);
}

/// K68 proof 3: many calls for different feeds at once never have more than
/// two picture requests on their way; two calls for one feed make one request.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn k68_picture_requests_for_feeds_without_a_row_are_paced_two_at_a_time_and_one_per_feed() {
    let (e, _s, _cap, _me) = setup();
    let png = one_px_png();
    let (client, hub) = pic_hub(json!({}), json!({}), 300, move |_, _| picture_answer(REV1, P1, None, Some(&png))).await;
    attach(&e, client);
    let mut calls = vec![];
    for slug in ["a1", "a2", "a3", "a4", "a5", "a6", "a1"] {
        let e = e.clone();
        calls.push(tokio::spawn(async move {
            e.feed_write_call("hc_feed_picture", &json!({ "key": feed_key(HUB_ID, slug), "picture_at": P1 })).await.unwrap()
        }));
    }
    for c in calls {
        assert!(c.await.unwrap()["data"].is_string(), "each call gets the picture");
    }
    assert_eq!(hub.most.load(std::sync::atomic::Ordering::SeqCst), 2, "at most two on their way at once (and the cap was reached)");
    assert_eq!(hub.pictures(), 6, "six feeds, six requests");
    assert_eq!(hub.pictures_of("a1"), 1, "two calls for one feed, one request");
}

/// K68 proof 4: with 80 pictures kept for feeds of the list, keeping one for
/// a feed without a row drops none of theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k68_a_picture_kept_for_a_feed_without_a_row_never_pushes_out_a_listed_feeds() {
    let (e, s, _cap, me) = setup();
    let png = one_px_png();
    let record = crate::pictures::from_png(crate::pictures::next_revision(None).unwrap(), png.clone(), 1).unwrap();
    for i in 0..80 {
        let slug = format!("l{i}");
        let f: HubFeed = serde_json::from_value(json!({ "id": slug, "state": { "mode": "off", "listed": true, "rev": "1" } })).unwrap();
        s.hear_feed(URL, HUB_ID, &f).unwrap();
        s.keep_feed_picture_for_test(&me, HUB_ID, &slug, &record);
    }
    let (client, hub) = pic_hub(json!({}), json!({}), 0, move |_, _| picture_answer(REV1, P1, None, Some(&png))).await;
    attach(&e, client);
    e.feed_write_call("hc_feed_picture", &json!({ "key": feed_key(HUB_ID, "ops"), "picture_at": P1 })).await.unwrap();
    assert_eq!(hub.pictures_of("ops"), 1);
    let lost: Vec<String> = (0..80)
        .map(|i| format!("l{i}"))
        .filter(|slug| s.feed_picture_kept(&me, HUB_ID, slug).unwrap().kept.is_none())
        .collect();
    assert!(lost.is_empty(), "listed feeds' pictures pushed out: {lost:?}");
    // the rowless picture was served but not kept, so the same picture_at asks again
    assert!(s.feed_picture_kept(&me, HUB_ID, "ops").unwrap().kept.is_none(), "not kept while 80 listed are");
    e.feed_write_call("hc_feed_picture", &json!({ "key": feed_key(HUB_ID, "ops"), "pictureAt": P1 })).await.unwrap();
    assert_eq!(hub.pictures_of("ops"), 2, "asked again");
}

/// K68, the cap's order (`trim_feed_pictures`): rowless pictures go before
/// listed ones, and the oldest rowless first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn k68_the_cap_drops_rowless_pictures_first_and_the_oldest_of_them() {
    let (_e, s, _cap, me) = setup();
    let record = crate::pictures::from_png(crate::pictures::next_revision(None).unwrap(), one_px_png(), 1).unwrap();
    let listed = |slug: &str| {
        let f: HubFeed = serde_json::from_value(json!({ "id": slug, "state": { "mode": "off", "listed": true, "rev": "1" } })).unwrap();
        s.hear_feed(URL, HUB_ID, &f).unwrap();
        s.keep_feed_picture_for_test(&me, HUB_ID, slug, &record);
    };
    let rowless = |slug: &str| s.keep_unlisted_feed_picture(&me, HUB_ID, slug, &record, P1).unwrap();
    let kept = |slug: &str| s.feed_picture_kept(&me, HUB_ID, slug).unwrap().kept.is_some();
    // 79 listed and one rowless, then an 80th listed: the rowless one goes, no listed one
    for i in 0..79 {
        listed(&format!("l{i}"));
    }
    rowless("r0");
    listed("l79");
    let lost: Vec<String> = (0..80).map(|i| format!("l{i}")).filter(|slug| !kept(slug)).collect();
    assert!(lost.is_empty(), "listed pictures dropped before the rowless one: {lost:?}");
    assert!(!kept("r0"), "the rowless picture goes");
    // at the cap with two rowless kept (l0 and l1 made room for them), a third
    // rowless: the older of the two goes, the newer and the new one stay
    s.drop_feed_picture(&me, HUB_ID, "l0").unwrap();
    s.drop_feed_picture(&me, HUB_ID, "l1").unwrap();
    rowless("r1");
    rowless("r2");
    rowless("r3");
    assert_eq!((kept("r1"), kept("r2"), kept("r3")), (false, true, true), "the oldest rowless goes");
    let lost: Vec<String> = (2..80).map(|i| format!("l{i}")).filter(|slug| !kept(slug)).collect();
    assert!(lost.is_empty(), "no listed picture dropped: {lost:?}");
}

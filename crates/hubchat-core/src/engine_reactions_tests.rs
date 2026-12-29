//! Engine reaction notification, sync, and HTTP drain tests (Hubchat 1.7.0).
use super::*;
use crate::hub::{Envelope, Profile};
use crate::reactions::{Reaction, ReactionChange, ReactionNews};
use crate::store::NOTIFY_REACTIONS_KEY;
use std::sync::{Arc, Mutex};

struct Capture(Mutex<Vec<Event>>);
impl Host for Capture {
    fn event(&self, ev: Event) {
        self.0.lock().unwrap().push(ev);
    }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
        unreachable!()
    }
    fn download_dir(&self) -> PathBuf {
        Default::default()
    }
}

fn setup() -> (Arc<Engine>, Arc<Store>, Arc<Capture>, String) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    let addr = me.address();
    store.set_meta("identity.address", &addr).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new())));
    let eng = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    (eng, store, cap, addr)
}

fn seed(store: &Store, hubs: &[&str], id: &str, peer: &str, me: &str, body: &str) {
    for h in hubs {
        store.add_hub(h, "2026-12-06T14:00:00Z").unwrap();
    }
    let env = Envelope {
        id: id.into(),
        from: peer.into(),
        to: me.into(),
        body: body.into(),
        kind: None,
        reply_to: None,
        sent_at: None,
        received_at: "2026-12-06T14:00:00.000Z".into(),
        attachments: vec![],
        meta: None,
        thread_id: None,
    };
    for h in hubs {
        store.insert_incoming(h, &env, "2026-12-06T14:00:00.000Z").unwrap();
    }
}

#[test]
fn reaction_notifications_off_by_default_and_all_peer_adds_when_enabled() {
    let (e, s, cap, me) = setup();
    let (hub_a, hub_b) = ("http://hub-a:7370", "http://hub-b:7370");
    let bob = "bob.222222";
    seed(&s, &[hub_a, hub_b], "m-1", bob, &me, "Ship Hubchat 1.7.0 today?");

    // Default: notify_reactions is false -> 0 Event::Reaction on live peer add
    assert!(!s.notify_reactions());
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "1".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: bob.into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() }],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Turn reaction notifications ON -> does NOT retroactively fire for 👍
    s.set_meta(NOTIFY_REACTIONS_KEY, "on").unwrap();
    assert!(s.notify_reactions());

    // Live peer add ❤️ -> fires Event::Reaction once; reaction_notice has reply=false and respects preview
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "2".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![
                    Reaction { by: bob.into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() },
                    Reaction { by: bob.into(), emoji: "❤️".into(), at: "2026-12-06T15:01:00.000Z".into() },
                ],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    let rx_events: Vec<Event> = cap
        .0
        .lock()
        .unwrap()
        .drain(..)
        .filter(|ev| matches!(ev, Event::Reaction { .. }))
        .collect();
    assert_eq!(rx_events.len(), 1);
    let n_prev = crate::notification_reply::reaction_notice(&rx_events[0], &s, true).unwrap();
    assert!(!n_prev.can_reply(), "reaction notification must never offer inline reply");
    assert_eq!(n_prev.body, "Reacted ❤️ to “Ship Hubchat 1.7.0 today?”");
    let n_noprev = crate::notification_reply::reaction_notice(&rx_events[0], &s, false).unwrap();
    assert!(!n_noprev.can_reply());
    assert_eq!(n_noprev.body, "New reaction");

    // Hub B reports the same ❤️ -> 0 duplicate Event::Reaction
    e.hear_reaction_news(
        hub_b,
        &ReactionNews {
            cursor: "1".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: bob.into(), emoji: "❤️".into(), at: "2026-12-06T15:01:01.000Z".into() }],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Self reaction -> 0 Event::Reaction
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "3".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![
                    Reaction { by: bob.into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() },
                    Reaction { by: bob.into(), emoji: "❤️".into(), at: "2026-12-06T15:01:00.000Z".into() },
                    Reaction { by: me.clone(), emoji: "✅".into(), at: "2026-12-06T15:02:00.000Z".into() },
                ],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Removal -> 0 Event::Reaction
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "4".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: me.clone(), emoji: "✅".into(), at: "2026-12-06T15:02:00.000Z".into() }],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Catch-up / reset (silent = true) -> 0 Event::Reaction even for brand-new peer emoji
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "5".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: bob.into(), emoji: "👀".into(), at: "2026-12-06T15:03:00.000Z".into() }],
            }],
            more: false,
            reset: true,
        },
        true,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tell_reactions_applies_200_and_reverts_on_403() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    async fn fake_hub(code: u16, resp_json: &'static str) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = s.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp_json}",
                        resp_json.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        (url, task)
    }

    // 200 OK drains pending and saves authoritative snapshot
    let (url_ok, t1) = fake_hub(
        200,
        r#"{"ok":true,"message_id":"m-1","changed":true,"reactions":[{"by":"peer.1","emoji":"👍","at":"2026-12-06T15:00:00.000Z"}]}"#,
    )
    .await;
    let (e, s, _cap, me) = setup();
    seed(&s, &[&url_ok], "m-1", "peer.1", &me, "hello");
    s.set_hub_reactions(&url_ok, true).unwrap();
    e.react("m-1", "👍", "add").unwrap();
    let client = HubClient::new(HubAddress::parse(&url_ok).unwrap());
    e.tell_reactions(&client, &url_ok, &["reactions".into()]).await.unwrap();
    assert!(s.pending_reactions_for_hub(&url_ok, i64::MAX).unwrap().is_empty());
    let rx = s.message("m-1").unwrap().unwrap().reactions;
    assert_eq!(rx.len(), 1);
    assert_eq!(rx[0].by, "peer.1");
    t1.abort();

    // 403 Forbidden drops pending, reverts optimistic pill, and emits ReactionFailed
    let (url_403, t2) = fake_hub(403, r#"{"detail":"blocked"}"#).await;
    let (e2, s2, cap2, me2) = setup();
    seed(&s2, &[&url_403], "m-2", "peer.2", &me2, "hello");
    s2.set_hub_reactions(&url_403, true).unwrap();
    e2.react("m-2", "👍", "add").unwrap();
    assert_eq!(s2.message("m-2").unwrap().unwrap().reactions.len(), 1);
    let client2 = HubClient::new(HubAddress::parse(&url_403).unwrap());
    e2.tell_reactions(&client2, &url_403, &["reactions".into()]).await.unwrap();
    assert!(s2.pending_reactions_for_hub(&url_403, i64::MAX).unwrap().is_empty());
    assert!(s2.message("m-2").unwrap().unwrap().reactions.is_empty());
    assert!(cap2.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::ReactionFailed { .. })));
    t2.abort();
}

#[test]
fn message_exposes_hubs_and_hub_status_exposes_cached_reactions() {
    let (e, s, _cap, me) = setup();
    let (hub_a, hub_b) = ("http://hub-a:7370", "http://hub-b:7370");
    seed(&s, &[hub_a, hub_b], "m-multi", "bob.222222", &me, "hello both");
    s.set_hub_reactions(hub_a, false).unwrap();
    s.set_hub_reactions(hub_b, true).unwrap();

    // Message JSON exposes all holding hubs from `message_hubs` (not only first-arrival `hub`).
    let msg = s.message("m-multi").unwrap().unwrap();
    let msg_json = serde_json::to_value(&msg).unwrap();
    assert_eq!(msg.hub.as_deref(), Some(hub_a));
    assert_eq!(
        msg_json["hubs"],
        serde_json::json!([hub_a, hub_b]),
        "Message must expose all message_hubs: {msg_json}"
    );

    // Disabled hub exposes persisted supports_reactions_cached in HubStatus,
    // while Engine::has_reactions refuses disabled hubs.
    s.set_hub_enabled(hub_b, false).unwrap();
    assert!(!e.has_reactions(hub_b), "disabled hub must not accept reactions");
    let statuses = e.hub_statuses();
    let st_b = statuses.iter().find(|h| h.url == hub_b).expect("disabled hub_b listed");
    let st_b_json = serde_json::to_value(st_b).unwrap();
    assert_eq!(
        st_b_json["supports_reactions_cached"],
        serde_json::json!(true),
        "HubStatus must expose persisted hub.reactions flag: {st_b_json}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod upgrade_reprobe_tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::Notify;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    use tokio_tungstenite::tungstenite::Message as WsMessage;

    struct UpgradeState {
        version: String,
        features: Vec<String>,
        close_ws_code: Option<u16>,
        pending_typing_only: bool,
        pending_changes: Vec<Value>,
        reactions_on_m1: Vec<Reaction>,
        reaction_seq: u64,
        reaction_posts: Vec<(String, String, String)>,
        /// Mail hub 2.11.0 `/healthz`: the hub's id and its `max_feed_history` (feeds), sent when set.
        hub_id: Option<String>,
        max_feed_history: Option<u32>,
        /// The hub's short name and one earlier one, sent when set.
        slug: Option<[&'static str; 2]>,
        /// Requests to `/api/feeds...` (a feed call reached the hub).
        feed_requests: usize,
    }

    struct UpgradeHub {
        url: String,
        state: Arc<Mutex<UpgradeState>>,
        notify: Arc<Notify>,
        healthz_count: Arc<AtomicUsize>,
        ws_connections: Arc<AtomicUsize>,
        parked_syncs: Arc<AtomicUsize>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for UpgradeHub {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl UpgradeHub {
        async fn start(version: &str, features: &[&str]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let state = Arc::new(Mutex::new(UpgradeState {
                version: version.into(),
                features: features.iter().map(|s| s.to_string()).collect(),
                close_ws_code: None,
                hub_id: None,
                max_feed_history: None,
                slug: None,
                feed_requests: 0,
                pending_typing_only: false,
                pending_changes: Vec::new(),
                reactions_on_m1: Vec::new(),
                reaction_seq: 0,
                reaction_posts: Vec::new(),
            }));
            let notify = Arc::new(Notify::new());
            let healthz_count = Arc::new(AtomicUsize::new(0));
            let ws_connections = Arc::new(AtomicUsize::new(0));
            let parked_syncs = Arc::new(AtomicUsize::new(0));
            let (s2, n2, hz2, ws2, pk2) = (
                state.clone(),
                notify.clone(),
                healthz_count.clone(),
                ws_connections.clone(),
                parked_syncs.clone(),
            );
            let task = tokio::spawn(async move {
                while let Ok((sock, _)) = listener.accept().await {
                    let (s, n, hz, ws, pk) =
                        (s2.clone(), n2.clone(), hz2.clone(), ws2.clone(), pk2.clone());
                    tokio::spawn(async move { serve_conn(sock, s, n, hz, ws, pk).await });
                }
            });
            Self {
                url,
                state,
                notify,
                healthz_count,
                ws_connections,
                parked_syncs,
                task,
            }
        }
    }

    fn build_sync_answer(st: &mut UpgradeState, req_body: &Value) -> Option<Value> {
        let wait = req_body["wait"].as_u64().unwrap_or(0);
        let rx_asked = req_body.get("reactions").and_then(Value::as_str);
        if st.pending_typing_only {
            st.pending_typing_only = false;
            return Some(json!({
                "name": "star-hub",
                "version": st.version,
                "cursor": req_body["cursor"].as_str().unwrap_or("c0"),
                "changes": [],
                "roster": [],
                "roster_removed": [],
                "more": false,
                "typing_only": true,
                "typing": [{ "from": "bob.222222" }],
                "typing_seq": 1
            }));
        }
        let rx_due = rx_asked.is_some_and(|cur| {
            let cur_n = cur.parse::<u64>().unwrap_or(0);
            cur.is_empty() || cur_n < st.reaction_seq
        });
        let has_changes = !st.pending_changes.is_empty();
        if wait > 0 && !rx_due && !has_changes {
            return None;
        }
        let changes = std::mem::take(&mut st.pending_changes);
        let mut ans = json!({
            "name": "star-hub",
            "version": st.version,
            "cursor": "c1",
            "changes": changes,
            "roster": [],
            "roster_removed": [],
            "more": false
        });
        if rx_asked.is_some() {
            let changes = if st.reactions_on_m1.is_empty() {
                json!([])
            } else {
                json!([{
                    "message_id": "m-1",
                    "reactions": st.reactions_on_m1
                }])
            };
            ans["reactions"] = json!({
                "cursor": st.reaction_seq.to_string(),
                "changes": changes,
                "more": false,
                "reset": false
            });
        }
        Some(ans)
    }

    async fn serve_conn(
        mut sock: TcpStream,
        state: Arc<Mutex<UpgradeState>>,
        notify: Arc<Notify>,
        healthz_count: Arc<AtomicUsize>,
        ws_connections: Arc<AtomicUsize>,
        parked_syncs: Arc<AtomicUsize>,
    ) {
        let mut buf = vec![0u8; 8192];
        let mut n;
        loop {
            n = sock.peek(&mut buf).await.unwrap_or(0);
            if n == 0 {
                return;
            }
            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let head = String::from_utf8_lossy(&buf[..n]).to_string();
        let first = head.lines().next().unwrap_or("").to_string();
        if head.to_ascii_lowercase().contains("upgrade: websocket") {
            ws_connections.fetch_add(1, Ordering::SeqCst);
            let cb = |_req: &Request, mut resp: Response| {
                resp.headers_mut()
                    .insert("sec-websocket-protocol", "orgtree-hub-stream.1".parse().unwrap());
                Ok(resp)
            };
            let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(sock, cb).await else {
                return;
            };
            serve_ws(&mut ws, state, notify, parked_syncs).await;
            return;
        }

        let mut total = 0;
        while total < n {
            let k = sock.read(&mut buf[total..n]).await.unwrap_or(0);
            if k == 0 {
                break;
            }
            total += k;
        }
        let have = buf[..total].to_vec();
        let want: usize = head
            .to_ascii_lowercase()
            .lines()
            .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse().ok()))
            .unwrap_or(0);
        let head_len = have
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| i + 4)
            .unwrap_or(have.len());
        let mut body_bytes = have[head_len..].to_vec();
        while body_bytes.len() < want {
            let mut more = vec![0u8; 8192];
            let k = sock.read(&mut more).await.unwrap_or(0);
            if k == 0 {
                break;
            }
            body_bytes.extend_from_slice(&more[..k]);
        }
        let req_json: Value = serde_json::from_slice(&body_bytes).unwrap_or(Value::Null);

        let (status, body) = if first.contains("/healthz") {
            healthz_count.fetch_add(1, Ordering::SeqCst);
            let st = state.lock().unwrap();
            let mut h = json!({
                "ok": true,
                "name": "star-hub",
                "orgs": 1,
                "version": st.version,
                "features": st.features,
                "max_attachment_bytes": 1_000_000
            });
            if let Some(id) = &st.hub_id {
                h["hub_id"] = json!(id);
            }
            if let Some(m) = st.max_feed_history {
                h["max_feed_history"] = json!(m);
            }
            if let Some([now, former]) = st.slug {
                h["slug"] = json!(now);
                h["former_slugs"] = json!([former]);
            }
            (200, h)
        } else if first.contains("/api/feeds") {
            state.lock().unwrap().feed_requests += 1;
            (200, json!({ "ok": true }))
        } else if first.contains("/api/register") {
            (200, json!({ "name": "star-hub", "roster": [] }))
        } else if first.contains("/api/roster") {
            (200, json!({ "roster": [] }))
        } else if first.contains("/api/reactions") {
            let mid = req_json["message_id"].as_str().unwrap_or("").to_string();
            let emoji = req_json["emoji"].as_str().unwrap_or("").to_string();
            let op = req_json["op"].as_str().unwrap_or("").to_string();
            let mut st = state.lock().unwrap();
            st.reaction_posts.push((mid.clone(), emoji.clone(), op.clone()));
            if op == "add" {
                if !st
                    .reactions_on_m1
                    .iter()
                    .any(|r| r.by == "me.local" && r.emoji == emoji)
                {
                    st.reactions_on_m1.push(Reaction {
                        by: "me.local".into(),
                        emoji,
                        at: "2026-12-08T12:25:00.000Z".into(),
                    });
                }
            } else {
                st.reactions_on_m1
                    .retain(|r| !(r.by == "me.local" && r.emoji == emoji));
            }
            st.reaction_seq += 1;
            let snap = st.reactions_on_m1.clone();
            notify.notify_waiters();
            (
                200,
                json!({
                    "ok": true,
                    "message_id": mid,
                    "changed": true,
                    "reactions": snap
                }),
            )
        } else if first.contains("/api/sync") {
            let mut counted = false;
            let ans = loop {
                let notified = notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if let Some(a) = build_sync_answer(&mut state.lock().unwrap(), &req_json) {
                    break a;
                }
                if !counted {
                    counted = true;
                    parked_syncs.fetch_add(1, Ordering::SeqCst);
                }
                if tokio::time::timeout(Duration::from_secs(10), notified)
                    .await
                    .is_err()
                {
                    let st = state.lock().unwrap();
                    break json!({
                        "name": "star-hub",
                        "version": st.version,
                        "cursor": "c1",
                        "changes": [],
                        "roster": [],
                        "roster_removed": [],
                        "more": false
                    });
                }
            };
            (200, ans)
        } else {
            (200, json!({ "ok": true }))
        };
        let text = body.to_string();
        let resp = format!(
            "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
            text.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    }

    async fn serve_ws(
        ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>,
        state: Arc<Mutex<UpgradeState>>,
        notify: Arc<Notify>,
        parked_syncs: Arc<AtomicUsize>,
    ) {
        let Some(Ok(WsMessage::Text(_hello))) = ws.next().await else {
            return;
        };
        let version = state.lock().unwrap().version.clone();
        let welcome = json!({
            "type": "welcome",
            "v": 1,
            "hub": "star-hub",
            "version": version,
            "slugs": ["alice.test"],
            "ping_s": 25,
            "max_request": 65536
        });
        if ws.send(WsMessage::Text(welcome.to_string().into())).await.is_err() {
            return;
        }
        let mut parked: Option<(u64, Value)> = None;
        loop {
            let close_code = { state.lock().unwrap().close_ws_code.take() };
            if let Some(code) = close_code {
                let _ = ws
                    .send(WsMessage::Close(Some(CloseFrame {
                        code: code.into(),
                        reason: "upgrade".into(),
                    })))
                    .await;
                return;
            }
            if let Some((id, req_body)) = parked.clone() {
                let ans = { build_sync_answer(&mut state.lock().unwrap(), &req_body) };
                if let Some(ans) = ans {
                    parked = None;
                    let frame = json!({ "type": "answer", "id": id, "status": 200, "body": ans });
                    if ws.send(WsMessage::Text(frame.to_string().into())).await.is_err() {
                        return;
                    }
                }
            }
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            tokio::select! {
                msg = ws.next() => {
                    let Some(Ok(m)) = msg else { return };
                    let WsMessage::Text(t) = m else { continue };
                    let Ok(v) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                    if v["type"] != "sync" { continue; }
                    let id = v["id"].as_u64().unwrap_or(0);
                    let req_body = v["body"].clone();
                    let ans = { build_sync_answer(&mut state.lock().unwrap(), &req_body) };
                    if let Some(ans) = ans {
                        let frame = json!({ "type": "answer", "id": id, "status": 200, "body": ans });
                        if ws.send(WsMessage::Text(frame.to_string().into())).await.is_err() {
                            return;
                        }
                    } else {
                        parked = Some((id, req_body));
                        parked_syncs.fetch_add(1, Ordering::SeqCst);
                    }
                }
                _ = notified => {}
            }
        }
    }

    async fn wait_for(label: &str, max_ms: u64, mut cond: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(max_ms);
        loop {
            if cond() {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out after {max_ms} ms waiting for: {label}"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Alpha finding #1 (Hubchat 1.9.0-alpha.1, every feed call answered "<hub> isn't connected."):
    /// a hub's `/healthz` feeds word (its id, `feeds`, `max_feed_history`) is recorded when the engine
    /// connects through its real path, nothing seeded by hand: a hub saved before 1.9.0 has no record
    /// until it answers. A feed call then reaches the hub. A reprobe rewrites the record (here the hub
    /// loses `feeds` and answers with another id), and the feeds event tells the window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hubs_feeds_word_is_recorded_on_connect_and_rewritten_by_a_reprobe() {
        const H1: &str = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
        const H2: &str = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
        let hub = UpgradeHub::start("2.11.0", &["sync", "stream", "typing", "feeds"]).await;
        {
            let mut st = hub.state.lock().unwrap();
            st.hub_id = Some(H1.into());
            st.max_feed_history = Some(256);
            st.slug = Some(["star-hub", "old-name"]);
        }
        let (e, s, cap, me) = setup();
        seed(&s, &[&hub.url], "m-1", "bob.222222", &me, "hello");
        assert_eq!(s.hub_feeds(&hub.url).unwrap(), (None, false, None), "a hub saved before 1.9.0 has no record");
        assert!(s.hub_names(&hub.url).unwrap().unknown, "nor told its names");
        e.start().unwrap();
        wait_for("connected to the 2.11.0 hub", 5_000, || {
            e.hub_statuses().iter().any(|h| h.url == hub.url && h.state == HubState::Connected)
                && hub.parked_syncs.load(Ordering::SeqCst) >= 1
        })
        .await;
        assert_eq!(s.hub_feeds(&hub.url).unwrap(), (Some(H1.to_string()), true, Some(256)), "the record from /healthz");
        assert_eq!(s.hub_names(&hub.url).unwrap(), crate::hub_names::HubNames { slug: Some("star-hub".into()), former: vec!["old-name".into()], unknown: false });
        assert!(e.hub_statuses().iter().any(|h| h.slug.as_deref() == Some("star-hub")), "the window hears the short name");
        let before = hub.state.lock().unwrap().feed_requests;
        match e.resolve_feed(&hub.url, "build").await {
            Ok(crate::engine::engine_feeds::FeedOpened::Unavailable { reason }) => panic!("resolve answered: {reason}"),
            _ => {}
        }
        assert!(hub.state.lock().unwrap().feed_requests > before, "resolveFeed asked the hub");

        cap.0.lock().unwrap().clear();
        {
            let mut st = hub.state.lock().unwrap();
            st.features = vec!["sync".into(), "stream".into(), "typing".into()];
            st.hub_id = Some(H2.into());
            st.max_feed_history = None;
            st.slug = None;
            st.close_ws_code = Some(1012);
        }
        hub.notify.notify_waiters();
        wait_for("the reprobe rewrites the record", 8_000, || s.hub_feeds(&hub.url).unwrap() == (Some(H2.to_string()), false, None)).await;
        assert!(
            cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Feeds)),
            "the feeds event fires when the record changes, so the list redraws"
        );
        assert_eq!(s.hub_names(&hub.url).unwrap(), Default::default(), "a hub that tells no name has none");
        e.shutdown();
    }

    /// Alpha finding #1, the second fault: the window's hub status carries the hub's id and its
    /// `max_feed_history` (api.ts `HubStatus`; feedList.ts groups feeds by `hub_id`), connected
    /// through the real path, and a disabled hub's row keeps what was last recorded for its URL.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hubs_status_carries_its_id_and_feed_cap_also_when_disabled() {
        const H1: &str = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
        let hub = UpgradeHub::start("2.11.0", &["sync", "stream", "typing", "feeds"]).await;
        {
            let mut st = hub.state.lock().unwrap();
            st.hub_id = Some(H1.into());
            st.max_feed_history = Some(256);
        }
        let (e, s, _cap, me) = setup();
        seed(&s, &[&hub.url], "m-1", "bob.222222", &me, "hello");
        let status = |e: &Engine| {
            let h = e.hub_statuses().into_iter().find(|h| h.url == hub.url).unwrap();
            let v = serde_json::to_value(&h).unwrap();
            (v["state"].clone(), v["hub_id"].as_str().map(str::to_owned), v["max_feed_history"].as_u64())
        };
        e.start().unwrap();
        wait_for("connected to the 2.11.0 hub", 5_000, || {
            e.hub_statuses().iter().any(|h| h.url == hub.url && h.state == HubState::Connected)
        })
        .await;
        let (_, id, max) = status(&e);
        assert_eq!((id.as_deref(), max), (Some(H1), Some(256)), "a connected hub's status");
        e.set_hub_enabled(&hub.url, false).unwrap();
        let (state, id, max) = status(&e);
        assert_eq!(state, serde_json::json!("disabled"));
        assert_eq!((id.as_deref(), max), (Some(H1), Some(256)), "a disabled hub's row keeps its URL's record");
        e.shutdown();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hub_upgrade_over_ws_1012_refreshes_features_and_enables_reactions() {
        let hub = UpgradeHub::start("2.8.0", &["sync", "stream", "typing"]).await;
        let (e, s, cap, me) = setup();
        seed(&s, &[&hub.url], "m-1", "bob.222222", &me, "hello");
        e.start().unwrap();

        wait_for("initial 2.8.0 WS connect and parked sync", 5_000, || {
            e.hub_statuses()
                .iter()
                .any(|h| h.url == hub.url && h.state == HubState::Connected && h.version.as_deref() == Some("2.8.0"))
                && hub.ws_connections.load(Ordering::SeqCst) >= 1
                && hub.parked_syncs.load(Ordering::SeqCst) >= 1
        })
        .await;
        assert!(!e.has_reactions(&hub.url));
        assert!(!s.hub_supports_reactions(&hub.url).unwrap());
        cap.0.lock().unwrap().clear();

        // In-place upgrade 2.8.0 -> 2.9.0 with WS 1012 Service Restart.
        {
            let mut st = hub.state.lock().unwrap();
            st.version = "2.9.0".into();
            st.features = vec![
                "sync".into(),
                "stream".into(),
                "typing".into(),
                "reactions".into(),
                "client_kinds".into(),
            ];
            st.reactions_on_m1.push(Reaction {
                by: "bob.222222".into(),
                emoji: "🔥".into(),
                at: "2026-12-08T12:24:00.000Z".into(),
            });
            st.reaction_seq = 1;
            st.close_ws_code = Some(1012);
        }
        hub.notify.notify_waiters();

        // Without restarting Engine, /healthz is re-probed, features/persisted flags update,
        // incoming peer reactions sync live, and Engine::react drains POST /api/reactions.
        wait_for("2.9.0 reactions feature after WS 1012 upgrade", 8_000, || {
            e.hub_statuses().iter().any(|h| {
                h.url == hub.url
                    && h.state == HubState::Connected
                    && h.version.as_deref() == Some("2.9.0")
                    && h.features.iter().any(|f| f == "reactions")
                    && h.features.iter().any(|f| f == "client_kinds")
            })
        })
        .await;
        assert!(e.has_reactions(&hub.url));
        assert!(hub.healthz_count.load(Ordering::SeqCst) >= 2, "must re-probe /healthz after upgrade");
        assert!(s.hub_supports_reactions(&hub.url).unwrap());
        assert_eq!(
            s.meta(&crate::store::hub_client_kinds_key(&hub.url))
                .unwrap()
                .as_deref(),
            Some("1")
        );
        assert!(
            cap.0
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, Event::Hub { url } if url == &hub.url)),
            "upgrade reprobe must emit Event::Hub"
        );

        wait_for("incoming peer reaction synced after upgrade", 5_000, || {
            s.message("m-1")
                .unwrap()
                .is_some_and(|m| m.reactions.iter().any(|r| r.by == "bob.222222" && r.emoji == "🔥"))
        })
        .await;

        e.react("m-1", "👍", "add").unwrap();
        wait_for("outbound POST /api/reactions drained after upgrade", 5_000, || {
            hub.state
                .lock()
                .unwrap()
                .reaction_posts
                .iter()
                .any(|(mid, em, op)| mid == "m-1" && em == "👍" && op == "add")
                && s.pending_reactions_for_hub(&hub.url, i64::MAX).unwrap().is_empty()
        })
        .await;
        e.shutdown();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hub_upgrade_over_long_poll_typing_only_refreshes_features() {
        // Pure HTTP long-poll (no "stream"): covers non-stream native hubs and Hubchat Web.
        let hub = UpgradeHub::start("2.8.0", &["sync", "typing"]).await;
        let (e, s, _cap, me) = setup();
        seed(&s, &[&hub.url], "m-1", "bob.222222", &me, "hello long poll");
        e.start().unwrap();

        wait_for("initial 2.8.0 long-poll connect and parked sync", 5_000, || {
            e.hub_statuses()
                .iter()
                .any(|h| h.url == hub.url && h.state == HubState::Connected && h.version.as_deref() == Some("2.8.0"))
                && hub.parked_syncs.load(Ordering::SeqCst) >= 1
        })
        .await;
        assert_eq!(hub.ws_connections.load(Ordering::SeqCst), 0);
        assert!(!e.has_reactions(&hub.url));

        // In-place upgrade 2.8.0 -> 2.9.0 delivered first on a `typing_only` long-poll answer.
        {
            let mut st = hub.state.lock().unwrap();
            st.version = "2.9.0".into();
            st.features = vec!["sync".into(), "typing".into(), "reactions".into()];
            st.reactions_on_m1.push(Reaction {
                by: "bob.222222".into(),
                emoji: "👀".into(),
                at: "2026-12-08T12:24:30.000Z".into(),
            });
            st.reaction_seq = 1;
            st.pending_typing_only = true;
        }
        hub.notify.notify_waiters();

        wait_for("2.9.0 reactions feature after typing_only long-poll answer", 5_000, || {
            e.hub_statuses().iter().any(|h| {
                h.url == hub.url
                    && h.state == HubState::Connected
                    && h.version.as_deref() == Some("2.9.0")
                    && h.features.iter().any(|f| f == "reactions")
            })
        })
        .await;
        assert!(e.has_reactions(&hub.url));
        assert!(hub.healthz_count.load(Ordering::SeqCst) >= 2, "must re-probe /healthz after upgrade");
        assert!(s.hub_supports_reactions(&hub.url).unwrap());

        wait_for("incoming peer reaction synced over long-poll after upgrade", 5_000, || {
            s.message("m-1")
                .unwrap()
                .is_some_and(|m| m.reactions.iter().any(|r| r.by == "bob.222222" && r.emoji == "👀"))
        })
        .await;

        e.react("m-1", "❤️", "add").unwrap();
        wait_for("outbound POST /api/reactions drained over long-poll", 5_000, || {
            hub.state
                .lock()
                .unwrap()
                .reaction_posts
                .iter()
                .any(|(mid, em, op)| mid == "m-1" && em == "❤️" && op == "add")
                && s.pending_reactions_for_hub(&hub.url, i64::MAX).unwrap().is_empty()
        })
        .await;
        e.shutdown();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ws_reconnect_same_version_refreshes_changed_features() {
        let hub = UpgradeHub::start("2.9.0", &["sync", "stream"]).await;
        let (e, s, _cap, me) = setup();
        seed(&s, &[&hub.url], "m-1", "bob.222222", &me, "hello same-version");
        e.start().unwrap();

        wait_for("initial 2.9.0 WS connect without reactions", 5_000, || {
            e.hub_statuses()
                .iter()
                .any(|h| h.url == hub.url && h.state == HubState::Connected)
                && hub.ws_connections.load(Ordering::SeqCst) >= 1
                && hub.parked_syncs.load(Ordering::SeqCst) >= 1
        })
        .await;
        assert!(!e.has_reactions(&hub.url));

        // Same version "2.9.0", new feature enabled across a WS 1012 restart.
        {
            let mut st = hub.state.lock().unwrap();
            st.features = vec!["sync".into(), "stream".into(), "reactions".into()];
            st.close_ws_code = Some(1012);
        }
        hub.notify.notify_waiters();

        wait_for("same-version feature change picked up after WS reconnect", 8_000, || {
            e.hub_statuses().iter().any(|h| {
                h.url == hub.url
                    && h.state == HubState::Connected
                    && h.features.iter().any(|f| f == "reactions")
            })
        })
        .await;
        assert!(e.has_reactions(&hub.url));
        e.shutdown();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sync_new_hub_copy_emits_chat_filled_while_receipt_update_stays_chat() {
        let hub_old = UpgradeHub::start("2.8.0", &["sync"]).await;
        let hub_new = UpgradeHub::start("2.9.0", &["sync", "reactions"]).await;
        let (e, s, cap, me) = setup();
        s.add_hub(&hub_old.url, "2026-12-08T12:00:00.000Z").unwrap();
        s.add_hub(&hub_new.url, "2026-12-08T12:00:00.000Z").unwrap();
        // Existing outgoing message initially held only by hub_old (e.g., older than the 200-row window).
        s.upsert_synced(
            &hub_old.url,
            &me,
            &crate::hub_v2::SyncedMessage {
                env: crate::hub::Envelope {
                    id: "m-old".into(),
                    from: me.clone(),
                    to: "bob.222222".into(),
                    body: "older row".into(),
                    kind: None,
                    reply_to: None,
                    thread_id: None,
                    sent_at: Some("2026-12-08T12:00:00.000Z".into()),
                    received_at: "2026-12-08T12:00:00.000Z".into(),
                    attachments: vec![],
                    meta: None,
                },
                fetched_at: None,
                delivered_at: None,
                read_at: None,
                seen_at: None,
                thread: None,
                translation: None,
                body_bytes: None,
                conversation: None, thread_ref: None, content_digest: None, route_facts: serde_json::Value::Null, reactions: vec![],
            },
        )
        .unwrap();
        e.start().unwrap();

        wait_for("both hubs connected and parked in sync", 5_000, || {
            let statuses = e.hub_statuses();
            statuses.iter().any(|h| h.url == hub_old.url && h.state == HubState::Connected)
                && statuses.iter().any(|h| h.url == hub_new.url && h.state == HubState::Connected)
                && hub_old.parked_syncs.load(Ordering::SeqCst) >= 1
                && hub_new.parked_syncs.load(Ordering::SeqCst) >= 1
        })
        .await;
        cap.0.lock().unwrap().clear();

        // 1. Ordinary receipt update from hub_old (already holds m-old):
        // must emit Event::Chat, NOT Event::ChatFilled (preserves bounded 200-row refresh).
        hub_old.state.lock().unwrap().pending_changes.push(json!({
            "type": "message",
            "message": {
                "id": "m-old",
                "from": me,
                "to": "bob.222222",
                "body": "older row",
                "sent_at": "2026-12-08T12:00:00.000Z",
                "received_at": "2026-12-08T12:00:00.000Z",
                "delivered_at": "2026-12-08T12:00:05.000Z"
            }
        }));
        hub_old.notify.notify_waiters();
        wait_for("receipt update applied on m-old", 5_000, || {
            s.message("m-old").unwrap().is_some_and(|m| m.delivered_at.is_some())
        })
        .await;
        {
            let evs = cap.0.lock().unwrap();
            assert!(
                evs.iter().any(|ev| matches!(ev, Event::Chat { peer } if peer == "bob.222222")),
                "receipt update must emit Event::Chat: {evs:?}"
            );
            assert!(
                !evs.iter().any(|ev| matches!(ev, Event::ChatFilled { peer } if peer == "bob.222222")),
                "ordinary receipt update must NOT emit Event::ChatFilled: {evs:?}"
            );
        }
        cap.0.lock().unwrap().clear();

        // 2. Second hub copy of m-old arrives from hub_new:
        // message_hubs gains hub_new -> MUST emit Event::ChatFilled so loaded rows outside the 200-row window refresh.
        hub_new.state.lock().unwrap().pending_changes.push(json!({
            "type": "message",
            "message": {
                "id": "m-old",
                "from": me,
                "to": "bob.222222",
                "body": "older row",
                "sent_at": "2026-12-08T12:00:00.000Z",
                "received_at": "2026-12-08T12:00:00.000Z",
                "delivered_at": "2026-12-08T12:00:05.000Z"
            }
        }));
        hub_new.notify.notify_waiters();
        wait_for("hub_new recorded in message_hubs for m-old", 5_000, || {
            s.message_hubs("m-old").unwrap().contains(&hub_new.url)
        })
        .await;
        wait_for("Event::ChatFilled emitted on new hub holder", 2_000, || {
            cap.0
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, Event::ChatFilled { peer } if peer == "bob.222222"))
        })
        .await;

        let msg = e
            .chat("bob.222222", None, None, 50)
            .unwrap()
            .into_iter()
            .find(|m| m.id == "m-old")
            .unwrap();
        assert!(msg.hubs.contains(&hub_old.url) && msg.hubs.contains(&hub_new.url));
        e.shutdown();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn removed_sole_hub_readded_serializes_empty_hubs_and_rejects_react() {
        let hub_a = UpgradeHub::start("2.9.0", &["sync", "reactions"]).await;
        let (e, s, cap, me) = setup();
        seed(&s, &[&hub_a.url], "m-sole", "bob.222222", &me, "hello sole");
        e.start().unwrap();

        wait_for("hub_a connected with reactions", 5_000, || {
            e.hub_statuses().iter().any(|h| {
                h.url == hub_a.url
                    && h.state == HubState::Connected
                    && h.features.iter().any(|f| f == "reactions")
            })
        })
        .await;
        cap.0.lock().unwrap().clear();

        // Remove hub_a: message_hubs becomes empty while messages.hub keeps the historical label.
        e.remove_hub(&hub_a.url, false).await.unwrap();
        assert!(
            cap.0
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, Event::ChatFilled { peer } if peer == "bob.222222")),
            "removing a hub holding plain DM messages must emit Event::ChatFilled"
        );
        assert!(s.message_hubs("m-sole").unwrap().is_empty());
        assert!(!s.message_held_on_hub("m-sole", &hub_a.url).unwrap());

        // Re-add the same hub URL before any matching copy exists on it.
        e.add_hub(&hub_a.url).unwrap();
        wait_for("re-added hub_a connected with reactions", 5_000, || {
            e.hub_statuses().iter().any(|h| {
                h.url == hub_a.url
                    && h.state == HubState::Connected
                    && h.features.iter().any(|f| f == "reactions")
            })
        })
        .await;

        let msg = e
            .chat("bob.222222", None, None, 50)
            .unwrap()
            .into_iter()
            .find(|m| m.id == "m-sole")
            .unwrap();
        assert_eq!(msg.hub.as_deref(), Some(hub_a.url.as_str()));
        assert!(msg.hubs.is_empty());
        let json = serde_json::to_value(&msg).unwrap();
        assert_eq!(
            json.get("hubs"),
            Some(&json!([])),
            "authoritative empty holdings must serialize as explicit hubs: [], not omitted: {json}"
        );

        let err_auto = e.react("m-sole", "👍", "add").unwrap_err().to_string();
        assert_eq!(err_auto, "invalid input: This message isn't on any hub.");

        s.set_send_hub("bob.222222", Some(&hub_a.url)).unwrap();
        let err_pin = e.react("m-sole", "👍", "add").unwrap_err().to_string();
        assert_eq!(err_pin, "invalid input: This message isn't on star-hub.");
        assert!(s.pending_reactions_for_hub(&hub_a.url, i64::MAX).unwrap().is_empty());
        e.shutdown();
    }
}

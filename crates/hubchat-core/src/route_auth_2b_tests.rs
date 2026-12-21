//! Focused 2B Option B offline receiver authorization controls (`2B-A1`,
//! `2B-A2`, `2B-A3`) over frozen `8298ab4e`.
//!
//! Honest verification boundary (do not overclaim):
//! - These synthetic `Auth2bHub` tests prove local client-side `ReadGrant`
//!   admission/downgrade controls, post-await revocation fencing, SQLite
//!   commit gating, cross-alias suspension invalidation, and `403 hub_token_*`
//!   propagation across reachable Hubchat receiver boundaries.
//! - They do NOT prove real Mail hub server-side token enforcement,
//!   pre-403 HTTP long-poll server revocation, WebSocket `Carrier` internals,
//!   or post-unauthorized withdrawal recovery across `sync.cursor.<url>`
//!   advances. Option B stays strictly dormant in production (`default = []`,
//!   `shell_route_enrollment = false`, `SHOW_HUB_VERIFICATION = false`) until
//!   Mail hub provides an authoritative withdrawal/reset reconciliation contract.

use super::*;
use crate::hub::Health;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orgtree_mailhub_routing::wire::{canonical, sha256, Content};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::collections::VecDeque;

const TOK_A: &str = "auth2b-synth-member-tok-a";
const TOK_A_ROT: &str = "auth2b-synth-member-tok-a-rot";
const TOK_B: &str = "auth2b-synth-member-tok-b";

#[derive(Clone, Debug)]
struct Auth2bReq {
    method: String,
    path: String,
    body: String,
}

/// Deterministic barrier-capable local HTTP/1.1 test hub for 2B controls.
struct Auth2bHub {
    url: String,
    seen: Arc<Mutex<Vec<Auth2bReq>>>,
    health_reply: Arc<Mutex<(u16, String)>>,
    queues: Arc<Mutex<HashMap<String, VecDeque<(u16, String)>>>>,
    barriers: Arc<Mutex<HashMap<String, (Arc<Notify>, Arc<Notify>)>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Auth2bHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Auth2bHub {
    async fn start(default_health: Value) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self::start_on(listener, default_health)
    }

    async fn start_ordered_pair(health_a: Value, health_b: Value) -> (Self, Self) {
        let l1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let l2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let u1 = format!("http://{}", l1.local_addr().unwrap());
        let u2 = format!("http://{}", l2.local_addr().unwrap());
        if u1 < u2 {
            (Self::start_on(l1, health_a), Self::start_on(l2, health_b))
        } else {
            (Self::start_on(l2, health_a), Self::start_on(l1, health_b))
        }
    }

    fn start_on(listener: tokio::net::TcpListener, default_health: Value) -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let health_reply = Arc::new(Mutex::new((200u16, default_health.to_string())));
        let queues = Arc::new(Mutex::new(HashMap::<String, VecDeque<(u16, String)>>::new()));
        let barriers = Arc::new(Mutex::new(
            HashMap::<String, (Arc<Notify>, Arc<Notify>)>::new(),
        ));

        let s_seen = seen.clone();
        let s_health = health_reply.clone();
        let s_queues = queues.clone();
        let s_barriers = barriers.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let seen = s_seen.clone();
                let health_reply = s_health.clone();
                let queues = s_queues.clone();
                let barriers = s_barriers.clone();
                tokio::spawn(async move {
                    let read_res = tokio::time::timeout(Duration::from_secs(5), async {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let head_end = loop {
                            let n = stream.read(&mut chunk).await.unwrap_or(0);
                            if n == 0 {
                                return None;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break pos;
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                        let len = head
                            .lines()
                            .skip(1)
                            .find_map(|line| {
                                let (name, val) = line.split_once(':')?;
                                name.trim()
                                    .eq_ignore_ascii_case("content-length")
                                    .then(|| val.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        let need = head_end + 4 + len;
                        while buf.len() < need {
                            let n = stream.read(&mut chunk).await.unwrap_or(0);
                            if n == 0 {
                                return None;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        let body = String::from_utf8_lossy(&buf[head_end + 4..need]).into_owned();
                        Some((head, body))
                    })
                    .await;
                    let Ok(Some((head, body))) = read_res else {
                        return;
                    };
                    let mut parts = head.lines().next().unwrap_or("").split(' ');
                    let method = parts.next().unwrap_or("").to_owned();
                    let path = parts
                        .next()
                        .unwrap_or("")
                        .split('?')
                        .next()
                        .unwrap_or("")
                        .to_owned();
                    let key = format!("{method} {path}");
                    seen.lock().unwrap().push(Auth2bReq {
                        method: method.clone(),
                        path: path.clone(),
                        body,
                    });
                    let barrier = barriers.lock().unwrap().remove(&key);
                    if let Some((entered, release)) = barrier {
                        entered.notify_one();
                        let _ =
                            tokio::time::timeout(Duration::from_secs(5), release.notified()).await;
                    }
                    let (status, payload) = {
                        let mut q = queues.lock().unwrap();
                        if let Some(reply) = q.get_mut(&key).and_then(VecDeque::pop_front) {
                            reply
                        } else if key == "GET /healthz" {
                            health_reply.lock().unwrap().clone()
                        } else if key == "POST /api/register" {
                            (200, r#"{"name":"Auth2b","roster":[]}"#.to_owned())
                        } else if key == "POST /api/receipts" {
                            (200, r#"{"recorded":1}"#.to_owned())
                        } else if method == "DELETE" && path.starts_with("/api/messages/") {
                            (200, r#"{"deleted":1}"#.to_owned())
                        } else if key == "POST /api/sync" {
                            (200, "null".to_owned())
                        } else {
                            (404, r#"{"detail":"not found"}"#.to_owned())
                        }
                    };
                    let reason = match status {
                        200 => "OK",
                        401 => "Unauthorized",
                        403 => "Forbidden",
                        422 => "Unprocessable Entity",
                        _ => "Error",
                    };
                    let raw = format!(
                        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = stream.write_all(raw.as_bytes()).await;
                });
            }
        });
        Self {
            url,
            seen,
            health_reply,
            queues,
            barriers,
            task,
        }
    }

    fn set_health(&self, h: Value) {
        *self.health_reply.lock().unwrap() = (200, h.to_string());
    }

    fn push(&self, method: &str, path: &str, status: u16, body: impl Into<String>) {
        self.queues
            .lock()
            .unwrap()
            .entry(format!("{method} {path}"))
            .or_default()
            .push_back((status, body.into()));
    }

    fn arm_barrier(&self, method: &str, path: &str) -> (Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        self.barriers.lock().unwrap().insert(
            format!("{method} {path}"),
            (entered.clone(), release.clone()),
        );
        (entered, release)
    }

    fn calls(&self, method: &str, path_prefix: &str) -> Vec<Auth2bReq> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.method == method && r.path.starts_with(path_prefix))
            .cloned()
            .collect()
    }

    fn clear_seen(&self) {
        self.seen.lock().unwrap().clear();
    }
}

fn pubkey_for_seed(seed: u8) -> String {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
    URL_SAFE_NO_PAD.encode(pair.public_key().as_ref())
}

fn secure_health_json(
    uuid: &str,
    pk: &str,
    token_id: &str,
    token_kind: &str,
    door_redacted: bool,
    features: &[&str],
) -> Value {
    let k = json!({"version": "1", "public_key": pk});
    json!({
        "ok": true,
        "name": "Auth2b",
        "hub_id": uuid,
        "secure": true,
        "door_redacted": door_redacted,
        "features": features,
        "route_key": k,
        "route_keys": [k],
        "token": {
            "valid": true,
            "id": token_id,
            "kind": token_kind
        }
    })
}

fn signed_copy(
    uuid: &str,
    seed: u8,
    id: &str,
    me: &str,
    full_body: &str,
    preview_body: Option<&str>,
) -> Value {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
    let from_owner = "b".repeat(64);
    let to_owner = "a".repeat(64);
    let sent_at = "2026-12-20T00:00:00.000Z";
    let accepted_at = "2026-12-20T00:00:08.000Z";
    let body_sha = sha256(full_body.as_bytes());
    let digest = Content {
        from_owner: &from_owner,
        to_owner: &to_owner,
        conversation: "main",
        id,
        kind: None,
        sent_at,
        thread_id: None,
        reply_to: None,
        meta: &Value::Null,
        body_sha256: &body_sha,
        files: &[],
    }
    .digest()
    .unwrap();
    let fact_input = json!([
        "mailhub/fact/v1",
        uuid,
        "Auth2b",
        id,
        from_owner,
        to_owner,
        digest,
        accepted_at,
        "1"
    ]);
    let sig = URL_SAFE_NO_PAD.encode(pair.sign(&canonical(&fact_input).unwrap()).as_ref());
    let mut v = json!({
        "id": id,
        "from": THEM,
        "to": me,
        "body": preview_body.unwrap_or(full_body),
        "sent_at": sent_at,
        "received_at": accepted_at,
        "conversation": "main",
        "content_digest": digest,
        "route_facts": {
            "generation": "1",
            "settled": false,
            "facts": [{
                "hub_id": uuid,
                "name": "Auth2b",
                "id": id,
                "from_owner": from_owner,
                "to_owner": to_owner,
                "accepted_at": accepted_at,
                "content_digest": digest,
                "key_version": "1",
                "signature": sig
            }]
        }
    });
    if preview_body.is_some() {
        v["body_bytes"] = json!(full_body.len());
    }
    v
}

fn ordinary_msg(id: &str, me: &str, body: &str, received_at: &str) -> Value {
    json!({
        "id": id,
        "from": THEM,
        "to": me,
        "body": body,
        "sent_at": received_at,
        "received_at": received_at
    })
}

fn seed_roster(s: &Store, url: &str, me: &str) {
    s.set_roster(
        url,
        &[(THEM, "b"), (me, "a")].map(|(slug, c)| {
            serde_json::from_value(
                json!({"slug": slug, "kind": "person", "picture_owner": c.repeat(64)}),
            )
            .unwrap()
        }),
    )
    .unwrap();
}

fn attach_secure_hub(
    e: &Arc<Engine>,
    url: &str,
    uuid: &str,
    token: Option<&str>,
    features: &[&str],
) -> (HubClient, CancelFlag) {
    let _ = e.store.add_hub(url, "Auth2b");
    e.store.set_hub_feeds(url, Some(uuid), false, None).unwrap();
    attach_hub(e, url, "Auth2b", HubState::Connected, features);
    let (client, stop) = {
        let mut hubs = e.hubs.lock().unwrap();
        let rt = hubs.get_mut(url).unwrap();
        rt.status.hub_id = Some(uuid.to_owned());
        rt.status.secure = true;
        rt.client = rt.client.clone().bind_stop(rt.stop.clone());
        (rt.client.clone(), rt.stop.clone())
    };
    if let Some(tok) = token {
        e.set_hub_token(url, Some(tok.to_owned())).unwrap();
    }
    (client, stop)
}

fn table_count(s: &Store, sql: &str) -> i64 {
    s.with_for_test(|c| c.query_row(sql, [], |r| r.get(0)))
        .unwrap()
}

fn all_r1_features() -> Vec<&'static str> {
    vec![
        "sync",
        "delete",
        "lazy_history",
        "threads",
        crate::hub_v2::PRIVATE_READ,
        RETAINED_COPY_READS_V1,
        "unread_membership_v1",
    ]
}

#[tokio::test]
async fn routes_2b_a1_pre_pinned_boundary_refusal_tombstone_non_leak_and_ordinary_progress() {
    let pk_a = pubkey_for_seed(21);
    let features = all_r1_features();

    // Verify all 4 unauthorized postures:
    // 0: default-off Engine::new (even with pin + R1 + secure member token)
    // 1: opted-in engine, unpinned secure member hub
    // 2: opted-in engine, pinned secure hub lacking RETAINED_COPY_READS_V1
    // 3: opted-in engine, pinned R1 hub with non-member token / redacted door
    for posture in 0..4usize {
        let h_feats: Vec<&str> = if posture == 2 {
            vec!["sync", "delete", "lazy_history", "threads"]
        } else {
            features.clone()
        };
        let token_kind = if posture == 3 { "invite" } else { "member" };
        let health_json =
            secure_health_json(A_ID, &pk_a, "tok-a1", token_kind, posture == 3, &h_feats);
        let hub = Auth2bHub::start(health_json.clone()).await;
        let url = &hub.url;

        let s = Arc::new(Store::open_in_memory().unwrap());
        let me_id = Identity::generate(&format!("a1-{posture}")).unwrap();
        let me = me_id.address();
        s.set_meta("identity.address", &me).unwrap();
        s.add_hub(url, "Auth2b").unwrap();
        let events = Arc::new(Events(Mutex::new(Vec::new())));
        let e = if posture == 0 {
            Engine::new(s.clone(), me_id, Profile::default(), events.clone())
        } else {
            Engine::new_with_route_enrollment_for_test(
                s.clone(),
                me_id,
                Profile::default(),
                events.clone(),
                true,
            )
        };
        e.set_device("dev-a1", "Dev A1");
        let (client, stop) = attach_secure_hub(&e, url, A_ID, Some(TOK_A), &h_feats);
        seed_roster(&s, url, &me);
        if posture != 1 {
            assert!(s.pin_route_key(url, A_ID, "1", &pk_a).unwrap());
        }
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();

        // Seed existing ordinary messages: one to collide with oversized protected copy,
        // one to be deleted by ordinary Change::Deleted, and one queued for ordinary DELETE.
        let ord_existing: crate::hub_v2::SyncedMessage = serde_json::from_value(ordinary_msg(
            "m-ord-existing",
            &me,
            "keep me ordinary",
            "2026-12-20T00:00:01.000Z",
        ))
        .unwrap();
        let ord_del: crate::hub_v2::SyncedMessage = serde_json::from_value(ordinary_msg(
            "m-ord-del",
            &me,
            "delete me ordinary",
            "2026-12-20T00:00:02.000Z",
        ))
        .unwrap();
        assert!(s.upsert_synced(url, &me, &ord_existing).unwrap());
        assert!(s.upsert_synced(url, &me, &ord_del).unwrap());
        s.queue_deletes(url, &["m-ord-queued-del".into()], "later")
            .unwrap();

        let prot = signed_copy(A_ID, 21, "m-prot", &me, "protected hello", None);
        let mut poison = signed_copy(
            A_ID,
            21,
            "m-ord-existing",
            &me,
            "oversized collision",
            Some("over"),
        );
        poison["body_bytes"] = json!(LONG_BODY_FETCH_MAX + 1);
        let ord_live = ordinary_msg("m-ord-live", &me, "ordinary live", "2026-12-20T00:00:09.000Z");

        let batch = json!({
            "name": "Auth2b",
            "cursor": "2-0-0000000000000000",
            "more": false,
            "changes": [
                {"type": "message", "message": prot},
                {"type": "message", "message": poison},
                {"type": "message", "message": ord_live},
                {"type": "deleted", "id": "m-prot", "from": THEM},
                {"type": "deleted", "id": "m-unknown-prot", "from": THEM},
                {"type": "deleted", "id": "m-ord-del", "from": THEM}
            ],
            "roster": [
                {"slug": THEM, "kind": "person", "picture_owner": "b".repeat(64)},
                {"slug": me, "kind": "person", "picture_owner": "a".repeat(64)}
            ]
        });
        hub.push("POST", "/api/sync", 200, batch.to_string());
        hub.push("POST", "/api/sync", 200, "null");

        let health: Health = serde_json::from_value(health_json).unwrap();
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
        )
        .await
        .unwrap();

        // Ordinary progress intact.
        assert_eq!(
            s.meta(&cursor_key(url)).unwrap().as_deref(),
            Some("2-0-0000000000000000"),
            "posture {posture}: cursor must advance for ordinary sync"
        );
        assert!(s.message("m-ord-live").unwrap().is_some());
        assert!(s.message("m-ord-del").unwrap().is_none());
        assert!(s.message("m-ord-existing").unwrap().is_some());
        assert_eq!(hub.calls("DELETE", "/api/messages/m-ord-queued-del").len(), 1);

        // Protected admission, global route_retired poisoning, and tombstone/leak fences.
        assert!(s.message("m-prot").unwrap().is_none());
        assert_eq!(table_count(&s, "SELECT count(*) FROM routed_mail"), 0);
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_copies"), 0);
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_file_proofs"), 0);
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_retired"), 0);
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_removed"), 0);
        assert_eq!(
            table_count(&s, "SELECT count(*) FROM route_pending WHERE id='m-prot'"),
            1,
            "posture {posture}: unauthorized Change::Deleted must not delete parked route_pending copy"
        );
        assert_eq!(
            hub.calls("GET", "/api/messages/").len(),
            0,
            "posture {posture}: zero protected GET /routes or /body"
        );
        assert_eq!(
            hub.calls("POST", "/api/unread-membership").len(),
            0,
            "posture {posture}: zero membership scans"
        );
        for req in hub.calls("POST", "/api/sync") {
            let body: Value = serde_json::from_str(&req.body).unwrap();
            assert!(
                body.get("route_updates").is_none(),
                "posture {posture}: zero route_updates sync param"
            );
        }
        let rec_calls = hub.calls("POST", "/api/receipts");
        assert_eq!(rec_calls.len(), 1, "posture {posture}: ordinary delivery receipt only");
        let rec_body: Value = serde_json::from_str(&rec_calls[0].body).unwrap();
        let rec_ids: Vec<&str> = rec_body["receipts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(rec_ids, vec!["m-ord-live"]);
        assert!(
            events
                .0
                .lock()
                .unwrap()
                .iter()
                .all(|ev| !matches!(ev, Event::Incoming { id, .. } if id == "m-prot")),
            "posture {posture}: zero Event::Incoming for unauthorized protected copy"
        );
        assert!(e.next_route_body().is_none());

        // Reachable non-sync boundaries while unauthorized:
        // 1) read_elsewhere rejects untagged pre-start_ms ID colliding with route_pending (P1 #3.3).
        s.set_old_unread(url, THEM, 2, None).unwrap();
        let mut untagged_collide =
            ordinary_msg("m-prot", &me, "untagged", "2026-12-19T00:00:00.000Z");
        untagged_collide["read_at"] = json!("2026-12-20T00:00:00.000Z");
        assert!(e
            .read_elsewhere(
                url,
                &me,
                &serde_json::from_value(untagged_collide).unwrap(),
                None
            )
            .unwrap()
            .is_none());
        // 2) read_unloaded skips protected and route-table IDs while ordinary unloaded still sends.
        let unloaded_page = json!({
            "messages": [
                signed_copy(A_ID, 21, "m-unloaded-prot", &me, "secret", None),
                ordinary_msg("m-prot", &me, "collide pending", "2026-12-19T00:00:00.000Z"),
                ordinary_msg("m-unloaded-ord", &me, "ord", "2026-12-19T00:00:00.000Z")
            ],
            "before": null
        });
        hub.clear_seen();
        s.set_meta(&start_key(url), "1800000000000").unwrap();
        hub.push("GET", "/api/history", 200, unloaded_page.to_string());
        let mut clients = HashMap::new();
        clients.insert(url.clone(), client.clone());
        e.read_unloaded(THEM, &s.unloaded_unread(THEM).unwrap(), &clients)
            .await;
        let unload_recs = hub.calls("POST", "/api/receipts");
        assert_eq!(unload_recs.len(), 1);
        let unload_body: Value = serde_json::from_str(&unload_recs[0].body).unwrap();
        let unload_ids: Vec<&str> = unload_body["receipts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(unload_ids, vec!["m-unloaded-ord"]);

        // 3) take_chat_list fails closed on unauthorized protected newest message
        //    (0 member_preview / preview_scope / custody / Event::Chat).
        events.0.lock().unwrap().clear();
        let list_prot = signed_copy(A_ID, 21, "m-list-prot", &me, "list prot", None);
        let list_resp = json!({
            "conversations": [{"with": THEM, "unread": 1, "last": list_prot}]
        });
        hub.push("GET", "/api/conversations", 200, list_resp.to_string());
        hub.push("GET", "/api/threads", 200, json!({"threads": []}).to_string());
        e.take_chat_list(&client, url, None).await.unwrap();
        assert!(s.message("m-list-prot").unwrap().is_none());
        assert_eq!(
            table_count(
                &s,
                "SELECT count(*) FROM history_marks WHERE member_preview IS NOT NULL OR preview_scope IS NOT NULL"
            ),
            0
        );
        assert!(events
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|ev| !matches!(ev, Event::Chat { .. } | Event::ChatFilled { .. })));
    }

    // Review Assertion (i): unauthorized 422 and r.reset preserve previously admitted
    // `routed_mail` rows/holders in `forget_hub_messages` while still resetting ordinary rows.
    {
        let valid_health = secure_health_json(A_ID, &pk_a, "tok-a1-r", "member", false, &features);
        let hub = Auth2bHub::start(valid_health.clone()).await;
        let url = &hub.url;
        let (e, _, s) = make_route_engine(url);
        let me = e.me().address();
        e.set_device("dev-reset", "Dev Reset");
        let (client, stop) = attach_secure_hub(&e, url, A_ID, Some(TOK_A), &features);
        seed_roster(&s, url, &me);
        assert!(s.pin_route_key(url, A_ID, "1", &pk_a).unwrap());
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();

        // Admit protected "m-custody" while authorized, plus ordinary "m-ord-reset".
        let custody = signed_copy(A_ID, 21, "m-custody", &me, "keep custody", None);
        let ord_reset = ordinary_msg("m-ord-reset", &me, "reset me", "2026-12-20T00:00:01.000Z");
        let batch_auth = json!({
            "name": "Auth2b",
            "cursor": "2-0-0000000000000000",
            "more": false,
            "changes": [
                {"type": "message", "message": custody},
                {"type": "message", "message": ord_reset}
            ],
            "roster": [
                {"slug": THEM, "kind": "person", "picture_owner": "b".repeat(64)},
                {"slug": me, "kind": "person", "picture_owner": "a".repeat(64)}
            ]
        });
        hub.push("POST", "/api/sync", 200, batch_auth.to_string());
        hub.push("POST", "/api/sync", 200, "null");
        let h_ok: Health = serde_json::from_value(valid_health.clone()).unwrap();
        let _ = e
            .sync_session(&client, url, &stop, &Profile::default(), &h_ok)
            .await;
        assert!(s.message("m-custody").unwrap().is_some());
        assert_eq!(s.message_hubs("m-custody").unwrap(), vec![url.clone()]);
        assert!(s.message("m-ord-reset").unwrap().is_some());

        // Now become unauthorized (invite token) and receive r.reset = true, then 422 cursor reset.
        let unauth_health = secure_health_json(A_ID, &pk_a, "tok-a1-inv", "invite", false, &features);
        hub.set_health(unauth_health.clone());
        let h_unauth: Health = serde_json::from_value(unauth_health).unwrap();
        hub.push(
            "POST",
            "/api/sync",
            200,
            json!({
                "name": "Auth2b",
                "cursor": "3-0-0000000000000000",
                "reset": true,
                "more": false,
                "changes": []
            })
            .to_string(),
        );
        hub.push("POST", "/api/sync", 200, "null");
        let _ = e
            .sync_session(&client, url, &stop, &Profile::default(), &h_unauth)
            .await;
        assert!(
            s.message("m-ord-reset").unwrap().is_none(),
            "r.reset must still forget ordinary hub messages"
        );
        assert!(
            s.message("m-custody").unwrap().is_some(),
            "r.reset must preserve previously admitted routed_mail message"
        );
        assert_eq!(s.message_hubs("m-custody").unwrap(), vec![url.clone()]);

        // Re-seed an ordinary row and trigger 422 cursor reset while unauthorized.
        let ord2: crate::hub_v2::SyncedMessage = serde_json::from_value(ordinary_msg(
            "m-ord-422",
            &me,
            "reset on 422",
            "2026-12-20T00:00:02.000Z",
        ))
        .unwrap();
        assert!(s.upsert_synced(url, &me, &ord2).unwrap());
        hub.push("POST", "/api/sync", 422, r#"{"detail":"unknown cursor"}"#);
        hub.push("POST", "/api/sync", 200, "null");
        let _ = e
            .sync_session(&client, url, &stop, &Profile::default(), &h_unauth)
            .await;
        assert!(s.message("m-ord-422").unwrap().is_none());
        assert!(s.message("m-custody").unwrap().is_some());
        assert_eq!(s.message_hubs("m-custody").unwrap(), vec![url.clone()]);
        assert_eq!(table_count(&s, "SELECT count(*) FROM routed_mail"), 1);

        // Review Assertion (iii): `send_deletes_now` 403 hub_token_* trips TokenRequired
        // and clears `rt.read_grant`.
        hub.set_health(valid_health);
        let grant = e
            .try_mint_read_grant(url, &stop, &h_ok)
            .await
            .unwrap()
            .expect("live ReadGrant minted");
        assert!(e.snapshot_read_grant(url).is_some());
        s.queue_deletes(url, &["m-del-403".into()], "later")
            .unwrap();
        hub.push(
            "DELETE",
            "/api/messages/m-del-403",
            403,
            r#"{"code":"hub_token_revoked","detail":"token revoked"}"#,
        );
        e.send_deletes_now(std::slice::from_ref(url)).await;
        assert!(
            e.snapshot_read_grant(url).is_none(),
            "send_deletes_now 403 hub_token_* must clear rt.read_grant"
        );
        assert!(!e.grant_still_valid(&grant).unwrap());
        let st = e
            .hub_statuses()
            .into_iter()
            .find(|h| h.url == *url)
            .unwrap();
        assert_eq!(st.state, HubState::TokenRequired);
        assert_eq!(st.token_error.as_deref(), Some("hub_token_revoked"));
        assert_eq!(s.pending_deletes(url).unwrap(), vec!["m-del-403".to_owned()]);
    }
}

#[tokio::test]
async fn routes_2b_a2_post_wait_revocation_identical_healthz_reprobe_cross_alias_and_401_backoff() {
    let pk_a = pubkey_for_seed(31);
    let features = all_r1_features();
    let health_json = secure_health_json(A_ID, &pk_a, "tok-a2", "member", false, &features);
    let health: Health = serde_json::from_value(health_json.clone()).unwrap();

    // 1) Mid-sync_route_page revocation (replace-and-restore token) + identical-/healthz Reprobe.
    {
        let hub = Auth2bHub::start(health_json.clone()).await;
        let url = &hub.url;
        let (e, events, s) = make_route_engine(url);
        let me = e.me().address();
        e.set_device("dev-a2", "Dev A2");
        let (client, stop) = attach_secure_hub(&e, url, A_ID, Some(TOK_A), &features);
        seed_roster(&s, url, &me);
        assert!(s.pin_route_key(url, A_ID, "1", &pk_a).unwrap());
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();

        // Pre-admit "m-held" so we can assert a revoked sync Change::Deleted cannot remove it.
        let held = signed_copy(A_ID, 31, "m-held", &me, "held message", None);
        assert!(s
            .upsert_synced_authorized_for_test(
                url,
                &me,
                &serde_json::from_value(held).unwrap(),
                0,
                false
            )
            .unwrap());

        let race = signed_copy(A_ID, 31, "m-sync-race", &me, "raced body", None);
        let batch = json!({
            "name": "Auth2b",
            "cursor": "2-0-0000000000000000",
            "more": false,
            "changes": [
                {"type": "message", "message": race},
                {"type": "deleted", "id": "m-held", "from": THEM}
            ],
            "route_updates": {"cursor": "rc-1", "reset": true, "more": false, "changes": []}
        });
        hub.push("POST", "/api/sync", 200, batch.to_string());
        let (entered, release) = hub.arm_barrier("POST", "/api/sync");

        let e_task = e.clone();
        let c_task = client.clone();
        let u_task = url.clone();
        let s_task = stop.clone();
        let h_task = health.clone();
        let handle = tokio::spawn(async move {
            e_task
                .sync_session(&c_task, &u_task, &s_task, &Profile::default(), &h_task)
                .await
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .expect("sync reached server barrier");
        // Rotate token AND immediately restore original token while sync is in flight
        // (via load_hub_tokens so status_wake does not preempt the in-flight sync reply):
        // generation bump + rt.read_grant clear must still invalidate the in-flight grant.
        e.load_hub_tokens(HashMap::from([(url.clone(), TOK_A_ROT.into())]));
        e.load_hub_tokens(HashMap::from([(url.clone(), TOK_A.into())]));
        release.notify_one();

        let end = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(
            matches!(end, SessionEnd::Reprobe(Some(_))),
            "revoked mid-sync session must unconditionally return SessionEnd::Reprobe even on identical /healthz"
        );
        // Also verify set_hub_token replace-and-restore invalidates a live ReadGrant
        // atomically with zero mid-update window.
        let g_rot = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        e.set_hub_token(url, Some(TOK_A_ROT.into())).unwrap();
        e.set_hub_token(url, Some(TOK_A.into())).unwrap();
        assert!(e.snapshot_read_grant(url).is_none());
        assert!(!e.grant_still_valid(&g_rot).unwrap());
        assert!(s.message("m-sync-race").unwrap().is_none());
        assert_eq!(
            table_count(&s, "SELECT count(*) FROM route_pending WHERE id='m-sync-race'"),
            1
        );
        assert!(s.message("m-held").unwrap().is_some());
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_removed"), 0);
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_cursors"), 0);
        assert!(hub.calls("POST", "/api/receipts").is_empty());
        assert!(events
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|ev| !matches!(ev, Event::Incoming { id, .. } if id == "m-sync-race")));
    }

    // 2) Identical-/healthz invalidation on r.typing_only triggers unconditional Reprobe,
    //    and real carrier socket drop/reconnect invalidates a live ReadGrant.
    {
        let hub = Auth2bHub::start(health_json.clone()).await;
        let url = &hub.url;
        let (e, _, s) = make_route_engine(url);
        let me = e.me().address();
        e.set_device("dev-typing", "Dev Typing");
        let (client, stop) = attach_secure_hub(&e, url, A_ID, Some(TOK_A), &features);
        seed_roster(&s, url, &me);
        assert!(s.pin_route_key(url, A_ID, "1", &pk_a).unwrap());
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();

        hub.push(
            "POST",
            "/api/sync",
            200,
            json!({"name": "Auth2b", "cursor": "1-0-0000000000000000", "typing_only": true, "typing": [], "typing_seq": 1}).to_string(),
        );
        let (entered, release) = hub.arm_barrier("POST", "/api/sync");
        let e_task = e.clone();
        let c_task = client.clone();
        let u_task = url.clone();
        let s_task = stop.clone();
        let h_task = health.clone();
        let handle = tokio::spawn(async move {
            e_task
                .sync_session(&c_task, &u_task, &s_task, &Profile::default(), &h_task)
                .await
        });
        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        // Non-kicking token rotate+restore while r.typing_only sync is in flight
        // avoids holding carrier.inner and forces needs_reprobe = true on identical /healthz.
        e.load_hub_tokens(HashMap::from([(url.clone(), TOK_A_ROT.into())]));
        e.load_hub_tokens(HashMap::from([(url.clone(), TOK_A.into())]));
        release.notify_one();

        let end = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(
            matches!(end, SessionEnd::Reprobe(Some(_))),
            "r.typing_only after mid-sync invalidation must return SessionEnd::Reprobe even on identical /healthz"
        );

        // Real carrier socket drop/reconnect invalidates a freshly minted ReadGrant
        // on the same runtime even with unchanged /healthz.
        let g_ws = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        assert!(e.grant_still_valid(&g_ws).unwrap());
        client.carrier.test_reconnect().await;
        assert!(
            !e.grant_still_valid(&g_ws).unwrap(),
            "carrier reconnect must invalidate live ReadGrant via connection binding"
        );
    }

    // 3) Rotated + RE-MINTED grant_seq fence mid-GET /body + mid-DELETE + mid-history_page
    //    + mid-membership_scan + 403 hub_token_revoked from flush_route_reads & membership_scan.
    {
        let hub = Auth2bHub::start(health_json.clone()).await;
        let url = &hub.url;
        let (e, events, s) = make_route_engine(url);
        let me = e.me().address();
        e.set_device("dev-mid", "Dev Mid");
        let (client, stop) = attach_secure_hub(&e, url, A_ID, Some(TOK_A), &features);
        seed_roster(&s, url, &me);
        assert!(s.pin_route_key(url, A_ID, "1", &pk_a).unwrap());
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();

        let full_body = "full verified body content for grant_seq check";
        let preview_msg = signed_copy(A_ID, 31, "m-long-seq", &me, full_body, Some("full "));
        let delivery = crate::store::Delivery {
            at: "t0",
            public_reads: false,
            latch_unread: false,
            notify: true,
            quiet: false,
        };
        assert!(
            !s.upsert_live_synced_at_outcome(
                url,
                &me,
                &serde_json::from_value(preview_msg).unwrap(),
                0,
                delivery
            )
            .unwrap()
            .accepted
        );
        let pending = s.due_copies(url, 0, true).unwrap().pop().unwrap();
        let g1 = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();

        hub.push("GET", "/api/messages/m-long-seq/body", 200, full_body);
        let (entered, release) = hub.arm_barrier("GET", "/api/messages/m-long-seq/body");
        let e_task = e.clone();
        let c_task = client.clone();
        let u_task = url.clone();
        let s_task = stop.clone();
        let g1_task = g1.clone();
        let body_handle = tokio::spawn(async move {
            e_task
                .fetch_route_body(&u_task, c_task, s_task, g1_task, pending)
                .await;
        });
        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        // Rotate token AND re-mint a brand new live grant g2 while g1's GET /body is in flight!
        e.set_hub_token(url, Some(TOK_A_ROT.into())).unwrap();
        let g2 = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(g1.grant_seq, g2.grant_seq);
        release.notify_one();
        body_handle.await.unwrap();
        assert!(
            s.message("m-long-seq").unwrap().is_none(),
            "newer grant_seq g2 must NOT authorize g1's earlier in-flight body reply"
        );
        assert_eq!(
            table_count(&s, "SELECT count(*) FROM route_pending WHERE id='m-long-seq'"),
            1
        );

        // Mid-DELETE revocation leaves pending_deletes retryable.
        let del_msg = signed_copy(A_ID, 31, "m-del-mid", &me, "to delete", None);
        assert!(s
            .upsert_synced_authorized_for_test(
                url,
                &me,
                &serde_json::from_value(del_msg).unwrap(),
                0,
                false
            )
            .unwrap());
        s.forget_message("m-del-mid", &[], "later").unwrap();
        let g_del = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        let (del_in, del_rel) = hub.arm_barrier("DELETE", "/api/messages/m-del-mid");
        let e_d = e.clone();
        let c_d = client.clone();
        let u_d = url.clone();
        let g_d = g_del.clone();
        let del_handle = tokio::spawn(async move {
            e_d.send_queued_deletes(&c_d, &u_d, &["delete".into()], u64::MAX, Some(&g_d))
                .await
        });
        tokio::time::timeout(Duration::from_secs(5), del_in.notified())
            .await
            .unwrap();
        e.set_hub_token(url, Some(TOK_A.into())).unwrap();
        del_rel.notify_one();
        del_handle.await.unwrap().unwrap();
        assert_eq!(
            s.pending_deletes(url).unwrap(),
            vec!["m-del-mid".to_owned()],
            "mid-DELETE revocation must keep pending_deletes retryable"
        );

        // Mid-history_page revocation parks protected copy without custody.
        let hist_msg = signed_copy(A_ID, 31, "m-hist-mid", &me, "hist body", None);
        let _g_hist = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        hub.push(
            "GET",
            "/api/history",
            200,
            json!({"messages": [hist_msg], "before": null}).to_string(),
        );
        let (h_in, h_rel) = hub.arm_barrier("GET", "/api/history");
        let e_h = e.clone();
        let c_h = client.clone();
        let u_h = url.clone();
        let hist_handle = tokio::spawn(async move {
            e_h.history_page(&u_h, &c_h, THEM, 0, &Default::default(), 10)
                .await
        });
        tokio::time::timeout(Duration::from_secs(5), h_in.notified())
            .await
            .unwrap();
        e.set_hub_token(url, Some(TOK_A_ROT.into())).unwrap();
        h_rel.notify_one();
        let step = hist_handle.await.unwrap().unwrap().unwrap();
        assert_eq!(step.added, 0);
        assert!(s.message("m-hist-mid").unwrap().is_none());

        // Mid-flush_route_reads revocation keeps read_sent=0; 403 hub_token_revoked trips TokenRequired.
        let read_msg = signed_copy(A_ID, 31, "m-read-mid", &me, "read body", None);
        assert!(s
            .upsert_synced_authorized_for_test(
                url,
                &me,
                &serde_json::from_value(read_msg).unwrap(),
                0,
                false
            )
            .unwrap());
        s.mark_seen_for_routes(THEM, "now", true).unwrap();
        let g_r1 = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        let (r_in, r_rel) = hub.arm_barrier("POST", "/api/receipts");
        let e_r = e.clone();
        let c_r = client.clone();
        let u_r = url.clone();
        let g_r = g_r1.clone();
        let read_handle = tokio::spawn(async move {
            e_r.flush_route_reads(&c_r, &u_r, true, &g_r).await
        });
        tokio::time::timeout(Duration::from_secs(5), r_in.notified())
            .await
            .unwrap();
        e.set_hub_token(url, Some(TOK_A.into())).unwrap();
        r_rel.notify_one();
        assert!(
            !read_handle.await.unwrap().unwrap(),
            "mid-receipt revocation must refuse finish_route_reads commit"
        );
        assert_eq!(s.owed_route_reads(url, true).unwrap().len(), 1);

        let g_r2 = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        hub.push(
            "POST",
            "/api/receipts",
            403,
            r#"{"code":"hub_token_revoked","detail":"revoked"}"#,
        );
        let err = e
            .flush_route_reads(&client, url, true, &g_r2)
            .await
            .unwrap_err();
        assert!(err.is_hub_token());
        assert!(e.snapshot_read_grant(url).is_none());

        // Restore Connected state, then test mid-membership_scan page 2 revocation AND 403 hub_token_revoked.
        e.set_status_for(url, &stop, |st| st.state = HubState::Connected);
        s.set_old_unread(url, THEM, 2, None).unwrap();
        let page1 = json!({
            "hub_id": A_ID,
            "slug": me,
            "with": THEM,
            "thread": null,
            "thread_ref": null,
            "sync_cursor": "1-0-0000000000000000",
            "mail_seq": "10",
            "retention_epoch": "1",
            "from_owner": "b".repeat(64),
            "to_owner": "a".repeat(64),
            "routed": [{"id": "m-u1", "content_digest": "1".repeat(64)}],
            "legacy_ids": [],
            "after": "next-p2"
        });
        let g_m1 = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        hub.clear_seen();
        events.0.lock().unwrap().clear();
        hub.push("POST", "/api/unread-membership", 200, page1.to_string());
        let (m_in, m_rel) = hub.arm_barrier("POST", "/api/unread-membership");
        let e_m = e.clone();
        let c_m = client.clone();
        let u_m = url.clone();
        let g_m = g_m1.clone();
        let mem_handle = tokio::spawn(async move {
            e_m.refresh_membership(&c_m, &u_m, Some(&g_m)).await
        });
        tokio::time::timeout(Duration::from_secs(5), m_in.notified())
            .await
            .unwrap();
        e.set_hub_token(url, Some(TOK_A_ROT.into())).unwrap();
        m_rel.notify_one();
        mem_handle.await.unwrap().unwrap();
        assert_eq!(
            hub.calls("POST", "/api/unread-membership").len(),
            1,
            "revoked membership_scan must not dispatch page 2"
        );
        assert_eq!(table_count(&s, "SELECT count(*) FROM unread_members"), 0);
        assert!(events
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|ev| !matches!(ev, Event::Chat { .. })));

        // membership_scan 403 hub_token_revoked propagates and clears rt.read_grant.
        s.membership_session(url, true).unwrap();
        let g_m2 = e
            .try_mint_read_grant(url, &stop, &health)
            .await
            .unwrap()
            .unwrap();
        hub.push(
            "POST",
            "/api/unread-membership",
            403,
            r#"{"code":"hub_token_revoked","detail":"revoked"}"#,
        );
        let m_err = e
            .refresh_membership(&client, url, Some(&g_m2))
            .await
            .unwrap_err();
        assert!(m_err.is_hub_token());
        assert!(e.snapshot_read_grant(url).is_none());
    }

    // 4) Cross-alias UUID suspension + set_device A -> B -> A invalidation.
    {
        let hub1 = Auth2bHub::start(health_json.clone()).await;
        let hub2 = Auth2bHub::start(health_json.clone()).await;
        let (e, _, s) = make_route_engine(&hub1.url);
        let me = e.me().address();
        e.set_device("dev-A", "A");
        let (_, stop1) = attach_secure_hub(&e, &hub1.url, A_ID, Some(TOK_A), &features);
        let (_, stop2) = attach_secure_hub(&e, &hub2.url, A_ID, Some(TOK_A), &features);
        for u in [&hub1.url, &hub2.url] {
            seed_roster(&s, u, &me);
            assert!(s.pin_route_key(u, A_ID, "1", &pk_a).unwrap());
        }
        let g1 = e
            .try_mint_read_grant(&hub1.url, &stop1, &health)
            .await
            .unwrap()
            .unwrap();
        let g2 = e
            .try_mint_read_grant(&hub2.url, &stop2, &health)
            .await
            .unwrap()
            .unwrap();
        assert!(e.grant_still_valid(&g1).unwrap() && e.grant_still_valid(&g2).unwrap());

        // Conflicting signing key observed on hub1 suspends A_ID and clears hub2's ReadGrant too!
        let bad_pk = pubkey_for_seed(99);
        let bad_h: Health = serde_json::from_value(secure_health_json(
            A_ID, &bad_pk, "tok-a2", "member", false, &features,
        ))
        .unwrap();
        assert!(e
            .try_mint_read_grant(&hub1.url, &stop1, &bad_h)
            .await
            .unwrap()
            .is_none());
        assert!(e.snapshot_read_grant(&hub1.url).is_none());
        assert!(
            e.snapshot_read_grant(&hub2.url).is_none(),
            "cross-alias UUID suspension must clear sibling alias ReadGrant immediately"
        );
        assert!(!e.grant_still_valid(&g2).unwrap());

        // Re-pin hub1, mint grant with dev-A, flip device A -> B -> A: old grant stays invalid.
        assert!(s.pin_route_key(&hub1.url, A_ID, "1", &pk_a).unwrap());
        let g_dev = e
            .try_mint_read_grant(&hub1.url, &stop1, &health)
            .await
            .unwrap()
            .unwrap();
        e.set_device("dev-B", "B");
        e.set_device("dev-A", "A");
        assert!(e.snapshot_read_grant(&hub1.url).is_none());
        assert!(!e.grant_still_valid(&g_dev).unwrap());
    }

    // 5) Review Assertion (ii): consecutive 401s invalidate ReadGrant and return Err(401)
    //    without infinite SessionEnd::Reprobe spinning; recovered single 401 reprobes cleanly.
    {
        let hub = Auth2bHub::start(health_json.clone()).await;
        let url = &hub.url;
        let (e, _, s) = make_route_engine(url);
        let me = e.me().address();
        e.set_device("dev-401", "Dev 401");
        let (client, stop) = attach_secure_hub(&e, url, A_ID, Some(TOK_A), &features);
        seed_roster(&s, url, &me);
        assert!(s.pin_route_key(url, A_ID, "1", &pk_a).unwrap());
        s.set_meta(&cursor_key(url), "1-0-0000000000000000")
            .unwrap();

        // Consecutive 401 -> register once -> second 401 returns Err(401) for backoff (no spin!).
        hub.push("POST", "/api/sync", 401, r#"{"detail":"signed out"}"#);
        hub.push("POST", "/api/sync", 401, r#"{"detail":"still signed out"}"#);
        let err = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(err.status(), Some(401));
        assert_eq!(hub.calls("POST", "/api/register").len(), 1);
        assert_eq!(hub.calls("POST", "/api/sync").len(), 2);
        assert!(e.snapshot_read_grant(url).is_none());

        // Single 401 followed by recovered 200 sync exits cleanly via SessionEnd::Reprobe.
        hub.clear_seen();
        hub.push("POST", "/api/sync", 401, r#"{"detail":"re-register"}"#);
        hub.push(
            "POST",
            "/api/sync",
            200,
            json!({"name": "Auth2b", "cursor": "2-0-0000000000000000", "more": false, "changes": []})
                .to_string(),
        );
        let end = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(end, SessionEnd::Reprobe(Some(_))));
        assert_eq!(hub.calls("POST", "/api/register").len(), 1);

        // Authorized 422 (had_grant == true) clears sync.cursor.<url>, forgets ordinary rows,
        // preserves routed_mail custody, clears rt.read_grant, and returns SessionEnd::Reprobe(None).
        let custody_422 = signed_copy(A_ID, 31, "m-custody-422", &me, "keep on auth 422", None);
        assert!(s
            .upsert_synced_authorized_for_test(
                url,
                &me,
                &serde_json::from_value(custody_422).unwrap(),
                0,
                false
            )
            .unwrap());
        let ord_422: crate::hub_v2::SyncedMessage = serde_json::from_value(ordinary_msg(
            "m-ord-auth-422",
            &me,
            "forget on auth 422",
            "2026-12-20T00:00:05.000Z",
        ))
        .unwrap();
        assert!(s.upsert_synced(url, &me, &ord_422).unwrap());
        assert_eq!(
            s.meta(&cursor_key(url)).unwrap().as_deref(),
            Some("2-0-0000000000000000")
        );
        hub.push("POST", "/api/sync", 422, r#"{"detail":"unknown cursor"}"#);
        let end_422 = tokio::time::timeout(
            Duration::from_secs(5),
            e.sync_session(&client, url, &stop, &Profile::default(), &health),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            matches!(end_422, SessionEnd::Reprobe(None)),
            "authorized 422 with active ReadGrant must return SessionEnd::Reprobe(None)"
        );
        assert!(s.meta(&cursor_key(url)).unwrap().is_none());
        assert!(e.snapshot_read_grant(url).is_none());
        assert!(s.message("m-ord-auth-422").unwrap().is_none());
        assert!(s.message("m-custody-422").unwrap().is_some());
        assert_eq!(s.message_hubs("m-custody-422").unwrap(), vec![url.clone()]);
    }
}

#[tokio::test]
async fn routes_2b_a3_two_hub_same_id_isolation_and_ordinary_progress_both_orders() {
    let pk_a = pubkey_for_seed(41);
    let pk_b = pubkey_for_seed(42);
    let features = all_r1_features();

    for a_first in [true, false] {
        let h_a_json = secure_health_json(A_ID, &pk_a, "tok-a3-a", "member", false, &features);
        let h_b_json = secure_health_json(B_ID, &pk_b, "tok-a3-b", "member", false, &features);
        let (hub_a, hub_b) =
            Auth2bHub::start_ordered_pair(h_a_json.clone(), h_b_json.clone()).await;
        assert!(
            hub_a.url < hub_b.url,
            "deterministic URL order required so body_routes lists unauthorized hub_a before hub_b"
        );
        let (e, events, s) = make_route_engine(&hub_a.url);
        let me = e.me().address();
        e.set_device("dev-a3", "Dev A3");

        let (client_a, stop_a) = attach_secure_hub(&e, &hub_a.url, A_ID, Some(TOK_A), &features);
        let (client_b, stop_b) = attach_secure_hub(&e, &hub_b.url, B_ID, Some(TOK_B), &features);
        seed_roster(&s, &hub_a.url, &me);
        seed_roster(&s, &hub_b.url, &me);
        assert!(s.pin_route_key(&hub_a.url, A_ID, "1", &pk_a).unwrap());
        assert!(s.pin_route_key(&hub_b.url, B_ID, "1", &pk_b).unwrap());
        s.set_meta(&cursor_key(&hub_a.url), "1-0-0000000000000000")
            .unwrap();
        s.set_meta(&cursor_key(&hub_b.url), "1-0-0000000000000000")
            .unwrap();

        let h_a: Health = serde_json::from_value(h_a_json.clone()).unwrap();
        let h_b: Health = serde_json::from_value(h_b_json.clone()).unwrap();
        let grant_a = e
            .try_mint_read_grant(&hub_a.url, &stop_a, &h_a)
            .await
            .unwrap()
            .unwrap();
        let grant_b = e
            .try_mint_read_grant(&hub_b.url, &stop_b, &h_b)
            .await
            .unwrap()
            .unwrap();

        // Per-hub token revocation on Hub A MUST NOT invalidate Hub B's ReadGrant.
        e.set_hub_token(&hub_a.url, None).unwrap();
        assert!(!e.grant_still_valid(&grant_a).unwrap());
        assert!(
            e.grant_still_valid(&grant_b).unwrap(),
            "revoking Hub A token must preserve Hub B ReadGrant"
        );

        let same_a = signed_copy(A_ID, 41, "m-shared", &me, "shared protected", None);
        let same_b = signed_copy(B_ID, 42, "m-shared", &me, "shared protected", None);
        let ord_a = ordinary_msg("m-ord-a", &me, "ord from A", "2026-12-20T00:00:01.000Z");
        let ord_b = ordinary_msg("m-ord-b", &me, "ord from B", "2026-12-20T00:00:02.000Z");

        let batch_a = json!({
            "name": "Auth2b",
            "cursor": "2-0-0000000000000000",
            "more": false,
            "changes": [
                {"type": "message", "message": same_a},
                {"type": "message", "message": ord_a}
            ]
        });
        let batch_b = json!({
            "name": "Auth2b",
            "cursor": "2-0-0000000000000000",
            "more": false,
            "changes": [
                {"type": "message", "message": same_b},
                {"type": "message", "message": ord_b}
            ]
        });
        // Hub A's /healthz reflects an unauthorized non-member invite posture
        // without suspending its confirmed pin (`door_redacted=false`); sticky
        // `door_redacted=true` pin suspension is verified separately below.
        let unauth_a = secure_health_json(A_ID, &pk_a, "tok-a3-inv", "invite", false, &features);
        hub_a.set_health(unauth_a.clone());
        let h_a_unauth: Health = serde_json::from_value(unauth_a.clone()).unwrap();

        hub_a.push("POST", "/api/sync", 200, batch_a.to_string());
        hub_a.push("POST", "/api/sync", 200, "null");
        hub_b.push("POST", "/api/sync", 200, batch_b.to_string());
        hub_b.push("POST", "/api/sync", 200, "null");

        if a_first {
            let _ = e
                .sync_session(&client_a, &hub_a.url, &stop_a, &Profile::default(), &h_a_unauth)
                .await;
            let _ = e
                .sync_session(&client_b, &hub_b.url, &stop_b, &Profile::default(), &h_b)
                .await;
        } else {
            let _ = e
                .sync_session(&client_b, &hub_b.url, &stop_b, &Profile::default(), &h_b)
                .await;
            let _ = e
                .sync_session(&client_a, &hub_a.url, &stop_a, &Profile::default(), &h_a_unauth)
                .await;
        }

        // Both ordinary messages & cursors progressed; protected "m-shared" held ONLY on Hub B.
        assert_eq!(
            s.meta(&cursor_key(&hub_a.url)).unwrap().as_deref(),
            Some("2-0-0000000000000000")
        );
        assert_eq!(
            s.meta(&cursor_key(&hub_b.url)).unwrap().as_deref(),
            Some("2-0-0000000000000000")
        );
        assert!(s.message("m-ord-a").unwrap().is_some());
        assert!(s.message("m-ord-b").unwrap().is_some());
        assert!(s.message("m-shared").unwrap().is_some());
        assert_eq!(s.message_hubs("m-shared").unwrap(), vec![hub_b.url.clone()]);
        assert_eq!(
            table_count(&s, "SELECT count(*) FROM route_pending WHERE id='m-shared'"),
            1
        );
        let a_recs: Vec<String> = hub_a
            .calls("POST", "/api/receipts")
            .into_iter()
            .flat_map(|r| {
                serde_json::from_str::<Value>(&r.body).unwrap()["receipts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| item["id"].as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(a_recs, vec!["m-ord-a".to_owned()]);
        assert_eq!(
            events
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|ev| matches!(ev, Event::Incoming { id, .. } if id == "m-shared"))
                .count(),
            1
        );

        // Unauthorized Change::Deleted for "m-shared" on Hub A must NOT mutate Hub B's custody
        // or leak ChatFilled / UnreadRemoved events.
        events.0.lock().unwrap().clear();
        hub_a.push(
            "POST",
            "/api/sync",
            200,
            json!({
                "name": "Auth2b",
                "cursor": "3-0-0000000000000000",
                "more": false,
                "changes": [{"type": "deleted", "id": "m-shared", "from": THEM}]
            })
            .to_string(),
        );
        hub_a.push("POST", "/api/sync", 200, "null");
        let _ = e
            .sync_session(&client_a, &hub_a.url, &stop_a, &Profile::default(), &h_a_unauth)
            .await;
        assert!(s.message("m-shared").unwrap().is_some());
        assert_eq!(s.message_hubs("m-shared").unwrap(), vec![hub_b.url.clone()]);
        assert_eq!(table_count(&s, "SELECT count(*) FROM route_removed"), 0);
        assert!(events
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|ev| !matches!(
                ev,
                Event::ChatFilled { .. } | Event::UnreadRemoved { .. }
            )));

        // Pure token revocation / non-member invite posture must keep Hub A's
        // confirmed pin intact ("verified"), while still refusing ReadGrant
        // even after a token is saved against an invite-kind `/healthz`.
        assert_eq!(
            e.route_verification(&hub_a.url).unwrap().status,
            "verified",
            "token revocation without door_redacted must not suspend Hub A's pin"
        );
        e.set_hub_token(&hub_a.url, Some(TOK_A.into())).unwrap();
        assert!(
            e.try_mint_read_grant(&hub_a.url, &stop_a, &h_a_unauth)
                .await
                .unwrap()
                .is_none(),
            "invite-kind /healthz must refuse ReadGrant even when a token is saved"
        );
        assert_eq!(
            e.route_verification(&hub_a.url).unwrap().status,
            "verified",
            "invite-kind refusal without door_redacted must leave Hub A's pin confirmed"
        );

        // Authorized Change::Deleted on Hub A for routed "m-shared" (held only on sibling Hub B,
        // so removed == 0) must return SiblingSurvived: commit route_removed for A_ID, emit
        // Event::ChatFilled for sibling refresh, and preserve Hub A's history_marks.old_unread
        // without emitting Event::UnreadRemoved or Event::Chat.
        s.set_old_unread(&hub_a.url, THEM, 2, None).unwrap();
        hub_a.set_health(h_a_json.clone());
        events.0.lock().unwrap().clear();
        hub_a.push(
            "POST",
            "/api/sync",
            200,
            json!({
                "name": "Auth2b",
                "cursor": "4-0-0000000000000000",
                "more": false,
                "changes": [{"type": "deleted", "id": "m-shared", "from": THEM}]
            })
            .to_string(),
        );
        hub_a.push("POST", "/api/sync", 200, "null");
        let _ = e
            .sync_session(&client_a, &hub_a.url, &stop_a, &Profile::default(), &h_a)
            .await;
        assert!(s.message("m-shared").unwrap().is_some());
        assert_eq!(s.message_hubs("m-shared").unwrap(), vec![hub_b.url.clone()]);
        assert_eq!(
            table_count(
                &s,
                &format!(
                    "SELECT count(*) FROM route_removed WHERE id='m-shared' AND uuid='{A_ID}'"
                )
            ),
            1
        );
        let a_old_unread: i64 = s
            .with_for_test(|c| {
                c.query_row(
                    "SELECT old_unread FROM history_marks WHERE hub=? AND peer=?",
                    rusqlite::params![&hub_a.url, THEM],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(
            a_old_unread, 2,
            "authorized routed delete no-op must not decrement history_marks.old_unread"
        );
        assert!(
            events
                .0
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, Event::ChatFilled { peer } if peer == THEM)),
            "authorized routed delete no-op with surviving sibling must emit Event::ChatFilled"
        );
        assert!(events
            .0
            .lock()
            .unwrap()
            .iter()
            .all(|ev| !matches!(ev, Event::UnreadRemoved { .. } | Event::Chat { .. })));

        // Separate sticky pin-suspension check: observing `door_redacted=true` on
        // Hub A suspends A_ID's pin without affecting Hub B, and restoring a valid
        // member token + healthy `/healthz` alone MUST NOT lift sticky suspension
        // or admit/delete protected copies until explicit reconfirmation.
        let redacted_a =
            secure_health_json(A_ID, &pk_a, "tok-a3-inv", "invite", true, &features);
        hub_a.set_health(redacted_a.clone());
        let h_a_redacted: Health = serde_json::from_value(redacted_a).unwrap();
        assert!(
            e.try_mint_read_grant(&hub_a.url, &stop_a, &h_a_redacted)
                .await
                .unwrap()
                .is_none(),
            "door_redacted=true must refuse ReadGrant"
        );
        assert_eq!(
            e.route_verification(&hub_a.url).unwrap().status,
            "suspended",
            "door_redacted=true must trigger sticky pin suspension on Hub A"
        );
        assert_eq!(
            e.route_verification(&hub_b.url).unwrap().status,
            "verified",
            "Hub A sticky pin suspension must not affect sibling Hub B"
        );
        hub_a.set_health(h_a_json.clone());
        e.set_hub_token(&hub_a.url, Some(TOK_A.into())).unwrap();
        assert!(
            e.try_mint_read_grant(&hub_a.url, &stop_a, &h_a)
                .await
                .unwrap()
                .is_none(),
            "restoring healthy member /healthz and token alone must not lift sticky pin suspension"
        );
        assert_eq!(
            e.route_verification(&hub_a.url).unwrap().status,
            "suspended"
        );
        let susp_prot =
            signed_copy(A_ID, 41, "m-susp-prot", &me, "blocked by sticky suspension", None);
        let susp_ord = ordinary_msg(
            "m-ord-a-susp",
            &me,
            "ord while suspended",
            "2026-12-20T00:00:09.000Z",
        );
        events.0.lock().unwrap().clear();
        hub_a.push(
            "POST",
            "/api/sync",
            200,
            json!({
                "name": "Auth2b",
                "cursor": "5-0-0000000000000000",
                "more": false,
                "changes": [
                    {"type": "message", "message": susp_prot},
                    {"type": "message", "message": susp_ord},
                    {"type": "deleted", "id": "m-susp-prot", "from": THEM}
                ]
            })
            .to_string(),
        );
        hub_a.push("POST", "/api/sync", 200, "null");
        let _ = e
            .sync_session(&client_a, &hub_a.url, &stop_a, &Profile::default(), &h_a)
            .await;
        assert_eq!(
            s.meta(&cursor_key(&hub_a.url)).unwrap().as_deref(),
            Some("5-0-0000000000000000")
        );
        assert!(s.message("m-ord-a-susp").unwrap().is_some());
        assert!(s.message("m-susp-prot").unwrap().is_none());
        assert_eq!(
            table_count(
                &s,
                "SELECT count(*) FROM route_pending WHERE id='m-susp-prot'"
            ),
            1
        );
        assert_eq!(
            table_count(
                &s,
                "SELECT count(*) FROM route_removed WHERE id='m-susp-prot'"
            ),
            0
        );

        // Re-revoke Hub A so it is strictly unauthorized before deterministic body_loop fallback.
        e.set_hub_token(&hub_a.url, None).unwrap();
        hub_a.set_health(unauth_a.clone());

        // P1 #3.4: body_loop deterministically tries lexicographically first unauthorized Hub A,
        // skips it, and falls back to authorized Hub B on a routed pending_bodies row on both hubs.
        let _g_b2 = e
            .try_mint_read_grant(&hub_b.url, &stop_b, &h_b)
            .await
            .unwrap()
            .unwrap();
        s.with_for_test(|c| {
            c.execute(
                "INSERT OR IGNORE INTO message_hubs(id, hub) VALUES('m-shared', ?)",
                [&hub_a.url],
            )?;
            c.execute(
                "INSERT INTO body_fetches(id, done, failures, retry_at) VALUES('m-shared', 0, 0, 0)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            s.body_routes("m-shared").unwrap(),
            vec![hub_a.url.clone(), hub_b.url.clone()],
            "body_routes must order unauthorized hub_a ahead of authorized hub_b"
        );
        hub_a.clear_seen();
        hub_b.clear_seen();
        hub_b.push("GET", "/api/messages/m-shared/body", 200, "full body from B");
        let worker = tokio::spawn(e.clone().body_loop());
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if s.message("m-shared").unwrap().unwrap().body == "full body from B" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        e.stopped.store(true, std::sync::atomic::Ordering::Relaxed);
        e.body_changed.notify_one();
        worker.await.unwrap();
        assert_eq!(
            s.message("m-shared").unwrap().unwrap().body,
            "full body from B"
        );
        assert!(
            hub_a.calls("GET", "/api/messages/").is_empty(),
            "body_loop must skip unauthorized Hub A for routed body fetch"
        );
        assert_eq!(hub_b.calls("GET", "/api/messages/m-shared/body").len(), 1);
    }
}

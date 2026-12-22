//! Focused F1 default-off negative controls and strict secure-member comparison
//! eligibility checks over frozen `9f96375e` (Option B).
//!
//! Scope boundaries (deliberate, do not overclaim):
//! - Production comparison is strictly secure-member-only and stays disabled by
//!   default (`CORE_ROUTE_ENROLLMENT_COMPILED && shell_route_enrollment`, with
//!   `Engine::new` always defaulting `shell_route_enrollment = false` and no
//!   shell/UI enablement).
//! - Secure policy echoed in `/healthz` does not prove transport security.
//! - Zero-effect assertions in N1/N4 are scoped strictly to the tested signed
//!   copy and fresh unpinned fixture (`engine.rs:1980, 2344, 2370-2413, 2451`
//!   still observe keys, admit/remove changes, and permit the unverified flush
//!   branch under eligibility). These controls do not establish pre-pinned 2B
//!   custody fences, server authorization, receipt recording, or positive read.

use super::*;
use crate::engine::engine_enrollment::CORE_ROUTE_ENROLLMENT_COMPILED;
use crate::hub::{Health, COMPARISON_HEALTH_MAX_BYTES};
use crate::store::store_routes_tests::manifest::signed;
use crate::store::Comparison;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{Ed25519KeyPair, KeyPair};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const SYNTH_MEMBER_TOKEN: &str = "f1-synth-member-token-only";

#[derive(Clone)]
enum Framing {
    DeclaredLength,
    Chunked(usize),
}

#[derive(Clone)]
struct CannedReply {
    status: u16,
    reason: &'static str,
    framing: Framing,
    body: Vec<u8>,
}

impl CannedReply {
    fn ok_json(body: Vec<u8>, framing: Framing) -> Self {
        Self {
            status: 200,
            reason: "OK",
            framing,
            body,
        }
    }

    fn status_json(status: u16, reason: &'static str, body: Vec<u8>) -> Self {
        Self {
            status,
            reason,
            framing: Framing::DeclaredLength,
            body,
        }
    }
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    path: String,
    body: String,
    token_header_count: usize,
    token_matched_expected: bool,
}

/// Bounded local HTTP/1.1 responder that checks exactly one expected synthetic
/// `X-Hub-Token` header on each request without ever recording or logging the
/// secret value, and supports exact status codes plus declared or chunked
/// response framing.
struct StrictLocalHub {
    url: String,
    seen: Arc<Mutex<Vec<RecordedRequest>>>,
    health_queue: Arc<Mutex<VecDeque<CannedReply>>>,
    sync_batches: Arc<Mutex<VecDeque<String>>>,
    idle_sync_cursor: Arc<Mutex<String>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for StrictLocalHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl StrictLocalHub {
    async fn start(expected_token: Option<&str>, default_health: CannedReply) -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        const MAX_REQ_HEAD_BYTES: usize = 16 * 1024;
        const MAX_REQ_BODY_BYTES: usize = 64 * 1024;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let expected = expected_token.map(str::to_owned);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let health_queue = Arc::new(Mutex::new(VecDeque::<CannedReply>::new()));
        let sync_batches = Arc::new(Mutex::new(VecDeque::<String>::new()));
        let idle_sync_cursor = Arc::new(Mutex::new("2-0-0000000000000000".to_owned()));

        let s_expected = expected.clone();
        let s_seen = seen.clone();
        let s_hq = health_queue.clone();
        let s_hd = Arc::new(Mutex::new(default_health));
        let s_sync = sync_batches.clone();
        let s_idle = idle_sync_cursor.clone();

        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let expected = s_expected.clone();
                let seen = s_seen.clone();
                let health_queue = s_hq.clone();
                let default_health = s_hd.clone();
                let sync_batches = s_sync.clone();
                let idle_sync_cursor = s_idle.clone();
                tokio::spawn(async move {
                    let read_res = tokio::time::timeout(Duration::from_secs(5), async {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let head_end = loop {
                            let n = stream.read(&mut chunk).await.unwrap_or(0);
                            if n == 0 {
                                return None;
                            }
                            if buf.len().saturating_add(n) > MAX_REQ_HEAD_BYTES + MAX_REQ_BODY_BYTES
                            {
                                return None;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                if pos > MAX_REQ_HEAD_BYTES {
                                    return None;
                                }
                                break pos;
                            }
                            if buf.len() > MAX_REQ_HEAD_BYTES {
                                return None;
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                        let content_len = head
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
                        if content_len > MAX_REQ_BODY_BYTES {
                            return None;
                        }
                        let need = head_end + 4 + content_len;
                        while buf.len() < need {
                            let n = stream.read(&mut chunk).await.unwrap_or(0);
                            if n == 0 {
                                return None;
                            }
                            if buf.len().saturating_add(n) > need + MAX_REQ_BODY_BYTES {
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

                    let mut lines = head.lines();
                    let req_line = lines.next().unwrap_or("");
                    let mut parts = req_line.split(' ');
                    let method = parts.next().unwrap_or("").to_owned();
                    let path = parts
                        .next()
                        .unwrap_or("")
                        .split('?')
                        .next()
                        .unwrap_or("")
                        .to_owned();

                    let mut token_header_count = 0usize;
                    let mut all_matched = true;
                    for line in lines {
                        if let Some((name, val)) = line.split_once(':') {
                            if name.trim().eq_ignore_ascii_case("x-hub-token") {
                                token_header_count += 1;
                                let trimmed = val.trim();
                                match expected.as_deref() {
                                    Some(exp) => {
                                        if trimmed != exp {
                                            all_matched = false;
                                        }
                                    }
                                    None => {
                                        all_matched = false;
                                    }
                                }
                            }
                        }
                    }
                    let token_matched_expected = match expected.as_deref() {
                        Some(_) => token_header_count == 1 && all_matched,
                        None => token_header_count == 0,
                    };

                    seen.lock().unwrap().push(RecordedRequest {
                        method: method.clone(),
                        path: path.clone(),
                        body,
                        token_header_count,
                        token_matched_expected,
                    });

                    let reply = if method == "GET" && path == "/healthz" {
                        health_queue
                            .lock()
                            .unwrap()
                            .pop_front()
                            .unwrap_or_else(|| default_health.lock().unwrap().clone())
                    } else if method == "POST" && path == "/api/receipts" {
                        CannedReply::ok_json(br#"{"recorded":1}"#.to_vec(), Framing::DeclaredLength)
                    } else if method == "POST" && path == "/api/sync" {
                        let next = sync_batches.lock().unwrap().pop_front();
                        match next {
                            Some(b) => {
                                CannedReply::ok_json(b.into_bytes(), Framing::DeclaredLength)
                            }
                            None => {
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                let cur = idle_sync_cursor.lock().unwrap().clone();
                                CannedReply::ok_json(
                                    json!({
                                        "name": "f1-hub",
                                        "cursor": cur,
                                        "changes": [],
                                        "roster": [],
                                        "roster_removed": [],
                                        "more": false
                                    })
                                    .to_string()
                                    .into_bytes(),
                                    Framing::DeclaredLength,
                                )
                            }
                        }
                    } else {
                        CannedReply::status_json(
                            404,
                            "Not Found",
                            br#"{"detail":"not found"}"#.to_vec(),
                        )
                    };

                    match reply.framing {
                        Framing::DeclaredLength if reply.status == 204 => {
                            let hdr = format!(
                                "HTTP/1.1 {} {}\r\nconnection: close\r\n\r\n",
                                reply.status, reply.reason
                            );
                            let _ = stream.write_all(hdr.as_bytes()).await;
                        }
                        Framing::DeclaredLength => {
                            let hdr = format!(
                                "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                                reply.status,
                                reply.reason,
                                reply.body.len()
                            );
                            if stream.write_all(hdr.as_bytes()).await.is_ok() {
                                let _ = stream.write_all(&reply.body).await;
                            }
                        }
                        Framing::Chunked(chunk_size) => {
                            let step = chunk_size.max(1);
                            let hdr = format!(
                                "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n",
                                reply.status, reply.reason
                            );
                            if stream.write_all(hdr.as_bytes()).await.is_ok() {
                                let mut ok = true;
                                for slice in reply.body.chunks(step) {
                                    let prefix = format!("{:x}\r\n", slice.len());
                                    if stream.write_all(prefix.as_bytes()).await.is_err()
                                        || stream.write_all(slice).await.is_err()
                                        || stream.write_all(b"\r\n").await.is_err()
                                    {
                                        ok = false;
                                        break;
                                    }
                                }
                                if ok {
                                    let _ = stream.write_all(b"0\r\n\r\n").await;
                                }
                            }
                        }
                    }
                    let _ = stream.flush().await;
                    let _ = stream.shutdown().await;
                });
            }
        });

        Self {
            url,
            seen,
            health_queue,
            sync_batches,
            idle_sync_cursor,
            task,
        }
    }

    fn push_health(&self, reply: CannedReply) {
        self.health_queue.lock().unwrap().push_back(reply);
    }

    fn clear_health_queue(&self) {
        self.health_queue.lock().unwrap().clear();
    }

    fn calls(&self, method: &str, path_prefix: &str) -> Vec<RecordedRequest> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.method == method && r.path.starts_with(path_prefix))
            .cloned()
            .collect()
    }

    fn healthz_count(&self) -> usize {
        self.calls("GET", "/healthz").len()
    }

    fn assert_all_requests_authenticated(&self) {
        let reqs = self.seen.lock().unwrap();
        for (idx, r) in reqs.iter().enumerate() {
            assert_eq!(
                r.token_header_count, 1,
                "request #{idx} ({} {}) must carry exactly one X-Hub-Token header",
                r.method, r.path
            );
            assert!(
                r.token_matched_expected,
                "request #{idx} ({} {}) X-Hub-Token did not match expected synthetic token",
                r.method, r.path
            );
        }
    }
}

fn signed_copy_with_id(hub: &str, id: &str) -> (Value, String) {
    use orgtree_mailhub_routing::wire::{canonical, sha256, Content, FileDigest};
    let (mut m, _) = signed(hub);
    let pair = Ed25519KeyPair::from_seed_unchecked(&[if hub == A { 11 } else { 12 }; 32]).unwrap();
    let at = "2026-12-20T00:00:00.000Z";
    m["id"] = json!(id);
    m["received_at"] = json!(at);
    let body_sha = sha256(m["body"].as_str().unwrap().as_bytes());
    let files: Vec<FileDigest<'_>> = m["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| FileDigest {
            name: a["name"].as_str().unwrap(),
            bytes: a["bytes"].as_u64().unwrap(),
            sha256: a["sha256"].as_str().unwrap(),
        })
        .collect();
    let digest = Content {
        from_owner: m["route_facts"]["facts"][0]["from_owner"].as_str().unwrap(),
        to_owner: m["route_facts"]["facts"][0]["to_owner"].as_str().unwrap(),
        conversation: m["conversation"].as_str().unwrap(),
        id,
        kind: m.get("kind").and_then(Value::as_str),
        sent_at: m["sent_at"].as_str().unwrap(),
        thread_id: m.get("thread_id").and_then(Value::as_str),
        reply_to: m.get("reply_to").and_then(Value::as_str),
        meta: m.get("meta").unwrap_or(&Value::Null),
        body_sha256: &body_sha,
        files: &files,
    }
    .digest()
    .unwrap();
    m["content_digest"] = json!(digest);
    let f = &mut m["route_facts"]["facts"][0];
    f["id"] = json!(id);
    f["content_digest"] = json!(digest);
    f["accepted_at"] = json!(at);
    let input = json!([
        "mailhub/fact/v1",
        f["hub_id"],
        f["name"],
        f["id"],
        f["from_owner"],
        f["to_owner"],
        f["content_digest"],
        at,
        "1"
    ]);
    f["signature"] = json!(URL_SAFE_NO_PAD.encode(pair.sign(&canonical(&input).unwrap()).as_ref()));
    (m, URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()))
}

fn rotated_v2_entry_for_a(uuid: &str) -> (Value, String) {
    use orgtree_mailhub_routing::wire::canonical;
    let pair_v1 = Ed25519KeyPair::from_seed_unchecked(&[11; 32]).unwrap();
    let pair_v2 = Ed25519KeyPair::from_seed_unchecked(&[13; 32]).unwrap();
    let pk_v2 = URL_SAFE_NO_PAD.encode(pair_v2.public_key().as_ref());
    let rot_input = json!(["mailhub/rotation/v1", uuid, "1", "2", pk_v2]);
    let endorsement =
        URL_SAFE_NO_PAD.encode(pair_v1.sign(&canonical(&rot_input).unwrap()).as_ref());
    (
        json!({
            "version": "2",
            "public_key": pk_v2,
            "previous": "1",
            "endorsement": endorsement,
        }),
        pk_v2,
    )
}

fn expected_fingerprint(pk_b64: &str) -> String {
    let raw = URL_SAFE_NO_PAD.decode(pk_b64).unwrap();
    let digest = Sha256::digest(&raw);
    format!("ed25519-sha256:{digest:x}")
}

fn secure_r1_health(uuid: &str, pk: &str, token_id: &str, features: &[&str]) -> Value {
    let key = json!({"version": "1", "public_key": pk});
    json!({
        "ok": true,
        "name": "f1-hub",
        "secure": true,
        "hub_id": uuid,
        "features": features,
        "route_key": key,
        "route_keys": [key],
        "token": {
            "valid": true,
            "kind": "member",
            "id": token_id,
            "label": "Fixture Device"
        }
    })
}

fn pad_json_to_bytes(value: &Value, target_bytes: usize) -> Vec<u8> {
    let mut s = value.to_string();
    assert!(s.ends_with('}'));
    assert!(
        s.len() <= target_bytes,
        "base JSON length {} exceeds target {}",
        s.len(),
        target_bytes
    );
    let pad = target_bytes - s.len();
    s.pop();
    s.push_str(&" ".repeat(pad));
    s.push('}');
    let bytes = s.into_bytes();
    assert_eq!(bytes.len(), target_bytes);
    bytes
}

fn seed_matching_roster(s: &Store, url: &str, me: &str) {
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

fn ordinary_sync_change(id: &str, to: &str, body: &str) -> Value {
    json!({
        "type": "message",
        "message": {
            "id": id,
            "from": THEM,
            "to": to,
            "body": body,
            "received_at": "2026-12-20T00:00:05.000Z",
            "attachments": []
        }
    })
}

fn attach_secure_hub(
    e: &Arc<Engine>,
    url: &str,
    uuid: &str,
    secure: bool,
    features: &[&str],
    token: Option<&str>,
) {
    e.store.add_hub(url, "t0").unwrap();
    e.store.set_hub_feeds(url, Some(uuid), false, None).unwrap();
    attach_hub(e, url, "f1-hub", HubState::Connected, features);
    {
        let mut hubs = e.hubs.lock().unwrap();
        let rt = hubs.get_mut(url).unwrap();
        rt.client = rt.client.clone().bind_stop(rt.stop.clone());
        rt.status.hub_id = Some(uuid.into());
        rt.status.secure = secure;
    }
    if let Some(tok) = token {
        e.set_hub_token(url, Some(tok.to_owned())).unwrap();
    }
}

fn assert_no_pin_tables_or_verified_meta(db: &Path, label: &str) {
    let ro = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for table in [
        "route_endpoints",
        "route_trust",
        "route_keys",
        "route_cursors",
    ] {
        let count: i64 = ro
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "{label}: expected 0 rows in {table}");
    }
    let verified_meta: i64 = ro
        .query_row(
            "SELECT count(*) FROM meta WHERE key LIKE 'route.verified.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        verified_meta, 0,
        "{label}: expected 0 route.verified.* metadata rows"
    );
}

fn assert_no_custody_rows(db: &Path, label: &str) {
    let ro = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for table in ["routed_mail", "route_copies"] {
        let count: i64 = ro
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "{label}: expected 0 rows in {table}");
    }
}

fn pending_ids_in_db(db: &Path, hub_url: &str) -> Vec<String> {
    let ro = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut st = ro
        .prepare("SELECT id FROM route_pending WHERE hub=? ORDER BY id")
        .unwrap();
    st.query_map([hub_url], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap()
}

async fn run_live_sync_with_signed_and_ordinary(
    e: &Arc<Engine>,
    s: &Arc<Store>,
    hub: &StrictLocalHub,
    health: &Health,
    signed_copy: Value,
    ordinary_id: &str,
    initial_cursor: &str,
    next_cursor: &str,
) {
    let url = &hub.url;
    let me = e.me().address();
    let stop = CancelFlag::default();
    let client = e.hub_client(url).unwrap().bind_stop(stop.clone());
    client.note_health(health).await;
    s.set_meta(&cursor_key(url), initial_cursor).unwrap();
    *hub.idle_sync_cursor.lock().unwrap() = next_cursor.to_owned();
    let prior_receipts = hub.calls("POST", "/api/receipts").len();

    hub.sync_batches.lock().unwrap().push_back(
        json!({
            "name": "f1-hub",
            "cursor": next_cursor,
            "changes": [
                {"type": "message", "message": signed_copy},
                ordinary_sync_change(ordinary_id, &me, "hello ordinary")
            ],
            "more": false
        })
        .to_string(),
    );

    let e_run = e.clone();
    let c_run = client.clone();
    let u_run = url.clone();
    let stop_run = stop.clone();
    let h_run = health.clone();
    let handle = tokio::spawn(async move {
        e_run
            .sync_session(&c_run, &u_run, &stop_run, &Profile::default(), &h_run)
            .await
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let cursor_committed = s.meta(&cursor_key(url)).unwrap().as_deref() == Some(next_cursor);
        let receipt_sent = hub.calls("POST", "/api/receipts").len() > prior_receipts;
        if cursor_committed && receipt_sent && s.message(ordinary_id).unwrap().is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for ordinary receipt and committed cursor"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    stop.cancel();
    let res = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("sync_session must join promptly after cancel")
        .expect("sync_session task must not panic");
    assert!(
        matches!(res, Ok(SessionEnd::Stopped) | Err(Error::FilePaused)),
        "expected clean cancellation result from sync_session, got: {res:?}"
    );
}

#[tokio::test]
async fn routes_f1_n1_default_off_engine_on_secure_r1_hub_keeps_inactive_parks_signed_copy_and_preserves_ordinary_sync(
) {
    assert!(CORE_ROUTE_ENROLLMENT_COMPILED);

    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("f1-n1.sqlite");
    let s = Arc::new(Store::open(&db).unwrap());
    let me_id = Identity::generate("f1-n1").unwrap();
    let me = me_id.address();
    s.set_meta("identity.address", &me).unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));

    let (mut signed_copy, pk) = signed_copy_with_id(A, "m-signed-f1-n1");
    signed_copy["to"] = json!(me);
    let r1_features = [
        "sync",
        "delete",
        RETAINED_COPY_READS_V1,
        "unread_membership_v1",
    ];
    let h_val = secure_r1_health(A_ID, &pk, "tok-f1-n1", &r1_features);
    let health: Health = serde_json::from_value(h_val.clone()).unwrap();
    let hub = StrictLocalHub::start(
        Some(SYNTH_MEMBER_TOKEN),
        CannedReply::ok_json(h_val.to_string().into_bytes(), Framing::DeclaredLength),
    )
    .await;
    let url = &hub.url;

    // Plain `Engine::new` remains shell-off AND strict even under `cfg(test)`.
    let e = Engine::new_with_route_enrollment_for_test(s.clone(), me_id, Profile::default(), events.clone(), false);
    assert!(!e.route_enrollment_eligible());
    e.set_device("f1-n1-dev", "fixture");
    attach_secure_hub(&e, url, A_ID, true, &r1_features, Some(SYNTH_MEMBER_TOKEN));
    seed_matching_roster(&s, url, &me);

    assert_no_pin_tables_or_verified_meta(&db, "F1-N1 before");
    assert_no_custody_rows(&db, "F1-N1 before");
    assert!(pending_ids_in_db(&db, url).is_empty());

    // Default-off IPC checks: status is `inactive`, comparison IPCs return
    // `Err(Error::Cancelled)`, `cancel_comparison` returns unit `()`, 0 GETs.
    let v = e.route_verification(url).unwrap();
    assert_eq!(v.status, "inactive");
    assert!(v.confirmed_ms.is_none());
    assert!(matches!(e.begin_comparison(url), Err(Error::Cancelled)));
    assert!(matches!(
        e.comparison_choices("no-attempt").await,
        Err(Error::Cancelled)
    ));
    let dummy_choice = Comparison {
        hub_id: A_ID.into(),
        version: "1".into(),
        role: "current".into(),
        fingerprint: expected_fingerprint(&pk),
    };
    assert!(matches!(
        e.confirm_comparison("no-attempt", dummy_choice).await,
        Err(Error::Cancelled)
    ));
    let (): () = e.cancel_comparison("no-attempt");
    assert_eq!(hub.healthz_count(), 0);

    // Run live sync with matching owner roster, exact signed copy, and unrelated
    // ordinary message. `sync_session` observes the hub's keys passively and
    // latches `route.keys_required.<url>`, parking the unpinned signed copy.
    run_live_sync_with_signed_and_ordinary(
        &e,
        &s,
        &hub,
        &health,
        signed_copy,
        "m-ord-f1-n1",
        "1-0-0000000000000000",
        "2-0-0000000000000000",
    )
    .await;

    assert_eq!(
        s.meta(&format!("route.keys_required.{url}"))
            .unwrap()
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        pending_ids_in_db(&db, url),
        vec!["m-signed-f1-n1".to_owned()]
    );
    assert!(s.message("m-signed-f1-n1").unwrap().is_none());
    assert!(s.route_evidence("m-signed-f1-n1").unwrap().is_empty());
    assert!(s.owed_deliveries(url).unwrap().is_empty());
    assert!(s.owed_route_reads(url, true).unwrap().is_empty());
    assert_no_pin_tables_or_verified_meta(&db, "F1-N1 after");
    assert_no_custody_rows(&db, "F1-N1 after");

    // Ordinary message delivered, notified once, receipted once, cursor advanced.
    assert!(s.message("m-ord-f1-n1").unwrap().is_some());
    assert_eq!(
        s.meta(&cursor_key(url)).unwrap().as_deref(),
        Some("2-0-0000000000000000")
    );
    {
        let evs = events.0.lock().unwrap();
        assert_eq!(
            evs.iter()
                .filter(|ev| matches!(ev, Event::Incoming { id, .. } if id == "m-signed-f1-n1"))
                .count(),
            0
        );
        assert_eq!(
            evs.iter()
                .filter(|ev| matches!(ev, Event::Incoming { id, .. } if id == "m-ord-f1-n1"))
                .count(),
            1
        );
    }

    let receipts = hub.calls("POST", "/api/receipts");
    assert_eq!(receipts.len(), 1);
    let rec_body: Value = serde_json::from_str(&receipts[0].body).unwrap();
    let rec_ids: Vec<&str> = rec_body["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(rec_ids, vec!["m-ord-f1-n1"]);

    for req in hub.calls("POST", "/api/sync") {
        let body: Value = serde_json::from_str(&req.body).unwrap();
        assert!(body.get("route_updates").is_none());
    }
    assert_eq!(hub.healthz_count(), 0);
    assert!(hub.calls("GET", "/api/messages/").is_empty());
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());
    assert!(hub.calls("DELETE", "/api/messages/").is_empty());

    // Direct retry/flush helpers remain inert on default-off Engine::new.
    let client = e.hub_client(url).unwrap();
    let forged_grant = engine_enrollment::ReadGrant {
        grant_seq: 999,
        url: url.to_owned(),
        hub_id: A_ID.to_owned(),
        account: me.clone(),
        device: "f1-n1-dev".to_owned(),
        binding: (0, 0),
        stop: CancelFlag::default(),
        secure: true,
        member_token_id: Some("tok-f1-n1".to_owned()),
        features: engine_enrollment::ReadGrantFeatures {
            unread_membership: true,
            private_read: true,
            delete: true,
        },
    };
    assert!(!e.retry_inline_copies(url, &forged_grant).unwrap());
    assert!(e.next_route_body().is_none());
    assert!(!e
        .flush_route_reads(&client, url, true, &forged_grant)
        .await
        .unwrap());
    e.refresh_membership(&client, url, None).await.unwrap();
    e.refresh_membership(&client, url, Some(&forged_grant))
        .await
        .unwrap();
    assert_eq!(hub.calls("POST", "/api/receipts").len(), 1);
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());
    hub.assert_all_requests_authenticated();
}

#[tokio::test]
async fn routes_f1_n2_bounded_comparison_health_cap_declared_and_chunked_before_parse_both_stages()
{
    assert_eq!(COMPARISON_HEALTH_MAX_BYTES, 65_536);

    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("f1-n2.sqlite");
    let s = Arc::new(Store::open(&db).unwrap());
    let me_id = Identity::generate("f1-n2").unwrap();
    let me = me_id.address();
    s.set_meta("identity.address", &me).unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));

    let (_, pk) = signed(A);
    let r1_features = ["sync", RETAINED_COPY_READS_V1];
    let valid_v1 = secure_r1_health(A_ID, &pk, "tok-f1-n2", &r1_features);
    let valid_v1_other_id = secure_r1_health(A_ID, &pk, "tok-f1-n2-changed", &r1_features);

    let exact_limit_bytes = pad_json_to_bytes(&valid_v1, COMPARISON_HEALTH_MAX_BYTES);
    let exact_limit_other_id_bytes =
        pad_json_to_bytes(&valid_v1_other_id, COMPARISON_HEALTH_MAX_BYTES);
    let over_limit_by_one_bytes = pad_json_to_bytes(&valid_v1, COMPARISON_HEALTH_MAX_BYTES + 1);
    let larger_valid_history_bytes = pad_json_to_bytes(&valid_v1, 70_000);

    let hub = StrictLocalHub::start(
        Some(SYNTH_MEMBER_TOKEN),
        CannedReply::ok_json(valid_v1.to_string().into_bytes(), Framing::DeclaredLength),
    )
    .await;
    let url = &hub.url;

    // Part A: Direct `HubClient::comparison_health()` bounded-reader error +
    // parser-entry witness on declared and chunked 65,536 / 65,537 / 70,000 B.
    let parse_entries = Arc::new(AtomicUsize::new(0));
    let standalone = HubClient::new(HubAddress::parse(url).unwrap())
        .with_access_token(Some(SYNTH_MEMBER_TOKEN.to_owned()));
    standalone.set_comparison_parse_counter(Some(parse_entries.clone()));

    for framing in [Framing::DeclaredLength, Framing::Chunked(16_384)] {
        for (label, bytes) in [
            ("65537_by_one", &over_limit_by_one_bytes),
            ("70000_below_256k_server_cap", &larger_valid_history_bytes),
        ] {
            parse_entries.store(0, Ordering::SeqCst);
            let gets_before = hub.healthz_count();
            hub.push_health(CannedReply::ok_json(bytes.clone(), framing.clone()));
            let err = standalone.comparison_health().await.unwrap_err();
            assert!(
                matches!(err, Error::BodyTooLarge(n) if n == COMPARISON_HEALTH_MAX_BYTES as u64),
                "{label}: expected Error::BodyTooLarge(65536), got {err:?}"
            );
            assert_eq!(
                parse_entries.load(Ordering::SeqCst),
                0,
                "{label}: parser must never be entered on overflow"
            );
            assert_eq!(hub.healthz_count(), gets_before + 1);
        }

        // Exact 65,536-byte body enters parser once and decodes cleanly.
        parse_entries.store(0, Ordering::SeqCst);
        let gets_before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            exact_limit_bytes.clone(),
            framing.clone(),
        ));
        let h = standalone.comparison_health().await.unwrap();
        assert_eq!(parse_entries.load(Ordering::SeqCst), 1);
        assert_eq!(hub.healthz_count(), gets_before + 1);
        assert!(h.secure);
        assert_eq!(
            h.token.as_ref().and_then(|t| t.id.as_deref()),
            Some("tok-f1-n2")
        );
    }

    // Ordinary `healthz()` remains separate and accepts normal & > 64 KiB bodies.
    parse_entries.store(0, Ordering::SeqCst);
    hub.push_health(CannedReply::ok_json(
        larger_valid_history_bytes.clone(),
        Framing::DeclaredLength,
    ));
    let ord = standalone.healthz().await.unwrap();
    assert!(ord.ok && ord.secure);
    assert_eq!(parse_entries.load(Ordering::SeqCst), 0);

    // Part B: Full strict two-stage `Engine` comparison with per-client
    // parser-entry witness at BOTH Probe 1 and Probe 2 (declared and chunked),
    // never committing a pin.
    let e = Engine::new_with_route_enrollment_for_test(
        s.clone(),
        me_id,
        Profile::default(),
        events,
        true,
    );
    e.set_device("f1-n2-dev", "fixture");
    attach_secure_hub(&e, url, A_ID, true, &r1_features, Some(SYNTH_MEMBER_TOKEN));
    let h_parsed: Health = serde_json::from_value(valid_v1.clone()).unwrap();
    assert!(!s.observe_route_keys(url, &h_parsed).unwrap());
    e.hub_client(url)
        .unwrap()
        .set_comparison_parse_counter(Some(parse_entries.clone()));

    assert_no_pin_tables_or_verified_meta(&db, "F1-N2 before engine probes");

    for framing in [Framing::DeclaredLength, Framing::Chunked(16_384)] {
        // 1. Probe 1 rejects 65,537 B and 70,000 B BEFORE parse (no retry/fallback).
        for bytes in [&over_limit_by_one_bytes, &larger_valid_history_bytes] {
            hub.clear_health_queue();
            parse_entries.store(0, Ordering::SeqCst);
            let gets_before = hub.healthz_count();
            hub.push_health(CannedReply::ok_json(bytes.clone(), framing.clone()));
            let t = e.begin_comparison(url).unwrap();
            assert!(e.comparison_choices(&t).await.is_err());
            assert_eq!(parse_entries.load(Ordering::SeqCst), 0);
            assert_eq!(hub.healthz_count(), gets_before + 1);
            // Cancelled on error: replay makes 0 additional GETs.
            assert!(e.comparison_choices(&t).await.is_err());
            assert_eq!(hub.healthz_count(), gets_before + 1);
            assert_eq!(e.route_verification(url).unwrap().status, "unverified");
            assert_no_pin_tables_or_verified_meta(&db, "F1-N2 probe 1 overflow");
        }

        // 2. Probe 1 accepts exact 65,536 B without committing a pin.
        hub.clear_health_queue();
        parse_entries.store(0, Ordering::SeqCst);
        let gets_before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            exact_limit_bytes.clone(),
            framing.clone(),
        ));
        let t = e.begin_comparison(url).unwrap();
        let choices = e.comparison_choices(&t).await.unwrap();
        assert_eq!(parse_entries.load(Ordering::SeqCst), 1);
        assert_eq!(hub.healthz_count(), gets_before + 1);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].fingerprint, expected_fingerprint(&pk));
        e.cancel_comparison(&t);
        assert_no_pin_tables_or_verified_meta(&db, "F1-N2 probe 1 exact 65536");

        // 3. Probe 2 rejects 65,537 B BEFORE parse (parse counter stays 1).
        hub.clear_health_queue();
        parse_entries.store(0, Ordering::SeqCst);
        let gets_before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            valid_v1.to_string().into_bytes(),
            Framing::DeclaredLength,
        ));
        hub.push_health(CannedReply::ok_json(
            over_limit_by_one_bytes.clone(),
            framing.clone(),
        ));
        let t = e.begin_comparison(url).unwrap();
        let c1 = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        assert_eq!(parse_entries.load(Ordering::SeqCst), 1);
        assert_eq!(hub.healthz_count(), gets_before + 1);
        assert!(e.confirm_comparison(&t, c1.clone()).await.is_err());
        assert_eq!(
            parse_entries.load(Ordering::SeqCst),
            1,
            "Probe 2 overflow must be refused before entering parse_unique"
        );
        assert_eq!(hub.healthz_count(), gets_before + 2);
        // No replay after failed Probe 2.
        assert!(e.confirm_comparison(&t, c1).await.is_err());
        assert_eq!(hub.healthz_count(), gets_before + 2);
        assert_no_pin_tables_or_verified_meta(&db, "F1-N2 probe 2 overflow");

        // 4. Probe 2 accepts exact 65,536 B through bounded reader & parser
        //    (`parse_entries == 2`) without committing a pin (rejected after
        //    decode on changed `token.id`).
        hub.clear_health_queue();
        parse_entries.store(0, Ordering::SeqCst);
        let gets_before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            exact_limit_bytes.clone(),
            framing.clone(),
        ));
        hub.push_health(CannedReply::ok_json(
            exact_limit_other_id_bytes.clone(),
            framing.clone(),
        ));
        let t = e.begin_comparison(url).unwrap();
        let c1 = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        assert_eq!(parse_entries.load(Ordering::SeqCst), 1);
        assert!(e.confirm_comparison(&t, c1.clone()).await.is_err());
        assert_eq!(
            parse_entries.load(Ordering::SeqCst),
            2,
            "exact 65,536 B Probe 2 must pass bounded reader into parse_unique"
        );
        assert_eq!(hub.healthz_count(), gets_before + 2);
        assert!(e.confirm_comparison(&t, c1).await.is_err());
        assert_eq!(hub.healthz_count(), gets_before + 2);
        assert_no_pin_tables_or_verified_meta(&db, "F1-N2 probe 2 exact 65536");
    }

    hub.assert_all_requests_authenticated();
}

#[tokio::test]
async fn routes_f1_n3_strict_secure_member_rejects_open_nonmember_invalid_id_non200_utf8_and_missing_r1_both_probes(
) {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("f1-n3.sqlite");
    let s = Arc::new(Store::open(&db).unwrap());
    let me_id = Identity::generate("f1-n3").unwrap();
    let me = me_id.address();
    s.set_meta("identity.address", &me).unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));

    let (_, pk) = signed(A);
    let r1_features = ["sync", RETAINED_COPY_READS_V1];
    let good_val = secure_r1_health(A_ID, &pk, "tok-f1-n3", &r1_features);
    let good_health: Health = serde_json::from_value(good_val.clone()).unwrap();

    // A. Open-mode hub rejected on strict opt-in Engine with 0 GETs and status `unavailable`.
    {
        let mut open_val = good_val.clone();
        open_val["secure"] = json!(false);
        open_val.as_object_mut().unwrap().remove("token");
        let open_hub = StrictLocalHub::start(
            None,
            CannedReply::ok_json(open_val.to_string().into_bytes(), Framing::DeclaredLength),
        )
        .await;
        let (e_open, _, s_open) = make_route_engine(&open_hub.url);
        e_open.set_device("f1-n3-open", "fixture");
        attach_secure_hub(&e_open, &open_hub.url, A_ID, false, &r1_features, None);
        let open_parsed: Health = serde_json::from_value(open_val).unwrap();
        assert!(!s_open
            .observe_route_keys(&open_hub.url, &open_parsed)
            .unwrap());

        assert_eq!(
            e_open.route_verification(&open_hub.url).unwrap().status,
            "unavailable"
        );
        assert!(e_open.begin_comparison(&open_hub.url).is_err());
        assert_eq!(open_hub.healthz_count(), 0);

        // Strict `PinState::offer` and tokenless `HubClient::comparison_health` also reject.
        let pin_state = s_open
            .enrollment_state(&open_hub.url, &e_open.me().address())
            .unwrap()
            .unwrap();
        assert!(pin_state.offer(&open_parsed, false).is_none());
        let tokenless = HubClient::new(HubAddress::parse(&open_hub.url).unwrap());
        assert!(tokenless.comparison_health().await.is_err());
        assert_eq!(open_hub.healthz_count(), 0);
    }

    // B. Strict secure hub: missing saved token at start -> 0 GETs;
    //    removing saved token after Probe 1 -> invalidated at `engine.rs:638`
    //    before Probe 2 (1 GET total, 0 Probe-2 GETs, no replay).
    let hub = StrictLocalHub::start(
        Some(SYNTH_MEMBER_TOKEN),
        CannedReply::ok_json(good_val.to_string().into_bytes(), Framing::DeclaredLength),
    )
    .await;
    let url = &hub.url;
    let e = Engine::new_with_route_enrollment_for_test(
        s.clone(),
        me_id,
        Profile::default(),
        events,
        true,
    );
    e.set_device("f1-n3-dev", "fixture");
    attach_secure_hub(&e, url, A_ID, true, &r1_features, None);
    assert!(!s.observe_route_keys(url, &good_health).unwrap());

    assert!(
        e.begin_comparison(url).is_err(),
        "missing saved credential at start must fail before any GET"
    );
    assert_eq!(hub.healthz_count(), 0);

    // Save synthetic member token -> Probe 1 succeeds (1 GET), then clear token ->
    // `set_hub_token(None)` invalidates attempt before Probe 2 (still 1 GET total).
    e.set_hub_token(url, Some(SYNTH_MEMBER_TOKEN.to_owned()))
        .unwrap();
    let t = e.begin_comparison(url).unwrap();
    let c1 = e.comparison_choices(&t).await.unwrap().pop().unwrap();
    assert_eq!(hub.healthz_count(), 1);
    assert_no_pin_tables_or_verified_meta(&db, "F1-N3 after probe 1");

    e.set_hub_token(url, None).unwrap();
    assert!(e.confirm_comparison(&t, c1.clone()).await.is_err());
    assert_eq!(
        hub.healthz_count(),
        1,
        "token removal after Probe 1 must invalidate before sending Probe 2"
    );
    assert!(e.confirm_comparison(&t, c1).await.is_err());
    assert_eq!(hub.healthz_count(), 1);
    assert_no_pin_tables_or_verified_meta(&db, "F1-N3 after token removal");

    // Restore saved member token for strict two-probe negative cases.
    e.set_hub_token(url, Some(SYNTH_MEMBER_TOKEN.to_owned()))
        .unwrap();

    // C. Build every strict Probe-1 and Probe-2 negative response (keeping
    //    all other fields valid so each fails for its exact tested reason, and
    //    keeping plausible `label` values to verify `label` is never authority).
    let mut bad_cases: Vec<(&str, CannedReply)> = Vec::new();

    // Non-200 2xx status codes (`is_success()` true, exact 200 false).
    bad_cases.push((
        "status_201_created",
        CannedReply::status_json(201, "Created", good_val.to_string().into_bytes()),
    ));
    bad_cases.push((
        "status_204_no_content",
        CannedReply::status_json(204, "No Content", Vec::new()),
    ));

    // Explicit `secure: false` and omitted `secure`.
    {
        let mut v = good_val.clone();
        v["secure"] = json!(false);
        bad_cases.push((
            "explicit_secure_false",
            CannedReply::ok_json(v.to_string().into_bytes(), Framing::DeclaredLength),
        ));
    }
    {
        let mut v = good_val.clone();
        v.as_object_mut().unwrap().remove("secure");
        bad_cases.push((
            "omitted_secure",
            CannedReply::ok_json(v.to_string().into_bytes(), Framing::DeclaredLength),
        ));
    }

    // Missing `retained_copy_reads_v1` even when old write features are present.
    {
        let v = secure_r1_health(
            A_ID,
            &pk,
            "tok-f1-n3",
            &[
                "sync",
                "route_facts_v1",
                "message_copies_v1",
                "device_routes_v1",
                "unread_membership_v1",
            ],
        );
        bad_cases.push((
            "missing_r1_feature",
            CannedReply::ok_json(v.to_string().into_bytes(), Framing::DeclaredLength),
        ));
    }

    // `door_redacted: true`.
    {
        let mut v = good_val.clone();
        v["door_redacted"] = json!(true);
        bad_cases.push((
            "door_redacted_true",
            CannedReply::ok_json(v.to_string().into_bytes(), Framing::DeclaredLength),
        ));
    }

    // Duplicate JSON key on secure hub.
    {
        let dup = format!(
            r#"{{"ok":true,"name":"f1-hub","secure":true,"hub_id":"{A_ID}","features":["sync","{RETAINED_COPY_READS_V1}"],"route_key":{{"version":"1","public_key":"{pk}"}},"route_keys":[{{"version":"1","public_key":"{pk}"}}],"token":{{"valid":true,"kind":"member","id":"tok-f1-n3","id":"tok-f1-n3-dup","label":"Fixture Device"}}}}"#
        );
        bad_cases.push((
            "duplicate_token_id_key",
            CannedReply::ok_json(dup.into_bytes(), Framing::DeclaredLength),
        ));
    }

    // Invalid UTF-8 bytes exercised on BOTH Probe 1 and Probe 2.
    {
        let mut bad_utf8 = b"{\"ok\":true,\"name\":\"bad-".to_vec();
        bad_utf8.push(0xff);
        bad_utf8.extend_from_slice(
            format!(
                r#"","secure":true,"hub_id":"{A_ID}","features":["sync","{RETAINED_COPY_READS_V1}"],"route_key":{{"version":"1","public_key":"{pk}"}},"route_keys":[{{"version":"1","public_key":"{pk}"}}],"token":{{"valid":true,"kind":"member","id":"tok-f1-n3","label":"Fixture Device"}}}}"#
            )
            .as_bytes(),
        );
        bad_cases.push((
            "invalid_utf8_bytes",
            CannedReply::ok_json(bad_utf8, Framing::DeclaredLength),
        ));
    }

    // Non-member, legacy `role` alias, invalid/missing `token.id` (with valid `label`).
    for (label, tok) in [
        (
            "kind_operator",
            json!({"valid": true, "kind": "operator", "id": "tok-f1-n3", "label": "Trusted"}),
        ),
        (
            "legacy_role_alias_without_kind",
            json!({"valid": true, "role": "member", "id": "tok-f1-n3", "label": "Trusted"}),
        ),
        (
            "missing_kind",
            json!({"valid": true, "id": "tok-f1-n3", "label": "Trusted"}),
        ),
        (
            "valid_false",
            json!({"valid": false, "kind": "member", "id": "tok-f1-n3", "label": "Trusted"}),
        ),
        ("token_null", Value::Null),
        (
            "missing_token_id_with_label",
            json!({"valid": true, "kind": "member", "label": "Trusted"}),
        ),
        (
            "null_token_id_with_label",
            json!({"valid": true, "kind": "member", "id": null, "label": "Trusted"}),
        ),
        (
            "empty_token_id_with_label",
            json!({"valid": true, "kind": "member", "id": "", "label": "Trusted"}),
        ),
        (
            "whitespace_only_token_id",
            json!({"valid": true, "kind": "member", "id": "   ", "label": "Trusted"}),
        ),
        (
            "leading_space_token_id",
            json!({"valid": true, "kind": "member", "id": " tok-f1-n3", "label": "Trusted"}),
        ),
        (
            "trailing_space_token_id",
            json!({"valid": true, "kind": "member", "id": "tok-f1-n3 ", "label": "Trusted"}),
        ),
        (
            "unicode_nbsp_token_id",
            json!({"valid": true, "kind": "member", "id": "\u{00A0}tok-f1-n3", "label": "Trusted"}),
        ),
        (
            "control_lf_token_id",
            json!({"valid": true, "kind": "member", "id": "tok\nf1-n3", "label": "Trusted"}),
        ),
        (
            "control_cr_token_id",
            json!({"valid": true, "kind": "member", "id": "tok\rf1-n3", "label": "Trusted"}),
        ),
        (
            "control_nul_token_id",
            json!({"valid": true, "kind": "member", "id": "tok\u{0000}f1-n3", "label": "Trusted"}),
        ),
        (
            "control_del_token_id",
            json!({"valid": true, "kind": "member", "id": "tok\u{007f}f1-n3", "label": "Trusted"}),
        ),
        (
            "non_string_token_id",
            json!({"valid": true, "kind": "member", "id": 12345, "label": "Trusted"}),
        ),
    ] {
        let mut v = good_val.clone();
        v["token"] = tok;
        bad_cases.push((
            label,
            CannedReply::ok_json(v.to_string().into_bytes(), Framing::DeclaredLength),
        ));
    }

    for (label, bad_reply) in bad_cases {
        // Probe 1 refusal (exact 1 GET, 0 extra on replay).
        hub.clear_health_queue();
        let before = hub.healthz_count();
        hub.push_health(bad_reply.clone());
        let t = e.begin_comparison(url).unwrap();
        assert!(
            e.comparison_choices(&t).await.is_err(),
            "Probe 1 must reject {label}"
        );
        assert_eq!(
            hub.healthz_count(),
            before + 1,
            "Probe 1 GET count: {label}"
        );
        assert!(e.comparison_choices(&t).await.is_err());
        assert_eq!(hub.healthz_count(), before + 1, "Probe 1 replay: {label}");

        // Probe 2 refusal (good Probe 1 -> bad Probe 2, exact 2 GETs, 0 extra on replay).
        hub.clear_health_queue();
        let before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            good_val.to_string().into_bytes(),
            Framing::DeclaredLength,
        ));
        hub.push_health(bad_reply);
        let t = e.begin_comparison(url).unwrap();
        let c1 = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        assert_eq!(hub.healthz_count(), before + 1);
        assert!(
            e.confirm_comparison(&t, c1.clone()).await.is_err(),
            "Probe 2 must reject {label}"
        );
        assert_eq!(
            hub.healthz_count(),
            before + 2,
            "Probe 2 GET count: {label}"
        );
        assert!(e.confirm_comparison(&t, c1).await.is_err());
        assert_eq!(hub.healthz_count(), before + 2, "Probe 2 replay: {label}");

        assert_eq!(e.route_verification(url).unwrap().status, "unverified");
        assert_no_pin_tables_or_verified_meta(&db, label);
    }

    // Direct `PinState::offer` defense-in-depth rejects missing/invalid `token.id`
    // even when `label` is populated and `has_token == true`, and never treats
    // `token.label` as identity/authority (omitted or altered label with the same
    // valid `id` yields an equal `Offer`; altered `id` yields a distinct `Offer`,
    // without committing any pin).
    let pin_state = s.enrollment_state(url, &me).unwrap().unwrap();
    for bad_id in [None, Some(""), Some(" tok"), Some("tok "), Some("tok\n1")] {
        let mut h = good_health.clone();
        h.token.as_mut().unwrap().id = bad_id.map(str::to_owned);
        h.token.as_mut().unwrap().label = Some("Trusted Label".into());
        assert!(
            pin_state.offer(&h, true).is_none(),
            "PinState::offer must reject invalid token.id {bad_id:?}"
        );
    }
    let baseline_offer = pin_state.offer(&good_health, true).unwrap();
    let mut no_label_health = good_health.clone();
    no_label_health.token.as_mut().unwrap().label = None;
    let mut different_label_health = good_health.clone();
    different_label_health.token.as_mut().unwrap().label = Some("Renamed Label".into());
    let mut different_id_health = good_health.clone();
    different_id_health.token.as_mut().unwrap().id = Some("tok-f1-n3-other".into());
    assert!(pin_state.offer(&no_label_health, true).as_ref() == Some(&baseline_offer));
    assert!(pin_state.offer(&different_label_health, true).as_ref() == Some(&baseline_offer));
    assert!(pin_state.offer(&different_id_health, true).as_ref() != Some(&baseline_offer));
    assert_no_pin_tables_or_verified_meta(&db, "F1-N3 label non-authority offer check");

    hub.assert_all_requests_authenticated();
}

#[tokio::test]
async fn routes_f1_n4_changed_second_probe_choice_mismatch_and_no_pin_or_custody_effect_with_ordinary_sync(
) {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("f1-n4.sqlite");
    let s = Arc::new(Store::open(&db).unwrap());
    let me_id = Identity::generate("f1-n4").unwrap();
    let me = me_id.address();
    s.set_meta("identity.address", &me).unwrap();
    let events = Arc::new(Events(Mutex::new(Vec::new())));

    let (mut signed_copy, pk_a) = signed_copy_with_id(A, "m-signed-f1-n4");
    signed_copy["to"] = json!(me);
    let (_, pk_b) = signed(B);
    let (v2_entry, pk_v2) = rotated_v2_entry_for_a(A_ID);

    let r1_features = [
        "sync",
        "delete",
        RETAINED_COPY_READS_V1,
        "unread_membership_v1",
    ];
    let probe1_val = secure_r1_health(A_ID, &pk_a, "tok-f1-n4-a", &r1_features);
    let probe1_health: Health = serde_json::from_value(probe1_val.clone()).unwrap();

    let hub = StrictLocalHub::start(
        Some(SYNTH_MEMBER_TOKEN),
        CannedReply::ok_json(probe1_val.to_string().into_bytes(), Framing::DeclaredLength),
    )
    .await;
    let url = &hub.url;

    let e = Engine::new_with_route_enrollment_for_test(
        s.clone(),
        me_id,
        Profile::default(),
        events.clone(),
        true,
    );
    e.set_device("f1-n4-dev", "fixture");
    attach_secure_hub(&e, url, A_ID, true, &r1_features, Some(SYNTH_MEMBER_TOKEN));
    seed_matching_roster(&s, url, &me);
    assert!(!s.observe_route_keys(url, &probe1_health).unwrap());
    assert_eq!(
        s.meta(&format!("route.keys_required.{url}"))
            .unwrap()
            .as_deref(),
        Some("1")
    );

    assert_no_pin_tables_or_verified_meta(&db, "F1-N4 initial");
    assert_no_custody_rows(&db, "F1-N4 initial");
    assert!(pending_ids_in_db(&db, url).is_empty());

    // Part A: Mismatched caller `Comparison` choice is refused by `claim_comparison`
    // BEFORE sending Probe 2 (exact 1 GET total, 0 Probe-2 GETs, no replay).
    for field in ["hub_id", "version", "role", "fingerprint"] {
        hub.clear_health_queue();
        let before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            probe1_val.to_string().into_bytes(),
            Framing::DeclaredLength,
        ));
        let t = e.begin_comparison(url).unwrap();
        let c1 = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        assert_eq!(hub.healthz_count(), before + 1);
        assert_no_pin_tables_or_verified_meta(&db, "F1-N4 before mismatched choice");

        let mut wrong = c1.clone();
        match field {
            "hub_id" => wrong.hub_id = B_ID.into(),
            "version" => wrong.version = "2".into(),
            "role" => wrong.role = "historical".into(),
            "fingerprint" => wrong.fingerprint = expected_fingerprint(&pk_b),
            _ => unreachable!(),
        }
        assert!(
            e.confirm_comparison(&t, wrong).await.is_err(),
            "mismatched {field} must be refused"
        );
        assert_eq!(
            hub.healthz_count(),
            before + 1,
            "mismatched {field} must fail in claim_comparison before Probe 2"
        );
        // Replay with original valid c1 is also refused with 0 extra GETs.
        assert!(e.confirm_comparison(&t, c1).await.is_err());
        assert_eq!(hub.healthz_count(), before + 1);
        assert_no_pin_tables_or_verified_meta(&db, "F1-N4 after mismatched choice");
    }

    // Part B: Changed Probe 2 mutations fail after EXACTLY 2 GETs and refuse replay.
    let mut probe2_mutations: Vec<(&str, Value)> = Vec::new();

    // 1. Changed `token.id` alone (keeping identical `label`, keys, hub_id, features).
    probe2_mutations.push((
        "changed_token_id_same_label",
        secure_r1_health(A_ID, &pk_a, "tok-f1-n4-b", &r1_features),
    ));

    // 2. Revoked `valid: false` (same `token.id`).
    {
        let mut v = probe1_val.clone();
        v["token"]["valid"] = json!(false);
        probe2_mutations.push(("revoked_token_valid_false", v));
    }

    // 3. Downgraded `kind: "operator"` (same `token.id`).
    {
        let mut v = probe1_val.clone();
        v["token"]["kind"] = json!("operator");
        probe2_mutations.push(("changed_kind_operator", v));
    }

    // 4. Swapped v1 public key / fingerprint.
    probe2_mutations.push((
        "swapped_v1_public_key",
        secure_r1_health(A_ID, &pk_b, "tok-f1-n4-a", &r1_features),
    ));

    // 5. Valid endorsed v1 -> v2 rotation between Probe 1 and Probe 2.
    {
        let mut v = probe1_val.clone();
        let v1_entry = json!({"version": "1", "public_key": pk_a});
        v["route_key"] = json!({"version": "2", "public_key": pk_v2});
        v["route_keys"] = json!([v1_entry, v2_entry.clone()]);
        let rot_health: Health = serde_json::from_value(v.clone()).unwrap();
        let pin_state = s.enrollment_state(url, &me).unwrap().unwrap();
        assert!(
            pin_state.offer(&rot_health, true).is_some(),
            "rotated Probe 2 fixture must be structurally valid so failure proves Probe-1/2 mismatch"
        );
        probe2_mutations.push(("rotated_v1_to_v2_history", v));
    }

    // 6. Broken `route_keys` ordering / tampered endorsement.
    {
        let mut v = probe1_val.clone();
        let v1_entry = json!({"version": "1", "public_key": pk_a});
        let mut tampered_v2 = v2_entry.clone();
        tampered_v2["endorsement"] = json!(URL_SAFE_NO_PAD.encode([0u8; 64]));
        v["route_key"] = json!({"version": "2", "public_key": pk_v2});
        v["route_keys"] = json!([v1_entry, tampered_v2]);
        probe2_mutations.push(("tampered_v2_endorsement", v));
    }
    {
        let mut v = probe1_val.clone();
        let v1_entry = json!({"version": "1", "public_key": pk_a});
        v["route_key"] = json!({"version": "2", "public_key": pk_v2});
        v["route_keys"] = json!([v2_entry, v1_entry]);
        probe2_mutations.push(("broken_route_keys_order", v));
    }

    // 7. Changed `hub_id`.
    probe2_mutations.push((
        "changed_hub_id",
        secure_r1_health(B_ID, &pk_a, "tok-f1-n4-a", &r1_features),
    ));

    // 8. Lost `retained_copy_reads_v1`.
    probe2_mutations.push((
        "lost_r1_capability",
        secure_r1_health(
            A_ID,
            &pk_a,
            "tok-f1-n4-a",
            &["sync", "route_facts_v1", "unread_membership_v1"],
        ),
    ));

    // 9. Downgraded `secure: false`.
    {
        let mut v = probe1_val.clone();
        v["secure"] = json!(false);
        v.as_object_mut().unwrap().remove("token");
        probe2_mutations.push(("downgraded_secure_false", v));
    }

    // 10. `door_redacted: true`.
    {
        let mut v = probe1_val.clone();
        v["door_redacted"] = json!(true);
        probe2_mutations.push(("door_redacted_true", v));
    }

    for (label, probe2_val) in probe2_mutations {
        hub.clear_health_queue();
        let before = hub.healthz_count();
        hub.push_health(CannedReply::ok_json(
            probe1_val.to_string().into_bytes(),
            Framing::DeclaredLength,
        ));
        hub.push_health(CannedReply::ok_json(
            probe2_val.to_string().into_bytes(),
            Framing::DeclaredLength,
        ));

        let t = e.begin_comparison(url).unwrap();
        let c1 = e.comparison_choices(&t).await.unwrap().pop().unwrap();
        assert_eq!(hub.healthz_count(), before + 1);
        assert_no_pin_tables_or_verified_meta(&db, label);

        assert!(
            e.confirm_comparison(&t, c1.clone()).await.is_err(),
            "Probe 2 mutation must be rejected: {label}"
        );
        assert_eq!(
            hub.healthz_count(),
            before + 2,
            "Probe 2 mutation must perform exact 2 GETs: {label}"
        );
        // Replay fails with 0 additional GETs.
        assert!(e.confirm_comparison(&t, c1).await.is_err());
        assert_eq!(
            hub.healthz_count(),
            before + 2,
            "replay after {label} must send 0 extra GETs"
        );
        let st = e.route_verification(url).unwrap();
        assert_eq!(st.status, "unverified", "{label}");
        assert!(st.confirmed_ms.is_none(), "{label}");
        assert_no_pin_tables_or_verified_meta(&db, label);
    }

    // Part C: Follow-on live `sync_session` carrying the exact signed copy and
    // an unrelated ordinary message on the fresh unpinned store with matching
    // seeded owner roster and passive key latch.
    let healthz_before_sync = hub.healthz_count();
    run_live_sync_with_signed_and_ordinary(
        &e,
        &s,
        &hub,
        &probe1_health,
        signed_copy,
        "m-ord-f1-n4",
        "1-0-0000000000000000",
        "2-0-0000000000000000",
    )
    .await;

    let st_after = e.route_verification(url).unwrap();
    assert_eq!(st_after.status, "unverified");
    assert!(st_after.confirmed_ms.is_none());
    assert_eq!(
        s.meta(&format!("route.keys_required.{url}"))
            .unwrap()
            .as_deref(),
        Some("1")
    );
    assert_no_pin_tables_or_verified_meta(&db, "F1-N4 after sync");
    assert_no_custody_rows(&db, "F1-N4 after sync");
    assert_eq!(
        pending_ids_in_db(&db, url),
        vec!["m-signed-f1-n4".to_owned()]
    );
    assert!(s.message("m-signed-f1-n4").unwrap().is_none());
    assert!(s.route_evidence("m-signed-f1-n4").unwrap().is_empty());
    assert!(s.owed_deliveries(url).unwrap().is_empty());
    assert!(s.owed_route_reads(url, true).unwrap().is_empty());

    assert!(s.message("m-ord-f1-n4").unwrap().is_some());
    assert_eq!(
        s.meta(&cursor_key(url)).unwrap().as_deref(),
        Some("2-0-0000000000000000")
    );
    {
        let evs = events.0.lock().unwrap();
        assert_eq!(
            evs.iter()
                .filter(|ev| matches!(ev, Event::Incoming { id, .. } if id == "m-signed-f1-n4"))
                .count(),
            0
        );
        assert_eq!(
            evs.iter()
                .filter(|ev| matches!(ev, Event::Incoming { id, .. } if id == "m-ord-f1-n4"))
                .count(),
            1
        );
    }

    let receipts = hub.calls("POST", "/api/receipts");
    assert_eq!(receipts.len(), 1);
    let rec_body: Value = serde_json::from_str(&receipts[0].body).unwrap();
    let rec_ids: Vec<&str> = rec_body["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(rec_ids, vec!["m-ord-f1-n4"]);

    for req in hub.calls("POST", "/api/sync") {
        let body: Value = serde_json::from_str(&req.body).unwrap();
        assert!(body.get("route_updates").is_none());
    }
    assert_eq!(hub.healthz_count(), healthz_before_sync);
    assert!(hub.calls("GET", "/api/messages/").is_empty());
    assert!(hub.calls("POST", "/api/unread-membership").is_empty());
    assert!(hub.calls("DELETE", "/api/messages/").is_empty());
    hub.assert_all_requests_authenticated();
}

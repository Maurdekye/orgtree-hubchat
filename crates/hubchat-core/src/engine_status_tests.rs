//! Our status (engine_status; user 2026-10-31 08:52Z): scratch stores and a
//! fake hub on 127.0.0.1 that answers the few calls a session makes; never a
//! real hub.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const A: &str = "http://127.0.0.1:7997";
const B: &str = "http://127.0.0.1:7998";

struct Events(Mutex<Vec<Event>>);
impl Host for Events {
    fn event(&self, ev: Event) { self.0.lock().unwrap().push(ev); }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> { unreachable!() }
    fn download_dir(&self) -> PathBuf { PathBuf::new() }
}

fn engine_with(hubs: &[&str]) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("status-proof").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    for (i, h) in hubs.iter().enumerate() {
        store.add_hub(h, &format!("t{i}")).unwrap();
    }
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let e = Engine::new(store.clone(), me, Profile::default(), events.clone());
    (e, events, store)
}

/// How many times the window heard that our status changed.
fn told_window(ev: &Events) -> usize {
    ev.0.lock().unwrap().iter().filter(|e| matches!(e, Event::Status)).count()
}
fn owed(s: &Store, url: &str) -> Option<String> { s.meta(&format!("status.owed.{url}")).unwrap() }
fn said(s: &Store, url: &str) -> Option<String> { s.meta(&format!("status.said.{url}")).unwrap() }
fn some(s: &str) -> Option<String> { Some(s.into()) }

#[test]
fn a_pick_is_kept_and_owed_to_every_saved_hub() {
    let (e, ev, s) = engine_with(&[A, B]);
    assert_eq!(e.status(), "auto", "Automatic until one is picked");
    e.set_status("dnd").unwrap();
    assert_eq!((e.status(), owed(&s, A), owed(&s, B)), ("dnd".into(), some("dnd"), some("dnd")));
    assert_eq!(chosen_status(&s), "dnd", "what the shell reads for each notification");
    assert_eq!(told_window(&ev), 1, "the window hears of it");
    assert!(e.set_status("away").is_err(), "not a status");
    assert_eq!((e.status(), told_window(&ev)), ("dnd".into(), 1), "a refused pick changes nothing");
}

#[test]
fn a_changed_word_from_a_hub_is_a_pick_on_another_of_our_devices() {
    let (e, ev, s) = engine_with(&[A]);
    e.hub_said_status(A, "auto", false).unwrap();
    assert_eq!((e.status(), said(&s, A), owed(&s, A), told_window(&ev)), ("auto".into(), some("auto"), None, 0), "a first word, as ours");
    e.hub_said_status(A, "dnd", false).unwrap();
    assert_eq!((e.status(), told_window(&ev)), ("dnd".into(), 1), "picked on another device: taken");
    e.hub_said_status(A, "dnd", false).unwrap();
    assert_eq!(told_window(&ev), 1, "the same word again is no change");
    e.hub_said_status(A, "busy", false).unwrap();
    assert_eq!((e.status(), told_window(&ev)), ("busy".into(), 2));
    e.hub_said_status(A, "away", false).unwrap();
    assert_eq!((e.status(), said(&s, A)), ("busy".into(), some("busy")), "a word it doesn't know changes nothing");
}

#[test]
fn a_first_word_is_taken_when_it_is_a_choice_and_a_hub_that_never_heard_ours_is_told_it() {
    let (e, _, s) = engine_with(&[A, B]);
    e.hub_said_status(A, "busy", false).unwrap();
    assert_eq!(e.status(), "busy", "a new device takes the status chosen elsewhere");
    e.hub_said_status(B, "auto", false).unwrap();
    assert_eq!((e.status(), owed(&s, B)), ("busy".into(), some("busy")), "Automatic from a hub that never heard ours: it is owed ours");
    // a reset answer (a re-created hub database) is a first word too
    e.hub_said_status(A, "auto", true).unwrap();
    assert_eq!((e.status(), owed(&s, A)), ("busy".into(), some("busy")));
}

#[test]
fn our_pick_waits_for_its_own_word() {
    let (e, ev, s) = engine_with(&[A, B]);
    e.hub_said_status(A, "auto", false).unwrap();
    e.set_status("dnd").unwrap();
    // an answer from before the hub was told
    e.hub_said_status(A, "auto", false).unwrap();
    assert_eq!((e.status(), owed(&s, A), said(&s, A)), ("dnd".into(), some("dnd"), some("auto")), "not a change");
    e.hub_said_status(A, "dnd", false).unwrap();
    assert_eq!((owed(&s, A), said(&s, A), owed(&s, B)), (None, some("dnd"), some("dnd")), "its own word ends the wait, on that hub only");
    // then a pick on another device: taken, and owed instead to the hub still owed ours
    e.hub_said_status(A, "online", false).unwrap();
    assert_eq!((e.status(), owed(&s, B)), ("online".into(), some("online")));
    assert_eq!(told_window(&ev), 2);
}

/// A fake hub: /healthz (features sync and status), /api/register and the
/// first /api/sync answered at once (its word on our status: auto); each
/// later sync held until the client hangs up; /api/status answered with
/// `status_code`. Every request's path and body is kept.
struct FakeHub {
    url: String,
    seen: Arc<Mutex<Vec<(String, String)>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for FakeHub {
    fn drop(&mut self) { self.task.abort(); }
}
impl FakeHub {
    fn seen(&self, path: &str) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|(p, _)| p == path).map(|(_, b)| b.clone()).collect()
    }
}

async fn fake_hub(status_code: u16) -> FakeHub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let task = tokio::spawn(async move {
        let syncs = Arc::new(AtomicUsize::new(0));
        while let Ok((mut stream, _)) = listener.accept().await {
            let (log, syncs) = (log.clone(), syncs.clone());
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                // the head, then the body by its length
                let (head, body) = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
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
                log.lock().unwrap().push((path.clone(), body));
                let now = unix_ms();
                let (code, json) = match path.as_str() {
                    "/healthz" => (200, format!(r#"{{"ok":true,"name":"status-proof","version":"2.3.0","features":["sync","status"],"now":{now}}}"#)),
                    "/api/register" => (200, r#"{"name":"status-proof"}"#.to_string()),
                    "/api/sync" if syncs.fetch_add(1, Ordering::SeqCst) > 0 => {
                        // parked until the client hangs up
                        let _ = stream.read(&mut chunk).await;
                        return;
                    }
                    "/api/sync" => (200, format!(r#"{{"name":"status-proof","cursor":"1-0-0000000000000000","changes":[],"roster":[],"more":false,"now":{now},"status":"auto"}}"#)),
                    "/api/status" => (status_code, r#"{"detail":"as asked"}"#.to_string()),
                    _ => (404, r#"{"detail":"not found"}"#.to_string()),
                };
                let resp = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len());
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });
    FakeHub { url, seen, task }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn telling_a_hub_ends_what_it_is_owed() {
    for (code, owed_after, said_after) in [(200, None, some("dnd")), (403, None, None), (503, some("dnd"), None)] {
        let hub = fake_hub(code).await;
        let (e, _, s) = engine_with(&[&hub.url]);
        let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
        e.set_status("dnd").unwrap();
        e.tell_status(&client, &hub.url, &["sync".to_string()]).await.unwrap();
        assert_eq!((hub.seen("/api/status").len(), owed(&s, &hub.url)), (0, None), "a hub without the feature is owed nothing");
        e.set_status("dnd").unwrap();
        e.tell_status(&client, &hub.url, &["sync".to_string(), "status".to_string()]).await.unwrap();
        assert_eq!(hub.seen("/api/status"), vec![r#"{"status":"dnd"}"#.to_string()], "told ({code})");
        assert_eq!((owed(&s, &hub.url), said(&s, &hub.url)), (owed_after, said_after), "after a {code}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pick_wakes_a_parked_sync_to_tell_its_hub_at_once() {
    let hub = fake_hub(200).await;
    let (e, _, s) = engine_with(&[&hub.url]);
    e.spawn_hub(HubAddress::parse(&hub.url).unwrap(), "t0".into(), None);
    let t0 = std::time::Instant::now();
    while hub.seen("/api/sync").len() < 2 {
        assert!(t0.elapsed() < Duration::from_secs(5), "never parked: {:?}", hub.seen.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let t1 = std::time::Instant::now();
    e.set_status("dnd").unwrap();
    while hub.seen("/api/status").is_empty() {
        assert!(t1.elapsed() < Duration::from_secs(3), "not told while its sync was parked: {:?}", hub.seen.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(hub.seen("/api/status"), vec![r#"{"status":"dnd"}"#.to_string()]);
    println!("told in {:?}, its sync parked again: {}", t1.elapsed(), hub.seen("/api/sync").len() >= 3);
    let t2 = std::time::Instant::now();
    while owed(&s, &hub.url).is_some() || hub.seen("/api/sync").len() < 3 {
        assert!(t2.elapsed() < Duration::from_secs(3), "{:?} {:?}", owed(&s, &hub.url), hub.seen.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(said(&s, &hub.url), some("dnd"), "its word is ours now; the sync goes on");
}

/// Invisible (Mail hub feature `invisible`, schema 12; user 2026-10-31 14:13Z,
/// people only): a status like the others, but told only to a hub that can
/// hide us; one that can't is not asked (it would refuse it) and keeps its
/// last word. It mutes nothing: the shell mutes on `dnd` only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invisible_is_told_only_to_a_hub_that_can_hide_us() {
    let hub = fake_hub(200).await;
    let (e, ev, s) = engine_with(&[&hub.url]);
    let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
    e.set_status("invisible").unwrap();
    assert_eq!((e.status(), owed(&s, &hub.url), told_window(&ev)), ("invisible".into(), some("invisible"), 1));
    assert_eq!(chosen_status(&s), "invisible");
    assert_ne!(chosen_status(&s), "dnd", "the shell mutes on dnd only: Invisible hides presence, not notifications");
    e.tell_status(&client, &hub.url, &["sync".to_string(), "status".to_string()]).await.unwrap();
    assert_eq!((hub.seen("/api/status").len(), owed(&s, &hub.url), said(&s, &hub.url)), (0, None, None), "a hub that can't hide us is not asked");
    e.set_status("invisible").unwrap();
    e.tell_status(&client, &hub.url, &["sync".to_string(), "status".to_string(), "invisible".to_string()]).await.unwrap();
    assert_eq!(hub.seen("/api/status"), vec![r#"{"status":"invisible"}"#.to_string()], "told a hub with the feature");
    assert_eq!((owed(&s, &hub.url), said(&s, &hub.url)), (None, some("invisible")));
}

#[test]
fn invisible_picked_on_another_of_our_devices_is_taken() {
    let (e, ev, _) = engine_with(&[A]);
    e.hub_said_status(A, "auto", false).unwrap();
    e.hub_said_status(A, "invisible", false).unwrap();
    assert_eq!((e.status(), told_window(&ev)), ("invisible".into(), 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hub_upgrading_to_client_kinds_triggers_one_directory_refresh() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let syncs = Arc::new(AtomicUsize::new(0));
    let syncs_srv = syncs.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (log, syncs) = (log.clone(), syncs_srv.clone());
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                let head = loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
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
                    break head;
                };
                let target = head.split(' ').nth(1).unwrap_or("").to_string();
                let path = target.split('?').next().unwrap_or("");
                log.lock().unwrap().push(target.clone());
                let now = unix_ms();
                let (code, json) = match path {
                    "/healthz" => (200, format!(r#"{{"ok":true,"name":"ck-upgrade","version":"2.8.0","features":["sync","client_kinds"],"now":{now}}}"#)),
                    "/api/register" => (200, r#"{"name":"ck-upgrade","roster":[]}"#.to_string()),
                    "/api/roster" => {
                        let kind = if target.contains("client_kinds=1") { "agent/org" } else { "org" };
                        (200, format!(r#"{{"roster":[{{"slug":"acme.111111","kind":"{kind}","kind_at":500,"org_name":"Acme"}}]}}"#))
                    }
                    "/api/sync" if syncs.fetch_add(1, Ordering::SeqCst) > 0 => {
                        let _ = stream.read(&mut chunk).await;
                        return;
                    }
                    "/api/sync" => (200, format!(r#"{{"name":"ck-upgrade","cursor":"1-0-0000000000000000","changes":[],"roster":[],"more":false,"now":{now}}}"#)),
                    _ => (404, r#"{"detail":"not found"}"#.to_string()),
                };
                let resp = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len());
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    // Simulate a hub synced previously on 2.7.x (saved cursor, legacy kind "org",
    // hub.client_kinds absent, migration 27's refresh already consumed).
    let (e, _, s) = engine_with(&[&url]);
    s.set_meta(&cursor_key(&url), "1-0-0000000000000000").unwrap();
    let old_entry: crate::hub::RosterEntry = serde_json::from_value(serde_json::json!({
        "slug": "acme.111111", "kind": "org", "org_name": "Acme"
    })).unwrap();
    s.set_roster(&url, &[old_entry]).unwrap();
    assert_eq!(s.directory().unwrap()[0].kind, "org");

    e.spawn_hub(HubAddress::parse(&url).unwrap(), "t0".into(), None);
    let t0 = std::time::Instant::now();
    while syncs.load(Ordering::SeqCst) < 1 {
        assert!(t0.elapsed() < Duration::from_secs(5), "never synced: {:?}", seen.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    task.abort();

    let reqs = seen.lock().unwrap().clone();
    assert!(
        reqs.iter().any(|t| t.starts_with("/api/roster") && t.contains("client_kinds=1")),
        "upgrading hub to client_kinds must refresh /api/roster?client_kinds=1: {reqs:?}"
    );
    let dir = s.directory().unwrap();
    assert_eq!(dir.len(), 1);
    assert_eq!(dir[0].kind, "agent/org", "stored legacy kind must upgrade to canonical kind");
    assert!(s.meta(&directory_refresh_key(&url)).unwrap().is_none(), "refresh flag clears once done");
}

#[test]
fn set_hub_client_kinds_atomically_sets_refresh_intent_for_synced_hub() {
    let (_, _, s) = engine_with(&[A, B]);
    // Hub A already has a saved sync cursor (simulates pre-2.8 hub upgraded to 2.8)
    s.set_meta(&cursor_key(A), "1-0-0000000000000000").unwrap();
    assert!(s.meta(&directory_refresh_key(A)).unwrap().is_none());

    // Calling set_hub_client_kinds alone must atomically persist BOTH the
    // capability and the pending directory refresh intent in one transaction.
    assert!(s.set_hub_client_kinds(A, true).unwrap());
    assert_eq!(
        s.meta(&directory_refresh_key(A)).unwrap().as_deref(),
        Some("yes"),
        "capability upgrade on a synced hub must atomically mark directory refresh due"
    );

    // After refresh completes and clears the flag, a repeated true call must not re-arm it.
    s.delete_meta(&directory_refresh_key(A)).unwrap();
    assert!(!s.set_hub_client_kinds(A, true).unwrap());
    assert!(s.meta(&directory_refresh_key(A)).unwrap().is_none());

    // Hub B has no saved cursor (first sync sends whole roster): do not arm refresh.
    assert!(s.set_hub_client_kinds(B, true).unwrap());
    assert!(s.meta(&directory_refresh_key(B)).unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn directory_refresh_keeps_pending_flag_on_503_and_retries() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_srv = calls.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let calls = calls_srv.clone();
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                loop {
                    let n = stream.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let target = head.split(' ').nth(1).unwrap_or("");
                let attempt = calls.fetch_add(1, Ordering::SeqCst);
                let (code, json) = match attempt {
                    // Attempt 0: transient 503 — must keep pending flag and return Err
                    0 => (503, r#"{"detail":"temporarily unavailable"}"#.to_string()),
                    // Attempt 1: succeeds with canonical kind — clears flag
                    1 => {
                        let kind = if target.contains("client_kinds=1") { "agent/org" } else { "org" };
                        (200, format!(r#"{{"roster":[{{"slug":"acme.111111","kind":"{kind}","kind_at":500,"org_name":"Acme"}}]}}"#))
                    }
                    // Attempt 2: permanent 404 — clears flag and returns Ok
                    _ => (404, r#"{"detail":"not found"}"#.to_string()),
                };
                let resp = format!(
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let (e, _, s) = engine_with(&[&url]);
    s.set_meta(&cursor_key(&url), "1-0-0000000000000000").unwrap();
    s.set_meta(&directory_refresh_key(&url), "yes").unwrap();
    let old_entry: crate::hub::RosterEntry = serde_json::from_value(serde_json::json!({
        "slug": "acme.111111", "kind": "org", "org_name": "Acme"
    }))
    .unwrap();
    s.set_roster(&url, &[old_entry]).unwrap();

    let client = HubClient::new(HubAddress::parse(&url).unwrap());
    let health: crate::hub::Health = serde_json::from_value(serde_json::json!({
        "ok": true,
        "name": "ck-retry",
        "version": "2.8.0",
        "features": ["sync", "client_kinds"]
    }))
    .unwrap();

    // First attempt hits 503: must fail (retryable) and preserve pending refresh flag
    let err = e.refresh_directory_once(&client, &url, &health).await;
    assert!(err.is_err(), "HTTP 503 during directory refresh must return Err to retry");
    assert_eq!(
        s.meta(&directory_refresh_key(&url)).unwrap().as_deref(),
        Some("yes"),
        "HTTP 503 must not discard the pending directory refresh flag"
    );
    assert_eq!(s.directory().unwrap()[0].kind, "org");

    // Second attempt succeeds with 200: upgrades kind and clears flag
    e.refresh_directory_once(&client, &url, &health).await.unwrap();
    assert_eq!(s.directory().unwrap()[0].kind, "agent/org");
    assert!(s.meta(&directory_refresh_key(&url)).unwrap().is_none(), "refresh flag clears once succeeded");

    // Permanent 404 control: does not loop forever; clears flag and returns Ok
    s.set_meta(&directory_refresh_key(&url), "yes").unwrap();
    e.refresh_directory_once(&client, &url, &health).await.unwrap();
    assert!(s.meta(&directory_refresh_key(&url)).unwrap().is_none(), "permanent 404 clears refresh flag");

    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn report_active_sends_per_hub_thread_ref_and_skips_unheld_or_replaced_threads() {
    use crate::hub_threads::{HubThread, ThreadChange};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn spawn_active_capture() -> (String, Arc<Mutex<Vec<serde_json::Value>>>, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let captured: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
        let cap_srv = captured.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let cap = cap_srv.clone();
                tokio::spawn(async move {
                    let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
                    let (head_end, len) = loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&buf[..at]);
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
                        break (at + 4, len);
                    };
                    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&buf[head_end..head_end + len]) {
                        cap.lock().unwrap().push(v);
                    }
                    let json = r#"{"ok":true}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                        json.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        (url, captured, task)
    }

    let (url_a, cap_a, task_a) = spawn_active_capture().await;
    let (url_b, cap_b, task_b) = spawn_active_capture().await;
    let (e, _, s) = engine_with(&[&url_a, &url_b]);

    let add_rt = |url: &str| {
        let addr = HubAddress::parse(url).unwrap();
        let rt = HubRuntime {
            client: HubClient::new(addr),
            read_grant: None,
            status: HubStatus { hub_id: None, slug: None, max_feed_history: None,
                url: url.to_string(),
                name: "cap".into(),
                state: HubState::Connected,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: crate::hub::LEGACY_MAX_ATTACHMENT_BYTES,
                features: vec!["active".into(), "threads".into(), "client_kinds".into()],
                version: Some("2.8.0".into()),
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
            retry_now: Arc::new(Notify::new()),
            kick: Arc::new(Notify::new()),
            fill: Arc::new(Notify::new()),
            stop: CancelFlag::default(),
        };
        e.hubs.lock().unwrap().insert(url.to_string(), rt);
    };
    add_rt(&url_a);
    add_rt(&url_b);

    let make_thread = |id: &str| HubThread {
        id: id.into(),
        with: "acme.111111".into(),
        peer_owner: None,
        thread: "work".into(),
        state: "open".into(),
        rev: 1,
        created_by: None,
        created_at: None,
        state_by: None,
        state_at: None,
        active_at: None,
        picture: None,
    };

    // Only hub A holds the thread (id = "42"); hub B does not hold it
    s.put_thread(&url_a, &make_thread("42")).unwrap();

    e.set_active_thread(Some("acme.111111/work"));
    e.report_active(true).await;

    let a1 = cap_a.lock().unwrap().last().cloned().expect("hub A active body");
    assert_eq!(
        a1["thread"],
        serde_json::json!({ "with": "acme.111111", "thread": "work", "thread_ref": "42" }),
        "hub A must receive originating thread_ref: {a1}"
    );
    let b1 = cap_b.lock().unwrap().last().cloned().expect("hub B active body");
    assert!(
        b1.get("thread").is_none(),
        "hub B does not hold thread and must not get an unreferenced thread payload: {b1}"
    );

    // Dissolve id="42" and recreate "work" as id="99" without re-selecting the thread:
    // stale view must not attach replacement id="99"
    s.hear_threads(
        &url_a,
        &[ThreadChange::Gone { id: "42".into(), with: "acme.111111".into(), thread: "work".into() }],
        false,
    )
    .unwrap();
    s.put_thread(&url_a, &make_thread("99")).unwrap();

    e.report_active(true).await;
    let a2 = cap_a.lock().unwrap().last().cloned().expect("hub A active body after replacement");
    assert!(
        a2.get("thread").is_none(),
        "dissolved thread view must not report replacement thread_ref: {a2}"
    );

    // After re-selecting the recreated thread, report_active sends thread_ref="99"
    e.set_active_thread(Some("acme.111111/work"));
    e.report_active(true).await;
    let a3 = cap_a.lock().unwrap().last().cloned().expect("hub A active body after re-select");
    assert_eq!(
        a3["thread"],
        serde_json::json!({ "with": "acme.111111", "thread": "work", "thread_ref": "99" }),
        "re-selected replacement thread must carry new thread_ref: {a3}"
    );

    task_a.abort();
    task_b.abort();
}

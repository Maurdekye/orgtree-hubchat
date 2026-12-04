//! A message queued for a thread goes into that thread or nowhere (review
//! 2026-12-04, finding 1; plan: a thread message is never sent as a plain
//! one). The queue's own send function is driven against a hub that records
//! every request; no engine task is started.
use super::*;
use crate::hub_threads::{HubThread, ThreadChange};

const PAT: &str = "pat.abcdef";

struct Quiet(Mutex<Vec<Event>>);
impl Host for Quiet {
    fn event(&self, e: Event) {
        self.0.lock().unwrap().push(e);
    }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
        unreachable!()
    }
    fn download_dir(&self) -> PathBuf {
        PathBuf::new()
    }
}

/// A hub that takes every request with a send's answer and keeps its
/// method, path and body.
struct Recorder {
    url: String,
    seen: Arc<Mutex<Vec<(String, String, String)>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Recorder {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Recorder {
    fn seen(&self) -> Vec<(String, String, String)> {
        self.seen.lock().unwrap().clone()
    }
}

async fn recorder() -> Recorder {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let (mut buf, mut chunk) = (Vec::new(), [0u8; 4096]);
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
                let method = head.split(' ').next().unwrap_or("").to_string();
                let path = head.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                log.lock().unwrap().push((method, path, body));
                let json = r#"{"id":"x","received_at":"2026-12-04T00:00:00.000Z"}"#;
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len());
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    Recorder { url, seen, task }
}

fn thread(id: &str) -> HubThread {
    serde_json::from_value(serde_json::json!({
        "id": id, "with": PAT, "peer_owner": "o1", "thread": "plans", "state": "open", "rev": 1,
        "created_by": PAT, "created_at": "2026-12-04T00:00:00.000Z", "state_by": PAT, "state_at": "2026-12-04T00:00:00.000Z"
    }))
    .unwrap()
}

fn queue(store: &Store, id: &str, peer: &str) {
    store.queue_outgoing(&NewOutgoing { id: id.into(), peer: peer.into(), body: format!("text of {id}"), kind: None, reply_to: None, attachments: vec![] }, &now()).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_thread_message_stops_when_its_thread_goes_and_is_never_sent_plain() {
    let hub = recorder().await;
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("thread-gone").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.add_hub(&hub.url, "t0").unwrap();
    let e = Engine::new(store.clone(), me, Profile::default(), Arc::new(Quiet(Mutex::new(Vec::new()))));
    let client = HubClient::new(HubAddress::parse(&hub.url).unwrap());
    let route = || (hub.url.clone(), client.clone(), u64::MAX);
    let key = crate::chat::key(PAT, Some("plans"));
    let left = crate::chat::key(PAT, Some(&crate::chat::gone("plans", 1)));
    store.put_thread(&hub.url, &thread("1")).unwrap();

    // POSITIVE CONTROL: while the thread is there, the queue sends through the thread route and names the
    // thread's own id, so the harness really does send
    queue(&store, "live", &key);
    assert!(e.send_one_on("live", route()).await.unwrap());
    let sent = hub.seen();
    assert_eq!(sent.iter().map(|(m, p, _)| (m.as_str(), p.as_str())).collect::<Vec<_>>(), [("POST", "/api/threads/send")], "POSITIVE CONTROL");
    let body: serde_json::Value = serde_json::from_str(&sent[0].2).unwrap();
    assert_eq!((body["to"].clone(), body["thread_id"].clone(), body["thread_ref"].clone()), (PAT.into(), "plans".into(), "1".into()), "{body}");

    // a message is queued, the thread's draft and the main conversation's are being written, and the hub
    // removes the thread before the queue gets to the message
    queue(&store, "late", &key);
    store.set_draft(&key, "still writing").unwrap();
    store.set_draft(PAT, "for the main conversation").unwrap();
    store.hear_threads(&hub.url, &[ThreadChange::Gone { id: "1".into(), with: PAT.into(), thread: "plans".into() }], false).unwrap();
    let _ = e.send_one_on("late", route()).await;
    assert_eq!(hub.seen().len(), 1, "no request for it at all: not a plain send, not into any thread");
    let m = store.message("late").unwrap().unwrap();
    assert_eq!((m.peer.as_str(), m.state.as_str(), m.error.as_deref()), (left.as_str(), "failed", Some(crate::chat::THREAD_GONE)), "it stays the removed thread's own, stopped, with words to act on");
    assert!(e.retry("late").is_err(), "and it cannot be retried into anything");
    assert_eq!(store.message("live").unwrap().unwrap().peer, PAT, "what was sent is the contact's main conversation again");
    assert_eq!(store.draft(PAT).unwrap().as_deref(), Some("for the main conversation"), "the main draft is its own");
    assert_eq!((store.draft(&key).unwrap(), store.draft(&left).unwrap()), (None, None));
    let kept: Vec<_> = store.chat(&left, None, None, 50).unwrap().into_iter().filter(|m| m.body == "still writing").collect();
    assert_eq!(kept.iter().map(|m| (m.state.as_str(), m.error.as_deref())).collect::<Vec<_>>(), [("failed", Some(crate::chat::THREAD_GONE))], "the thread's draft is kept with what is left of it, as an unsent message");

    // a thread made later under the same name takes neither the message nor the draft
    store.put_thread(&hub.url, &thread("2")).unwrap();
    assert!(store.chat(&key, None, None, 50).unwrap().is_empty());
    assert_eq!(store.draft(&key).unwrap(), None);
    let _ = e.send_one_on("late", route()).await;
    assert!(e.retry("late").is_err());
    assert_eq!(hub.seen().len(), 1, "still nothing was sent");

    // a row whose thread this hub no longer lists stops before any request, too (the catalog is the gate)
    queue(&store, "orphan", &crate::chat::key(PAT, Some("never-there")));
    assert!(e.send_one_on("orphan", route()).await.unwrap());
    assert_eq!(store.message("orphan").unwrap().unwrap().state, "failed");
    assert_eq!(hub.seen().len(), 1);
    // and a new message in the new thread names the new thread's id
    queue(&store, "fresh", &key);
    assert!(e.send_one_on("fresh", route()).await.unwrap());
    let last: serde_json::Value = serde_json::from_str(&hub.seen()[1].2).unwrap();
    assert_eq!((hub.seen()[1].1.as_str(), last["thread_ref"].clone()), ("/api/threads/send", "2".into()));
    assert!(hub.seen().iter().all(|(_, p, _)| p != "/api/send"), "no plain send at any point");
}

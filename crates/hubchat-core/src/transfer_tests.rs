//! Engine-level transfer protocol recovery; all traffic stays on loopback.
use super::*;
use crate::store::{NewAttachment, NewOutgoing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct HostStub;
impl Host for HostStub {
    fn event(&self, _: Event) {}
    fn open_source(&self, path: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(path)
    }
    fn download_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }
}
async fn request(s: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    loop {
        let mut b = [0];
        s.read_exact(&mut b).await.unwrap();
        buf.push(b[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
        assert!(buf.len() < 16384)
    }
    let headers = String::from_utf8(buf).unwrap();
    let length = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = vec![0; length];
    s.read_exact(&mut body).await.unwrap();
    headers
}
async fn response(s: &mut TcpStream, status: u16, value: serde_json::Value) {
    let body = value.to_string();
    s.write_all(format!("HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
}
fn engine(store: Arc<Store>) -> Arc<Engine> {
    Engine::new(
        store,
        Identity::generate("recovery-proof").unwrap(),
        Profile {
            kind: "person".into(),
            org_name: String::new(),
            username: "test".into(),
            blurb: String::new(),
        },
        Arc::new(HostStub),
    )
}

#[tokio::test]
async fn existing_session_survives_outages_and_only_missing_or_gone_is_replaced() {
    for status in [503, 401, 404, 410] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
        let url = client.address().to_string();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            assert!(request(&mut socket)
                .await
                .starts_with("GET /api/uploads/old "));
            response(
                &mut socket,
                status,
                serde_json::json!({"detail":"scripted"}),
            )
            .await;
            drop(socket);
            if matches!(status, 404 | 410) {
                let (mut socket, _) = listener.accept().await.unwrap();
                assert!(request(&mut socket).await.starts_with("POST /api/uploads "));
                response(
                    &mut socket,
                    200,
                    serde_json::json!({"id":"new","bytes":3,"offset":0,"complete":false}),
                )
                .await;
                drop(socket);
                let (mut socket, _) = listener.accept().await.unwrap();
                assert!(request(&mut socket)
                    .await
                    .starts_with("GET /api/uploads/new "));
                response(
                    &mut socket,
                    200,
                    serde_json::json!({"id":"new","bytes":3,"offset":3,"complete":true}),
                )
                .await;
            } else {
                assert!(
                    tokio::time::timeout(Duration::from_millis(75), listener.accept())
                        .await
                        .is_err(),
                    "outage must not open replacement session"
                );
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        tokio::fs::write(&source, b"xyz").await.unwrap();
        let store = Arc::new(Store::open_in_memory().unwrap());
        store
            .queue_outgoing(
                &NewOutgoing {
                    id: "message".into(),
                    peer: "peer".into(),
                    body: "hold this".into(),
                    kind: None,
                    reply_to: None,
                    attachments: vec![NewAttachment {
                        name: "file".into(),
                        bytes: 3,
                        source: source.to_string_lossy().into_owned(),
                    }],
                },
                "now",
            )
            .unwrap();
        let a = store
            .message("message")
            .unwrap()
            .unwrap()
            .attachments
            .remove(0);
        store
            .set_upload(&a.local_id, "uploading", "old", &url)
            .unwrap();
        let a = store
            .message("message")
            .unwrap()
            .unwrap()
            .attachments
            .remove(0);
        let engine = engine(store.clone());
        let result = engine
            .upload_resumable(
                &client,
                &url,
                &a,
                tokio::fs::File::open(source).await.unwrap(),
                Arc::new(|_, _| {}),
                CancelFlag::default(),
            )
            .await;
        let after = store
            .message("message")
            .unwrap()
            .unwrap()
            .attachments
            .remove(0);
        if matches!(status, 404 | 410) {
            assert_eq!(result.unwrap().id, "new");
            assert_eq!(after.hub_id.as_deref(), Some("new"));
        } else {
            assert_eq!(result.unwrap_err().status(), Some(status));
            assert_eq!(after.hub_id.as_deref(), Some("old"));
        }
        server.await.unwrap();
    }
}

#[tokio::test]
async fn missing_source_holds_entire_message_without_network_send() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("proof.db");
    let store = Arc::new(Store::open(&db).unwrap());
    store
        .queue_outgoing(
            &NewOutgoing {
                id: "message".into(),
                peer: "peer".into(),
                body: "must wait".into(),
                kind: None,
                reply_to: None,
                attachments: vec![NewAttachment {
                    name: "missing".into(),
                    bytes: 3,
                    source: "missing".into(),
                }],
            },
            "now",
        )
        .unwrap();
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute("UPDATE attachments SET source=NULL", [])
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap();
    let url = address.to_string();
    let e = engine(store.clone());
    e.hubs.lock().unwrap().insert(
        url.clone(),
        HubRuntime {
            client: HubClient::new(address),
            read_grant: None,
            status: HubStatus { hub_id: None, slug: None, max_feed_history: None,
                url,
                name: "mock".into(),
                state: HubState::Connected,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: 1073741824,
                features: vec!["uploads".into()],
                version: None,
                answered_ms: None,
                waiting_since_ms: None,
                translation: None, clock_offset_ms: None, supports_reactions_cached: false,
                secure: false, has_token: false, token_hint: None, token_error: None,
            },
            retry_now: Arc::new(Notify::new()),
            kick: Arc::new(Notify::new()), fill: Arc::new(Notify::new()),
            stop: CancelFlag::default(),
        },
    );
    assert!(e.send_one("message").await.unwrap());
    let msg = store.message("message").unwrap().unwrap();
    assert_eq!(msg.state, "failed");
    assert_eq!(msg.attachments.len(), 1);
    assert_eq!(msg.attachments[0].state, "failed");
    assert!(
        tokio::time::timeout(Duration::from_millis(75), listener.accept())
            .await
            .is_err()
    );
}

struct StageHost {
    dir: PathBuf,
    gate: Option<(
        std::sync::mpsc::Sender<()>,
        Mutex<std::sync::mpsc::Receiver<()>>,
    )>,
}
impl Host for StageHost {
    fn event(&self, _: Event) {}
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        if let Some((entered, release)) = &self.gate {
            entered.send(()).unwrap();
            release.lock().unwrap().recv().unwrap();
        }
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.dir.clone()
    }
    fn staging_dir(&self) -> PathBuf {
        self.dir.join("private-outbox")
    }
}
fn staged_engine(store: Arc<Store>, host: StageHost) -> Arc<Engine> {
    Engine::new(
        store,
        Identity::generate("snapshot-proof").unwrap(),
        Profile {
            kind: "person".into(),
            org_name: String::new(),
            username: "test".into(),
            blurb: String::new(),
        },
        Arc::new(host),
    )
}
fn outgoing(id: &str, sources: &[(&std::path::Path, u64)]) -> NewOutgoing {
    NewOutgoing {
        id: id.into(),
        peer: "peer.abcdef".into(),
        body: "all files or no send".into(),
        kind: None,
        reply_to: None,
        attachments: sources
            .iter()
            .map(|(p, n)| NewAttachment {
                name: "../../not-a-path.bin".into(),
                bytes: *n,
                source: p.to_string_lossy().into_owned(),
            })
            .collect(),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn snapshot_finishes_before_admission_without_blocking_runtime_and_survives_restart() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let source = dir.path().join("selected.bin");
    let original = vec![47u8; 3 * 1024 * 1024];
    std::fs::write(&source, &original).unwrap();
    let store = Arc::new(Store::open(&db).unwrap());
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let engine = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: Some((entered_tx, Mutex::new(release_rx))),
        },
    );
    let engine2 = engine.clone();
    let message = outgoing("snapshot", &[(&source, original.len() as u64)]);
    let send = tokio::spawn(async move { engine2.send(message).await });
    tokio::time::timeout(Duration::from_secs(3), async {
        while entered_rx.try_recv().is_err() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        store.message("snapshot").unwrap().is_none(),
        "partially staged message cannot be sent"
    );
    assert!(!send.is_finished());
    release_tx.send(()).unwrap();
    send.await.unwrap().unwrap();
    std::fs::write(&source, vec![99; original.len()]).unwrap();
    std::fs::remove_file(&source).unwrap();
    drop(engine);
    drop(store);
    let reopened = Store::open(&db).unwrap();
    let a = reopened
        .message("snapshot")
        .unwrap()
        .unwrap()
        .attachments
        .remove(0);
    assert_eq!(
        a.source_sha256,
        Some(hex::encode(Sha256::digest(&original)))
    );
    let copy = PathBuf::from(a.staged_path.unwrap());
    assert!(copy.starts_with(dir.path().join("private-outbox")));
    assert_eq!(std::fs::read(copy).unwrap(), original);
    assert_eq!(a.state, "pending");
    assert_eq!(a.source.as_deref(), source.to_str());
}

#[tokio::test]
async fn preparation_failure_and_duplicate_admission_leave_no_unowned_copies() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("file.bin");
    std::fs::write(&source, b"abc").unwrap();
    let store = Arc::new(Store::open(&dir.path().join("store.db")).unwrap());
    let engine = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: None,
        },
    );
    let missing = dir.path().join("missing");
    assert!(engine
        .send(outgoing("broken", &[(&source, 3), (&missing, 3)]))
        .await
        .is_err());
    assert!(store.message("broken").unwrap().is_none());
    let root = dir.path().join("private-outbox");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    for declared in [2, 4] {
        assert!(engine
            .send(outgoing("wrong-length", &[(&source, declared)]))
            .await
            .is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }
    engine
        .send(outgoing("kept", &[(&source, 3)]))
        .await
        .unwrap();
    let copy = store.message("kept").unwrap().unwrap().attachments[0]
        .source
        .clone()
        .unwrap();
    assert!(engine
        .send(outgoing("kept", &[(&source, 3)]))
        .await
        .is_err());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    assert_eq!(std::fs::read(copy).unwrap(), b"abc");
}

#[tokio::test]
async fn staged_copies_are_collected_after_success_and_deletion_but_failed_mail_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("photo.jpg");
    std::fs::write(&source, b"abc").unwrap();
    let db = dir.path().join("store.db");
    let store = Arc::new(Store::open(&db).unwrap());
    let engine = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: None,
        },
    );
    let root = dir.path().join("private-outbox");
    for id in ["sent-copy", "failed-copy", "deleted-copy", "chat-copy"] {
        engine.send(outgoing(id, &[(&source, 3)])).await.unwrap();
        let a = store.message(id).unwrap().unwrap().attachments.remove(0);
        assert_eq!(a.source.as_deref(), source.to_str());
        assert!(a.staged_path.is_some());
    }
    store
        .set_state("failed-copy", "failed", Some("offline"))
        .unwrap();
    // Unsend window stays open while sent/delivered: private copy stays until read or deleted.
    store.set_state("sent-copy", "sent", None).unwrap();
    engine.clean_staging().await;
    assert!(
        store.message("sent-copy").unwrap().unwrap().attachments[0]
            .staged_path
            .is_some(),
        "sent message keeps staged copy until unsend window closes (read)"
    );
    store.set_state("sent-copy", "delivered", None).unwrap();
    engine.clean_staging().await;
    assert!(
        store.message("sent-copy").unwrap().unwrap().attachments[0]
            .staged_path
            .is_some(),
        "delivered unread message keeps staged copy until unsend window closes (read)"
    );
    store.set_state("sent-copy", "read", None).unwrap();
    engine.delete_message("deleted-copy").await.unwrap();
    engine.clean_staging().await;
    let sent = store
        .message("sent-copy")
        .unwrap()
        .unwrap()
        .attachments
        .remove(0);
    assert!(sent.staged_path.is_none());
    assert_eq!(sent.source.as_deref(), source.to_str());
    let failed = store
        .message("failed-copy")
        .unwrap()
        .unwrap()
        .attachments
        .remove(0);
    assert_eq!(std::fs::read(failed.staged_path.unwrap()).unwrap(), b"abc");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
    engine.delete_chat("peer.abcdef").await.unwrap();
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    assert_eq!(
        std::fs::read(&source).unwrap(),
        b"abc",
        "never delete the user's original"
    );
    // A process can stop after a successful read-state transaction, before unlink.
    engine
        .send(outgoing("restart-clean", &[(&source, 3)]))
        .await
        .unwrap();
    store.set_state("restart-clean", "read", None).unwrap();
    drop(engine);
    drop(store);
    let store = Store::open(&db).unwrap();
    crate::staging::collect(&root, &store).unwrap();
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    // Old orphan copies disappear, fresh preparation and referenced failures stay.
    let old = root.join("11111111111111111111111111111111");
    let fresh = root.join("22222222222222222222222222222222");
    for p in [&old, &fresh] {
        std::fs::create_dir(p).unwrap();
        std::fs::write(p.join("0.bin"), b"abc").unwrap();
    }
    let oldtime = std::time::SystemTime::now() - Duration::from_secs(25 * 60 * 60);
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x02000000).access_mode(0x100);
    }
    opts.open(&old)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(oldtime))
        .unwrap();
    crate::staging::sweep_orphans(&root, &store).unwrap();
    assert!(!old.exists());
    assert!(fresh.exists());
}

#[tokio::test]
async fn failed_staging_unlink_stays_durable_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    std::fs::write(&source, b"abc").unwrap();
    let store = Arc::new(Store::open(&dir.path().join("db")).unwrap());
    let engine = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: None,
        },
    );
    engine
        .send(outgoing("cleanup-error", &[(&source, 3)]))
        .await
        .unwrap();
    let path = store.message("cleanup-error").unwrap().unwrap().attachments[0]
        .staged_path
        .clone()
        .unwrap();
    let held = PathBuf::from(&path).with_extension("held");
    std::fs::rename(&path, &held).unwrap();
    std::fs::create_dir(&path).unwrap();
    store.set_state("cleanup-error", "read", None).unwrap();
    engine.clean_staging().await;
    assert!(
        store.message("cleanup-error").unwrap().unwrap().attachments[0]
            .staged_path
            .is_some()
    );
    assert_eq!(store.staging_due(i64::MAX).unwrap(), vec![path.clone()]);
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(held, &path).unwrap();
    store.staging_retry(&path, 0).unwrap();
    engine.clean_staging().await;
    assert!(!PathBuf::from(&path).exists());
    assert!(store.staging_due(i64::MAX).unwrap().is_empty());
}

#[tokio::test]
async fn preparation_reports_local_bytes_before_admission_and_names_full_disk() {
    struct ProgressHost {
        dir: PathBuf,
        store: Arc<Store>,
        ticks: Mutex<Vec<(u64, u64)>>,
        full: bool,
    }
    impl Host for ProgressHost {
        fn event(&self, ev: Event) {
            if let Event::Preparing {
                message_id,
                done,
                total,
                ..
            } = ev
            {
                assert!(
                    self.store.message(&message_id).unwrap().is_none(),
                    "preparation is not queue admission"
                );
                self.ticks.lock().unwrap().push((done, total));
            }
        }
        fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
            if self.full {
                return Err(std::io::Error::from_raw_os_error(if cfg!(windows) {
                    112
                } else {
                    28
                }));
            }
            std::fs::File::open(source)
        }
        fn download_dir(&self) -> PathBuf {
            self.dir.clone()
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&tmp.path().join("store.db")).unwrap());
    let host = Arc::new(ProgressHost {
        dir: tmp.path().join("out"),
        store: store.clone(),
        ticks: Mutex::new(Vec::new()),
        full: false,
    });
    let e = Engine::new(
        store.clone(),
        Identity::generate("preparing").unwrap(),
        Profile::default(),
        host.clone(),
    );
    let mut atts = Vec::new();
    for (i, n) in [3 * 1024 * 1024usize, 1024 * 1024].into_iter().enumerate() {
        let file = tmp.path().join(format!("source-{i}"));
        std::fs::write(&file, vec![7; n]).unwrap();
        atts.push(NewAttachment {
            name: format!("source-{i}"),
            bytes: n as u64,
            source: file.to_string_lossy().into_owned(),
        });
    }
    let message = NewOutgoing {
        id: "preparing-proof".into(),
        peer: "someone.123456".into(),
        body: "files".into(),
        kind: None,
        reply_to: None,
        attachments: atts,
    };
    e.send(message.clone()).await.unwrap();
    let ticks = host.ticks.lock().unwrap().clone();
    assert_eq!(ticks.first(), Some(&(0, 4 * 1024 * 1024)));
    assert_eq!(ticks.last(), Some(&(4 * 1024 * 1024, 4 * 1024 * 1024)));
    assert!(ticks.windows(2).all(|w| w[0].0 <= w[1].0));
    let failed = Engine::new(
        store.clone(),
        Identity::generate("preparing-fail").unwrap(),
        Profile::default(),
        Arc::new(ProgressHost {
            dir: tmp.path().join("full"),
            store: store.clone(),
            ticks: Mutex::new(Vec::new()),
            full: true,
        }),
    );
    let mut message = message;
    message.id = "full-proof".into();
    let error = failed.send(message).await.unwrap_err();
    assert!(error.to_string().contains("not enough space"));
    assert!(store.message("full-proof").unwrap().is_none());
}

#[tokio::test]
async fn queued_upload_cancel_survives_reopen_and_removal_is_explicit() {
    let dir=tempfile::tempdir().unwrap();let db=dir.path().join("store.db");
    let store=Arc::new(Store::open(&db).unwrap());let e=engine(store.clone());
    for (id,body) in [("with-body","keep me"),("file-only","")] {
        store.queue_outgoing(&NewOutgoing{id:id.into(),peer:"peer".into(),body:body.into(),kind:None,reply_to:None,attachments:vec![NewAttachment{name:"file".into(),bytes:3,source:"original-must-stay".into()}]},"now").unwrap();
    }
    let id=store.message("with-body").unwrap().unwrap().attachments[0].local_id.clone();
    e.cancel_transfer(&id).unwrap();e.cancel_transfer(&id).unwrap();
    assert!(store.complete_upload(&id,"late-reply","hub").is_err());
    assert!(store.set_upload(&id,"uploading","late-session","hub").is_err());
    store.requeue_send("with-body").unwrap();
    store.defer_send("with-body","hub",0).unwrap();
    e.fail("peer","with-body","late worker error").unwrap();
    assert_eq!(store.message("with-body").unwrap().unwrap().error.as_deref(),Some("Upload cancelled; retry or remove the file"));
    assert_eq!(store.message("with-body").unwrap().unwrap().state,"failed");
    assert!(store.queued().unwrap().iter().all(|m|m.id!="with-body"));
    drop(e);drop(store);
    let store=Arc::new(Store::open(&db).unwrap());let e=engine(store.clone());
    assert_eq!(store.message("with-body").unwrap().unwrap().attachments[0].state,"cancelled");
    e.retry("with-body").unwrap();
    assert_eq!(store.message("with-body").unwrap().unwrap().state,"queued");
    e.cancel_transfer(&id).unwrap();e.remove_attachment("with-body",&id).await.unwrap();
    let m=store.message("with-body").unwrap().unwrap();assert!(m.attachments.is_empty());assert_eq!(m.body,"keep me");assert_eq!(m.state,"queued");
    let id=store.message("file-only").unwrap().unwrap().attachments[0].local_id.clone();
    e.cancel_transfer(&id).unwrap();
    assert!(e.remove_attachment("file-only",&id).await.is_err());
    assert_eq!(store.message("file-only").unwrap().unwrap().attachments.len(),1,"empty-message rejection rolls deletion back");
}

#[tokio::test]
async fn cancelling_active_upload_blocks_early_retry_and_never_dispatches_mail() {
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client=HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
    let url=client.address().to_string();
    let dir=tempfile::tempdir().unwrap();let file=dir.path().join("source");std::fs::write(&file,b"abc").unwrap();
    let store=Arc::new(Store::open_in_memory().unwrap());let e=engine(store.clone());
    store.queue_outgoing(&NewOutgoing{id:"m".into(),peer:"peer".into(),body:"body".into(),kind:None,reply_to:None,attachments:vec![NewAttachment{name:"file".into(),bytes:3,source:file.to_string_lossy().into()}]},"now").unwrap();
    let id=store.message("m").unwrap().unwrap().attachments[0].local_id.clone();
    let (ready,wait)=tokio::sync::oneshot::channel();
    let server=tokio::spawn(async move {
        let (mut socket,_)=listener.accept().await.unwrap();assert!(request(&mut socket).await.starts_with("POST /api/attachments"));
        ready.send(()).unwrap();
        let mut rest=Vec::new();socket.read_to_end(&mut rest).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(100),listener.accept()).await.is_err(),"cancel must not dispatch mail");
    });
    let controls=async {
        wait.await.unwrap();
        assert!(e.send_one_on("m",(url.clone(),client.clone(),1024)).await.unwrap(),"busy launch must not request a deferral");
        assert_eq!(store.message("m").unwrap().unwrap().state,"sending");
        e.cancel_transfer(&id).unwrap();
        assert!(e.retry("m").is_err());assert!(e.remove_attachment("m",&id).await.is_err());
    };
    let (result,())=tokio::time::timeout(Duration::from_secs(3),async{tokio::join!(e.send_one_on("m",(url.clone(),client.clone(),1024)),controls)}).await.unwrap();
    assert!(result.is_ok());assert_eq!(store.message("m").unwrap().unwrap().state,"failed");
    assert_eq!(store.message("m").unwrap().unwrap().attachments[0].state,"cancelled");
    assert!(e.send_writers.lock().unwrap().is_empty());e.retry("m").unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn shutdown_of_upload_is_resumable_and_has_no_failure_notice() {
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client=HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());let url=client.address().to_string();
    let dir=tempfile::tempdir().unwrap();let file=dir.path().join("source");std::fs::write(&file,b"abc").unwrap();
    let store=Arc::new(Store::open_in_memory().unwrap());let e=engine(store.clone());
    store.queue_outgoing(&NewOutgoing{id:"m".into(),peer:"peer".into(),body:"body".into(),kind:None,reply_to:None,attachments:vec![NewAttachment{name:"file".into(),bytes:3,source:file.to_string_lossy().into()}]},"now").unwrap();
    let (ready,wait)=tokio::sync::oneshot::channel();
    let server=tokio::spawn(async move {let(mut socket,_)=listener.accept().await.unwrap();request(&mut socket).await;ready.send(()).unwrap();let mut rest=Vec::new();socket.read_to_end(&mut rest).await.unwrap();});
    let pause=async {wait.await.unwrap();e.shutdown();};
    let (result,())=tokio::time::timeout(Duration::from_secs(3),async{tokio::join!(e.send_one_on("m",(url,client,1024)),pause)}).await.unwrap();
    assert!(matches!(result,Err(Error::FilePaused)));let m=store.message("m").unwrap().unwrap();assert_eq!(m.state,"queued");assert_eq!(m.attachments[0].state,"pending");
    assert!(store.pending_transfer_failures(u64::MAX/2).unwrap().is_empty());server.await.unwrap();
}

#[tokio::test]
async fn legacy_snapshot_discards_unverifiable_session_and_survives_reopen() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let source = dir.path().join("original");
    std::fs::write(&source, b"new").unwrap();
    let store = Arc::new(Store::open(&db).unwrap());
    store
        .queue_outgoing(&outgoing("legacy", &[(&source, 3)]), "now")
        .unwrap();
    let lid = store.message("legacy").unwrap().unwrap().attachments[0]
        .local_id
        .clone();
    store
        .set_upload(&lid, "uploading", "old-partial", "http://hub")
        .unwrap();
    store
        .upload_checkpoint(&lid, "http://hub", "old-partial", 2)
        .unwrap();
    store.set_state("legacy", "sending", None).unwrap();
    let e = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: None,
        },
    );
    let m = e
        .snapshot_legacy(store.message("legacy").unwrap().unwrap(), "http://hub")
        .await
        .unwrap();
    let a = &m.attachments[0];
    assert!(a.hub_id.is_none());
    assert_eq!(a.upload_confirmed, 0);
    assert_eq!(a.source.as_deref(), source.to_str());
    assert_eq!(a.source_sha256, Some(hex::encode(Sha256::digest(b"new"))));
    std::fs::write(&source, b"bad").unwrap();
    drop(e);
    drop(store);
    let store = Store::open(&db).unwrap();
    let a = store
        .message("legacy")
        .unwrap()
        .unwrap()
        .attachments
        .remove(0);
    assert_eq!(std::fs::read(a.staged_path.unwrap()).unwrap(), b"new");
    assert_eq!(std::fs::read(source).unwrap(), b"bad");
}

#[tokio::test]
async fn legacy_completed_remote_copy_does_not_require_original_file() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("gone");
    let store = Arc::new(Store::open_in_memory().unwrap());
    store
        .queue_outgoing(&outgoing("legacy", &[(&missing, 3)]), "now")
        .unwrap();
    let lid = store.message("legacy").unwrap().unwrap().attachments[0]
        .local_id
        .clone();
    store
        .set_upload(&lid, "uploaded", "complete", "http://hub")
        .unwrap();
    store.set_state("legacy", "sending", None).unwrap();
    let e = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: None,
        },
    );
    let m = e
        .snapshot_legacy(store.message("legacy").unwrap().unwrap(), "http://hub")
        .await
        .unwrap();
    assert_eq!(m.attachments[0].hub_id.as_deref(), Some("complete"));
    assert!(m.attachments[0].staged_path.is_none());
    assert!(e.snapshot_legacy(m, "http://different-hub").await.is_err());
    assert_eq!(store.message("legacy").unwrap().unwrap().state, "failed");
    assert_eq!(
        store.pending_transfer_failures(u64::MAX / 2).unwrap().len(),
        1
    );
}

#[tokio::test(flavor = "current_thread")]
async fn legacy_preparation_cannot_revive_cancelled_or_deleted_message() {
    for deleted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("original");
        std::fs::write(&source, b"abc").unwrap();
        let store = Arc::new(Store::open_in_memory().unwrap());
        store
            .queue_outgoing(&outgoing("legacy", &[(&source, 3)]), "now")
            .unwrap();
        let lid = store.message("legacy").unwrap().unwrap().attachments[0]
            .local_id
            .clone();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let e = staged_engine(
            store.clone(),
            StageHost {
                dir: dir.path().into(),
                gate: Some((entered_tx, Mutex::new(release_rx))),
            },
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
        let url = client.address().to_string();
        let worker = e.clone();
        let task =
            tokio::spawn(async move { worker.send_one_on("legacy", (url, client, 1024)).await });
        tokio::time::timeout(Duration::from_secs(3), async {
            while entered_rx.try_recv().is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        if deleted {
            e.delete_message("legacy").await.unwrap();
        } else {
            e.cancel_transfer(&lid).unwrap();
            assert!(e.retry("legacy").is_err());
        }
        release_tx.send(()).unwrap();
        assert!(task.await.unwrap().unwrap());
        assert!(e.send_writers.lock().unwrap().is_empty());
        if !deleted {
            let m = store.message("legacy").unwrap().unwrap();
            assert_eq!(m.state, "failed");
            assert_eq!(m.attachments[0].state, "cancelled");
            assert!(m.attachments[0].staged_path.is_none());
        }
        assert_eq!(
            std::fs::read_dir(dir.path().join("private-outbox"))
                .unwrap()
                .count(),
            0
        );
        assert_eq!(std::fs::read(&source).unwrap(), b"abc");
        assert!(store
            .pending_transfer_failures(u64::MAX / 2)
            .unwrap()
            .is_empty());
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn legacy_sender_starts_new_session_and_uploads_snapshot_after_source_changes() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    let size = RESUMABLE_MIN as usize;
    std::fs::write(&source, vec![7u8; size]).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    store
        .queue_outgoing(&outgoing("legacy", &[(&source, size as u64)]), "now")
        .unwrap();
    let lid = store.message("legacy").unwrap().unwrap().attachments[0]
        .local_id
        .clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap();
    let client = HubClient::new(address);
    let url = client.address().to_string();
    store
        .set_upload(&lid, "uploading", "untrusted-old-session", &url)
        .unwrap();
    store
        .upload_checkpoint(&lid, &url, "untrusted-old-session", 4096)
        .unwrap();
    let e = staged_engine(
        store.clone(),
        StageHost {
            dir: dir.path().into(),
            gate: None,
        },
    );
    e.hubs.lock().unwrap().insert(
        url.clone(),
        HubRuntime {
            client: client.clone(),
            read_grant: None,
            status: HubStatus { hub_id: None, slug: None, max_feed_history: None,
                url: url.clone(),
                name: "mock".into(),
                state: HubState::Connected,
                error: None,
                retry_at_ms: None,
                max_attachment_bytes: 1073741824,
                features: vec!["uploads".into()],
                version: None,
                answered_ms: None,
                waiting_since_ms: None,
                translation: None, clock_offset_ms: None, supports_reactions_cached: false,
                secure: false, has_token: false, token_hint: None, token_error: None,
            },
            retry_now: Arc::new(Notify::new()),
            kick: Arc::new(Notify::new()), fill: Arc::new(Notify::new()),
            stop: CancelFlag::default(),
        },
    );
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        assert!(
            request(&mut socket).await.starts_with("POST /api/uploads "),
            "legacy partial must never be resumed"
        );
        std::fs::write(&source, vec![9u8; size]).unwrap();
        response(
            &mut socket,
            200,
            serde_json::json!({"id":"fresh","bytes":size,"offset":0,"complete":false}),
        )
        .await;
        drop(socket);
        let (mut socket, _) = listener.accept().await.unwrap();
        assert!(request(&mut socket)
            .await
            .starts_with("GET /api/uploads/fresh "));
        response(
            &mut socket,
            200,
            serde_json::json!({"id":"fresh","bytes":size,"offset":0,"complete":false}),
        )
        .await;
        drop(socket);
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut headers = Vec::new();
        while !headers.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            socket.read_exact(&mut b).await.unwrap();
            headers.push(b[0]);
            assert!(headers.len() < 16384);
        }
        let headers = String::from_utf8(headers).unwrap();
        assert!(headers.starts_with("PATCH /api/uploads/fresh?offset=0 "));
        let length: usize = headers
            .lines()
            .find_map(|l| {
                l.split_once(':')
                    .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                    .map(|(_, v)| v.trim().parse().unwrap())
            })
            .unwrap();
        assert_eq!(length, size);
        let mut bytes = vec![0; length];
        socket.read_exact(&mut bytes).await.unwrap();
        assert!(bytes.iter().all(|b| *b == 7));
        response(&mut socket, 503, serde_json::json!({"detail":"try again"})).await;
        drop(socket);
        assert!(
            tokio::time::timeout(Duration::from_millis(75), listener.accept())
                .await
                .is_err(),
            "message must stay queued on incomplete upload"
        );
    });
    assert!(!tokio::time::timeout(
        Duration::from_secs(5),
        e.send_one_on("legacy", (url, client, 2 * size as u64))
    )
    .await
    .unwrap()
    .unwrap());
    server.await.unwrap();
    let m = store.message("legacy").unwrap().unwrap();
    assert_eq!(m.state, "queued");
    assert_eq!(m.attachments[0].hub_id.as_deref(), Some("fresh"));
    assert!(m.attachments[0].staged_path.is_some());
}

#[tokio::test]
async fn lifecycle_pause_closes_upload_without_cancelling_or_notifying() {
    for whole_engine in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("source");
        std::fs::write(&file, b"abc").unwrap();
        let store = Arc::new(Store::open_in_memory().unwrap());
        store
            .queue_outgoing(&outgoing("file", &[(&file, 3)]), "now")
            .unwrap();
        let e = staged_engine(
            store.clone(),
            StageHost {
                dir: dir.path().into(),
                gate: None,
            },
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            HubClient::new(HubAddress::parse(&listener.local_addr().unwrap().to_string()).unwrap());
        let url = client.address().to_string();
        let (entered, wait) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            assert!(request(&mut socket)
                .await
                .starts_with("POST /api/attachments"));
            entered.send(()).unwrap();
            let mut b = [0];
            assert_eq!(socket.read(&mut b).await.unwrap(), 0);
        });
        let pause = async {
            wait.await.unwrap();
            if whole_engine {
                e.set_suspended(true);
            } else {
                e.set_files_paused(true);
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(e.send_one_on("file", (url, client, 1024)), pause)
        })
        .await
        .unwrap();
        assert!(matches!(result, Err(Error::FilePaused)));
        server.await.unwrap();
        let m = store.message("file").unwrap().unwrap();
        assert_eq!(m.state, "queued");
        assert_eq!(m.attachments[0].state, "pending");
        assert!(m.attachments[0].staged_path.is_some());
        assert!(store
            .pending_transfer_failures(u64::MAX / 2)
            .unwrap()
            .is_empty());
        assert!(e.transfers.lock().unwrap().is_empty());
        assert!(e.send_writers.lock().unwrap().is_empty());
    }
}

#[test]
fn file_lifetime_work_survives_reopen_and_excludes_terminal_mail() {
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("lifetime.db");
    let store=Store::open(&path).unwrap();
    assert!(!store.pending_file_work().unwrap());
    let mut msg=outgoing("lifetime",&[]);
    store.queue_outgoing(&msg,"2026-10-11T06:50:00Z").unwrap();
    assert!(!store.pending_file_work().unwrap());
    rusqlite::Connection::open(&path).unwrap().execute("UPDATE messages SET body=?1 WHERE id='lifetime'",["x".repeat(BODY_INLINE_MAX as usize+1)]).unwrap();
    assert!(store.pending_file_work().unwrap());
    rusqlite::Connection::open(&path).unwrap().execute("UPDATE messages SET state='failed' WHERE id='lifetime'",[]).unwrap();
    assert!(!store.pending_file_work().unwrap());
    msg.id="file-lifetime".into();
    msg.attachments.push(crate::store::NewAttachment{name:"a".into(),bytes:3,source:"original".into()});
    store.queue_outgoing(&msg,"2026-10-11T06:50:00Z").unwrap();
    drop(store);
    let store=Store::open(&path).unwrap();
    assert!(store.pending_file_work().unwrap());
    rusqlite::Connection::open(&path).unwrap().execute("UPDATE messages SET state='sent' WHERE id='file-lifetime'",[]).unwrap();
    assert!(!store.pending_file_work().unwrap());
    let a=store.message("file-lifetime").unwrap().unwrap().attachments.remove(0);
    store.begin_download(&a.local_id,"private.part","destination").unwrap();
    let db=rusqlite::Connection::open(&path).unwrap();
    for state in ["queued","running","paused","publishing","exporting"] {
        db.execute("UPDATE download_jobs SET state=?1,error=NULL",[state]).unwrap();
        assert!(store.pending_file_work().unwrap(),"{state}");
    }
    for state in ["done","failed","cancelled","expired"] {
        db.execute("UPDATE download_jobs SET state=?1",[state]).unwrap();
        assert!(!store.pending_file_work().unwrap(),"{state}");
    }
    db.execute("UPDATE download_jobs SET state='exporting',error='Retry needed'",[]).unwrap();
    assert!(!store.pending_file_work().unwrap());
}

#[tokio::test]
async fn file_lifetime_signals_follow_file_admission_and_controls_not_plain_mail() {
    use std::sync::atomic::{AtomicUsize,Ordering};
    struct LifetimeHost { dir:PathBuf, changes:Arc<AtomicUsize> }
    impl Host for LifetimeHost {
        fn event(&self,_:Event) {}
        fn file_work_changed(&self) { self.changes.fetch_add(1,Ordering::SeqCst); }
        fn open_source(&self,path:&str)->std::io::Result<std::fs::File> {std::fs::File::open(path)}
        fn download_dir(&self)->PathBuf {self.dir.join("downloads")}
        fn staging_dir(&self)->PathBuf {self.dir.join("outbox")}
    }
    let dir=tempfile::tempdir().unwrap();
    let store=Arc::new(Store::open(&dir.path().join("lifetime.db")).unwrap());
    let changes=Arc::new(AtomicUsize::new(0));
    let e=Engine::new(store.clone(),Identity::generate("lifetime-test").unwrap(),
        Profile{kind:"person".into(),org_name:String::new(),username:"test".into(),blurb:String::new()},
        Arc::new(LifetimeHost{dir:dir.path().into(),changes:changes.clone()}));
    e.send(outgoing("ordinary",&[])).await.unwrap();
    assert_eq!(changes.load(Ordering::SeqCst),0);
    let source=dir.path().join("selected");std::fs::write(&source,b"snapshot").unwrap();
    e.send(outgoing("with-file",&[(&source,8)])).await.unwrap();
    assert_eq!(changes.load(Ordering::SeqCst),1);
    assert!(store.pending_file_work().unwrap());
    let a=store.message("with-file").unwrap().unwrap().attachments.remove(0);
    e.cancel_transfer(&a.local_id).unwrap();
    assert_eq!(changes.load(Ordering::SeqCst),2);
    assert!(!store.pending_file_work().unwrap());
    e.retry("with-file").unwrap();
    assert_eq!(changes.load(Ordering::SeqCst),3);
    e.delete_message("with-file").await.unwrap();
    assert_eq!(changes.load(Ordering::SeqCst),4);
    assert!(!store.pending_file_work().unwrap());
}

#[tokio::test]
async fn admit_for_releases_staged_source_after_commit_and_preserves_referenced_or_failed_captures() {
    use std::collections::{HashMap, HashSet};
    struct CameraStageHost {
        dir: PathBuf,
        store: Arc<Store>,
        uri_to_file: Mutex<HashMap<String, PathBuf>>,
        draft_protected: Mutex<HashSet<String>>,
        released: Mutex<Vec<String>>,
    }
    impl Host for CameraStageHost {
        fn event(&self, _: Event) {}
        fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
            if let Some(p) = self.uri_to_file.lock().unwrap().get(source).cloned() {
                return std::fs::File::open(p);
            }
            std::fs::File::open(source)
        }
        fn download_dir(&self) -> PathBuf { self.dir.join("downloads") }
        fn staging_dir(&self) -> PathBuf { self.dir.join("outbox") }
        fn release_staged_source(&self, source: &str) {
            self.released.lock().unwrap().push(source.to_owned());
            // Verify SQLite already owns the committed staged snapshot before any cleanup runs.
            let committed = self.store.message("cam-sent").ok().flatten()
                .or_else(|| self.store.message("cam-draft").ok().flatten());
            assert!(committed.is_some(), "release_staged_source called before admission commit");
            if self.draft_protected.lock().unwrap().contains(source) {
                return;
            }
            if let Some(p) = self.uri_to_file.lock().unwrap().get(source).cloned() {
                if let Some(parent) = p.parent() {
                    let _ = std::fs::remove_dir_all(parent);
                }
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("cam.db")).unwrap());
    let cam_sent_dir = dir.path().join("cache/camera/u1");
    let cam_sent_file = cam_sent_dir.join("photo-20261207-143025.jpg");
    let cam_draft_dir = dir.path().join("cache/camera/u2");
    let cam_draft_file = cam_draft_dir.join("photo-20261207-143026.jpg");
    let cam_fail_dir = dir.path().join("cache/camera/u3");
    let cam_fail_file = cam_fail_dir.join("photo-20261207-143027.jpg");
    std::fs::create_dir_all(&cam_sent_dir).unwrap();
    std::fs::create_dir_all(&cam_draft_dir).unwrap();
    std::fs::create_dir_all(&cam_fail_dir).unwrap();
    let bytes_sent = b"\xff\xd8\xff\xe0camera-bytes-sent";
    let bytes_draft = b"\xff\xd8\xff\xe0camera-bytes-draft";
    let bytes_fail = b"\xff\xd8\xff\xe0camera-bytes-fail";
    std::fs::write(&cam_sent_file, bytes_sent).unwrap();
    std::fs::write(&cam_draft_file, bytes_draft).unwrap();
    std::fs::write(&cam_fail_file, bytes_fail).unwrap();

    let uri_sent = "content://dev.orgtree.hubchat.test.camera/camera/u1/photo-20261207-143025.jpg";
    let uri_draft = "content://dev.orgtree.hubchat.test.camera/camera/u2/photo-20261207-143026.jpg";
    let uri_fail = "content://dev.orgtree.hubchat.test.camera/camera/u3/photo-20261207-143027.jpg";

    let host = Arc::new(CameraStageHost {
        dir: dir.path().into(),
        store: store.clone(),
        uri_to_file: Mutex::new(HashMap::from([
            (uri_sent.to_owned(), cam_sent_file.clone()),
            (uri_draft.to_owned(), cam_draft_file.clone()),
            (uri_fail.to_owned(), cam_fail_file.clone()),
        ])),
        draft_protected: Mutex::new(HashSet::from([uri_draft.to_owned()])),
        released: Mutex::new(Vec::new()),
    });
    let engine = Engine::new(
        store.clone(),
        Identity::generate("cam-stage-test").unwrap(),
        Profile { kind: "person".into(), org_name: String::new(), username: "test".into(), blurb: String::new() },
        host.clone(),
    );

    // 1. Unreferenced capture: send staging commits its copy and immediately deletes cache/camera/u1.
    engine.send(NewOutgoing {
        id: "cam-sent".into(),
        peer: "peer.abcdef".into(),
        body: "photo".into(),
        kind: None,
        reply_to: None,
        attachments: vec![NewAttachment { name: "photo-20261207-143025.jpg".into(), bytes: bytes_sent.len() as u64, source: uri_sent.into() }],
    }).await.unwrap();
    let staged_copy = store.message("cam-sent").unwrap().unwrap().attachments[0].staged_path.clone().unwrap();
    assert_eq!(std::fs::read(&staged_copy).unwrap(), bytes_sent);
    assert!(!cam_sent_dir.exists(), "camera cache dir must be deleted immediately once staging owns its copy");

    // 2. Capture still referenced by another unsent draft: staging owns its copy AND original stays intact.
    engine.send(NewOutgoing {
        id: "cam-draft".into(),
        peer: "peer.abcdef".into(),
        body: "photo2".into(),
        kind: None,
        reply_to: None,
        attachments: vec![NewAttachment { name: "photo-20261207-143026.jpg".into(), bytes: bytes_draft.len() as u64, source: uri_draft.into() }],
    }).await.unwrap();
    assert!(cam_draft_file.exists(), "capture still referenced by an unsent draft must not be deleted");

    // 3. Failed prepare/admission (second file missing): never releases or deletes the capture.
    let err = engine.send(NewOutgoing {
        id: "cam-fail".into(),
        peer: "peer.abcdef".into(),
        body: "fail".into(),
        kind: None,
        reply_to: None,
        attachments: vec![
            NewAttachment { name: "photo-20261207-143027.jpg".into(), bytes: bytes_fail.len() as u64, source: uri_fail.into() },
            NewAttachment { name: "missing.bin".into(), bytes: 5, source: dir.path().join("nope.bin").to_string_lossy().into_owned() },
        ],
    }).await;
    assert!(err.is_err());
    assert!(cam_fail_file.exists(), "failed admission must not delete original camera capture");
    assert!(!host.released.lock().unwrap().iter().any(|s| s == uri_fail));
}

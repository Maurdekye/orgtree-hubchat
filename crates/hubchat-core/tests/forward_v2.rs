//! Forwarding end to end (docs/question-cards.md, "A forwarded message")
//! against a running scratch mail hub with the `meta` feature: bob sends
//! alex a message with a file; alex's pc, which never downloaded the file,
//! forwards it to carol and to dana. The file never comes to alex's pc: a
//! hub with `attachment-copy` copies it itself, and an older hub's file
//! passes through a hidden folder that is gone afterwards, never Downloads
//! (USER 2026-11-29 17:44Z). Carol, whose address book lists bob, sees who
//! wrote it; the hub holds a plain first line and a mark with no address in
//! it; alex's phone gets the same forward by sync; a forward of the forward
//! keeps bob as its author. Set HUBCHAT_V2_HUB to the hub's address; skipped
//! when unset. With HUBCHAT_V2_HUB2 (another hub) the second test forwards
//! from one hub to the other.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::forward::{who_of, HEAD};
use hubchat_core::hub::Profile;
use hubchat_core::hub_v2::Before;
use hubchat_core::store::{NewAttachment, NewOutgoing, Store};
use hubchat_core::{HubAddress, HubClient, Identity};

struct TestHost {
    events: Mutex<Vec<Event>>,
    downloads: PathBuf,
}

impl Host for TestHost {
    fn event(&self, ev: Event) {
        self.events.lock().unwrap().push(ev);
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.downloads.clone()
    }
}

fn device(me: &Identity, device_id: &str, dir: &std::path::Path) -> Arc<Engine> {
    let host = Arc::new(TestHost { events: Mutex::new(Vec::new()), downloads: dir.join(device_id) });
    let store = Arc::new(Store::open_in_memory().unwrap());
    // the shells keep the device's own address with the store
    store.set_meta("identity.address", &me.address()).unwrap();
    let profile = Profile { kind: "person".into(), org_name: me.id().into(), username: me.id().into(), blurb: String::new() };
    let e = Engine::new(store, me.clone(), profile, host);
    e.set_device(device_id, device_id);
    e
}

async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// What a user would find in the device's Downloads folder (the core's own
/// hidden folders start with a dot).
fn in_downloads(device: &std::path::Path) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(device) else { return Vec::new() };
    dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect()
}

/// Every file of `len` bytes anywhere under the device's folder.
fn files_of(device: &std::path::Path, len: u64) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![device.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if e.metadata().is_ok_and(|m| m.len() == len) {
                out.push(p);
            }
        }
    }
    out
}

fn uid(p: &str) -> String {
    format!("{p}{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forward_with_a_file_crosses_a_meta_hub() {
    let Ok(hub) = std::env::var("HUBCHAT_V2_HUB") else {
        eprintln!("SKIPPED: set HUBCHAT_V2_HUB to a scratch mail hub with the meta feature");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (alex, bob, carol, dana) = (
        Identity::generate("alex").unwrap(),
        Identity::generate("bob").unwrap(),
        Identity::generate("carol").unwrap(),
        Identity::generate("dana").unwrap(),
    );
    let a = device(&alex, "alex-pc", dir.path());
    let p = device(&alex, "alex-phone", dir.path());
    let b = device(&bob, "bob-pc", dir.path());
    let c = device(&carol, "carol-pc", dir.path());
    let d = device(&dana, "dana-pc", dir.path());
    let all = [&a, &p, &b, &c, &d];
    for e in all {
        e.start().unwrap();
        e.add_hub(&hub).unwrap();
    }
    for e in all {
        until("first sync done", 30, || e.hub_statuses().iter().any(|s| s.state == HubState::Connected && s.answered_ms.is_some())).await;
        assert!(e.hub_statuses()[0].features.iter().any(|f| f == "meta"), "the hub lists meta");
    }
    // everyone is on the one hub, so each address book lists the others
    until("carol's address book lists bob", 30, || c.store().directory().unwrap().iter().any(|x| x.address == bob.address())).await;

    // bob sends alex a chart
    let bytes: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
    let picked = dir.path().join("chart.bin");
    std::fs::write(&picked, &bytes).unwrap();
    let m1 = uid("m1-");
    b.send(NewOutgoing {
        id: m1.clone(),
        peer: alex.address(),
        body: "The **chart** for Monday".into(),
        kind: None,
        reply_to: None,
        attachments: vec![NewAttachment { name: "chart.bin".into(), bytes: bytes.len() as u64, source: picked.to_string_lossy().into_owned() }],
    })
    .await
    .unwrap();
    until("alex's pc gets the chart", 30, || a.store().message(&m1).unwrap().is_some_and(|m| m.attachments.len() == 1)).await;
    let got = a.store().message(&m1).unwrap().unwrap();
    assert_eq!(got.attachments[0].local_path, None, "the fixture: alex never downloaded it");
    let check = a.forward_check(std::slice::from_ref(&m1)).unwrap();
    assert_eq!((check[0].refused.clone(), check[0].files[0].state), (None, "hub"), "asked first: it is on the hub only");
    let copies = a.hub_statuses()[0].features.iter().any(|f| f == "attachment-copy");
    let pc = dir.path().join("alex-pc");
    assert!(files_of(&pc, bytes.len() as u64).is_empty(), "the fixture: none of the file is on alex's pc");

    // alex's pc forwards it to carol and to dana
    let (f1, f2) = (uid("f1-"), uid("f2-"));
    a.forward(&f1, &carol.address(), &m1).await.unwrap();
    a.forward(&f2, &dana.address(), &m1).await.unwrap();
    let original = a.store().message(&m1).unwrap().unwrap();
    assert_eq!(original.attachments[0].local_path, None, "forwarding downloaded the file to alex's pc");
    assert_eq!(in_downloads(&pc), Vec::<String>::new(), "forwarding put something in Downloads");
    assert_eq!(a.forward_check(std::slice::from_ref(&m1)).unwrap()[0].files[0].state, "hub", "the original is as it was");
    let queued = a.store().message(&f1).unwrap().unwrap();
    if copies {
        // the hub made the copy: not one byte of the file was on this device at any time
        assert!(files_of(&pc, bytes.len() as u64).is_empty(), "the file's bytes are on alex's pc: {:?}", files_of(&pc, bytes.len() as u64));
        let file = &queued.attachments[0];
        assert_eq!((file.source.clone(), file.staged_path.clone()), (None, None), "the forward's file has a copy on this device");
        assert_eq!(file.hub.as_deref(), original.attachments[0].hub.as_deref().or(original.hub.as_deref()), "the copy is on the hub the file is on");
        assert!(file.hub_id.is_some() && file.hub_id != original.attachments[0].hub_id, "the forward has a file of its own on the hub");
        println!("  ok  the hub copied the file: none of it came to the forwarder's device");
    } else {
        // an older hub: the bytes pass through the core's hidden folder (one prepared copy per forward, as for
        // any send), and the folder they were downloaded to is gone again
        assert!(files_of(&pc, bytes.len() as u64).len() <= 2, "the downloaded copy was left behind: {:?}", files_of(&pc, bytes.len() as u64));
        println!("  ok  a hub without attachment-copy: the file passed through a hidden folder, not Downloads");
    }

    // carol gets the text without the plain first line, the file, and who wrote it
    until("carol gets the forward", 30, || c.store().message(&f1).unwrap().is_some_and(|m| m.attachments.len() == 1)).await;
    let at_carol = c.store().message(&f1).unwrap().unwrap();
    assert_eq!((at_carol.body.as_str(), at_carol.peer.as_str(), at_carol.kind.clone(), at_carol.reply_to.clone()), ("The **chart** for Monday", alex.address().as_str(), None, None));
    let mark = at_carol.qa.forward.clone().expect("it arrives as a forward");
    assert_eq!(mark.from, Some(bob.address()), "carol's hub lists bob, so she is told he wrote it");
    assert!(mark.at.is_some());
    let lid = at_carol.attachments[0].local_id.clone();
    let path = c.download(&f1, &lid).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the forwarded file comes down whole");
    println!("  ok  the forward arrives with its file, and names its author to someone who knows him");

    // what the hub holds: a plain first line for every client, and a mark with no address in it
    let client = HubClient::new(HubAddress::parse(&hub).unwrap());
    let page = client.history(&carol, &alex.address(), &Before::Cursor(String::new()), 50).await.unwrap();
    let raw = page.messages.iter().find(|m| m.env.id == f1).expect("f1 in carol's history");
    assert_eq!(raw.env.body, format!("{HEAD}The **chart** for Monday"), "what a client without the mark reads");
    assert_eq!((raw.env.kind.clone(), raw.env.reply_to.clone()), (None, None));
    let meta = raw.env.meta.clone().expect("meta on a meta hub");
    let f = &meta["forward"];
    let salt = f["salt"].as_str().unwrap();
    assert_eq!(f["who"], who_of(salt, &bob.address()));
    assert_eq!((f["v"].as_i64(), f["head"].as_u64()), (Some(1), Some(HEAD.len() as u64)));
    let said = format!("{}{}", raw.env.body, meta);
    assert!(!said.contains(&bob.address()), "bob's address is nowhere in what travelled: {said}");
    // each forward has its own salt
    let page = client.history(&dana, &alex.address(), &Before::Cursor(String::new()), 50).await.unwrap();
    let raw2 = page.messages.iter().find(|m| m.env.id == f2).expect("f2 in dana's history");
    assert_ne!(raw2.env.meta.as_ref().unwrap()["forward"]["salt"], f["salt"]);
    println!("  ok  the hub holds a plain first line and a salted hash, never the author's address");

    // alex's phone gets the pc's forward by sync, marked the same
    until("alex's phone gets the forward", 30, || p.store().message(&f1).unwrap().is_some()).await;
    let phone = p.store().message(&f1).unwrap().unwrap();
    assert!(phone.outgoing);
    assert_eq!((phone.body.as_str(), phone.peer.as_str()), ("The **chart** for Monday", carol.address().as_str()));
    assert_eq!(phone.qa.forward.unwrap().from, Some(bob.address()));
    println!("  ok  the sender's other device shows the same forward");

    // carol forwards it on to dana: bob stays its author, and alex is not named
    let f3 = uid("f3-");
    c.forward(&f3, &dana.address(), &f1).await.unwrap();
    until("dana gets carol's forward", 30, || d.store().message(&f3).unwrap().is_some_and(|m| m.attachments.len() == 1)).await;
    let at_dana = d.store().message(&f3).unwrap().unwrap();
    assert_eq!((at_dana.body.as_str(), at_dana.peer.as_str()), ("The **chart** for Monday", carol.address().as_str()), "one first line, not two");
    let mark2 = at_dana.qa.forward.unwrap();
    assert_eq!((mark2.from, mark2.salt.as_deref()), (Some(bob.address()), Some(salt)), "the first origin is kept as it came");
    println!("  ok  a forward of a forward keeps the first author");

    for e in all {
        e.shutdown();
    }
}

/// A forward to a chat on ANOTHER hub: the file cannot be copied there by the
/// hub it is on, so it passes through this device, in a hidden folder that
/// is gone afterwards, and never through Downloads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forward_to_another_hub_keeps_the_file_out_of_downloads() {
    let (Ok(one), Ok(two)) = (std::env::var("HUBCHAT_V2_HUB"), std::env::var("HUBCHAT_V2_HUB2")) else {
        eprintln!("SKIPPED: set HUBCHAT_V2_HUB and HUBCHAT_V2_HUB2 to two scratch mail hubs");
        return;
    };
    assert_ne!(one, two, "two different hubs");
    let dir = tempfile::tempdir().unwrap();
    let (alex, bob, erin) = (Identity::generate("alex").unwrap(), Identity::generate("bob").unwrap(), Identity::generate("erin").unwrap());
    let a = device(&alex, "alex-pc", dir.path());
    let b = device(&bob, "bob-pc", dir.path());
    let e = device(&erin, "erin-pc", dir.path());
    // bob is on the first hub only, erin on the second only, alex on both
    for (who, hubs) in [(&a, vec![&one, &two]), (&b, vec![&one]), (&e, vec![&two])] {
        who.start().unwrap();
        for h in &hubs {
            who.add_hub(h).unwrap();
        }
        let n = hubs.len();
        until("first sync done", 30, || who.hub_statuses().iter().filter(|s| s.state == HubState::Connected && s.answered_ms.is_some()).count() == n).await;
    }
    until("alex's address book lists erin", 30, || a.store().directory().unwrap().iter().any(|x| x.address == erin.address())).await;

    let bytes: Vec<u8> = (0..52_345u32).map(|i| (i % 249) as u8).collect();
    let picked = dir.path().join("plan.bin");
    std::fs::write(&picked, &bytes).unwrap();
    let m1 = uid("m1-");
    b.send(NewOutgoing {
        id: m1.clone(),
        peer: alex.address(),
        body: "The plan".into(),
        kind: None,
        reply_to: None,
        attachments: vec![NewAttachment { name: "plan.bin".into(), bytes: bytes.len() as u64, source: picked.to_string_lossy().into_owned() }],
    })
    .await
    .unwrap();
    until("alex gets the plan", 30, || a.store().message(&m1).unwrap().is_some_and(|m| m.attachments.len() == 1)).await;
    let pc = dir.path().join("alex-pc");
    assert!(files_of(&pc, bytes.len() as u64).is_empty(), "the fixture: none of the file is on alex's pc");

    let f1 = uid("f1-");
    a.forward(&f1, &erin.address(), &m1).await.unwrap();
    let original = a.store().message(&m1).unwrap().unwrap();
    assert_eq!(original.attachments[0].local_path, None, "forwarding marked the file as downloaded");
    assert_eq!(in_downloads(&pc), Vec::<String>::new(), "forwarding put something in Downloads");
    assert!(files_of(&pc, bytes.len() as u64).len() <= 1, "the downloaded copy was left behind: {:?}", files_of(&pc, bytes.len() as u64));
    until("erin gets the forward", 30, || e.store().message(&f1).unwrap().is_some_and(|m| m.attachments.len() == 1)).await;
    let got = e.store().message(&f1).unwrap().unwrap();
    assert_eq!(got.body, "The plan");
    let path = e.download(&f1, &got.attachments[0].local_id).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file crossed to the other hub whole");
    assert_eq!(in_downloads(&pc), Vec::<String>::new());
    println!("  ok  a forward to another hub: the file crossed, and nothing was put in the forwarder's Downloads");

    for x in [&a, &b, &e] {
        x.shutdown();
    }
}

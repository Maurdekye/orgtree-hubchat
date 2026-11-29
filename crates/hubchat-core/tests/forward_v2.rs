//! Forwarding end to end (docs/question-cards.md, "A forwarded message")
//! against a running scratch mail hub with the `meta` feature: bob sends
//! alex a message with a file; alex's pc, which never downloaded the file,
//! forwards it to carol and to dana. The file is downloaded first and goes
//! up again; carol, whose address book lists bob, sees who wrote it; the hub
//! holds a plain first line and a mark with no address in it; alex's phone
//! gets the same forward by sync; a forward of the forward keeps bob as its
//! author. Set HUBCHAT_V2_HUB to the hub's address; skipped when unset.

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
    assert_eq!((check[0].refused.clone(), check[0].files[0].state), (None, "hub"), "asked first: it will be downloaded");

    // alex's pc forwards it to carol and to dana
    let (f1, f2) = (uid("f1-"), uid("f2-"));
    a.forward(&f1, &carol.address(), &m1).await.unwrap();
    a.forward(&f2, &dana.address(), &m1).await.unwrap();
    let original = a.store().message(&m1).unwrap().unwrap();
    let saved = original.attachments[0].local_path.clone().expect("the file was downloaded first, as if alex had asked for it");
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    assert_eq!(a.forward_check(std::slice::from_ref(&m1)).unwrap()[0].files[0].state, "here");
    println!("  ok  a file that was only on the hub is downloaded first");

    // carol gets the text without the plain first line, the file, and who wrote it
    until("carol gets the forward", 30, || c.store().message(&f1).unwrap().is_some_and(|m| m.attachments.len() == 1)).await;
    let at_carol = c.store().message(&f1).unwrap().unwrap();
    assert_eq!((at_carol.body.as_str(), at_carol.peer.as_str(), at_carol.kind.clone(), at_carol.reply_to.clone()), ("The **chart** for Monday", alex.address().as_str(), None, None));
    let mark = at_carol.qa.forward.clone().expect("it arrives as a forward");
    assert_eq!(mark.from, Some(bob.address()), "carol's hub lists bob, so she is told he wrote it");
    assert!(mark.at.is_some());
    let lid = at_carol.attachments[0].local_id.clone();
    let path = c.download(&f1, &lid).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file went up again and comes down whole");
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

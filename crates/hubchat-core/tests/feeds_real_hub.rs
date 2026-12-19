//! Hubchat's feeds end to end against the REAL Mail hub (alpha finding #1,
//! 2026-12-18: Create answered "<hub> isn't connected." on a connected hub with
//! feeds, because nothing in Hubchat's feeds had ever met a real hub).
//!
//! - The hub is the `orgtree-mailhub` binary (integ/mailhub-2.11.0), started as a
//!   child process on loopback: `HUBCHAT_TEST_MAILHUB` names the executable.
//! - Its database is a private PostgreSQL started for the test from a template
//!   folder in the Mail hub's own `HUB_TEST_PG` form (PostgreSQL's `bin/` and an
//!   initdb'ed `template/data` with superuser `hubtest`, the password in
//!   `template/password.txt`; `tools/make-hub-test-pg.sh` of the feeds team makes
//!   one): `HUBCHAT_TEST_PG` names the folder. Each test copies the template,
//!   starts its own server on a free loopback port and makes a fresh database
//!   with the template's own `psql`.
//! - Either variable unset is a FAILURE with this message, never a skip: a test
//!   that silently does not run proves nothing (the old `tests/common` helper
//!   starts a Python hub that no longer exists, and its tests skip).
//! - Both children are stopped on every way out of a test (`Drop`, which also
//!   runs while a failing test unwinds), by their own handles. Run the test inside
//!   a kill-on-close Job (the team's `cargo-job.ps1`) so a killed run can't leave
//!   them behind.
//!
//! Two accounts, two engines, each with its own store on disk, connected through
//! the engine's real path (`add_hub`, what `hc_add_hub` calls). Nothing here
//! seeds the store: no `set_hub_feeds`. Every feed step goes through
//! `Engine::feed_call`, the dispatcher both shells route feed commands to
//! (src-tauri/src/commands.rs:1759, crates/hubchat-web/src/shell.rs), with the
//! command name and the argument object exactly as the shell builds them from
//! what `src/api.ts` sends; the api.ts line is cited beside each call. Answers are
//! read as the JSON the window gets.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hubchat_core::engine::{Engine, Event, Host, HubState};
use hubchat_core::hub::Profile;
use hubchat_core::store::Store;
use hubchat_core::Identity;
use serde_json::{json, Value};

// ---------------------------------------------------------------- the world

const NEED_HUB: &str = "set HUBCHAT_TEST_MAILHUB to the orgtree-mailhub executable of integ/mailhub-2.11.0 (dc445be or later) \
     to run the real-hub feed tests";
const NEED_PG: &str = "set HUBCHAT_TEST_PG to a folder in the Mail hub's HUB_TEST_PG form (PostgreSQL bin/ and an initdb'ed \
     template/data, superuser hubtest, password in template/password.txt; make one with the feeds team's \
     tools/make-hub-test-pg.sh) to run the real-hub feed tests";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn exe(bin: &Path, name: &str) -> PathBuf {
    bin.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() })
}

fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else {
            std::fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

/// A private PostgreSQL server for one test, from the template.
struct Pg {
    child: Option<Child>,
    bin: PathBuf,
    run: PathBuf,
    port: u16,
    password: String,
}

impl Pg {
    fn start(tag: &str) -> Pg {
        let root = PathBuf::from(std::env::var("HUBCHAT_TEST_PG").expect(NEED_PG));
        let bin = root.join("bin");
        let password = std::fs::read_to_string(root.join("template").join("password.txt"))
            .unwrap_or_else(|e| panic!("{NEED_PG}: template/password.txt: {e}"))
            .trim()
            .to_owned();
        let run = root.join("runs").join(format!("hc-{}-{tag}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
        copy_dir(&root.join("template").join("data"), &run.join("data")).expect("copy the template cluster");
        let port = free_port();
        let log = std::fs::File::create(run.join("postgres.log")).expect("postgres.log");
        let child = Command::new(exe(&bin, "postgres"))
            .arg("-D")
            .arg(run.join("data"))
            .args(["-p", &port.to_string(), "-c", "listen_addresses=127.0.0.1", "-c", "unix_socket_directories="])
            .args(["-c", "fsync=off", "-c", "synchronous_commit=off", "-c", "full_page_writes=off"])
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap_or_else(|e| panic!("start the test PostgreSQL ({}): {e}", bin.display()));
        let pg = Pg { child: Some(child), bin, run, port, password };
        let t0 = Instant::now();
        loop {
            let ok = Command::new(exe(&pg.bin, "pg_isready"))
                .args(["-h", "127.0.0.1", "-p", &port.to_string(), "-U", "hubtest", "-t", "5"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(60),
                "the test PostgreSQL never accepted connections (60 s):\n{}",
                tail(&pg.run.join("postgres.log"), 20)
            );
            std::thread::sleep(Duration::from_millis(250));
        }
        pg
    }

    /// A fresh empty database; its URL.
    fn database(&self, name: &str) -> String {
        let db = format!("hc_{name}_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
        let out = Command::new(exe(&self.bin, "psql"))
            .args(["-h", "127.0.0.1", "-p", &self.port.to_string(), "-U", "hubtest", "-d", "postgres", "-v", "ON_ERROR_STOP=1"])
            .args(["-c", &format!("CREATE DATABASE {db}")])
            .env("PGPASSWORD", &self.password)
            .env("PGCONNECT_TIMEOUT", "10")
            .output()
            .expect("run psql");
        assert!(out.status.success(), "CREATE DATABASE {db}: {}", String::from_utf8_lossy(&out.stderr));
        format!("postgres://hubtest:{}@127.0.0.1:{}/{db}", self.password, self.port)
    }
}

impl Drop for Pg {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = Command::new(exe(&self.bin, "pg_ctl"))
                .args(["stop", "-m", "immediate", "-D"])
                .arg(self.run.join("data"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = child.kill();
            let _ = child.wait();
        }
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.run).is_ok() || !self.run.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// The real hub as a child process on loopback.
struct RealHub {
    child: Option<Child>,
    /// `127.0.0.1:<port>`, what a person types into Add a hub.
    addr: String,
    logs: PathBuf,
    _data: tempfile::TempDir,
    /// What `restart` starts again: the executable, the database URL, the data folder, the port.
    again: (PathBuf, String, PathBuf, u16),
}

impl RealHub {
    async fn start(pg: &Pg, tag: &str) -> RealHub {
        let exe = PathBuf::from(std::env::var("HUBCHAT_TEST_MAILHUB").expect(NEED_HUB));
        assert!(exe.is_file(), "{NEED_HUB}: {} is not a file", exe.display());
        let db = pg.database(tag);
        let data = tempfile::tempdir().unwrap();
        let logs = data.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let hub_data = data.path().join("hub");
        std::fs::create_dir_all(&hub_data).unwrap();
        let port = free_port();
        let child = RealHub::spawn(&exe, &db, &hub_data, port, &logs);
        let mut hub = RealHub { child: Some(child), addr: format!("127.0.0.1:{port}"), logs, _data: data, again: (exe, db, hub_data, port) };
        hub.wait_healthy().await;
        hub
    }

    fn spawn(exe: &Path, db: &str, hub_data: &Path, port: u16, logs: &Path) -> Child {
        let log = |name: &str| std::fs::OpenOptions::new().create(true).append(true).open(logs.join(name)).unwrap();
        Command::new(exe)
            .arg("serve")
            .env("HUB_DATABASE_URL", &db)
            .env("HUB_DATA", &hub_data)
            .env("HUB_BIND", "127.0.0.1")
            .env("HUB_PORT", port.to_string())
            .env("HUB_NAME", "e2e-hub")
            .env("HUB_DB_POOL", "16")
            .env_remove("HUB_PUBLIC")
            .env_remove("HUB_SECURE")
            .stdin(Stdio::null())
            .stdout(log("hub.out"))
            .stderr(log("hub.err"))
            .spawn()
            .unwrap_or_else(|e| panic!("start {}: {e}", exe.display()))
    }

    /// Stop the hub and start it again on the same port, database and data folder.
    async fn restart(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let (exe, db, data, port) = self.again.clone();
        self.child = Some(RealHub::spawn(&exe, &db, &data, port, &self.logs));
        self.wait_healthy().await;
    }

    async fn wait_healthy(&mut self) {
        let hub = self;
        let client = hubchat_core::HubClient::new(hubchat_core::HubAddress::parse(&hub.addr).unwrap());
        let t0 = Instant::now();
        loop {
            if client.healthz().await.is_ok() {
                break;
            }
            if let Some(st) = hub.child.as_mut().unwrap().try_wait().unwrap() {
                panic!("the hub exited before it answered /healthz ({st}):\n{}", hub.tail());
            }
            assert!(t0.elapsed() < Duration::from_secs(60), "the hub never answered /healthz (60 s):\n{}", hub.tail());
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn tail(&self) -> String {
        format!("--- hub stderr ---\n{}\n--- hub stdout ---\n{}", tail(&self.logs.join("hub.err"), 30), tail(&self.logs.join("hub.out"), 15))
    }
}

impl Drop for RealHub {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The hub, then its database server: fields drop in this order.
struct World {
    hub: RealHub,
    _pg: Pg,
}

async fn world(tag: &str) -> World {
    let pg = Pg::start(tag);
    let hub = RealHub::start(&pg, tag).await;
    World { hub, _pg: pg }
}

// ---------------------------------------------------------------- a device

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

/// One person's device: an engine on its own store file.
struct Device {
    name: &'static str,
    engine: Arc<Engine>,
    host: Arc<TestHost>,
    id: Identity,
    db: PathBuf,
}

fn device(name: &'static str, dir: &Path) -> Device {
    let id = Identity::generate(name).unwrap();
    let db = dir.join(format!("{name}.db"));
    let (engine, host) = engine_on(name, &id, &db, dir);
    Device { name, engine, host, id, db }
}

fn engine_on(name: &str, id: &Identity, db: &Path, dir: &Path) -> (Arc<Engine>, Arc<TestHost>) {
    let downloads = dir.join(format!("{name}-downloads"));
    std::fs::create_dir_all(&downloads).unwrap();
    let host = Arc::new(TestHost { events: Mutex::new(Vec::new()), downloads });
    let store = Arc::new(Store::open(db).unwrap());
    // as the shell builds it (src-tauri/src/core.rs `profile_from_store`)
    let profile = Profile { kind: "person".into(), org_name: name.into(), username: id.id().to_owned(), blurb: String::new() };
    let engine = Engine::new(store, id.clone(), profile, host.clone());
    engine.start().unwrap();
    (engine, host)
}

impl Device {
    /// One feed command through the shells' dispatcher; the answer as the window gets it.
    async fn call(&self, cmd: &str, args: Value) -> Result<Value, String> {
        self.engine.feed_call(cmd, &args).await.map_err(|e| e.to_string())
    }

    async fn ok(&self, step: &str, cmd: &str, args: Value) -> Value {
        match self.call(cmd, args.clone()).await {
            Ok(v) => v,
            Err(e) => panic!("{step}: {}'s {cmd} {args} failed: {e}", self.name),
        }
    }

    /// The window's hub rows (`hc_state` → `hubs`, src-tauri/src/commands.rs:119).
    fn hubs(&self) -> Vec<Value> {
        self.engine.hub_statuses().iter().map(|h| serde_json::to_value(h).unwrap()).collect()
    }

    /// `api.feeds()` (api.ts:1066), the row of `key`.
    async fn feed_row(&self, key: &str) -> Option<Value> {
        let all = self.call("hc_feeds", json!({})).await.ok()?;
        all.as_array()?.iter().find(|f| f["key"] == key).cloned()
    }

    fn feed_events(&self, key: &str) -> usize {
        self.host.events.lock().unwrap().iter().filter(|e| matches!(e, Event::FeedIncoming { key: k, .. } if k == key)).count()
    }

    /// The feed_incoming events for `key`, oldest first: what a notification would say, and how many posts it
    /// stands for (the engine raises one per drain, for the last alerting post, with their `count`).
    fn alert_previews(&self, key: &str) -> Vec<(String, u64)> {
        self.host
            .events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                Event::FeedIncoming { key: k, preview, count, .. } if k == key => Some((preview.clone(), *count)),
                _ => None,
            })
            .collect()
    }

    async fn shut(self) -> (Identity, PathBuf) {
        self.engine.shutdown();
        (self.id, self.db)
    }
}

/// Wait until `$body` (an async block answering `Option`) has something; its value.
/// A macro so the block may borrow the test's locals.
macro_rules! until {
    ($what:expr, $secs:expr, $body:expr) => {
        until!($what, $secs, $body, async { String::new() })
    };
    // `$show`: an async block describing what there is instead, for the failure
    ($what:expr, $secs:expr, $body:expr, $show:expr) => {{
        let t0 = Instant::now();
        loop {
            if let Some(v) = $body.await {
                break v;
            }
            if t0.elapsed() >= Duration::from_secs($secs) {
                let seen: String = $show.await;
                panic!("timed out ({} s) waiting for {}; seen: {}", $secs, $what, seen);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }};
}

/// Connect a device to the hub the way Add a hub does (`api.addHub`, api.ts:1034 →
/// `hc_add_hub` → `Engine::add_hub`) and wait until its row says connected.
async fn connect(d: &Device, w: &World) -> Value {
    d.engine.add_hub(&w.hub.addr).unwrap_or_else(|e| panic!("{} adds the hub: {e}", d.name));
    let t0 = Instant::now();
    loop {
        if let Some(h) = d.hubs().into_iter().find(|h| h["state"] == json!(HubState::Connected)) {
            return h;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{} never connected: {:?}\n{}", d.name, d.hubs(), w.hub.tail());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn post_by_body<'a>(timeline: &'a Value, body: &str) -> Option<&'a Value> {
    timeline["posts"].as_array()?.iter().find(|p| p["body"] == body)
}

// ---------------------------------------------------------------- the scenario

/// What steps 1 to 5 leave for the steps after them.
struct Gate {
    /// The hub's URL as B's and A's rows name it.
    url: String,
    hub_id: String,
    key: String,
    first: &'static str,
    second: &'static str,
}

/// Steps 1 to 5. Faults that don't stop the scenario are collected in `faults` and fail the test at its end, so one
/// run shows them all.
async fn steps_1_to_5(w: &World, a: &Device, b: &Device, faults: &mut Vec<String>) -> Gate {
    // 1. A connects; the hub's row in the window's state carries the hub's id.
    let row = connect(a, w).await;
    let url = row["url"].as_str().unwrap().to_owned();
    // the hub's own word, read as plain JSON (not through the client under test)
    let healthz: Value = reqwest::get(format!("http://{}/healthz", w.hub.addr)).await.unwrap().json().await.unwrap();
    let real_id = healthz["hub_id"].as_str().expect("the real hub's /healthz names its hub_id").to_owned();
    let hub_id = match row.get("hub_id").and_then(Value::as_str) {
        Some(id) => {
            assert_eq!(id, real_id, "step 1: the row's hub_id is the hub's own: {row}");
            id.to_owned()
        }
        None => {
            faults.push(format!("step 1: the connected hub's row has no hub_id (api.ts:105 `HubStatus.hub_id`): {row}"));
            real_id
        }
    };
    if row.get("max_feed_history").and_then(Value::as_u64) != healthz["max_feed_history"].as_u64() {
        faults.push(format!(
            "step 1: the row's max_feed_history isn't the hub's {} (api.ts:108 `HubStatus.max_feed_history`): {row}",
            healthz["max_feed_history"]
        ));
    }
    assert!(
        row["features"].as_array().unwrap().iter().any(|f| f == "feeds"),
        "step 1: the hub's features lack feeds: {row}"
    );

    // 2. A's New chat path (NewChat.tsx:93-97): resolve a slug that doesn't exist, create it, open it.
    let slug = "build";
    // api.resolveFeed(hub, slug) (api.ts:1073), with the hub row's url as NewChat passes it
    let found = a.ok("step 2 resolve", "hc_resolve_feed", json!({ "hub": url, "slug": slug })).await;
    assert_eq!(found["result"], "missing", "step 2: a slug no one made resolves as missing: {found}");
    // api.openFeed(hub, slug, true, name) (api.ts:1081)
    let made = a.ok("step 2 create", "hc_open_feed", json!({ "hub": url, "slug": slug, "create": true, "name": "Build updates" })).await;
    assert_eq!(made["result"], "opened", "step 2: create opens the feed: {made}");
    let key = made["feed"]["key"].as_str().unwrap().to_owned();
    assert_eq!(key, format!("#{hub_id}/{slug}"), "step 2: the feed's key names the hub's id: {made}");
    assert_eq!(made["feed"]["pending_create"], true, "step 2: a new feed waits for its first post: {made}");
    // what the view does when it shows the feed: api.feedOpen(key) (api.ts:1089)
    a.ok("step 2 view", "hc_feed_open", json!({ "key": key })).await;

    // 3. A posts text: api.feedSend(post) (api.ts:1121), the post as the Composer builds it.
    let first = "First build is green";
    a.ok(
        "step 3",
        "hc_feed_send",
        json!({ "post": { "id": "a-post-1", "key": key, "body": first, "reply_to": null, "attachments": [] } }),
    )
    .await;
    // the view re-reads its timeline (api.feedTimeline, api.ts:1086) until the post is on the hub (no `state`)
    let sent = until!("step 3: A's first post on the hub", 20, async {
        let t = a.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        let p = post_by_body(&t, first)?.clone();
        if p.get("state").map_or(false, |s| s == "failed") {
            panic!("step 3: A's post failed: {p}");
        }
        p.get("state").is_none().then_some(p)
    }, async { format!("{:?}", a.call("hc_feed_timeline", json!({ "key": key })).await) });
    assert_eq!(sent["outgoing"], true, "step 3: {sent}");
    // K52: the hub took an own post while the window is read, in a feed A doesn't subscribe to, so the view calls
    // feedOpen once more (api.ts:1089; AGENTS.md, the open feed)
    a.ok("step 3 view", "hc_feed_open", json!({ "key": key })).await;
    let a_row = until!("step 3: A's list row shows the feed created and the post A saw", 10, async {
        a.feed_row(&key).await.filter(|r| r["pending_create"] == false && r["last"].is_object() && r["sort_at"].is_string())
    }, async { format!("{:?}", a.feed_row(&key).await) });
    assert_eq!(a_row["last"]["preview"], first, "step 3: the list row's preview: {a_row}");
    // "Inspecting or posting never changes whether you are subscribed" (feeds-design.md:121)
    assert_eq!(a_row["state"], "inspecting", "step 3: creating and posting subscribe no one: {a_row}");
    assert_eq!(a_row["empty"], false, "step 3: {a_row}");

    // 4. B connects, finds the feed (the list, then a search), opens it, reads the post, subscribes.
    connect(&b, &w).await;
    // api.findFeeds(q) (api.ts:1068): New chat's feed list with nothing typed, then with the name typed
    for q in ["", "bui"] {
        let s = b.ok("step 4 find", "hc_find_feeds", json!({ "q": q })).await;
        assert!(
            s["hits"].as_array().unwrap().iter().any(|h| h["key"] == key),
            "step 4: B's search for {q:?} lists the feed: {s}"
        );
        assert!(s["unavailable"].as_array().unwrap().is_empty(), "step 4: no hub is unavailable to B: {s}");
    }
    let s = b.ok("step 4 find", "hc_find_feeds", json!({ "q": "bui" })).await;
    let hit = s["hits"].as_array().unwrap().iter().find(|h| h["key"] == key).unwrap().clone();
    assert_eq!(hit["name"], "Build updates", "step 4: {hit}");
    // NewChat.tsx:158: api.openFeed(h.hub, h.slug) (api.ts:1081)
    let opened = b.ok("step 4 open", "hc_open_feed", json!({ "hub": hit["hub"], "slug": hit["slug"], "create": null, "name": null })).await;
    assert_eq!(opened["result"], "opened", "step 4: {opened}");
    assert_eq!(opened["feed"]["state"], "inspecting", "step 4: an opened feed is inspected first: {opened}");
    b.ok("step 4 view", "hc_feed_open", json!({ "key": key })).await;
    let t = until!("step 4: B reads A's post", 20, async {
        let t = b.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        post_by_body(&t, first).is_some().then_some(t)
    }, async { format!("{:?}", b.call("hc_feed_timeline", json!({ "key": key })).await) });
    let p = post_by_body(&t, first).unwrap();
    assert_eq!(p["outgoing"], false, "step 4: {p}");
    // api.feedSubscribe(key) (api.ts:1108)
    b.ok("step 4 subscribe", "hc_feed_subscribe", json!({ "key": key })).await;
    let b_row = until!("step 4: B's row subscribed", 10, async { b.feed_row(&key).await.filter(|r| r["state"] == "subscribed") }, async { format!("{:?}", b.feed_row(&key).await) });
    assert_eq!(b_row["unread"], 0, "step 4: what B has read isn't unread: {b_row}");

    // 5. A posts again; B hears it through its own sync without asking: the count, then read.
    let before = b.feed_events(&key);
    let second = "Second build is green too";
    a.ok(
        "step 5",
        "hc_feed_send",
        json!({ "post": { "id": "a-post-2", "key": key, "body": second, "reply_to": null, "attachments": [] } }),
    )
    .await;
    let b_row = until!("step 5: B's list row counts the new post", 30, async { b.feed_row(&key).await.filter(|r| r["unread"] == 1) }, async { format!("{:?}", b.feed_row(&key).await) });
    assert_eq!(b_row["last"]["preview"], second, "step 5: {b_row}");
    assert!(b.feed_events(&key) > before, "step 5: B's engine raised feed_incoming for the post (a notification)");
    // B opens the feed: the view calls feedOpen and then feedShown for the rows it drew (api.ts:1089, 1106)
    b.ok("step 5 view", "hc_feed_open", json!({ "key": key })).await;
    let t = until!("step 5: B's timeline has the new post", 20, async {
        let t = b.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        post_by_body(&t, second).is_some().then_some(t)
    }, async { format!("{:?}", b.call("hc_feed_timeline", json!({ "key": key })).await) });
    let id = post_by_body(&t, second).unwrap()["id"].as_str().unwrap().to_owned();
    b.ok("step 5 shown", "hc_feed_shown", json!({ "key": key, "ids": [id] })).await;
    until!("step 5: B's unread count back to 0", 20, async { b.feed_row(&key).await.filter(|r| r["unread"] == 0) }, async { format!("{:?}", b.feed_row(&key).await) });

    Gate { url, hub_id, key, first, second }
}

/// Steps 1 to 5: the gate for alpha.2.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn feeds_gate_create_post_find_subscribe_and_hear() {
    let w = world("gate").await;
    let dir = tempfile::tempdir().unwrap();
    let a = device("alice", dir.path());
    let b = device("bob", dir.path());
    let mut faults = Vec::new();
    steps_1_to_5(&w, &a, &b, &mut faults).await;
    let _ = (a.shut().await, b.shut().await);
    drop(w);
    assert!(faults.is_empty(), "faults found on the way:\n{}", faults.join("\n"));
}

/// A small PNG, base64 as the picture editor hands it over (`feedSetPicture`'s `data`).
fn png_b64() -> String {
    use base64::Engine as _;
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, 64, 64);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let px: Vec<u8> = (0..64 * 64).flat_map(|i| [(i % 256) as u8, 120, 200, 255]).collect();
        w.write_image_data(&px).unwrap();
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The window's timeline of a feed (api.feedTimeline, api.ts:1086); null when the call fails.
async fn timeline(d: &Device, key: &str) -> Value {
    d.call("hc_feed_timeline", json!({ "key": key })).await.unwrap_or(Value::Null)
}

fn post_by_id<'a>(timeline: &'a Value, id: &str) -> Option<&'a Value> {
    timeline["posts"].as_array()?.iter().find(|p| p["id"] == id)
}

/// Send one post the way the Composer does (api.feedSend, api.ts:1121) and wait until the hub has it; its row.
async fn post(d: &Device, key: &str, id: &str, body: &str, attachments: Value) -> Value {
    d.ok("send", "hc_feed_send", json!({ "post": { "id": id, "key": key, "body": body, "reply_to": null, "attachments": attachments } }))
        .await;
    until!(format!("{}'s post {id} on the hub", d.name), 30, async {
        let t = timeline(d, key).await;
        let p = t["posts"].as_array()?.iter().find(|p| p["body"] == body || (body.len() > 1000 && p["body_bytes"] == body.len()))?.clone();
        if p.get("state").map_or(false, |s| s == "failed") {
            panic!("{}'s post {id} failed: {p}", d.name);
        }
        p.get("state").is_none().then_some(p)
    }, async { format!("{}", timeline(d, key).await) })
}

/// A restarted engine reconnects by itself to the hubs its store saved.
async fn connect_saved(d: &Device, w: &World) {
    let t0 = Instant::now();
    while !d.hubs().iter().any(|h| h["state"] == json!(HubState::Connected)) {
        assert!(t0.elapsed() < Duration::from_secs(20), "{} never reconnected after the restart: {:?}\n{}", d.name, d.hubs(), w.hub.tail());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Steps 1 to 12 (11 and 12 run before 10, which unsubscribes B).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn feeds_whole_scenario_against_the_real_hub() {
    let w = world("whole").await;
    let dir = tempfile::tempdir().unwrap();
    let a = device("alice", dir.path());
    let b = device("bob", dir.path());
    let mut faults = Vec::new();
    let Gate { url, hub_id, key, first, second } = steps_1_to_5(&w, &a, &b, &mut faults).await;
    let a_addr = a.engine.me().address().to_string();
    let b_addr = b.engine.me().address().to_string();

    // 6. A's subscriber list (FeedInfo; api.feedSubscribers, api.ts:1114) shows B, and only B: A only inspects.
    let subs = a.ok("step 6", "hc_feed_subscribers", json!({ "key": key, "after": null })).await;
    let rows: Vec<&str> = subs["rows"].as_array().unwrap().iter().filter_map(|r| r["address"].as_str()).collect();
    assert_eq!(rows, vec![b_addr.as_str()], "step 6: the subscribers are B alone: {subs}");
    assert_eq!(subs["count"], 1, "step 6: {subs}");

    // 7. A post with a file; B downloads it (attops.ts:17 api.feedDownload(key, id, local_id), api.ts:1135).
    let src = dir.path().join("build.log");
    let payload: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&src, &payload).unwrap();
    let with_file = "The build log";
    post(&a, &key, "a-post-file", with_file, json!([{ "name": "build.log", "bytes": payload.len(), "source": src.to_string_lossy() }])).await;
    let on_b = until!("step 7: B has the post with its file", 30, async {
        let t = timeline(&b, &key).await;
        post_by_body(&t, with_file).filter(|p| p["files"].as_array().map_or(false, |f| f.len() == 1)).cloned()
    }, async { format!("{}", timeline(&b, &key).await) });
    let file = &on_b["files"][0];
    assert_eq!(file["name"], "build.log", "step 7: {on_b}");
    assert_eq!(file["bytes"], payload.len(), "step 7: {on_b}");
    let (post_id, local_id) = (on_b["id"].as_str().unwrap().to_owned(), file["local_id"].as_str().unwrap().to_owned());
    b.ok("step 7 download", "hc_feed_download", json!({ "key": key, "id": post_id, "file": local_id, "freshCopy": null })).await;
    let done = until!("step 7: B's download done", 30, async {
        let t = timeline(&b, &key).await;
        let f = post_by_id(&t, &post_id)?["files"][0].clone();
        (f["state"] == "done" && f["local_path"].is_string()).then_some(f)
    }, async { format!("{}", post_by_id(&timeline(&b, &key).await, &post_id).cloned().unwrap_or(Value::Null)) });
    let got = std::fs::read(done["local_path"].as_str().unwrap()).expect("step 7: read B's downloaded file");
    assert!(got == payload, "step 7: B's copy differs ({} bytes of {})", got.len(), payload.len());

    // A long text (over 64 KiB goes up as the post's body part) and its body (api.feedBody, api.ts:1134).
    let long = format!("Long release notes. {}", "All checks passed on every platform. ".repeat(2000));
    post(&a, &key, "a-post-long", &long, json!([])).await;
    let long_on_b = until!("step 7: B has the long post", 30, async {
        let t = timeline(&b, &key).await;
        t["posts"].as_array()?.iter().find(|p| p["body_bytes"] == long.len()).cloned()
    }, async { format!("{}", timeline(&b, &key).await) });
    let preview = long_on_b["body"].as_str().unwrap();
    assert!(!preview.is_empty() && long.starts_with(preview.trim_end_matches('…')), "step 7: B's preview is the text's start: {preview:.200}");
    let full = b.ok("step 7 body", "hc_feed_body", json!({ "key": key, "id": long_on_b["id"] })).await;
    assert!(full.as_str() == Some(long.as_str()), "step 7: B's full body differs ({} bytes)", full.as_str().map_or(0, str::len));

    // 8. A reaction: A reacts to its second post (api.feedReact, api.ts:1130); B, subscribed, sees it.
    let a_t = timeline(&a, &key).await;
    let a_second = post_by_body(&a_t, second).expect("step 8: A has its second post")["id"].as_str().unwrap().to_owned();
    let a_first = post_by_body(&a_t, first).expect("step 8: A has its first post")["id"].as_str().unwrap().to_owned();
    a.ok("step 8 react", "hc_feed_react", json!({ "key": key, "id": a_second, "emoji": "👍", "op": "add" })).await;
    until!("step 8: A's reaction applied on A", 20, async {
        let t = timeline(&a, &key).await;
        let p = post_by_id(&t, &a_second)?.clone();
        (p.get("pending_reactions").is_none() && p["reactions"].as_array()?.iter().any(|r| r["emoji"] == "👍" && r["mine"] == true)).then_some(p)
    }, async { format!("{}", post_by_id(&timeline(&a, &key).await, &a_second).cloned().unwrap_or_default()) });
    until!("step 8: B sees A's reaction", 20, async {
        let t = timeline(&b, &key).await;
        let p = post_by_body(&t, second)?.clone();
        p["reactions"].as_array()?.iter().any(|r| r["emoji"] == "👍" && r["count"] == 1 && r["mine"] == false).then_some(p)
    }, async { format!("{}", post_by_body(&timeline(&b, &key).await, second).cloned().unwrap_or_default()) });

    // A removes its first post (api.feedRemovePost, api.ts:1129): removed on both, its text gone.
    let b_first = post_by_body(&timeline(&b, &key).await, first).expect("step 8: B has the first post")["id"].as_str().unwrap().to_owned();
    a.ok("step 8 remove", "hc_feed_remove_post", json!({ "key": key, "id": a_first })).await;
    until!("step 8: the post removed on A", 20, async {
        let t = timeline(&a, &key).await;
        post_by_id(&t, &a_first).map_or(Some(Value::Null), |p| (p["removed"] == true && p["body"] != first).then(|| p.clone()))
    }, async { format!("{}", post_by_id(&timeline(&a, &key).await, &a_first).cloned().unwrap_or_default()) });
    until!("step 8: the post removed on B", 20, async {
        let t = timeline(&b, &key).await;
        post_by_id(&t, &b_first).map_or(Some(Value::Null), |p| (p["removed"] == true && p["body"] != first).then(|| p.clone()))
    }, async { format!("{}", post_by_id(&timeline(&b, &key).await, &b_first).cloned().unwrap_or_default()) });

    // Name and picture (FeedInfo; api.feedSetName, api.feedSetPicture, api.ts:1131-1132): B's row shows them, by A.
    a.ok("step 8 name", "hc_feed_set_name", json!({ "key": key, "name": "Build news" })).await;
    until!("step 8: B's row has the new name", 20, async {
        b.feed_row(&key).await.filter(|r| r["name"] == "Build news" && r["name_by"] == a_addr.as_str())
    }, async { format!("{:?}", b.feed_row(&key).await) });
    let pic = a.ok("step 8 picture", "hc_feed_set_picture", json!({ "key": key, "data": png_b64(), "crop": null })).await;
    assert!(pic.is_object(), "step 8: setting the picture answers the picture: {pic}");
    // The row draws it through useFeedPicture (pictures.ts:125), which asks api.feedPicture (api.ts:1118) only once the
    // row's `picture` names a revision and a sha256: B's engine fetches what the delivery's change announced, and B's
    // window makes no hc_feed_picture call here (lead m30c06907758b).
    let pictured = |r: &Value| r["picture"]["sha256"].is_string() && r["picture_by"] == a_addr.as_str();
    let row = until!("step 8: B's row has A's picture to draw", 20, async { b.feed_row(&key).await.filter(|r| pictured(r)) }, async {
        format!("{:?}", b.feed_row(&key).await)
    });
    let p = b.ok("step 8 picture on B", "hc_feed_picture", json!({ "key": key })).await;
    assert!(p["data"].is_string(), "step 8: B's kept picture serves the window: {p}");
    assert_eq!(p["sha256"], row["picture"]["sha256"], "step 8: {p}");
    // A clears it (K29: a clear has a revision, no sha256): B's row ends with that record, not the old picture.
    a.ok("step 8 clear", "hc_feed_set_picture", json!({ "key": key, "data": null, "crop": null })).await;
    until!("step 8: B's row has the cleared picture", 20, async {
        b.feed_row(&key).await.filter(|r| r["picture"].is_object() && r["picture"]["sha256"].is_null() && r["picture_by"] == a_addr.as_str())
    }, async { format!("{:?}", b.feed_row(&key).await) });

    // 9. A feed mention written by A (K18) opens on B: A makes #release and mentions it in #build.
    let made = a.ok("step 9 create", "hc_open_feed", json!({ "hub": url, "slug": "release", "create": true, "name": "Releases" })).await;
    let rkey = made["feed"]["key"].as_str().unwrap().to_owned();
    post(&a, &rkey, "a-post-release", "1.9.0 is out", json!([])).await;
    a.ok("step 9 picture", "hc_feed_set_picture", json!({ "key": rkey, "data": png_b64(), "crop": null })).await;
    let mention = a.feed_row(&rkey).await.expect("step 9: A lists #release")["mention"].as_str().unwrap().to_owned();
    assert_eq!(mention, format!("@feed:{}/release", &hub_id.replace('-', "")[..8]), "step 9: K18's form");
    let text = format!("Notes are in {mention}");
    post(&a, &key, "a-post-mention", &text, json!([])).await;
    until!("step 9: B has the mention post", 20, async { post_by_body(&timeline(&b, &key).await, &text).cloned() }, async {
        format!("{}", timeline(&b, &key).await)
    });
    // the chip asks the core (FeedMention.tsx: api.feedRefs, api.ts:1084) with the message's hub as `via`
    let b_url = b.hubs().into_iter().find_map(|h| h["url"].as_str().map(str::to_owned)).unwrap();
    let refs = b.ok("step 9 refs", "hc_feed_refs", json!({ "refs": [{ "mention": mention, "via": b_url }] })).await;
    let r = refs[0].clone();
    assert_eq!(r["status"], "found", "step 9: B's chip can open: {refs}");
    assert_eq!(r["key"], rkey.as_str(), "step 9: {refs}");
    assert_eq!(r["name"], "Releases", "step 9: {refs}");
    // a click: openFeedChip → api.openFeed(fhub, fslug) (FeedMention.tsx:134)
    let opened = b.ok("step 9 open", "hc_open_feed", json!({ "hub": r["hub"], "slug": "release", "create": null, "name": null })).await;
    assert_eq!(opened["result"], "opened", "step 9: {opened}");
    assert_eq!(opened["feed"]["state"], "inspecting", "step 9: a chip opens a feed inspected: {opened}");
    // #release had its picture before B ever heard of it: opening it brings it, with no delivery (B doesn't subscribe)
    until!("step 9: B's #release row has A's picture to draw", 20, async { b.feed_row(&rkey).await.filter(|r| pictured(r)) }, async {
        format!("{:?}", b.feed_row(&rkey).await)
    });

    // 11. A second device of B: the same identity on a fresh store, connected through add_hub (lead m3b50636b4667).
    // It learns the account's feeds from the hub alone (the first sync answer's feed news, one resolve per feed);
    // the test calls nothing but hc_feeds until the open below. What fails is collected.
    let b2 = {
        let db = dir.path().join("bob2.db");
        let (engine, host) = engine_on("bob2", &b.id, &db, dir.path());
        Device { name: "bob2", engine, host, id: b.id.clone(), db }
    };
    connect(&b2, &w).await;
    let t0 = Instant::now();
    let learned = |r: &Option<Value>, rr: &Option<Value>| {
        r.as_ref().is_some_and(|r| r["state"] == "subscribed" && r["name"] == "Build news")
            && rr.as_ref().is_some_and(|rr| rr["listed"] == true)
    };
    let (mut row2, mut rrow2) = (b2.feed_row(&key).await, b2.feed_row(&rkey).await);
    while !learned(&row2, &rrow2) && t0.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        (row2, rrow2) = (b2.feed_row(&key).await, b2.feed_row(&rkey).await);
    }
    if !learned(&row2, &rrow2) {
        faults.push(format!(
            "step 11: 20 s after connecting, B's second device doesn't hold #build subscribed as \"Build news\" and #release listed: #build {row2:?}, #release {rrow2:?}"
        ));
    }
    if let Some(row2) = &row2 {
        // read marks are per account: what B read on its first device is read on the second
        let t0 = Instant::now();
        let mut unread = (b.feed_row(&key).await.map(|r| r["unread"].clone()), row2["unread"].clone());
        while unread.0.as_ref() != Some(&unread.1) && t0.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let r2 = b2.feed_row(&key).await.map_or(Value::Null, |r| r["unread"].clone());
            unread = (b.feed_row(&key).await.map(|r| r["unread"].clone()), r2);
        }
        if unread.0.as_ref() != Some(&unread.1) {
            faults.push(format!("step 11: #build's unread differs: B's first device {:?}, its second {}", unread.0, unread.1));
        }
    }
    // the pictures, without asking: #build's cleared record, #release's picture (trigger three, and the state hint's heads)
    let t0 = Instant::now();
    let pictures = |r: &Option<Value>, rr: &Option<Value>| {
        r.as_ref().is_some_and(|r| r["picture"].is_object() && r["picture"]["sha256"].is_null())
            && rr.as_ref().is_some_and(|rr| pictured(rr))
    };
    let (mut row2, mut rrow2) = (b2.feed_row(&key).await, b2.feed_row(&rkey).await);
    while !pictures(&row2, &rrow2) && t0.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        (row2, rrow2) = (b2.feed_row(&key).await, b2.feed_row(&rkey).await);
    }
    if !pictures(&row2, &rrow2) {
        faults.push(format!(
            "step 11: B's second device lacks the pictures (#build's cleared record, #release's picture): #build {row2:?}, #release {rrow2:?}"
        ));
    }
    // the window opens #build there (api.feedOpen, api.ts:1089): the posts, with the removed one removed
    match b2.call("hc_feed_open", json!({ "key": key })).await {
        Err(e) => faults.push(format!("step 11: feedOpen on B's second device: {e}")),
        Ok(_) => {
            let t0 = Instant::now();
            let shows = |t: &Value| {
                post_by_body(t, second).is_some()
                    && post_by_body(t, with_file).is_some()
                    && post_by_id(t, &b_first).map_or(true, |p| p["removed"] == true && p["body"] != first)
            };
            let mut t2 = timeline(&b2, &key).await;
            while !shows(&t2) && t0.elapsed() < Duration::from_secs(20) {
                tokio::time::sleep(Duration::from_millis(100)).await;
                t2 = timeline(&b2, &key).await;
            }
            if !shows(&t2) {
                faults.push(format!("step 11: B's second device's #build timeline lacks the posts or shows the removed one: {t2}"));
            }
        }
    }

    // 12. 5b, "Only mentions and replies" (K56, K57; lead mcce5720c7b9c). Needs a Mail hub with `feed_references`:
    // against a hub without it, B's row says why and the call is refused, which this step reports as a failure.
    let row = b.feed_row(&key).await.expect("step 12: B lists #build");
    assert!(row["references_unavailable"].is_null(), "step 12: the hub offers the choice (it needs feed_references): {row}");
    assert_eq!(row["references_only"], false, "step 12: {row}");
    // B turns it on (the Subscribed menu: api.feedSetReferencesOnly, api.ts)
    b.ok("step 12 on", "hc_feed_set_references_only", json!({ "key": key, "on": true })).await;
    until!("step 12: B's row shows the choice", 10, async { b.feed_row(&key).await.filter(|r| r["references_only"] == true) }, async {
        format!("{:?}", b.feed_row(&key).await)
    });
    // the choice is the account's: B's second device hears it (the state hint) without asking
    until!("step 12: B's second device shows the choice", 20, async { b2.feed_row(&key).await.filter(|r| r["references_only"] == true) }, async {
        format!("{:?}", b2.feed_row(&key).await)
    });
    // A sends a plain post, then one that mentions B (K57: `@net:` and B's address)
    let base = b.feed_row(&key).await.unwrap();
    let (unread0, refs0) = (base["unread"].as_u64().unwrap(), base["unread_references"].as_u64().unwrap());
    let alerts0 = b.feed_events(&key);
    let plain = "A plain note under the choice";
    let to_b = format!("@net:{b_addr} can you check the nightly?");
    post(&a, &key, "a-post-plain-1", plain, json!([])).await;
    post(&a, &key, "a-post-mention-b", &to_b, json!([])).await;
    let row = until!("step 12: B's row counts both posts", 30, async {
        b.feed_row(&key).await.filter(|r| r["unread"].as_u64() == Some(unread0 + 2))
    }, async { format!("{:?}", b.feed_row(&key).await) });
    assert_eq!(row["unread_references"].as_u64(), Some(refs0 + 1), "step 12: of them one is a reference: {row}");
    until!("step 12: B is alerted for the mention", 10, async { (b.feed_events(&key) > alerts0).then_some(()) }, async {
        format!("{:?}", b.alert_previews(&key))
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    let said = b.alert_previews(&key)[alerts0..].to_vec();
    assert!(said.len() == 1 && said[0].0.contains("can you check the nightly"), "step 12: only the mention alerts B, the plain post doesn't: {said:?}");
    assert_eq!(said[0].1, 1, "step 12: the alert stands for the mention alone, the plain post isn't counted in it: {said:?}");
    // one more plain post while the choice is on, heard by B before the change (it must stay quiet after it)
    let quiet = "Another plain note, before the change";
    post(&a, &key, "a-post-plain-2", quiet, json!([])).await;
    until!("step 12: B's row counts the quiet post", 30, async {
        b.feed_row(&key).await.filter(|r| r["unread"].as_u64() == Some(unread0 + 3))
    }, async { format!("{:?}", b.feed_row(&key).await) });
    // B turns it off: what came before the change alerts nothing, a plain post after it alerts again
    let alerts1 = b.feed_events(&key);
    b.ok("step 12 off", "hc_feed_set_references_only", json!({ "key": key, "on": false })).await;
    until!("step 12: B's row shows all posts notify again", 10, async { b.feed_row(&key).await.filter(|r| r["references_only"] == false) }, async {
        format!("{:?}", b.feed_row(&key).await)
    });
    let after = "A plain note after the change";
    post(&a, &key, "a-post-plain-3", after, json!([])).await;
    until!("step 12: B is alerted for the plain post after the change", 30, async { (b.feed_events(&key) > alerts1).then_some(()) }, async {
        format!("{:?}", b.alert_previews(&key))
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    let said = b.alert_previews(&key)[alerts1..].to_vec();
    assert!(said.len() == 1 && said[0].0.contains(after), "step 12: only the post after the change alerts, nothing from before it: {said:?}");
    assert_eq!(said[0].1, 1, "step 12: the alert stands for that post alone, none from before the change is counted in it: {said:?}");
    until!("step 12: B's second device shows all posts notify again", 20, async { b2.feed_row(&key).await.filter(|r| r["references_only"] == false) }, async {
        format!("{:?}", b2.feed_row(&key).await)
    });
    let _ = b2.shut().await;

    // 10. B unsubscribes (api.feedUnsubscribe, api.ts:1110); B's engine restarts on the same store and keeps it all.
    b.ok("step 10", "hc_feed_unsubscribe", json!({ "key": key })).await;
    until!("step 10: B's row inspecting", 10, async { b.feed_row(&key).await.filter(|r| r["state"] == "inspecting") }, async {
        format!("{:?}", b.feed_row(&key).await)
    });
    let subs = a.ok("step 10", "hc_feed_subscribers", json!({ "key": key, "after": null })).await;
    assert_eq!(subs["count"], 0, "step 10: A's subscriber list is empty again: {subs}");
    let before_rows = b.call("hc_feeds", json!({})).await.unwrap();
    let before_posts = timeline(&b, &key).await["posts"].as_array().map_or(0, Vec::len);
    let (id, db) = b.shut().await;
    let (engine, host) = engine_on("bob", &id, &db, dir.path());
    let b = Device { name: "bob", engine, host, id, db };
    connect_saved(&b, &w).await;
    let row = b.feed_row(&key).await.unwrap_or_else(|| panic!("step 10: B lost #build on restart: {before_rows}"));
    assert_eq!(row["state"], "inspecting", "step 10: {row}");
    assert_eq!(row["name"], "Build news", "step 10: {row}");
    assert!(row["picture"].is_object(), "step 10: {row}");
    assert!(b.feed_row(&rkey).await.is_some_and(|r| r["listed"] == true), "step 10: B keeps #release listed");
    let after = b.call("hc_feed_timeline", json!({ "key": key })).await.unwrap();
    assert_eq!(after["posts"].as_array().map_or(0, Vec::len), before_posts, "step 10: B keeps the posts it had: {after}");
    // unsubscribed: a new post brings B no count and no notification
    let events = b.feed_events(&key);
    post(&a, &key, "a-post-after", "Nobody is told of this one", json!([])).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let row = b.feed_row(&key).await.unwrap();
    assert_eq!(row["unread"], 0, "step 10: an unsubscribed feed counts nothing: {row}");
    assert_eq!(b.feed_events(&key), events, "step 10: and notifies nothing");

    let _ = (a.shut().await, b.shut().await);
    drop(w);
    assert!(faults.is_empty(), "faults found on the way:\n{}", faults.join("\n"));
}

// ---------------------------------------------------------------- K66: the viewing room against the real hub

/// K66 (feed-view-addendum.md V6, Hubchat core, the whole path): B inspects
/// A's feed with its window on screen (`feedViewing`). A's new post, a
/// reaction and a withdrawal reach B's window with no `feedOpen` and no alert;
/// the post is unread and B's row doesn't move until B is shown it
/// (`feedShown`), which marks it by id; after the hub is stopped and started
/// again, what A posts reaches B's window too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn k66_an_open_inspected_feed_follows_the_real_hub() {
    let mut w = world("room").await;
    let dir = tempfile::tempdir().unwrap();
    let a = device("alice", dir.path());
    let b = device("bob", dir.path());
    let row = connect(&a, &w).await;
    assert!(row["features"].as_array().unwrap().iter().any(|f| f == "feed_view"), "the hub lists feed_view: {row}");
    let url = row["url"].as_str().unwrap().to_owned();
    let made = a.ok("create", "hc_open_feed", json!({ "hub": url, "slug": "build", "create": true, "name": "Build updates" })).await;
    let key = made["feed"]["key"].as_str().unwrap().to_owned();
    let send = |id: &'static str, body: &'static str| {
        let key = key.clone();
        let a = &a;
        async move { a.ok("A posts", "hc_feed_send", json!({ "post": { "id": id, "key": key, "body": body, "reply_to": null, "attachments": [] } })).await }
    };
    send("a-1", "First build is green").await;
    until!("A's first post on the hub", 20, async {
        let t = a.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        post_by_body(&t, "First build is green").filter(|p| p.get("state").is_none()).map(|_| ())
    });

    // B finds and opens it (inspecting), reads it, and its window is on screen
    connect(&b, &w).await;
    let hub_url = b.hubs()[0]["url"].as_str().unwrap().to_owned();
    let opened = b.ok("B opens", "hc_open_feed", json!({ "hub": hub_url, "slug": "build", "create": null, "name": null })).await;
    assert_eq!(opened["feed"]["state"], "inspecting", "{opened}");
    b.ok("B reads", "hc_feed_open", json!({ "key": key })).await;
    until!("B reads A's first post", 20, async {
        let t = b.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        post_by_body(&t, "First build is green").map(|_| ())
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let b_row = b.feed_row(&key).await.unwrap();
    b.ok("B's window on screen", "hc_feed_viewing", json!({ "key": key })).await;
    let in_b = |body: &'static str| {
        let key = key.clone();
        let b = &b;
        async move {
            let t = b.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
            post_by_body(&t, body).cloned()
        }
    };

    // A posts: it shows in B's window, unread, with no alert and B's row unmoved
    let t0 = Instant::now();
    send("a-2", "Second build is green").await;
    let p2 = until!("A's second post in B's open window", 15, in_b("Second build is green"), async {
        format!("{:?}", b.call("hc_feed_timeline", json!({ "key": key })).await)
    });
    let took = t0.elapsed();
    assert_eq!(p2["unread"], true, "unread until shown: {p2}");
    assert_eq!(b.feed_events(&key), 0, "no notification for an inspected feed");
    let still = b.feed_row(&key).await.unwrap();
    assert_eq!((&still["last"], &still["sort_at"], &still["unread"]), (&b_row["last"], &b_row["sort_at"], &b_row["unread"]), "B's row doesn't move");

    // a reaction and the withdrawal reach it too
    let first_id = until!("A's first post id", 10, async {
        let t = a.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        post_by_body(&t, "First build is green").and_then(|p| p["id"].as_str().map(str::to_owned))
    });
    a.ok("A reacts", "hc_feed_react", json!({ "key": key, "id": first_id, "emoji": "👍", "op": "add" })).await;
    until!("the reaction in B's window", 15, async {
        in_b("First build is green").await.filter(|p| p["reactions"].as_array().is_some_and(|r| !r.is_empty()))
    });
    let second_id = until!("A's second post id", 10, async {
        let t = a.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        post_by_body(&t, "Second build is green").filter(|p| p.get("state").is_none()).and_then(|p| p["id"].as_str().map(str::to_owned))
    });
    a.ok("A withdraws", "hc_feed_remove_post", json!({ "key": key, "id": second_id })).await;
    until!("the withdrawal in B's window", 15, async {
        let t = b.call("hc_feed_timeline", json!({ "key": key })).await.ok()?;
        t["posts"].as_array()?.iter().find(|p| p["id"] == second_id && p["removed"] == true).map(|_| ())
    });

    // a third post, shown to B: marked by id, and B's row shows it
    send("a-3", "Third build is green").await;
    let p3 = until!("A's third post in B's window", 15, in_b("Third build is green"));
    let p3_id = p3["id"].as_str().unwrap().to_owned();
    b.ok("B is shown it", "hc_feed_shown", json!({ "key": key, "ids": [p3_id] })).await;
    let marked = until!("B's row shows the post it was shown", 15, async {
        b.feed_row(&key).await.filter(|r| r["last"]["post_id"] == p3_id)
    }, async { format!("{:?}", b.feed_row(&key).await) });
    assert_eq!(marked["sort_at"], p3["at"], "and takes its post's time, not the hub's visit (K67): {marked}");
    assert_eq!(in_b("Third build is green").await.unwrap()["unread"], false);

    // the hub stops and starts again: what A posts after reaches B's open window
    w.hub.restart().await;
    send("a-4", "Fourth build, after the restart").await;
    until!("A's post after the restart in B's window", 40, in_b("Fourth build, after the restart"), async {
        format!("{:?}\n{}", b.call("hc_feed_timeline", json!({ "key": key })).await, w.hub.tail())
    });
    assert_eq!(b.feed_events(&key), 0, "still no notification");
    eprintln!("[k66] a post reached the open window in {} ms", took.as_millis());
    let _ = (a.shut().await, b.shut().await);
    drop(w);
}

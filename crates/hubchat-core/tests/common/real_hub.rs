//! A real Mail hub on loopback with a private PostgreSQL, for the tests that
//! need one (feeds_real_hub.rs's header says what the two variables name).
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const NEED_HUB: &str = "set HUBCHAT_TEST_MAILHUB to the orgtree-mailhub executable of integ/mailhub-2.11.0 (dc445be or later) \
     to run the real-hub feed tests";
pub const NEED_PG: &str = "set HUBCHAT_TEST_PG to a folder in the Mail hub's HUB_TEST_PG form (PostgreSQL bin/ and an initdb'ed \
     template/data, superuser hubtest, password in template/password.txt; make one with the feeds team's \
     tools/make-hub-test-pg.sh) to run the real-hub feed tests";

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

pub fn exe(bin: &Path, name: &str) -> PathBuf {
    bin.join(if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() })
}

pub fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

pub fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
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
pub struct Pg {
    child: Option<Child>,
    bin: PathBuf,
    run: PathBuf,
    port: u16,
    password: String,
}

impl Pg {
    pub fn start(tag: &str) -> Pg {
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
    pub fn database(&self, name: &str) -> String {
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
pub struct RealHub {
    child: Option<Child>,
    /// `127.0.0.1:<port>`, what a person types into Add a hub.
    pub addr: String,
    logs: PathBuf,
    _data: tempfile::TempDir,
    /// What `restart` starts again: the executable, the database URL, the data folder, the port.
    again: (PathBuf, String, PathBuf, u16),
    env: Vec<(&'static str, &'static str)>,
}

impl RealHub {
    pub async fn start(pg: &Pg, tag: &str) -> RealHub {
        RealHub::start_with(pg, tag, &[]).await
    }

    /// `start`, with more settings (`HUB_MULTIHUB`, which only hubs before 2.13 read).
    pub async fn start_with(pg: &Pg, tag: &str, env: &[(&'static str, &'static str)]) -> RealHub {
        RealHub::start_exe("HUBCHAT_TEST_MAILHUB", pg, tag, env).await
    }

    /// A 2.12 hub with delivery through several hubs switched off, which a later hub can't do
    /// (`HUBCHAT_TEST_MAILHUB_212` names its executable).
    #[allow(dead_code)]
    pub async fn start_single(pg: &Pg, tag: &str) -> RealHub {
        RealHub::start_exe("HUBCHAT_TEST_MAILHUB_212", pg, tag, &[("HUB_MULTIHUB", "0")]).await
    }

    async fn start_exe(var: &str, pg: &Pg, tag: &str, env: &[(&'static str, &'static str)]) -> RealHub {
        let exe = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("{var} is not set. {NEED_HUB}")));
        assert!(exe.is_file(), "{NEED_HUB}: {} is not a file", exe.display());
        let db = pg.database(tag);
        let data = tempfile::tempdir().unwrap();
        let logs = data.path().join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let hub_data = data.path().join("hub");
        std::fs::create_dir_all(&hub_data).unwrap();
        let port = free_port();
        let child = RealHub::spawn(&exe, &db, &hub_data, port, &logs, env);
        let mut hub = RealHub { child: Some(child), addr: format!("127.0.0.1:{port}"), logs, _data: data, again: (exe, db, hub_data, port), env: env.to_vec() };
        hub.wait_healthy().await;
        hub
    }

    pub fn spawn(exe: &Path, db: &str, hub_data: &Path, port: u16, logs: &Path, env: &[(&'static str, &'static str)]) -> Child {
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
            .env_remove("HUB_MULTIHUB")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(log("hub.out"))
            .stderr(log("hub.err"))
            .spawn()
            .unwrap_or_else(|e| panic!("start {}: {e}", exe.display()))
    }

    /// Every uploaded file is gone from this hub's disk (its database still lists them).
    #[allow(dead_code)]
    pub fn lose_files(&self) -> usize {
        fn clear(dir: &Path) -> usize {
            std::fs::read_dir(dir).unwrap().flatten().map(|e| if e.path().is_dir() { clear(&e.path()) } else { std::fs::remove_file(e.path()).is_ok() as usize }).sum()
        }
        clear(&self.again.2)
    }
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Stop the hub and start it again on the same port, database and data folder.
    pub async fn restart(&mut self) {
        self.stop();
        let (exe, db, data, port) = self.again.clone();
        self.child = Some(RealHub::spawn(&exe, &db, &data, port, &self.logs, &self.env));
        self.wait_healthy().await;
    }

    pub async fn wait_healthy(&mut self) {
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

    pub fn tail(&self) -> String {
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


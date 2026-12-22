//! One Hubchat device for a scripted end-to-end run: the real engine on its own
//! store file, driven by JSON lines. Orgtree's rig starts one per device
//! (tools/rig/proofs/multihub-hubchat.mjs in the Orgtree repository), so the two
//! apps' own code meets over real Mail hubs.
//!
//!     e2e_device --dir <folder> --id <hub address> --secret <secret> --device <id> [--name <shown name>]
//!
//! `--secret @<file>` reads it from a file, so it isn't on the command line.
//!
//! stdin, one per line: `{"n":1,"cmd":"chat","peer":"acme.a1b2c3"}`.
//! stdout, one per line: `{"n":1,"ok":<value>}`, `{"n":1,"error":"<why>"}`, and
//! `{"event":<Event>}` for what the shell would hear. The end of stdin ends it.
//! Synthetic accounts only.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use hubchat_core::engine::{Engine, Event, Host};
use hubchat_core::hub::Profile;
use hubchat_core::store::{NewAttachment, NewOutgoing, Store};
use hubchat_core::Identity;
use serde_json::{json, Value};

fn say(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

struct Lines {
    downloads: PathBuf,
}

impl Host for Lines {
    fn event(&self, ev: Event) {
        say(&json!({ "event": ev }));
    }
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.downloads.clone()
    }
}

fn given(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn arg(name: &str) -> String {
    given(name).unwrap_or_else(|| panic!("{name} is missing"))
}

async fn run(engine: &Arc<Engine>, q: &Value) -> Result<Value, String> {
    let s = |k: &str| q[k].as_str().unwrap_or_default();
    let e = |e: hubchat_core::Error| e.to_string();
    let v = |v: serde_json::Result<Value>| v.map_err(|e| e.to_string());
    Ok(match s("cmd") {
        "add_hub" => {
            engine.add_hub(s("address")).map_err(e)?;
            Value::Null
        }
        "hubs" => v(serde_json::to_value(engine.hub_statuses()))?,
        // what the window shows of a chat, and its badge
        "chat" => json!({
            "messages": v(serde_json::to_value(engine.chat(s("peer"), None, None, 200).map_err(e)?))?,
            "unread": engine.store().unread(s("peer")).map_err(e)?,
        }),
        "read" => {
            engine.mark_read(s("peer")).await.map_err(e)?;
            Value::Null
        }
        // the hub menu's choice for a contact (null: automatic)
        "send_hub" => {
            engine.set_send_hub(s("peer"), q["hub"].as_str()).map_err(e)?;
            Value::Null
        }
        // a click on a received file
        "download" => {
            engine.queue_download(s("id"), s("file")).map_err(e)?;
            Value::Null
        }
        "cancel" => {
            engine.cancel_message(s("id")).await.map_err(e)?;
            Value::Null
        }
        "message" => v(serde_json::to_value(engine.store().message(s("id")).map_err(e)?))?,
        "create_thread" => {
            let made = engine.create_thread(s("peer"), s("thread")).await.map_err(e)?;
            json!({ "existed": made.existed })
        }
        "set_thread_open" => {
            engine.set_thread_open(s("peer"), s("thread"), q["open"] == true).map_err(e)?;
            Value::Null
        }
        // what each of its hubs last said of the thread
        "thread_hubs" => {
            let hubs = engine.store().thread_hubs(s("peer"), s("thread")).map_err(e)?;
            hubs.iter().map(|h| json!({ "hub": h.hub, "open": h.open })).collect()
        }
        "threads" => v(serde_json::to_value(engine.threads().map_err(e)?))?,
        "send" => {
            let msg = NewOutgoing {
                id: s("id").into(),
                peer: s("peer").into(),
                body: s("body").into(),
                kind: None,
                reply_to: None,
                // paths on this computer
                attachments: q["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|path| {
                        let p = std::path::Path::new(path);
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let bytes = std::fs::metadata(p).map(|m| m.len()).map_err(|e| format!("{path}: {e}"))?;
                        Ok(NewAttachment { name, bytes, source: path.into() })
                    })
                    .collect::<Result<_, String>>()?,
            };
            engine.send(msg).await.map_err(e)?;
            Value::Null
        }
        other => return Err(format!("no command {other:?}")),
    })
}

#[tokio::main]
async fn main() {
    let dir = PathBuf::from(arg("--dir"));
    let downloads = dir.join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let mut secret = arg("--secret");
    if let Some(file) = secret.strip_prefix('@') {
        secret = std::fs::read_to_string(file).unwrap().trim().to_string();
    }
    let id = Identity::from_parts(&arg("--id"), &secret).unwrap();
    let store = Arc::new(Store::open(&dir.join("hubchat.db")).unwrap());
    // as the shell saves the account before it starts the engine: a hub's key is remembered for it
    store.set_meta("identity.address", &id.address()).unwrap();
    let profile = Profile { kind: "person".into(), org_name: given("--name").unwrap_or_else(|| "Pat Example".into()), username: arg("--id"), blurb: String::new() };
    let engine = Engine::new(store, id, profile, Arc::new(Lines { downloads }));
    let device = arg("--device");
    engine.set_device(&device, &device);
    engine.start().unwrap();
    say(&json!({ "event": "ready", "address": engine.me().address() }));

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    while let Some(line) = rx.recv().await {
        let q: Value = match serde_json::from_str(&line) {
            Ok(q) => q,
            Err(why) => {
                say(&json!({ "error": why.to_string() }));
                continue;
            }
        };
        match run(&engine, &q).await {
            Ok(ok) => say(&json!({ "n": q["n"], "ok": ok })),
            Err(why) => say(&json!({ "n": q["n"], "error": why })),
        }
    }
    engine.shutdown();
}

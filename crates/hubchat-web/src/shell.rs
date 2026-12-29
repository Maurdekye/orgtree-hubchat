//! The shell of Hubchat Web, without the browser: one store, one identity,
//! one engine, and the UI's commands answered from them.
//!
//! The commands have the SAME names and argument shapes as the apps' Tauri
//! commands (`src-tauri/src/commands.rs`), because the same UI calls them
//! through the same `src/api.ts` table: a command renamed there is renamed
//! here. Nothing in this module touches JavaScript, so its tests run
//! natively; `wasm.rs` wraps it for the browser.
//!
//! What a browser cannot do yet answers with a sentence the UI can show
//! (`NOT_YET`), never with a pretend success.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hubchat_core::engine::{Engine, Event, Host, Unreached};
use hubchat_core::hub::{Health, Profile};
use hubchat_core::questions::{Answer, QuestionMeta, ReplyMeta};
use hubchat_core::store::{NewOutgoing, Store};
use hubchat_core::{recovery, rt, HubAddress, Identity};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A command this shell does not do yet.
pub const NOT_YET: &str = "This isn't available in Hubchat Web yet.";

/// Spec R2.2: a page served over https may only call https.
pub const NEEDS_HTTPS: &str = "Hubchat Web can only reach a hub over HTTPS. Ask the hub's owner for its https:// address.";

/// Where events go: the event's name (`hc`, as the apps emit it) and its JSON.
pub type Sink = Arc<dyn Fn(&str, &str) + Send + Sync>;

pub(crate) type R<T> = Result<T, String>;

pub(crate) fn s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// This device had an identity, but its key is not in the browser's key
/// store (the lost-key screen).
#[derive(Clone, Serialize)]
pub struct KeyLost {
    address: Option<String>,
    unreadable: bool,
    /// Sign out of this device stopped partway (the key or the chats are
    /// still here): the screen offers to finish it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    signing_out: bool,
}

/// Sign out of this device has begun: set before the hubs are told and gone
/// with the wipe (as the apps' core.rs). A page opened while it is set never
/// starts the identity again (the hubs may already have dropped its device).
const SIGNING_OUT: &str = "signout.pending";

/// How long Sign out of this device waits for the hubs, all together.
const LEAVE_BUDGET: Duration = Duration::from_secs(20);

/// What taking an identity or starting over answers while Sign out of this device runs (as core.rs).
pub(crate) const STILL_SIGNING_OUT: &str = "Hubchat is still signing out of this device. Try again in a moment.";

/// `Engine::leave_hubs` within LEAVE_BUDGET; saved hubs that can't be read answer unknown_hubs, never
/// "all told".
async fn tell(e: &Engine, only: Option<Vec<String>>) -> Vec<Unreached> {
    e.leave_hubs(only.as_deref(), LEAVE_BUDGET).await.unwrap_or_else(|_| unknown_hubs())
}

/// The hubs a sign-out couldn't tell, as kept in the SIGNING_OUT mark (as core.rs): a list once they
/// were asked; "yes" while nobody knows which were told, so Try again asks them all.
fn mark_of(missed: &[Unreached]) -> String {
    if missed.iter().any(|u| u.url.is_empty()) { "yes".into() } else { serde_json::to_string(missed).unwrap_or_else(|_| "yes".into()) }
}

/// "Hubchat couldn't tell which hubs were told": an unnamed hub (src/lib/signOut.ts unreachedText).
fn unknown_hubs() -> Vec<Unreached> {
    vec![Unreached { url: String::new(), name: String::new() }]
}

/// Clears `Shell::signing_out_now` when the sign-out that set it ends, however it ends.
struct SigningOut<'a>(&'a AtomicBool);
impl Drop for SigningOut<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct ShellHost {
    sink: Sink,
    /// Where this shell's files are (`files.rs`): `/` of Hubchat Web's own
    /// files in a browser, a folder of their own in a test.
    root: PathBuf,
}

impl Host for ShellHost {
    fn event(&self, ev: Event) {
        if let Ok(json) = serde_json::to_string(&ev) {
            (self.sink)("hc", &json);
        }
    }
    // In a browser the core opens a source through its own file layer and
    // never asks for a `std::fs::File` (there is none in a page).
    #[cfg(target_arch = "wasm32")]
    fn open_source(&self, _source: &str) -> std::io::Result<std::fs::File> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, NOT_YET))
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn open_source(&self, source: &str) -> std::io::Result<std::fs::File> {
        std::fs::File::open(source)
    }
    fn download_dir(&self) -> PathBuf {
        self.root.join("downloads")
    }
    fn staging_dir(&self) -> PathBuf {
        self.root.join("outbox")
    }
}

/// An identity about to be taken on this device: the browser's key store
/// saves it first (`wasm.rs`), then `Shell::adopt` starts it, as the apps
/// save the key before they start the engine.
pub struct Adoption {
    pub me: Identity,
    pub brand_new: bool,
    pub(crate) meta: Vec<(&'static str, String)>,
    /// The hubs that come with it (a link, a key QR or a key file), added once it runs.
    pub(crate) hubs: Vec<String>,
}

pub struct Shell {
    store: Arc<Store>,
    engine: Mutex<Option<Arc<Engine>>>,
    host: Arc<ShellHost>,
    key_lost: Mutex<Option<KeyLost>>,
    /// What the browser calls this device ("Safari on iPhone").
    own_name: String,
    foreground: AtomicBool,
    open_chat: Mutex<Option<String>>,
    /// The link this browser is waiting on (`link.rs`): cancelled by a new one, Cancel or shutdown.
    pub(crate) link_stop: Mutex<Option<hubchat_core::hub::CancelFlag>>,
    /// What a link brought, until the user confirms or drops it. Memory only.
    pub(crate) pending: Mutex<Option<hubchat_core::link::Bundle>>,
    /// The hubs this page's server suggests (`hc_web_suggested_hubs`), which a link may be
    /// completed through (`link.rs`). Memory only: the page says them again at each start.
    pub(crate) suggested: Mutex<Vec<String>>,
    /// Set while Sign out of this device runs (its hub phase takes up to LEAVE_BUDGET): no identity is
    /// taken and nothing starts over meanwhile, and the sign-out isn't finished twice.
    signing_out_now: AtomicBool,
    /// The key of a sign-out that stopped partway (the page's key store still had it, or this page
    /// signed out with it): Try again asks the hubs that weren't told again. Memory only.
    leaving_key: Mutex<Option<Identity>>,
    /// Per-hub access tokens loaded from IndexedDB (`src/web/keys.ts`) and synced on change.
    pub(crate) hub_tokens: Mutex<std::collections::HashMap<String, String>>,
    /// Ephemeral per-hub access tokens entered/redeemed during device linking (P4).
    /// Held ONLY in memory until `hc_link_confirm`; dropped on cancel/discard.
    pub(crate) pending_tokens: Mutex<std::collections::HashMap<String, String>>,
    /// Set if IndexedDB failed to decrypt/parse saved hub tokens at boot.
    tokens_unreadable: Mutex<Option<String>>,
}

fn must_wipe(owner: Option<&str>, has_data: bool, new: &str, brand_new: bool) -> bool {
    has_data && owner.map_or(brand_new, |o| o != new)
}

/// A hub address a page can call: https anywhere, http only on this very
/// machine (which a browser treats as secure).
pub fn page_can_reach(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else { return url.starts_with("https://") };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

pub(crate) fn arg<T: DeserializeOwned>(args: &Value, name: &str) -> R<T> {
    let v = args.get(name).cloned().unwrap_or(Value::Null);
    serde_json::from_value(v).map_err(|e| format!("invalid args `{name}`: {e}"))
}

pub(crate) fn out<T: Serialize>(v: T) -> R<Value> {
    serde_json::to_value(v).map_err(s)
}

#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub(crate) enum Probe {
    Connected {
        url: String,
        name: String,
        max_attachment_bytes: u64,
        features: Vec<String>,
        version: Option<String>,
        orgs: Option<u64>,
        discovered: bool,
        secure: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        hub_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        token: Option<hubchat_core::hub::TokenProbe>,
    },
    Unreachable { url: String, error: String },
    NotAHub { url: String, error: String },
    Invalid { error: String },
}

/// What the composer sends (`hc_send`), as the apps' command takes it.
#[derive(Deserialize)]
struct SendRequest {
    #[serde(flatten)]
    msg: NewOutgoing,
    #[serde(default)]
    replies: Vec<String>,
    #[serde(default)]
    answers: Vec<Answer>,
    #[serde(default)]
    question: Option<QuestionMeta>,
    /// the thread the message was written in (`Thread.of`), as the window held it at Send
    #[serde(default)]
    of: Option<String>,
}

impl Shell {
    /// Open the shell on its store. `identity`: what the browser's key store
    /// holds, if anything. Without one, a store that belonged to an identity
    /// shows the lost-key screen.
    pub fn open(store: Arc<Store>, sink: Sink, own_name: &str, identity: Option<Identity>) -> R<Arc<Shell>> {
        Self::open_at(store, sink, own_name, identity, PathBuf::from("/"))
    }

    /// `open`, with preloaded per-hub access tokens from the browser's key store.
    pub fn open_with_tokens(
        store: Arc<Store>,
        sink: Sink,
        own_name: &str,
        identity: Option<Identity>,
        hub_tokens: std::collections::HashMap<String, String>,
        tokens_unreadable: Option<String>,
    ) -> R<Arc<Shell>> {
        Self::open_at_with_tokens(store, sink, own_name, identity, PathBuf::from("/"), hub_tokens, tokens_unreadable)
    }

    /// `open`, with this shell's files under `root`.
    pub fn open_at(store: Arc<Store>, sink: Sink, own_name: &str, identity: Option<Identity>, root: PathBuf) -> R<Arc<Shell>> {
        Self::open_at_with_tokens(store, sink, own_name, identity, root, std::collections::HashMap::new(), None)
    }

    fn open_at_with_tokens(
        store: Arc<Store>,
        sink: Sink,
        own_name: &str,
        identity: Option<Identity>,
        root: PathBuf,
        hub_tokens: std::collections::HashMap<String, String>,
        tokens_unreadable: Option<String>,
    ) -> R<Arc<Shell>> {
        let mut norm_tokens = std::collections::HashMap::new();
        for (k, v) in hub_tokens {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                continue;
            }
            let url = HubAddress::parse(&k).map(|a| a.to_string()).unwrap_or(k);
            norm_tokens.insert(url, trimmed.to_owned());
        }
        let shell = Arc::new(Shell {
            store,
            engine: Mutex::new(None),
            host: Arc::new(ShellHost { sink, root }),
            key_lost: Mutex::new(None),
            own_name: own_name.trim().to_owned(),
            foreground: AtomicBool::new(false),
            open_chat: Mutex::new(None),
            link_stop: Mutex::new(None),
            pending: Mutex::new(None),
            suggested: Mutex::new(Vec::new()),
            signing_out_now: AtomicBool::new(false),
            leaving_key: Mutex::new(None),
            hub_tokens: Mutex::new(norm_tokens),
            pending_tokens: Mutex::new(std::collections::HashMap::new()),
            tokens_unreadable: Mutex::new(tokens_unreadable),
        });
        match identity {
            // a sign-out that stopped partway: never resumed. Its screen offers Try again, which finishes
            // it (the page's key store is the page's to clear, wasm.rs, and opening is synchronous);
            // the apps finish it at start (core.rs load_key)
            Some(me) if shell.sign_out_pending() => {
                *shell.leaving_key.lock().unwrap() = Some(me);
                shell.stopped_signing_out();
            }
            Some(me) => shell.start_with(me)?,
            None => {
                *shell.key_lost.lock().unwrap() = shell.had_identity().then(|| KeyLost {
                    address: shell.store.meta("identity.address").ok().flatten(),
                    unreadable: false,
                    signing_out: shell.sign_out_pending(),
                });
            }
        }
        Ok(shell)
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// Where this shell's files are (`files.rs`).
    pub fn root(&self) -> &std::path::Path {
        &self.host.root
    }

    pub fn engine(&self) -> R<Arc<Engine>> {
        self.engine.lock().unwrap().clone().ok_or_else(|| "no identity yet".to_string())
    }

    /// One event to the page, under the name the apps emit it.
    pub(crate) fn emit(&self, name: &str, json: &str) {
        (self.host.sink)(name, json);
    }

    pub(crate) fn meta(&self, k: &str) -> String {
        self.store.meta(k).ok().flatten().unwrap_or_default()
    }

    fn had_identity(&self) -> bool {
        let has = |k: &str| self.store.meta(k).ok().flatten().is_some_and(|v| !v.is_empty());
        has("device.id") || has("identity.address")
    }

    pub(crate) fn device_name(&self) -> String {
        self.store.meta("device.name").ok().flatten().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            if self.own_name.is_empty() { "Hubchat Web".into() } else { self.own_name.clone() }
        })
    }

    fn start_with(&self, me: Identity) -> R<()> {
        let a = me.address();
        if self.store.meta("identity.address").ok().flatten().as_deref() != Some(a.as_str()) {
            let _ = self.store.set_meta("identity.address", &a);
        }
        *self.key_lost.lock().unwrap() = None;
        self.start_engine(me)
    }

    fn start_engine(&self, me: Identity) -> R<()> {
        let m = |k: &str| self.meta(k);
        let profile = Profile { kind: "person".into(), org_name: m("profile.name"), username: me.id().to_owned(), blurb: m("profile.about") };
        let engine = Engine::new(self.store.clone(), me, profile, self.host.clone());
        let saved_tokens = self.hub_tokens.lock().unwrap().clone();
        if !saved_tokens.is_empty() {
            engine.load_hub_tokens(saved_tokens);
        }
        // v2 hubs list each installation as a device: a stable id, a readable name
        let device_id = match self.store.meta("device.id").ok().flatten() {
            Some(id) => id,
            None => {
                let stamp: String = hubchat_core::engine::now().chars().filter(char::is_ascii_digit).take(14).collect();
                let id = format!("hc-{stamp}-{:04x}", rand::random::<u16>());
                self.store.set_meta("device.id", &id).map_err(s)?;
                id
            }
        };
        engine.set_device(&device_id, &self.device_name());
        engine.set_read_receipts(m("settings.read_receipts") != "off");
        engine.start().map_err(s)?;
        *self.engine.lock().unwrap() = Some(engine);
        Ok(())
    }

    /// Whether `cmd` takes an identity onto this device, and which: the
    /// caller saves the key, then calls `adopt`.
    pub fn plan_identity(&self, cmd: &str, args: &Value) -> R<Option<Adoption>> {
        let plan = match cmd {
            "hc_create_identity" => {
                let (id, name): (String, String) = (arg(args, "id")?, arg(args, "name")?);
                Adoption { me: Identity::generate(&id).map_err(s)?, brand_new: true, meta: vec![("profile.name", name.trim().to_owned())], hubs: Vec::new() }
            }
            "hc_restore_words" => {
                let words: String = arg(args, "words")?;
                Adoption { me: recovery::from_words(&words).map_err(s)?, brand_new: false, meta: vec![("recovery.saved", "yes".into())], hubs: Vec::new() }
            }
            // a link's review confirmed, a key QR, a key file
            _ => return self.plan_link(cmd, args),
        };
        if self.engine.lock().unwrap().is_some() {
            return Err("this device already has an identity".into());
        }
        if self.signing_out_now.load(Ordering::SeqCst) {
            return Err(STILL_SIGNING_OUT.into());
        }
        Ok(Some(plan))
    }

    /// Snapshot of persisted per-hub access tokens for `wasm.rs` IndexedDB sync.
    pub fn hub_tokens_snapshot(&self) -> std::collections::HashMap<String, String> {
        self.hub_tokens.lock().unwrap().clone()
    }

    pub(crate) fn set_hub_token_local(&self, url: &str, token: Option<String>) -> R<()> {
        let norm = HubAddress::parse(url).map_err(s)?.to_string();
        let trimmed = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        {
            let mut map = self.hub_tokens.lock().unwrap();
            match &trimmed {
                Some(t) => { map.insert(norm.clone(), t.clone()); }
                None => { map.remove(&norm); }
            }
        }
        *self.tokens_unreadable.lock().unwrap() = None;
        if let Ok(e) = self.engine() {
            e.set_hub_token(&norm, trimmed).map_err(s)?;
        }
        Ok(())
    }

    /// Take the identity (its key is saved): local data that belongs to
    /// another identity goes first (user 2026-10-10: a new identity must
    /// never inherit the old one's chats and hubs). Returns its address.
    pub fn adopt(&self, plan: Adoption) -> R<String> {
        if self.engine.lock().unwrap().is_some() {
            return Err("this device already has an identity".into());
        }
        if self.signing_out_now.load(Ordering::SeqCst) {
            return Err(STILL_SIGNING_OUT.into());
        }
        // a sign-out that stopped partway is finished first: its key was just replaced by this one
        // (the page's key store keeps one), and its data goes with the mark, so a later page can't
        // finish it by removing the identity taken now
        if self.sign_out_pending() {
            self.hub_tokens.lock().unwrap().clear();
            self.store.wipe().map_err(s)?;
            *self.leaving_key.lock().unwrap() = None;
        }
        let address = plan.me.address();
        let owner = self.store.meta("identity.address").ok().flatten();
        if must_wipe(owner.as_deref(), self.had_identity(), &address, plan.brand_new) {
            self.hub_tokens.lock().unwrap().clear();
            self.store.wipe().map_err(s)?;
        }
        for (k, v) in &plan.meta {
            self.store.set_meta(k, v).map_err(s)?;
        }
        let pending_toks = std::mem::take(&mut *self.pending_tokens.lock().unwrap());
        self.start_with(plan.me)?;
        if let Ok(e) = self.engine() {
            for h in &plan.hubs {
                let _ = e.add_hub(h);
            }
            for (url, tok) in pending_toks {
                if plan.hubs.iter().any(|h| HubAddress::parse(h).map(|a| a.to_string()).ok().as_deref() == Some(url.as_str())) {
                    let _ = self.set_hub_token_local(&url, Some(tok));
                }
            }
        }
        Ok(address)
    }

    /// The lost-key screen's Start over: this device's local data goes (the
    /// caller also clears the browser's key store).
    pub fn start_over(&self) -> R<()> {
        if self.engine.lock().unwrap().is_some() {
            return Err("this device already has an identity".into());
        }
        if self.signing_out_now.load(Ordering::SeqCst) {
            return Err(STILL_SIGNING_OUT.into());
        }
        self.hub_tokens.lock().unwrap().clear();
        self.pending_tokens.lock().unwrap().clear();
        *self.tokens_unreadable.lock().unwrap() = None;
        self.store.wipe().map_err(s)?;
        *self.key_lost.lock().unwrap() = None;
        Ok(())
    }

    /// Settings › Devices › Sign out of this device, in the apps' order: marked;
    /// every hub asked to forget this device and its push while the key can
    /// still sign; the engine stopped; then `clear_key` (the browser's key
    /// store, wasm.rs) and the local data. A step that fails leaves it
    /// stopped and marked: calling this again finishes it, and so does a page
    /// opened later. The answer: the hubs that weren't told.
    pub async fn sign_out_with<F, Fut>(&self, clear_key: F) -> R<Vec<String>>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = R<()>>,
    {
        if self.signing_out_now.swap(true, Ordering::SeqCst) {
            return Err(STILL_SIGNING_OUT.into());
        }
        let _running = SigningOut(&self.signing_out_now);
        let taken = {
            let mut slot = self.engine.lock().unwrap();
            if slot.is_some() {
                self.store.set_meta(SIGNING_OUT, "yes").map_err(s)?;
            }
            slot.take()
        };
        let missed = match taken {
            Some(e) => {
                if let Some(link) = self.link_stop.lock().unwrap().take() {
                    link.cancel();
                }
                *self.leaving_key.lock().unwrap() = Some(e.me().clone());
                let missed = tell(&e, None).await;
                e.shutdown();
                missed
            }
            // Try again on one that stopped partway: the hubs it couldn't tell are asked again while
            // the key is here; without it they are only named
            None if self.sign_out_pending() => {
                let kept: Option<Vec<Unreached>> = serde_json::from_str(&self.meta(SIGNING_OUT)).ok();
                let key = self.leaving_key.lock().unwrap().clone();
                match (key, self.store.meta("device.id").ok().flatten()) {
                    (Some(me), Some(device)) => {
                        let e = Engine::new(self.store.clone(), me, Profile::default(), self.host.clone());
                        let saved_tokens = self.hub_tokens.lock().unwrap().clone();
                        if !saved_tokens.is_empty() {
                            e.load_hub_tokens(saved_tokens);
                        }
                        e.set_device(&device, &self.device_name());
                        let only = kept.map(|k| k.into_iter().map(|u| u.url).collect::<Vec<_>>());
                        let missed = tell(&e, only).await;
                        e.shutdown();
                        missed
                    }
                    _ => kept.unwrap_or_else(unknown_hubs),
                }
            }
            None => return Err("no identity yet".into()),
        };
        let _ = self.store.set_meta(SIGNING_OUT, &mark_of(&missed));
        match clear_key().await.and_then(|_| self.store.wipe().map_err(s)) {
            Ok(()) => {
                self.hub_tokens.lock().unwrap().clear();
                self.pending_tokens.lock().unwrap().clear();
                *self.tokens_unreadable.lock().unwrap() = None;
                *self.key_lost.lock().unwrap() = None;
                *self.leaving_key.lock().unwrap() = None;
                Ok(missed.into_iter().map(|u| u.name).collect())
            }
            Err(e) => {
                self.stopped_signing_out();
                Err(format!("Hubchat couldn't finish signing out: {e}"))
            }
        }
    }

    fn sign_out_pending(&self) -> bool {
        self.store.meta(SIGNING_OUT).ok().flatten().is_some()
    }

    /// The screen that offers to finish a sign-out that stopped partway.
    fn stopped_signing_out(&self) {
        *self.key_lost.lock().unwrap() =
            Some(KeyLost { address: self.store.meta("identity.address").ok().flatten(), unreadable: false, signing_out: true });
    }

    fn state(&self) -> Value {
        let engine = self.engine().ok();
        let on = |k: &str| self.meta(k) != "off";
        json!({
            "me": engine.as_ref().map(|e| json!({
                "id": e.me().id(),
                "address": e.me().address(),
                "name": self.meta("profile.name"),
                "about": self.meta("profile.about"),
                "picture": self.store.picture_meta(&e.me().address()).ok().flatten(),
            })),
            "recovery_saved": self.meta("recovery.saved") == "yes",
            "read_receipts": on("settings.read_receipts"),
            "status": hubchat_core::engine::chosen_status(&self.store),
            "language": hubchat_core::engine::chosen_language(&self.store),
            // a browser shows notifications only through its push subscription: they are on
            // when it has one (off until the person turns them on)
            "notifications": { "enabled": engine.as_ref().is_some_and(|e| e.web_push().is_some()), "preview": on("settings.notify_preview"), "sound": false, "reactions": self.store.notify_reactions() },
            "stay_connected": null,
            "push": null,
            "file_background_hint": null,
            "device_name": self.device_name(),
            "device_maker": "",
            "hubs": engine.map(|e| e.hub_statuses()).unwrap_or_default(),
            "key_lost": self.key_lost.lock().unwrap().clone(),
            "key_restored": false,
            "tokens_unreadable": self.tokens_unreadable.lock().unwrap().clone(),
            // the layout; the page picks it by its own width (src/web/webApi.ts)
            "platform": "android",
            "shell": "web",
        })
    }

    fn discovery_with_token(&self, token: Option<String>) -> hubchat_core::link::Discovery {
        let store = self.store.clone();
        let engine = self.engine().ok();
        hubchat_core::link::Discovery::new(move |address| {
            hubchat_core::link::start_client_with_token(&store, address, token.clone(), || engine.clone())
        })
    }

    /// /healthz at `input` within `limit`. `name`: the hub that must answer. `origin`: the link
    /// this request belongs to (it ends with the link).
    pub(crate) async fn probe_with(&self, input: &str, name: Option<&str>, limit: Duration, origin: Option<hubchat_core::link::Reception>) -> Probe {
        self.probe_with_token(input, name, limit, origin, None).await
    }

    async fn probe_with_token(
        &self,
        input: &str,
        name: Option<&str>,
        limit: Duration,
        origin: Option<hubchat_core::link::Reception>,
        token: Option<String>,
    ) -> Probe {
        let addr = match HubAddress::parse(input) {
            Ok(a) => a,
            Err(e) => return Probe::Invalid { error: s(e) },
        };
        let url = addr.to_string();
        if !page_can_reach(&url) {
            return Probe::Invalid { error: NEEDS_HTTPS.into() };
        }
        let requests = match origin {
            Some(origin) => self.discovery_with_token(token).with_origin(origin),
            None => self.discovery_with_token(token),
        };
        let r: Result<hubchat_core::Result<Health>, _> = rt::time::timeout(limit, requests.health(addr)).await;
        match r {
            Err(_) => Probe::Unreachable { url, error: format!("no answer within {} s", limit.as_secs()) },
            Ok(Ok(h)) if name.is_some_and(|n| n != h.name) => Probe::NotAHub { url, error: format!("another hub answers there ({})", h.name) },
            Ok(Ok(h)) => Probe::Connected {
                url,
                max_attachment_bytes: h.max_attachment_bytes(),
                name: h.name,
                features: h.features,
                version: h.version,
                orgs: h.orgs,
                discovered: false,
                secure: h.secure,
                hub_id: h.hub_id,
                token: h.token,
            },
            Ok(Err(hubchat_core::Error::NotAHub(e))) => Probe::NotAHub { url, error: e },
            Ok(Err(e)) => Probe::Unreachable { url, error: s(e) },
        }
    }

    /// Check an address before adding it. A bare host is tried only where a
    /// page can reach it: over https, and on this machine's own ports.
    async fn probe_hub(&self, input: &str, token: Option<String>) -> Probe {
        let cands = match HubAddress::candidates(input) {
            Ok(c) => c,
            Err(e) => return Probe::Invalid { error: s(e) },
        };
        let urls: Vec<String> = cands.iter().map(|a| a.to_string()).filter(|u| page_can_reach(u)).collect();
        if urls.is_empty() {
            return Probe::Invalid { error: NEEDS_HTTPS.into() };
        }
        if cands.len() == 1 {
            return self.probe_with_token(&urls[0], None, Duration::from_secs(30), None, token).await;
        }
        // a bare host: each reachable address in turn, the likeliest first
        let mut first_failure = None;
        for u in &urls {
            match self.probe_with_token(u, None, Duration::from_secs(10), None, token.clone()).await {
                Probe::Connected { url, name, max_attachment_bytes, features, version, orgs, secure, hub_id, token, .. } => {
                    return Probe::Connected { url, name, max_attachment_bytes, features, version, orgs, discovered: true, secure, hub_id, token }
                }
                other => {
                    first_failure.get_or_insert(other);
                }
            }
        }
        first_failure.unwrap_or(Probe::Invalid { error: "no address answered".into() })
    }

    /// One command of the UI: the apps' name, the apps' arguments (as the
    /// page's `invoke` sends them, camelCase), the apps' answer.
    pub async fn call(self: &Arc<Self>, cmd: &str, args: &Value) -> R<Value> {
        let unit = |r: hubchat_core::Result<()>| r.map(|_| Value::Null).map_err(s);
        match cmd {
            // ------------------------------------------------------ state
            "hc_state" => Ok(self.state()),
            "hc_ui_state" => {
                let foreground: bool = arg(args, "foreground")?;
                let chat: Option<String> = arg(args, "chat")?;
                self.foreground.store(foreground, Ordering::Relaxed);
                if let Ok(e) = self.engine() {
                    e.set_active_thread(if foreground { chat.as_deref() } else { None });
                }
                *self.open_chat.lock().unwrap() = chat;
                Ok(Value::Null)
            }
            // --------------------------------------------------- identity
            "hc_check_id" => {
                let id: String = arg(args, "id")?;
                let r = hubchat_core::identity::validate_id(&id);
                Ok(json!({ "ok": r.is_ok(), "error": r.err().map(s), "max_len": recovery::MAX_ID_LEN }))
            }
            "hc_create_identity" | "hc_restore_words" => match self.plan_identity(cmd, args)? {
                // a caller without a key store of its own (tests)
                Some(plan) => out(self.adopt(plan)?),
                None => Err(NOT_YET.into()),
            },
            "hc_start_over" => self.start_over().map(|_| Value::Null),
            // a caller without a key store of its own (tests); the page's goes first (wasm.rs)
            "hc_sign_out" => out(self.sign_out_with(|| async { Ok(()) }).await?),
            "hc_retry_key" | "hc_key_restored_seen" => Ok(Value::Null),
            "hc_recovery_words" => out(recovery::to_words(self.engine()?.me()).map_err(s)?),
            // The apps write the recovery file themselves (`hc_save_recovery`); a
            // page cannot, so it gets the same text and hands it to the browser
            // (src/web/webApi.ts), then says `hc_recovery_saved`.
            "hc_recovery_file" => {
                let e = self.engine()?;
                let text = recovery::to_file(e.me(), &hubchat_core::engine::now()).map_err(s)?;
                Ok(json!({ "name": format!("hubchat-recovery-{}.txt", e.me().id()), "text": text }))
            }
            "hc_recovery_saved" => unit(self.store.set_meta("recovery.saved", "yes")),
            "hc_set_profile" => {
                let (name, about): (String, String) = (arg(args, "name")?, arg(args, "about")?);
                self.store.set_meta("profile.name", name.trim()).map_err(s)?;
                self.store.set_meta("profile.about", about.trim()).map_err(s)?;
                unit(self.engine()?.set_profile(name.trim(), about.trim()).await)
            }
            "hc_picture" => {
                let peer: String = arg(args, "peer")?;
                out(self.engine()?.picture(&peer).await.map_err(s)?)
            }
            "hc_picture_preview" => {
                let data: String = arg(args, "data")?;
                let bytes = hubchat_core::picture_image::decode_input(&data).map_err(s)?;
                out(hubchat_core::picture_image::preview(&bytes).map_err(s)?)
            }
            "hc_thread_picture" => {
                let contact: String = arg(args, "contact")?;
                let thread: String = arg(args, "thread")?;
                out(self.engine()?.thread_picture(&contact, &thread).await.map_err(s)?)
            }
            "hc_set_thread_picture" => {
                let contact: String = arg(args, "contact")?;
                let thread: String = arg(args, "thread")?;
                let of: Option<String> = arg(args, "of")?;
                let data: Option<String> = arg(args, "data")?;
                let crop: Option<hubchat_core::picture_image::Crop> = arg(args, "crop")?;
                let normalized = data
                    .map(|raw| {
                        let bytes = hubchat_core::picture_image::decode_input(&raw).map_err(s)?;
                        hubchat_core::picture_image::normalize(&bytes, crop.unwrap_or_default()).map_err(s)
                    })
                    .transpose()?;
                out(self.engine()?.set_thread_picture(&contact, &thread, of.as_deref(), normalized).await.map_err(s)?)
            }
            "hc_set_notifications" => {
                let v = |on: bool| if on { "on" } else { "off" };
                for (k, name) in [("settings.notify", "enabled"), ("settings.notify_preview", "preview"), ("settings.notify_sound", "sound")] {
                    self.store.set_meta(k, v(arg(args, name)?)).map_err(s)?;
                }
                let reactions = args.get("reactions").and_then(|x| x.as_bool()).unwrap_or(false);
                self.store.set_meta(hubchat_core::store::NOTIFY_REACTIONS_KEY, v(reactions)).map_err(s)?;
                // "Show message text" and "Reactions" go with the subscription: every hub is told
                if let Ok(e) = self.engine() {
                    if let Some(mut subscription) = e.web_push() {
                        let preview: bool = arg(args, "preview")?;
                        if subscription.preview != preview || subscription.reactions != reactions {
                            subscription.preview = preview;
                            subscription.reactions = reactions;
                            e.set_web_push(Some(&subscription)).map_err(s)?;
                        }
                    }
                }
                Ok(Value::Null)
            }
            // The hubs this page's server suggests (its /config.json, read by the page). A link
            // whose hub has no address a page can call is tried through them (link.rs). Needs no
            // identity: a new browser is linked before it has one.
            "hc_web_suggested_hubs" => {
                let addresses: Vec<String> = arg(args, "addresses")?;
                *self.suggested.lock().unwrap() = addresses.into_iter().take(16).collect();
                Ok(Value::Null)
            }
            // ---------------------------------------- notifications (engine_webpush)
            // What this browser's notifications are: where they go (the page compares it with
            // the browser's own subscription), and what each hub has of it.
            "hc_web_push" => {
                let e = self.engine()?;
                let s = e.web_push();
                Ok(json!({
                    "endpoint": s.as_ref().map(|s| s.endpoint.clone()),
                    "preview": s.as_ref().is_none_or(|s| s.preview),
                    "reactions": s.as_ref().is_some_and(|s| s.reactions),
                    "hubs": e.web_push_hubs().map_err(|e| e.to_string())?,
                    "resubscribe": e.web_push_must_resubscribe(),
                }))
            }
            // The page turned notifications on (its subscription) or off (null).
            "hc_web_push_set" => {
                let subscription: Option<hubchat_core::engine::WebPush> = arg(args, "subscription")?;
                unit(self.engine()?.set_web_push(subscription.as_ref()))
            }
            // Off, and every hub told now (before starting over, when nothing is left to tell them later).
            "hc_web_push_off" => {
                let e = self.engine()?;
                e.set_web_push(None).map_err(s)?;
                let _ = e.unregister_push().await;
                Ok(Value::Null)
            }
            "hc_set_active" => {
                if let Ok(e) = self.engine() {
                    e.set_active(arg(args, "on")?);
                }
                Ok(Value::Null)
            }
            "hc_composing" => {
                if let Ok(e) = self.engine() {
                    e.composing(&arg::<String>(args, "peer")?, arg(args, "on")?);
                }
                Ok(Value::Null)
            }
            "hc_set_device_name" => {
                let name: String = arg(args, "name")?;
                let name = name.trim();
                if name.chars().count() > 64 {
                    return Err("a device name has at most 64 characters".into());
                }
                self.store.set_meta("device.name", name).map_err(s)?;
                let now = self.device_name();
                if let Ok(e) = self.engine() {
                    let (id, _) = e.device();
                    e.set_device(&id, &now);
                }
                out(now)
            }
            "hc_set_status" => unit(self.engine()?.set_status(&arg::<String>(args, "status")?)),
            "hc_set_blocked" => unit(self.engine()?.set_blocked(&arg::<String>(args, "address")?, arg::<bool>(args, "on")?)),
            "hc_blocked" => out(self.engine()?.blocked().map_err(s)?),
            "hc_own_lockdown" => out(self.engine()?.own_lockdown().map_err(s)?),
            "hc_set_language" => unit(self.engine()?.set_language(arg::<String>(args, "language")?.trim())),
            "hc_set_read_receipts" => {
                let on: bool = arg(args, "on")?;
                self.store.set_meta("settings.read_receipts", if on { "on" } else { "off" }).map_err(s)?;
                if let Ok(e) = self.engine() {
                    e.set_read_receipts(on);
                }
                Ok(Value::Null)
            }
            // ------------------------------------------------------- hubs
            "hc_probe_hub" => out(self.probe_hub(&arg::<String>(args, "input")?, None).await),
            "hc_probe_hub_with_token" => {
                let input: String = arg(args, "input")?;
                let token: Option<String> = arg(args, "token")?;
                out(self.probe_hub(&input, token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())).await)
            }
            "hc_set_hub_token" => {
                let url: String = arg(args, "url")?;
                let token: String = arg(args, "token")?;
                let trimmed = token.trim().to_owned();
                if trimmed.is_empty() {
                    return Err("Access token cannot be empty.".into());
                }
                self.set_hub_token_local(&url, Some(trimmed))?;
                Ok(Value::Null)
            }
            "hc_clear_hub_token" => {
                let url: String = arg(args, "url")?;
                self.set_hub_token_local(&url, None)?;
                Ok(Value::Null)
            }
            "hc_redeem_hub_invite" => {
                let url: String = arg(args, "url")?;
                let invite: String = arg(args, "invite")?;
                let save: bool = arg::<Option<bool>>(args, "save")?.unwrap_or(true);
                let addr = HubAddress::parse(&url).map_err(s)?;
                let norm = addr.to_string();
                if !page_can_reach(&norm) {
                    return Err(NEEDS_HTTPS.into());
                }
                let redeemed = hubchat_core::HubClient::new(addr)
                    .redeem_invite(&invite, Some(&self.device_name()))
                    .await
                    .map_err(s)?;
                if save {
                    self.set_hub_token_local(&norm, Some(redeemed.token))?;
                }
                Ok(json!({
                    "url": norm,
                    "id": redeemed.id,
                    "kind": redeemed.kind,
                    "label": redeemed.label,
                    "token_hint": redeemed.token_hint,
                    "saved": save,
                }))
            }
            "hc_parse_hub_invite" => {
                let parsed = hubchat_core::setup::HubInviteLink::parse(&arg::<String>(args, "input")?).map_err(s)?;
                out(parsed)
            }
            "hc_probe_hub_invite_file" => {
                let raw: String = arg(args, "raw")?;
                let hub: Option<String> = arg(args, "hub")?;
                let (_file, probe) = hubchat_core::invite_file::probe_invite_file(&raw, hub.as_deref(), false)
                    .await
                    .map_err(s)?;
                out(probe)
            }
            "hc_accept_hub_invite_file" => {
                let raw: String = arg(args, "raw")?;
                let hub: Option<String> = arg(args, "hub")?;
                let e = self
                    .engine()
                    .map_err(|_| "Create or restore your Hubchat identity before joining a hub.".to_string())?;
                let (res, token) = e
                    .accept_hub_invite_file(&raw, hub.as_deref(), false)
                    .await
                    .map_err(s)?;
                self.set_hub_token_local(&res.url, Some(token))?;
                out(res)
            }
            "hc_route_verification" => out(self.engine()?.route_verification(&arg::<String>(args, "url")?).map_err(s)?),
            "hc_begin_comparison" => {
                let url: String = arg(args, "url")?;
                if !page_can_reach(&url) {
                    return Err(NEEDS_HTTPS.into());
                }
                out(self.engine()?.begin_comparison(&url).map_err(s)?)
            }
            "hc_comparison_choices" => out(self.engine()?.comparison_choices(&arg::<String>(args, "challenge")?).await.map_err(s)?),
            "hc_confirm_comparison" => unit(self.engine()?.confirm_comparison(&arg::<String>(args, "challenge")?, arg(args, "choice")?).await),
            "hc_cancel_comparison" => {
                self.engine()?.cancel_comparison(&arg::<String>(args, "challenge")?);
                Ok(Value::Null)
            }
            "hc_add_hub" => {
                let input: String = arg(args, "input")?;
                let url = HubAddress::parse(&input).map_err(s)?.to_string();
                if !page_can_reach(&url) {
                    return Err(NEEDS_HTTPS.into());
                }
                out(self.engine()?.add_hub(&url).map(|a| a.to_string()).map_err(s)?)
            }
            "hc_set_hub_enabled" => unit(self.engine()?.set_hub_enabled(&arg::<String>(args, "url")?, arg(args, "enabled")?)),
            "hc_remove_hub" => {
                let url: String = arg(args, "url")?;
                let unregister: bool = arg(args, "unregister")?;
                self.engine()?.remove_hub(&url, unregister).await.map_err(s)?;
                let _ = self.set_hub_token_local(&url, None);
                Ok(Value::Null)
            }
            "hc_retry_now" => {
                self.engine()?.retry_now();
                Ok(Value::Null)
            }
            // -------------------------------------------- directory, chats
            "hc_directory" => out(self.store.directory().map_err(s)?),
            "hc_resolve" => {
                let input: String = arg(args, "input")?;
                let me = self.engine().map(|e| e.me().address()).unwrap_or_default();
                let raw = input.trim().trim_start_matches("@net:").to_lowercase();
                let valid = !raw.is_empty() && raw.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-'));
                let dir = self.store.directory().map_err(s)?;
                let exact = dir.iter().find(|d| d.address == raw).cloned();
                let prefix = format!("{raw}.");
                let matches: Vec<_> = if exact.is_none() && valid { dir.into_iter().filter(|d| d.address.starts_with(&prefix)).collect() } else { Vec::new() };
                Ok(json!({ "exact": exact, "matches": matches, "is_me": raw == me, "valid": valid, "address": raw }))
            }
            "hc_chats" => out(self.store.chats().map_err(s)?),
            "hc_threads" => out(self.store.threads().map_err(s)?),
            // feeds (Mail hub 2.11.0): every feed command through the core, by its own name and arguments
            name if hubchat_core::engine::engine_feeds::is_feed_command(name) => self.engine()?.feed_call(name, args).await.map_err(s),
            "hc_create_thread" => out(self.engine()?.create_thread(&arg::<String>(args, "contact")?, &arg::<String>(args, "thread")?).await.map_err(s)?),
            "hc_set_thread_open" => unit(self.engine()?.set_thread_open_of(&arg::<String>(args, "contact")?, &arg::<String>(args, "thread")?, arg::<bool>(args, "open")?, arg::<Option<String>>(args, "of")?.as_deref())),
            "hc_close_dm" => unit(self.engine()?.close_dm(&arg::<String>(args, "peer")?)),
            "hc_open_dm" => unit(self.engine()?.open_dm(&arg::<String>(args, "peer")?)),
            "hc_chat" => {
                let peer: String = arg(args, "peer")?;
                let pair = |a: &str, b: &str| -> R<Option<(String, String)>> {
                    Ok(match (arg::<Option<String>>(args, a)?, arg::<Option<String>>(args, b)?) {
                        (Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    })
                };
                let (before, from) = (pair("beforeAt", "beforeId")?, pair("fromAt", "fromId")?);
                let (before, from) = (before.as_ref().map(|(a, b)| (a.as_str(), b.as_str())), from.as_ref().map(|(a, b)| (a.as_str(), b.as_str())));
                let limit = arg::<Option<u32>>(args, "limit")?.unwrap_or(50).min(5000);
                // the engine leaves out what older pages still have to fill in
                out(match self.engine() {
                    Ok(e) => e.chat(&peer, before, from, limit),
                    Err(_) => self.store.chat(&peer, before, from, limit),
                }
                .map_err(s)?)
            }
            "hc_load_older" => out(self.engine()?.load_older(&arg::<String>(args, "peer")?).await.map_err(s)?),
            "hc_refetch_chat" => out(self.engine()?.refetch_chat(&arg::<String>(args, "peer")?).await.map_err(s)?),
            "hc_message" => out(self.store.message(&arg::<String>(args, "id")?).map_err(s)?),
            "hc_send" => {
                let SendRequest { msg, replies, answers, question, of } = arg(args, "msg")?;
                unit(self.engine()?.send_from_with_question(msg, ReplyMeta { replies, answers }, question, of).await)
            }
            "hc_draft_answers" => out(self.store.draft_answers(&arg::<String>(args, "peer")?).map_err(s)?),
            "hc_set_draft_answers" => unit(self.store.set_draft_answers_of(&arg::<String>(args, "peer")?, &arg(args, "answers")?, arg::<Option<String>>(args, "of")?.as_deref())),
            "hc_replies" => out(self.store.replies_to(&arg::<String>(args, "peer")?, &arg::<String>(args, "id")?).map_err(s)?),
            "hc_card_answers" => out(self.store.card_answers(&arg::<String>(args, "peer")?, &arg::<Vec<String>>(args, "ids")?).map_err(s)?),
            "hc_forward_check" => out(self.engine()?.forward_check(&arg::<Vec<String>>(args, "ids")?).map_err(s)?),
            "hc_forward" => unit(
                self.engine()?
                    .forward_of(&arg::<String>(args, "id")?, &arg::<String>(args, "peer")?, &arg::<String>(args, "source")?, arg::<Option<String>>(args, "of")?.as_deref())
                    .await,
            ),
            "hc_retry" => unit(self.engine()?.retry(&arg::<String>(args, "id")?)),
            // ------------------------------------------------------ files (files.rs)
            "hc_file_info" => self.file_info(&arg::<String>(args, "source")?).await,
            "hc_download" => unit(
                self.engine()?
                    .queue_download_copy(&arg::<String>(args, "messageId")?, &arg::<String>(args, "localId")?, arg::<Option<bool>>(args, "freshCopy")?.unwrap_or(false))
                    .map(|_| ()),
            ),
            "hc_cancel_transfer" => unit(self.engine()?.cancel_transfer(&arg::<String>(args, "localId")?)),
            "hc_remove_attachment" => unit(self.engine()?.remove_attachment(&arg::<String>(args, "messageId")?, &arg::<String>(args, "localId")?).await),
            "hc_transfers" => out(self.store.transfer_page(arg::<Option<String>>(args, "after")?.as_deref().unwrap_or("")).map_err(s)?),
            "hc_transfer_history" => {
                out(self.engine()?.transfer_history(arg::<Option<String>>(args, "after")?.as_deref().unwrap_or("")).map_err(s)?)
            }
            "hc_mark_read" => unit(self.engine()?.mark_read(&arg::<String>(args, "peer")?).await),
            "hc_send_route" => out(self.engine()?.send_route(&arg::<String>(args, "peer")?).map_err(s)?),
            "hc_set_send_hub" => unit(self.engine()?.set_send_hub(&arg::<String>(args, "peer")?, arg::<Option<String>>(args, "hub")?.as_deref())),
            "hc_delete_message" => unit(self.engine()?.delete_message(&arg::<String>(args, "id")?).await),
            "hc_cancel_message" => out(self.engine()?.cancel_message_rpc(&arg::<String>(args, "id")?).await.map_err(s)?),
            "hc_delete_chat" => unit(self.engine()?.delete_chat(&arg::<String>(args, "peer")?).await),
            "hc_react" => unit(self.engine()?.react(&arg::<String>(args, "id")?, &arg::<String>(args, "emoji")?, &arg::<String>(args, "op")?)),
            "hc_devices" => {
                let e = self.engine()?;
                Ok(json!({ "this_device": e.device().0, "devices": e.devices().await }))
            }
            "hc_draft" => out(self.store.draft(&arg::<String>(args, "peer")?).map_err(s)?),
            "hc_set_draft" => unit(self.store.set_draft_of(&arg::<String>(args, "peer")?, &arg::<String>(args, "body")?, arg::<Option<String>>(args, "of")?.as_deref())),
            "hc_setup_status" => out(self.engine()?.setup_state(&arg::<String>(args, "org")?)),
            // ------------------- what belongs to an installed app: nothing here
            "hc_take_pending_chat" | "hc_take_pending_link" | "hc_take_pending_invite_file" | "hc_app_update_check" | "hc_vpn_active" | "hc_microphone_allowed" | "hc_app_installed" | "hc_clipboard_text" => Ok(Value::Null),
            "hc_local_network_permission" | "hc_request_local_network_permission" => Ok(json!("not_needed")),
            "hc_tray_updates" => Ok(Value::Null),
            "hc_exit_on_close" | "hc_set_exit_on_close" | "hc_set_autostart" | "hc_orgtree_links" | "hc_open_app" | "hc_is_local_network_target" => Ok(json!(false)),
            "hc_local_orgtree_orgs" => Ok(json!([])),
            "hc_orgtree_opens_invites" => Ok(json!({ "installed": false, "hub": false, "orgtree": false })),
            "hc_app_update_state" => Ok(json!("")),
            "hc_log_info" | "hc_set_verbose_logging" => Ok(json!({
                "active": false, "verbose": false, "default_verbose": false, "pinned": false, "dir": "", "fallback": false,
                "files": 0, "bytes": 0, "max_bytes": 0, "retention_days": 0,
            })),
            // linking, the key QR and the key file (link.rs)
            _ => match self.link_call(cmd, args).await {
                Some(answer) => answer,
                None => Err(NOT_YET.into()),
            },
        }
    }

    /// Stop the engine (the page is going away).
    pub fn shutdown(&self) {
        if let Some(link) = self.link_stop.lock().unwrap().take() {
            link.cancel();
        }
        if let Some(e) = self.engine.lock().unwrap().take() {
            e.shutdown();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn shell(store: Arc<Store>, identity: Option<Identity>) -> (Arc<Shell>, Arc<Mutex<Vec<(String, String)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink_seen = seen.clone();
        let sink: Sink = Arc::new(move |name, json| sink_seen.lock().unwrap().push((name.to_owned(), json.to_owned())));
        (Shell::open(store, sink, "Test browser", identity).unwrap(), seen)
    }

    pub(crate) fn fresh() -> (Arc<Shell>, Arc<Mutex<Vec<(String, String)>>>) {
        shell(Arc::new(Store::open_in_memory().unwrap()), None)
    }

    /// A shell whose files are in `root` (files.rs's tests).
    pub(crate) fn fresh_in(root: PathBuf) -> (Arc<Shell>, Arc<Mutex<Vec<(String, String)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink_seen = seen.clone();
        let sink: Sink = Arc::new(move |name, json| sink_seen.lock().unwrap().push((name.to_owned(), json.to_owned())));
        (Shell::open_at(Arc::new(Store::open_in_memory().unwrap()), sink, "Test browser", None, root).unwrap(), seen)
    }

    pub(crate) async fn take(shell: &Arc<Shell>, cmd: &str, args: Value) -> String {
        let plan = shell.plan_identity(cmd, &args).unwrap().expect("an identity command");
        shell.adopt(plan).unwrap()
    }

    #[tokio::test]
    async fn a_new_device_makes_an_identity_and_keeps_it() {
        let (sh, _) = fresh();
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!(st["me"], Value::Null);
        assert_eq!(st["key_lost"], Value::Null);
        assert_eq!(st["shell"], "web");
        assert_eq!(st["platform"], "android");
        assert_eq!(st["hubs"], json!([]));
        // the id is checked as the apps check it
        assert_eq!(sh.call("hc_check_id", &json!({ "id": "Maya" })).await.unwrap()["ok"], false);
        let ok = sh.call("hc_check_id", &json!({ "id": "maya" })).await.unwrap();
        assert_eq!((ok["ok"].clone(), ok["max_len"].clone()), (json!(true), json!(24)));
        // nothing that needs an identity works before there is one
        assert_eq!(sh.call("hc_recovery_words", &json!({})).await.unwrap_err(), "no identity yet");

        let address = take(&sh, "hc_create_identity", json!({ "id": "maya", "name": "  Maya Lin " })).await;
        assert!(address.starts_with("maya."), "{address}");
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!(st["me"]["address"], json!(address));
        assert_eq!(st["me"]["id"], "maya");
        assert_eq!(st["me"]["name"], "Maya Lin");
        assert_eq!(st["recovery_saved"], false);
        assert_eq!(st["device_name"], "Test browser");
        assert_eq!(sh.store().meta("identity.address").unwrap().as_deref(), Some(address.as_str()));
        assert!(sh.store().meta("device.id").unwrap().is_some_and(|d| d.starts_with("hc-")), "a device id is made at the first start");
        // one identity per device
        assert!(sh.plan_identity("hc_create_identity", &json!({ "id": "other", "name": "" })).is_err());

        let words: Vec<String> = serde_json::from_value(sh.call("hc_recovery_words", &json!({})).await.unwrap()).unwrap();
        assert_eq!(words.len(), 24);
        // the recovery file is the apps' text; the browser saves it, so reading it marks nothing saved
        let file = sh.call("hc_recovery_file", &json!({})).await.unwrap();
        assert_eq!(file["name"], "hubchat-recovery-maya.txt");
        let text = file["text"].as_str().unwrap();
        assert!(text.starts_with("Hubchat recovery words\r\n") && text.contains(&format!("Address: @net:{address}\r\n")), "{text}");
        assert!(text.contains(&format!(" 1. {}\r\n", words[0])) && text.contains(&format!("24. {}\r\n", words[23])), "{text}");
        assert_eq!(sh.call("hc_state", &json!({})).await.unwrap()["recovery_saved"], false);
        sh.call("hc_recovery_saved", &json!({})).await.unwrap();
        assert_eq!(sh.call("hc_state", &json!({})).await.unwrap()["recovery_saved"], true);

        // the same words on another device are the same address
        let (other, _) = fresh();
        let again = take(&other, "hc_restore_words", json!({ "words": words.join(" ") })).await;
        assert_eq!(again, address);
        assert_eq!(other.call("hc_state", &json!({})).await.unwrap()["recovery_saved"], true);
        sh.shutdown();
        other.shutdown();
    }

    #[tokio::test]
    async fn a_store_whose_key_is_gone_shows_the_lost_key_screen() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let (sh, _) = shell(store.clone(), None);
        let address = take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
        let me = sh.engine().unwrap().me().clone();
        sh.shutdown();
        // the browser's key store was cleared, its database was not
        let (lost, _) = shell(store.clone(), None);
        let st = lost.call("hc_state", &json!({})).await.unwrap();
        assert_eq!(st["me"], Value::Null);
        assert_eq!(st["key_lost"], json!({ "address": address, "unreadable": false }));
        // with the key, it is the same identity again, nothing lost
        let (back, _) = shell(store.clone(), Some(me));
        assert_eq!(back.call("hc_state", &json!({})).await.unwrap()["me"]["address"], json!(address));
        back.shutdown();
        // Start over forgets the old data, and a new identity inherits nothing
        let (lost, _) = shell(store, None);
        lost.call("hc_set_draft", &json!({ "peer": "ann.111111", "body": "left over" })).await.unwrap();
        lost.call("hc_start_over", &json!({})).await.unwrap();
        assert_eq!(lost.call("hc_state", &json!({})).await.unwrap()["key_lost"], Value::Null);
        assert_eq!(lost.call("hc_draft", &json!({ "peer": "ann.111111" })).await.unwrap(), Value::Null);
    }

    #[tokio::test]
    async fn signing_out_leaves_this_device_empty_and_on_the_welcome_screen() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let (sh, _) = shell(store.clone(), None);
        take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
        sh.call("hc_set_draft", &json!({ "peer": "ann.111111", "body": "half a thought" })).await.unwrap();
        sh.call("hc_set_notifications", &json!({ "enabled": true, "preview": false, "sound": false })).await.unwrap();
        sh.call("hc_sign_out", &json!({})).await.unwrap();
        // the welcome screen, not the lost-key screen: nothing of the identity is left to find
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!((st["me"].clone(), st["key_lost"].clone()), (Value::Null, Value::Null), "{st}");
        assert_eq!(sh.call("hc_recovery_words", &json!({})).await.unwrap_err(), "no identity yet");
        assert_eq!(store.meta("identity.address").unwrap(), None);
        assert_eq!(store.meta("device.id").unwrap(), None);
        assert_eq!(store.draft("ann.111111").unwrap(), None);
        // a page opened on this store later starts at the welcome screen too
        let (again, _) = shell(store, None);
        assert_eq!(again.call("hc_state", &json!({})).await.unwrap()["key_lost"], Value::Null);
        // signing out twice has nothing to sign out of
        assert_eq!(sh.call("hc_sign_out", &json!({})).await.unwrap_err(), "no identity yet");
    }

    /// A hub on loopback that answers 200 to everything and notes each request (method, path kind) and
    /// whether the store was already marked as signing out.
    async fn noting_hub(store: Arc<Store>, order: Arc<Mutex<Vec<String>>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = HubAddress::parse(&format!("http://{}", l.local_addr().unwrap())).unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let (store, order) = (store.clone(), order.clone());
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = c.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut words = head.split(' ');
                    let method = words.next().unwrap_or("").to_string();
                    let path = words.next().unwrap_or("").split('?').next().unwrap_or("").to_string();
                    let kind = if path.starts_with("/api/devices/") { "device".to_string() } else { path };
                    let marked = store.meta("signout.pending").ok().flatten().is_some();
                    order.lock().unwrap().push(format!("{method} {kind} marked={marked}"));
                    let _ = c.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
                });
            }
        });
        url
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_browser_signs_out_in_the_apps_order_hubs_then_key_then_data() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let (sh, _) = shell(store.clone(), None);
        take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
        let order = Arc::new(Mutex::new(Vec::new()));
        let hub = noting_hub(store.clone(), order.clone()).await;
        store.add_hub(&hub, "t").unwrap();
        let log = order.clone();
        let missed = sh.sign_out_with(|| async move { log.lock().unwrap().push("clear key".to_string()); Ok(()) }).await.unwrap();
        assert!(missed.is_empty(), "{missed:?}");
        assert_eq!(*order.lock().unwrap(), ["DELETE /api/push marked=true", "DELETE device marked=true", "clear key"]);
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!((st["me"].clone(), st["key_lost"].clone()), (Value::Null, Value::Null), "{st}");
        assert!(store.hubs().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_browser_sign_out_that_stops_partway_is_finished_not_resumed() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let (sh, _) = shell(store.clone(), None);
        let address = take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
        let me = sh.engine().unwrap().me().clone();
        sh.call("hc_set_draft", &json!({ "peer": "ann.111111", "body": "half a thought" })).await.unwrap();
        // the browser's key store refuses: stopped, marked, and the screen offers to finish
        let err = sh.sign_out_with(|| async { Err("the key store refused".to_string()) }).await.unwrap_err();
        assert_eq!(err, "Hubchat couldn't finish signing out: the key store refused");
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!(st["me"], Value::Null);
        assert_eq!(st["key_lost"], json!({ "address": address, "unreadable": false, "signing_out": true }));
        // the tab closed there: a page opened with the key still kept never starts the identity again
        let (again, _) = shell(store.clone(), Some(me));
        let st = again.call("hc_state", &json!({})).await.unwrap();
        assert_eq!(st["me"], Value::Null, "{st}");
        assert_eq!(st["key_lost"]["signing_out"], true, "{st}");
        // Try again finishes it: the key store, then the data
        assert_eq!(again.call("hc_sign_out", &json!({})).await.unwrap(), json!([]));
        let st = again.call("hc_state", &json!({})).await.unwrap();
        assert_eq!((st["me"].clone(), st["key_lost"].clone()), (Value::Null, Value::Null), "{st}");
        assert_eq!(store.draft("ann.111111").unwrap(), None);
        // a page opened after that is the welcome screen
        let (fresh, _) = shell(store, None);
        assert_eq!(fresh.call("hc_state", &json!({})).await.unwrap()["key_lost"], Value::Null);
    }

    #[tokio::test]
    async fn commands_take_the_apps_names_and_arguments() {
        let (sh, _) = fresh();
        take(&sh, "hc_create_identity", json!({ "id": "maya", "name": "Maya" })).await;
        // camelCase, as the page's invoke() sends them
        let page = sh.call("hc_chat", &json!({ "peer": "ann.111111", "beforeAt": null, "beforeId": null, "fromAt": null, "fromId": null, "limit": null })).await.unwrap();
        assert_eq!(page, json!([]));
        assert_eq!(sh.call("hc_chats", &json!({})).await.unwrap(), json!([]));
        assert_eq!(sh.call("hc_directory", &json!({})).await.unwrap(), json!([]));
        assert_eq!(sh.call("hc_transfers", &json!({ "after": null })).await.unwrap()["rows"], json!([]));
        sh.call("hc_set_draft", &json!({ "peer": "ann.111111", "body": "half a thought" })).await.unwrap();
        assert_eq!(sh.call("hc_draft", &json!({ "peer": "ann.111111" })).await.unwrap(), "half a thought");
        let r = sh.call("hc_resolve", &json!({ "input": "@net:Ann.111111" })).await.unwrap();
        assert_eq!((r["address"].clone(), r["valid"].clone(), r["is_me"].clone()), (json!("ann.111111"), json!(true), json!(false)));
        sh.call("hc_set_notifications", &json!({ "enabled": true, "preview": false, "sound": false })).await.unwrap();
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        // on the web notifications are on when the browser has a push subscription
        assert_eq!(st["notifications"], json!({ "enabled": false, "preview": false, "sound": false, "reactions": false }));
        let subscription = json!({ "endpoint": "https://push.example/x", "p256dh": "p", "auth": "a", "vapid": "v", "navigate": "https://chat.example/", "preview": false });
        sh.call("hc_web_push_set", &json!({ "subscription": subscription })).await.unwrap();
        assert_eq!(sh.call("hc_state", &json!({})).await.unwrap()["notifications"]["enabled"], true);
        assert_eq!(
            sh.call("hc_web_push", &json!({})).await.unwrap(),
            json!({ "endpoint": "https://push.example/x", "preview": false, "reactions": false, "hubs": [], "resubscribe": false })
        );
        // "Show message text" and "Reactions" change what the hubs are handed
        sh.call("hc_set_notifications", &json!({ "enabled": true, "preview": true, "sound": false, "reactions": true })).await.unwrap();
        assert_eq!(sh.call("hc_web_push", &json!({})).await.unwrap()["preview"], true);
        assert_eq!(sh.call("hc_web_push", &json!({})).await.unwrap()["reactions"], true);
        sh.call("hc_web_push_off", &json!({})).await.unwrap();
        assert_eq!(sh.call("hc_state", &json!({})).await.unwrap()["notifications"]["enabled"], false);
        assert_eq!(sh.call("hc_web_push", &json!({})).await.unwrap()["endpoint"], Value::Null);
        assert!(sh.call("hc_web_push_set", &json!({ "subscription": { "endpoint": 7 } })).await.is_err());
        assert_eq!(sh.call("hc_set_device_name", &json!({ "name": " Kitchen tablet " })).await.unwrap(), "Kitchen tablet");
        assert_eq!(sh.call("hc_set_device_name", &json!({ "name": "" })).await.unwrap(), "Test browser");
        sh.call("hc_ui_state", &json!({ "foreground": true, "chat": null })).await.unwrap();
        // a missing argument is said, not guessed
        assert!(sh.call("hc_set_draft", &json!({ "peer": "ann.111111" })).await.unwrap_err().contains("body"));
        // what a browser can't do yet says so
        assert_eq!(sh.call("hc_key_file_export", &json!({ "passphrase": "x", "dest": "y" })).await.unwrap_err(), NOT_YET);
        assert_eq!(sh.call("hc_no_such_command", &json!({})).await.unwrap_err(), NOT_YET);
        sh.shutdown();
    }

    #[tokio::test]
    async fn a_message_is_kept_and_queued_until_a_hub_takes_it() {
        let (sh, seen) = fresh();
        take(&sh, "hc_create_identity", json!({ "id": "maya", "name": "Maya" })).await;
        sh.call("hc_send", &json!({ "msg": { "id": "m1", "peer": "ann.111111", "body": "hello Ann", "kind": null, "reply_to": null } })).await.unwrap();
        let page = sh.call("hc_chat", &json!({ "peer": "ann.111111", "limit": 50 })).await.unwrap();
        assert_eq!(page.as_array().unwrap().len(), 1, "{page}");
        assert_eq!(page[0]["body"], "hello Ann");
        assert_eq!(page[0]["outgoing"], true);
        assert!(matches!(page[0]["state"].as_str(), Some("queued" | "sending")), "{}", page[0]["state"]);
        let chats = sh.call("hc_chats", &json!({})).await.unwrap();
        assert_eq!(chats[0]["peer"], "ann.111111");
        // the UI was told through the same `hc` events the apps emit
        assert!(seen.lock().unwrap().iter().any(|(name, json)| name == "hc" && json.contains(r#""type":"chat""#) && json.contains("ann.111111")), "{:?}", seen.lock().unwrap());
        sh.shutdown();
    }

    #[tokio::test]
    async fn a_page_forwards_by_naming_a_message_and_a_chat() {
        let (sh, _) = fresh();
        take(&sh, "hc_create_identity", json!({ "id": "maya", "name": "Maya" })).await;
        // asked first, the picker is told what cannot go
        let check = sh.call("hc_forward_check", &json!({ "ids": ["nope"] })).await.unwrap();
        assert_eq!(check[0]["id"], "nope");
        assert!(check[0]["refused"].as_str().unwrap().contains("no longer here"), "{check}");
        let err = sh.call("hc_forward", &json!({ "id": "f1", "peer": "ann.111111", "source": "nope" })).await.unwrap_err();
        assert!(err.contains("no longer here"), "{err}");
        // a message that is still queued is not forwarded either
        sh.call("hc_send", &json!({ "msg": { "id": "m1", "peer": "ann.111111", "body": "hello Ann", "kind": null, "reply_to": null } })).await.unwrap();
        let check = sh.call("hc_forward_check", &json!({ "ids": ["m1"] })).await.unwrap();
        assert!(check[0]["refused"].as_str().unwrap().contains("not sent"), "{check}");
        let err = sh.call("hc_forward", &json!({ "id": "f1", "peer": "bo.222222", "source": "m1" })).await.unwrap_err();
        assert!(err.contains("not sent"), "{err}");
        assert_eq!(sh.call("hc_message", &json!({ "id": "f1" })).await.unwrap(), Value::Null);
        sh.shutdown();
    }

    #[tokio::test]
    async fn web_shell_handles_picture_preview_and_thread_picture_commands() {
        let (sh, _) = fresh();
        take(&sh, "hc_create_identity", json!({ "id": "maya", "name": "Maya" })).await;
        const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPgEpH7DwABpAE8k4sOtwAAAABJRU5ErkJggg==";
        let prev = sh.call("hc_picture_preview", &json!({ "data": PNG_1X1 })).await.unwrap();
        assert_eq!((prev["width"].as_u64(), prev["height"].as_u64()), (Some(1), Some(1)));
        assert_eq!(sh.call("hc_thread_picture", &json!({ "contact": "ann.111111", "thread": "design" })).await.unwrap(), Value::Null);
        let err = sh
            .call("hc_set_thread_picture", &json!({ "contact": "ann.111111", "thread": "design", "of": null, "data": null, "crop": null }))
            .await
            .unwrap_err();
        assert!(err.contains("None of your hubs has this thread"), "{err}");
        sh.shutdown();
    }

    #[tokio::test]
    async fn only_addresses_a_page_can_reach_are_hubs() {
        for (url, ok) in [
            ("https://pc.example.ts.net", true),
            ("https://pc.example.ts.net:8443/hub", true),
            ("http://localhost:7371", true),
            ("http://127.0.0.1:7378", true),
            ("http://[::1]:7371", true),
            ("http://10.0.4.2:7371", false),
            ("http://pc.example.ts.net:7371", false),
            ("http://localhost.evil.example:7371", false),
            ("http://127.0.0.1.evil.example", false),
        ] {
            assert_eq!(page_can_reach(url), ok, "{url}");
        }
        let (sh, _) = fresh();
        take(&sh, "hc_create_identity", json!({ "id": "maya", "name": "Maya" })).await;
        // refused before any request is made
        let p = sh.call("hc_probe_hub", &json!({ "input": "http://10.0.4.2:7371" })).await.unwrap();
        assert_eq!(p, json!({ "result": "invalid", "error": NEEDS_HTTPS }));
        assert_eq!(sh.call("hc_add_hub", &json!({ "input": "http://10.0.4.2:7371" })).await.unwrap_err(), NEEDS_HTTPS);
        assert_eq!(sh.call("hc_add_hub", &json!({ "input": "pc.example.ts.net:7371" })).await.unwrap_err(), NEEDS_HTTPS);
        assert_eq!(sh.call("hc_state", &json!({})).await.unwrap()["hubs"], json!([]));
        // an https hub is taken (it connects when it can)
        assert_eq!(sh.call("hc_add_hub", &json!({ "input": "https://hub.invalid" })).await.unwrap(), "https://hub.invalid");
        let hubs = sh.call("hc_state", &json!({})).await.unwrap()["hubs"].clone();
        assert_eq!(hubs[0]["url"], "https://hub.invalid");
        sh.shutdown();
    }

    /// A hub on loopback that notes each request (method, path kind), waits for a permit of `hold`, then
    /// answers `code` (read when the request comes).
    async fn held_hub(code: Arc<std::sync::atomic::AtomicU16>, hold: Arc<tokio::sync::Semaphore>, seen: Arc<Mutex<Vec<String>>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = HubAddress::parse(&format!("http://{}", l.local_addr().unwrap())).unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let (code, hold, seen) = (code.clone(), hold.clone(), seen.clone());
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = c.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut words = head.split(' ');
                    let method = words.next().unwrap_or("").to_string();
                    let path = words.next().unwrap_or("").split('?').next().unwrap_or("").to_string();
                    let kind = if path.starts_with("/api/devices/") { "device".to_string() } else { path };
                    seen.lock().unwrap().push(format!("{method} {kind}"));
                    drop(hold.acquire().await.unwrap());
                    let code = code.load(Ordering::SeqCst);
                    let resp = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}");
                    let _ = c.write_all(resp.as_bytes()).await;
                });
            }
        });
        url
    }

    #[tokio::test]
    async fn linking_the_same_identity_back_after_a_stopped_sign_out_finishes_it_first() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let (sh, _) = shell(store.clone(), None);
        let address = take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
        let words: Vec<String> = serde_json::from_value(sh.call("hc_recovery_words", &json!({})).await.unwrap()).unwrap();
        let me = sh.engine().unwrap().me().clone();
        sh.call("hc_set_draft", &json!({ "peer": "ann.111111", "body": "half a thought" })).await.unwrap();
        let _ = sh.sign_out_with(|| async { Err("the key store refused".to_string()) }).await.unwrap_err();
        assert!(store.meta(SIGNING_OUT).unwrap().is_some());
        // the same address comes back (its words; a link or key is the same adopt): the stopped
        // sign-out is finished before it runs, so nothing is left for a later page to finish
        assert_eq!(take(&sh, "hc_restore_words", json!({ "words": words.join(" ") })).await, address);
        assert_eq!(store.meta(SIGNING_OUT).unwrap(), None);
        assert_eq!(store.draft("ann.111111").unwrap(), None);
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!((st["me"]["address"].clone(), st["key_lost"].clone()), (json!(address), Value::Null), "{st}");
        sh.shutdown();
        // a page opened later with that key runs it, never the stopped screen
        let (later, _) = shell(store, Some(me));
        assert_eq!(later.call("hc_state", &json!({})).await.unwrap()["me"]["address"], json!(address));
        later.shutdown();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_takes_an_identity_or_starts_over_while_the_hubs_are_being_told() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let (sh, _) = shell(store.clone(), None);
        take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
        let (hold, seen) = (Arc::new(tokio::sync::Semaphore::new(0)), Arc::new(Mutex::new(Vec::new())));
        let hub = held_hub(Arc::new(200.into()), hold.clone(), seen.clone()).await;
        store.add_hub(&hub, "t").unwrap();
        let probe = async {
            let started = std::time::Instant::now();
            while seen.lock().unwrap().is_empty() {
                assert!(started.elapsed() < Duration::from_secs(10), "the hub was never asked");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // the engine is taken, so this page has no identity now; still, nothing may take one
            assert_eq!(sh.plan_identity("hc_create_identity", &json!({ "id": "kim", "name": "Kim" })).err().unwrap(), STILL_SIGNING_OUT);
            let plan = Adoption { me: Identity::generate("kim").unwrap(), brand_new: true, meta: Vec::new(), hubs: Vec::new() };
            assert_eq!(sh.adopt(plan).unwrap_err(), STILL_SIGNING_OUT);
            assert_eq!(sh.start_over().unwrap_err(), STILL_SIGNING_OUT);
            assert_eq!(sh.sign_out_with(|| async { if true { panic!("finished twice") } Ok(()) }).await.unwrap_err(), STILL_SIGNING_OUT);
            hold.add_permits(1000);
        };
        let (missed, ()) = tokio::join!(sh.sign_out_with(|| async { Ok(()) }), probe);
        assert!(missed.unwrap().is_empty());
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!((st["me"].clone(), st["key_lost"].clone()), (Value::Null, Value::Null), "{st}");
        // it ended: an identity may be taken again
        assert!(sh.plan_identity("hc_create_identity", &json!({ "id": "kim", "name": "Kim" })).unwrap().is_some());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn try_again_asks_again_only_the_hubs_that_werent_told_while_the_key_is_here() {
        for key_kept in [true, false] {
            let store = Arc::new(Store::open_in_memory().unwrap());
            let (sh, _) = shell(store.clone(), None);
            take(&sh, "hc_create_identity", json!({ "id": "pat", "name": "Pat" })).await;
            let me = sh.engine().unwrap().me().clone();
            let (home_seen, office_seen) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
            let office_code = Arc::new(std::sync::atomic::AtomicU16::new(500));
            let open = || Arc::new(tokio::sync::Semaphore::new(1000));
            let home = held_hub(Arc::new(200.into()), open(), home_seen.clone()).await;
            let office = held_hub(office_code.clone(), open(), office_seen.clone()).await;
            for (url, name) in [(&home, "home"), (&office, "office")] {
                store.add_hub(url, "t").unwrap();
                store.hub_ok(url, name, None, "t").unwrap();
            }
            // office refuses, then the browser's key store refuses: stopped, office kept as not told
            let _ = sh.sign_out_with(|| async { Err("the key store refused".to_string()) }).await.unwrap_err();
            assert_eq!((home_seen.lock().unwrap().len(), office_seen.lock().unwrap().len()), (2, 2));
            office_code.store(200, Ordering::SeqCst);
            // the tab closed; a page opened later, with the key still kept or not, offers Try again
            let (again, _) = shell(store.clone(), key_kept.then_some(me));
            assert_eq!(again.call("hc_state", &json!({})).await.unwrap()["key_lost"]["signing_out"], true);
            let missed = again.sign_out_with(|| async { Ok(()) }).await.unwrap();
            if key_kept {
                assert!(missed.is_empty(), "{missed:?}");
                assert_eq!((home_seen.lock().unwrap().len(), office_seen.lock().unwrap().len()), (2, 4));
            } else {
                assert_eq!(missed, ["office"]);
                assert_eq!((home_seen.lock().unwrap().len(), office_seen.lock().unwrap().len()), (2, 2));
            }
            assert_eq!(store.meta(SIGNING_OUT).unwrap(), None);
        }
    }

    #[tokio::test]
    async fn secure_hub_tokens_lifecycle_and_ephemeral_link_tokens() {
        let (sh, _) = fresh();
        take(&sh, "hc_create_identity", json!({ "id": "sam", "name": "Sam" })).await;
        sh.call("hc_add_hub", &json!({ "input": "https://sec.example.test:7378" })).await.unwrap();

        // Set token -> present in snapshot and reflected in hc_state (has_token + non-secret hint).
        sh.call("hc_set_hub_token", &json!({ "url": "https://sec.example.test:7378", "token": "mht1_web_secret_abcd" })).await.unwrap();
        assert_eq!(sh.hub_tokens_snapshot().get("https://sec.example.test:7378").map(String::as_str), Some("mht1_web_secret_abcd"));
        let st = sh.call("hc_state", &json!({})).await.unwrap();
        assert_eq!(st["hubs"][0]["has_token"], true);
        assert_eq!(st["hubs"][0]["token_hint"], "••••abcd");

        // Parse hub invite link.
        let inv = sh.call("hc_parse_hub_invite", &json!({
            "input": "hubchat://hub?v=1&url=https%3A%2F%2Fsec.example.test%3A7378&invite=mhi1_inv123&name=Sec"
        })).await.unwrap();
        assert_eq!(inv["url"], "https://sec.example.test:7378");
        assert_eq!(inv["invite"], "mhi1_inv123");
        assert_eq!(inv["name"], "Sec");

        // P4: pending link tokens stay out of persisted snapshot and vanish on hc_link_discard.
        sh.pending_tokens.lock().unwrap().insert("https://ephemeral.example.test:7378".into(), "mht1_ephemeral_9999".into());
        assert!(!sh.hub_tokens_snapshot().contains_key("https://ephemeral.example.test:7378"));
        sh.call("hc_link_discard", &json!({})).await.unwrap();
        assert!(sh.pending_tokens.lock().unwrap().is_empty());
        assert!(!sh.hub_tokens_snapshot().contains_key("https://ephemeral.example.test:7378"));

        // Clear token removes it from snapshot.
        sh.call("hc_clear_hub_token", &json!({ "url": "https://sec.example.test:7378" })).await.unwrap();
        assert!(sh.hub_tokens_snapshot().is_empty());

        // Set again, then remove hub -> token is deleted with the hub.
        sh.call("hc_set_hub_token", &json!({ "url": "https://sec.example.test:7378", "token": "mht1_web_secret_efgh" })).await.unwrap();
        assert_eq!(sh.hub_tokens_snapshot().len(), 1);
        sh.call("hc_remove_hub", &json!({ "url": "https://sec.example.test:7378", "unregister": false })).await.unwrap();
        assert!(sh.hub_tokens_snapshot().is_empty());

        // Sign out clears all remaining hub tokens.
        sh.call("hc_set_hub_token", &json!({ "url": "https://other.example.test:7378", "token": "mht1_other_1234" })).await.unwrap();
        assert_eq!(sh.hub_tokens_snapshot().len(), 1);
        sh.sign_out_with(|| async { Ok(()) }).await.unwrap();
        assert!(sh.hub_tokens_snapshot().is_empty());
    }
}

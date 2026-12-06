//! Shell notification payloads and readiness-safe local admission.
use crate::{engine::{Engine, Event}, store::Store, Error};

/// Core publication precedes key loading so startup callbacks can find the core.
/// Concurrent attaches serialize loading; a failed load never latches readiness.
#[derive(Default)]
pub struct IdentityLoader(std::sync::Mutex<bool>);
impl IdentityLoader {
    /// Successful cold initialization is latched; later attachments must not
    /// reload a key in the middle of an intentional identity departure.
    pub fn attach(&self, load: impl FnOnce() -> std::result::Result<bool, String>) -> std::result::Result<(), String> {
        // Android mode-change callbacks can reenter attach during adoption.
        // Busy attachment must retry, never wait on its own establishment guard.
        let mut complete = self.0.try_lock().map_err(|_| "Identity startup is busy; retry".to_string())?;
        if !*complete { *complete = load()?; }
        Ok(())
    }
    /// Explicit recovery/adoption always remains allowed. Only an established
    /// engine completes initialization; false/error cannot latch or clear it.
    pub fn run(&self, ready: impl FnOnce() -> bool, load: impl FnOnce() -> std::result::Result<bool, String>) -> std::result::Result<(), String> {
        let mut complete = self.0.lock().map_err(|_| "Identity startup is unavailable; retry".to_string())?;
        let established = ready() || load()?;
        *complete |= established;
        Ok(())
    }
}

pub struct IncomingNotice {
    pub owner: String,
    pub peer: String,
    /// which conversation it is of: a thread's `Thread.of`, empty for a plain chat. A shell whose notifications
    /// can be answered carries it with the reply (`admit`), so the reply goes into that conversation only
    pub of: String,
    /// whether a reply may be offered on it (`can_reply`)
    reply: bool,
    pub title: String,
    pub body: String,
}

impl IncomingNotice {
    /// Whether a reply typed on this notification can be admitted, so whether the shell may offer one: always
    /// for a plain chat that the message is still in; for a thread only while the message is still in the
    /// thread's chat and the thread is still the conversation the message was accepted into.
    pub fn can_reply(&self) -> bool {
        self.reply
    }
}

pub fn incoming_notice(event: &Event, store: &Store, preview: bool) -> Option<IncomingNotice> {
    let Event::Incoming { owner, peer: came, id, of: accepted, preview: body, .. } = event else { return None };
    // A NOTIFICATION CAN BE SHOWN LATER THAN ITS MESSAGE CAME (it waits for a translation), and a thread can go
    // and another take its name meanwhile. The chat the message lies in NOW and the conversation that chat is
    // of are read together (`Store::notice_target`) and compared with what the message was accepted into: a
    // thread's notification offers a reply only when both still hold (review 2026-12-04: the word was read by
    // the chat's key at display time, so a held notification got the replacement's).
    let thread = crate::chat::split(came).1.is_some();
    let (peer, of, reply) = match store.notice_target(id, came) {
        Ok((now, word)) if now == *came => {
            let same = !thread || (!accepted.is_empty() && word == *accepted);
            (now, if same && thread { word } else { String::new() }, same)
        }
        // A thread's message that has left the thread's chat: its thread went. Plan section 3: a thread's
        // notification never falls back to the main conversation, so none is shown (review 2026-12-04: it was
        // shown for the contact's main chat). The message is in the main conversation, unread, as its other
        // mail is.
        Ok(_) if thread => return None,
        Ok((now, _)) => (now, String::new(), false),
        Err(e) => {
            tracing::warn!(error = %e, "the notification's conversation could not be read; it can be opened but not answered");
            (came.clone(), String::new(), !thread)
        }
    };
    let peer = &peer;
    Some(IncomingNotice {
        owner: owner.clone(),
        peer: peer.clone(),
        of,
        reply,
        title: {
            // the contact, and for a thread its name: "Acme · release-notes"
            let (contact, thread) = crate::chat::split(peer);
            let name = store.display_name(contact).ok().flatten().unwrap_or_else(|| contact.to_owned());
            crate::chat::titled(&name, thread)
        },
        body: if preview { body.clone() } else { "New message".into() },
    })
}

/// Format an `Event::Reaction` into a shell notification payload.
/// - Always sets `reply: false` (`can_reply() == false`) so Android never
///   attaches an inline reply action; tapping opens the chat/thread.
/// - Drops thread reactions whose thread has gone (matching `incoming_notice`,
///   never falling back to the main chat).
/// - Respects `preview`: true -> `Reacted <emoji> to “<gist>”` (or
///   `Reacted <emoji>`); false -> `New reaction`.
pub fn reaction_notice(event: &Event, store: &Store, preview: bool) -> Option<IncomingNotice> {
    let Event::Reaction { owner, peer: came, message_id, of: accepted, emoji, .. } = event else { return None };
    let thread = crate::chat::split(came).1.is_some();
    let (peer, of) = match store.notice_target(message_id, came) {
        Ok((now, word)) if now == *came => {
            let same = !thread || (!accepted.is_empty() && word == *accepted);
            (now, if same && thread { word } else { String::new() })
        }
        Ok(_) if thread => return None,
        Ok((now, _)) => (now, String::new()),
        Err(e) => {
            tracing::warn!(error = %e, "the reaction notification's conversation could not be read");
            (came.clone(), String::new())
        }
    };
    let title = {
        let (contact, thread_name) = crate::chat::split(&peer);
        let name = store.display_name(contact).ok().flatten().unwrap_or_else(|| contact.to_owned());
        crate::chat::titled(&name, thread_name)
    };
    let body = if preview {
        let gist = store
            .message(message_id)
            .ok()
            .flatten()
            .map(|m| {
                let stripped = if m.reply_to.is_some() {
                    crate::engine::strip_quote(&m.body)
                } else {
                    m.body.as_str()
                };
                let first = stripped
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                let mut chars = first.chars();
                let mut s: String = chars.by_ref().take(60).collect();
                if chars.next().is_some() {
                    s.push('…');
                }
                s
            })
            .unwrap_or_default();
        if gist.is_empty() {
            format!("Reacted {emoji}")
        } else {
            format!("Reacted {emoji} to “{gist}”")
        }
    } else {
        "New reaction".into()
    };
    Some(IncomingNotice {
        owner: owner.clone(),
        peer,
        of,
        reply: false,
        title,
        body,
    })
}

/// `of`: the conversation the answered notification was of, as the shell carried it from the notification
/// through its saved work (None: a plain chat, or a shell that does not carry it).
pub fn admit(engine: Option<&Engine>, owner: &str, id: &str, peer: &str, body: &str, of: Option<&str>) -> &'static str {
    let Some(engine) = engine else { return "retry" };
    match engine.queue_notification_reply_of(owner, id, peer, body, of) {
        Ok(_) => "queued",
        Err(Error::Invalid(_)) => "rejected",
        Err(_) => "retry",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Host, hub::Profile, Identity};
    use std::sync::{Arc, Barrier};
    struct SilentHost;
    impl Host for SilentHost {
        fn event(&self, _: Event) {}
        fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> { unreachable!() }
        fn download_dir(&self) -> std::path::PathBuf { Default::default() }
    }
    const ID: &str = "bb05866b-b96c-46c0-ae3f-236b3dd65fa2";
    const PEER: &str = "pat.abcdef";
    fn engine(store: Arc<Store>, me: Identity) -> Arc<Engine> {
        Engine::new(store, me, Profile::default(), Arc::new(SilentHost))
    }

    #[test]
    fn delayed_event_after_identity_switch_keeps_original_owner() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let a = Identity::generate("alice").unwrap();
        let owner_a = a.address();
        store.set_meta("identity.address", &owner_a).unwrap();
        let engine_a = engine(store.clone(), a);
        let ev = engine_a.incoming_event(PEER.into(), "incoming-id".into(), String::new(), "hello".into(), false);
        let entered = Arc::new(Barrier::new(2));
        let resume = Arc::new(Barrier::new(2));
        let (e, r, s) = (entered.clone(), resume.clone(), store.clone());
        let callback = std::thread::spawn(move || {
            e.wait(); r.wait();
            incoming_notice(&ev, &s, true).unwrap()
        });
        entered.wait();
        store.wipe().unwrap();
        let b = Identity::generate("bob").unwrap();
        store.set_meta("identity.address", &b.address()).unwrap();
        let engine_b = engine(store.clone(), b);
        resume.wait();
        let notice = callback.join().unwrap();
        assert_eq!(notice.owner, owner_a);
        assert_eq!(admit(Some(&engine_b), &notice.owner, ID, &notice.peer, "reply", None), "rejected");
        assert!(store.message(ID).unwrap().is_none());
    }

    #[test]
    fn published_core_without_engine_retains_reply_for_retry() {
        assert_eq!(admit(None, "alice.123456", ID, PEER, "sole saved text", None), "retry");
    }

    #[test]
    fn transient_init_failure_then_retry_admits_exactly_once() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let me = Identity::generate("alice").unwrap();
        let owner = me.address();
        store.set_meta("identity.address", &owner).unwrap();
        assert_eq!(admit(None, &owner, ID, PEER, "sole saved text", None), "retry");
        assert!(store.message(ID).unwrap().is_none());
        let engine = engine(store.clone(), me);
        assert_eq!(admit(Some(&engine), &owner, ID, PEER, "sole saved text", None), "queued");
        assert_eq!(admit(Some(&engine), &owner, ID, PEER, "sole saved text", None), "queued");
        assert_eq!(store.message(ID).unwrap().unwrap().body, "sole saved text");
        assert_eq!(store.queue_notification_reply(&owner, ID, PEER, "sole saved text").unwrap(), false);
    }

    #[test]
    fn concurrent_cold_attach_retries_and_failed_load_can_recover() {
        use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};
        let store = Arc::new(Store::open_in_memory().unwrap());
        let me = Identity::generate("alice").unwrap();
        let owner = me.address();
        store.set_meta("identity.address", &owner).unwrap();
        let published = Arc::new((IdentityLoader::default(), Mutex::new(None::<Arc<Engine>>)));
        assert!(published.0.attach(|| Err("injected startup I/O failure".into())).is_err());
        assert_eq!(admit(published.1.lock().unwrap().as_deref(), &owner, ID, PEER, "saved", None), "retry");
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let loads = Arc::new(AtomicUsize::new(0));
        let (p, e, r, n, s) = (published.clone(), entered.clone(), release.clone(), loads.clone(), store.clone());
        let first = std::thread::spawn(move || p.0.attach(|| {
            e.wait(); r.wait();
            n.fetch_add(1, Ordering::SeqCst);
            *p.1.lock().unwrap() = Some(engine(s, me));
            Ok(true)
        }));
        entered.wait(); // published core, but no engine while the first attach loads
        assert_eq!(admit(published.1.lock().unwrap().as_deref(), &owner, ID, PEER, "saved", None), "retry");
        let p = published.clone();
        let second_entered = Arc::new(Barrier::new(2));
        let e = second_entered.clone();
        let second = std::thread::spawn(move || {
            e.wait();
            p.0.attach(|| panic!("must not create a second engine"))
        });
        second_entered.wait();
        assert!(second.join().unwrap().is_err()); // first load still holds the gate
        release.wait();
        first.join().unwrap().unwrap();
        published.0.attach(|| panic!("completed first load must not run twice")).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        let e = published.1.lock().unwrap().clone().unwrap();
        for _ in 0..2 { assert_eq!(admit(Some(&e), &owner, ID, PEER, "saved", None), "queued"); }
        assert_eq!(store.message(ID).unwrap().unwrap().body, "saved");
        assert!(!store.queue_notification_reply(&owner, ID, PEER, "saved").unwrap());
        *published.1.lock().unwrap() = None; // intentional departure after startup
        published.0.attach(|| panic!("must not reload the departing key")).unwrap();
    }

    #[test]
    fn unreadable_key_is_retryable_without_failing_shell_attachment() {
        let loader = IdentityLoader::default();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        loader.attach(|| { calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Ok(false) }).unwrap();
        loader.attach(|| { calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Ok(true) }).unwrap();
        loader.attach(|| panic!("successful load should be latched")).unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    fn establish_then_depart(adoption: bool) {
        use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};
        for unreadable in [true, false] {
            let loader = Arc::new(IdentityLoader::default());
            if unreadable { loader.attach(|| Ok(false)).unwrap(); }
            else { assert!(loader.attach(|| Err("synthetic init I/O failure".into())).is_err()); }
            let store = Arc::new(Store::open_in_memory().unwrap());
            let a = Identity::generate("alice").unwrap();
            let key_still_present = a.clone();
            let active = Arc::new(Mutex::new(None::<Arc<Engine>>));
            // Explicit recovery/adoption establishment, using the same run path as Core.
            loader.run(|| active.lock().unwrap().is_some(), || {
                if adoption { assert!(active.lock().unwrap().is_none()); }
                store.set_meta("identity.address", &a.address()).unwrap();
                *active.lock().unwrap() = Some(engine(store.clone(), a));
                Ok(true)
            }).unwrap();
            let departing = active.lock().unwrap().take().unwrap();
            // Leave has taken A but unregister/key deletion are still pending.
            let calls = Arc::new(AtomicUsize::new(0));
            let (l, n, s, e) = (loader.clone(), calls.clone(), store.clone(), active.clone());
            let worker = std::thread::spawn(move || l.attach(|| {
                n.fetch_add(1, Ordering::SeqCst);
                *e.lock().unwrap() = Some(engine(s, key_still_present));
                Ok(true)
            }));
            worker.join().unwrap().unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 0, "background attach reloaded departing A");
            assert!(active.lock().unwrap().is_none());
            departing.shutdown();
            store.wipe().unwrap();
            // Completion suppresses automatic loads, not intended B adoption.
            let b = Identity::generate("bob").unwrap();
            let owner_b = b.address();
            loader.run(|| false, || {
                assert!(active.lock().unwrap().is_none());
                store.set_meta("identity.address", &owner_b).unwrap();
                *active.lock().unwrap() = Some(engine(store.clone(), b));
                Ok(true)
            }).unwrap();
            let e = active.lock().unwrap().clone().unwrap();
            assert_eq!(e.me().address(), owner_b);
            assert_eq!(admit(Some(&e), &owner_b, ID, PEER, "saved", None), "queued");
            assert_eq!(admit(Some(&e), &owner_b, ID, PEER, "saved", None), "queued");
            assert!(!store.queue_notification_reply(&owner_b, ID, PEER, "saved").unwrap());
        }
    }

    #[test]
    fn explicit_recovery_after_incomplete_start_does_not_reload_during_departure() {
        establish_then_depart(false);
    }

    #[test]
    fn adoption_after_incomplete_start_does_not_reload_or_block_next_adoption() {
        establish_then_depart(true);
    }

    #[test]
    fn already_established_engine_completes_incomplete_start() {
        let loader = IdentityLoader::default();
        loader.attach(|| Ok(false)).unwrap();
        loader.run(|| true, || panic!("already established")).unwrap();
        loader.attach(|| panic!("must not reload after departure")).unwrap();
    }

    #[test]
    fn incomplete_explicit_attempts_do_not_latch_or_clear_completion() {
        let loader = IdentityLoader::default();
        loader.attach(|| Ok(false)).unwrap();
        loader.run(|| false, || Ok(false)).unwrap(); // missing/unreadable key
        let mut attempted = false;
        loader.attach(|| { attempted = true; Ok(false) }).unwrap();
        assert!(attempted);
        assert!(loader.run(|| false, || Err("synthetic failure".into())).is_err());
        attempted = false;
        loader.attach(|| { attempted = true; Ok(false) }).unwrap();
        assert!(attempted);
        loader.run(|| false, || Ok(true)).unwrap(); // genuine establishment
        loader.run(|| false, || Ok(false)).unwrap();
        assert!(loader.run(|| false, || Err("synthetic later failure".into())).is_err());
        loader.attach(|| panic!("non-success must not clear established completion")).unwrap();
        let mut adoption = false;
        loader.run(|| false, || { adoption = true; Ok(true) }).unwrap();
        assert!(adoption); // completion never blocks an intentional adoption
    }

    #[test]
    fn nested_mode_change_attach_retries_without_blocking_establishment() {
        let loader = IdentityLoader::default();
        loader.attach(|| Ok(false)).unwrap();
        loader.run(|| false, || {
            assert!(loader.attach(|| panic!("must not reload during adoption")).is_err());
            Ok(true)
        }).unwrap();
        loader.attach(|| panic!("successful adoption should be complete")).unwrap();
    }

    #[test]
    fn stopped_engine_retries_but_established_invalid_identity_rejects() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let me = Identity::generate("alice").unwrap();
        let owner = me.address();
        store.set_meta("identity.address", &owner).unwrap();
        let e = engine(store.clone(), me);
        e.shutdown();
        assert_eq!(admit(Some(&e), &owner, ID, PEER, "saved", None), "retry");
        assert_eq!(admit(Some(&e), "another.ffffff", ID, PEER, "saved", None), "rejected");
        assert!(store.message(ID).unwrap().is_none());
    }
}

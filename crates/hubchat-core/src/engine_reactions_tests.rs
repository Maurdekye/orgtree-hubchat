//! Engine reaction notification, sync, and HTTP drain tests (Hubchat 1.7.0).
use super::*;
use crate::hub::{Envelope, Profile};
use crate::reactions::{Reaction, ReactionChange, ReactionNews};
use crate::store::NOTIFY_REACTIONS_KEY;
use std::sync::{Arc, Mutex};

struct Capture(Mutex<Vec<Event>>);
impl Host for Capture {
    fn event(&self, ev: Event) {
        self.0.lock().unwrap().push(ev);
    }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> {
        unreachable!()
    }
    fn download_dir(&self) -> PathBuf {
        Default::default()
    }
}

fn setup() -> (Arc<Engine>, Arc<Store>, Arc<Capture>, String) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("alice").unwrap();
    let addr = me.address();
    store.set_meta("identity.address", &addr).unwrap();
    let cap = Arc::new(Capture(Mutex::new(Vec::new())));
    let eng = Engine::new(store.clone(), me, Profile::default(), cap.clone());
    (eng, store, cap, addr)
}

fn seed(store: &Store, hubs: &[&str], id: &str, peer: &str, me: &str, body: &str) {
    for h in hubs {
        store.add_hub(h, "2026-12-06T14:00:00Z").unwrap();
    }
    let env = Envelope {
        id: id.into(),
        from: peer.into(),
        to: me.into(),
        body: body.into(),
        kind: None,
        reply_to: None,
        sent_at: None,
        received_at: "2026-12-06T14:00:00.000Z".into(),
        attachments: vec![],
        meta: None,
        thread_id: None,
    };
    for h in hubs {
        store.insert_incoming(h, &env, "2026-12-06T14:00:00.000Z").unwrap();
    }
}

#[test]
fn reaction_notifications_off_by_default_and_all_peer_adds_when_enabled() {
    let (e, s, cap, me) = setup();
    let (hub_a, hub_b) = ("http://hub-a:7370", "http://hub-b:7370");
    let bob = "bob.222222";
    seed(&s, &[hub_a, hub_b], "m-1", bob, &me, "Ship Hubchat 1.7.0 today?");

    // Default: notify_reactions is false -> 0 Event::Reaction on live peer add
    assert!(!s.notify_reactions());
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "1".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: bob.into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() }],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Turn reaction notifications ON -> does NOT retroactively fire for 👍
    s.set_meta(NOTIFY_REACTIONS_KEY, "on").unwrap();
    assert!(s.notify_reactions());

    // Live peer add ❤️ -> fires Event::Reaction once; reaction_notice has reply=false and respects preview
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "2".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![
                    Reaction { by: bob.into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() },
                    Reaction { by: bob.into(), emoji: "❤️".into(), at: "2026-12-06T15:01:00.000Z".into() },
                ],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    let rx_events: Vec<Event> = cap
        .0
        .lock()
        .unwrap()
        .drain(..)
        .filter(|ev| matches!(ev, Event::Reaction { .. }))
        .collect();
    assert_eq!(rx_events.len(), 1);
    let n_prev = crate::notification_reply::reaction_notice(&rx_events[0], &s, true).unwrap();
    assert!(!n_prev.can_reply(), "reaction notification must never offer inline reply");
    assert_eq!(n_prev.body, "Reacted ❤️ to “Ship Hubchat 1.7.0 today?”");
    let n_noprev = crate::notification_reply::reaction_notice(&rx_events[0], &s, false).unwrap();
    assert!(!n_noprev.can_reply());
    assert_eq!(n_noprev.body, "New reaction");

    // Hub B reports the same ❤️ -> 0 duplicate Event::Reaction
    e.hear_reaction_news(
        hub_b,
        &ReactionNews {
            cursor: "1".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: bob.into(), emoji: "❤️".into(), at: "2026-12-06T15:01:01.000Z".into() }],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Self reaction -> 0 Event::Reaction
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "3".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![
                    Reaction { by: bob.into(), emoji: "👍".into(), at: "2026-12-06T15:00:00.000Z".into() },
                    Reaction { by: bob.into(), emoji: "❤️".into(), at: "2026-12-06T15:01:00.000Z".into() },
                    Reaction { by: me.clone(), emoji: "✅".into(), at: "2026-12-06T15:02:00.000Z".into() },
                ],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Removal -> 0 Event::Reaction
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "4".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: me.clone(), emoji: "✅".into(), at: "2026-12-06T15:02:00.000Z".into() }],
            }],
            more: false,
            reset: false,
        },
        false,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));

    // Catch-up / reset (silent = true) -> 0 Event::Reaction even for brand-new peer emoji
    e.hear_reaction_news(
        hub_a,
        &ReactionNews {
            cursor: "5".into(),
            changes: vec![ReactionChange {
                message_id: "m-1".into(),
                reactions: vec![Reaction { by: bob.into(), emoji: "👀".into(), at: "2026-12-06T15:03:00.000Z".into() }],
            }],
            more: false,
            reset: true,
        },
        true,
        false,
    )
    .unwrap();
    assert!(!cap.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::Reaction { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tell_reactions_applies_200_and_reverts_on_403() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    async fn fake_hub(code: u16, resp_json: &'static str) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = s.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp_json}",
                        resp_json.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        (url, task)
    }

    // 200 OK drains pending and saves authoritative snapshot
    let (url_ok, t1) = fake_hub(
        200,
        r#"{"ok":true,"message_id":"m-1","changed":true,"reactions":[{"by":"peer.1","emoji":"👍","at":"2026-12-06T15:00:00.000Z"}]}"#,
    )
    .await;
    let (e, s, _cap, me) = setup();
    seed(&s, &[&url_ok], "m-1", "peer.1", &me, "hello");
    s.set_hub_reactions(&url_ok, true).unwrap();
    e.react("m-1", "👍", "add").unwrap();
    let client = HubClient::new(HubAddress::parse(&url_ok).unwrap());
    e.tell_reactions(&client, &url_ok, &["reactions".into()]).await.unwrap();
    assert!(s.pending_reactions_for_hub(&url_ok, i64::MAX).unwrap().is_empty());
    let rx = s.message("m-1").unwrap().unwrap().reactions;
    assert_eq!(rx.len(), 1);
    assert_eq!(rx[0].by, "peer.1");
    t1.abort();

    // 403 Forbidden drops pending, reverts optimistic pill, and emits ReactionFailed
    let (url_403, t2) = fake_hub(403, r#"{"detail":"blocked"}"#).await;
    let (e2, s2, cap2, me2) = setup();
    seed(&s2, &[&url_403], "m-2", "peer.2", &me2, "hello");
    s2.set_hub_reactions(&url_403, true).unwrap();
    e2.react("m-2", "👍", "add").unwrap();
    assert_eq!(s2.message("m-2").unwrap().unwrap().reactions.len(), 1);
    let client2 = HubClient::new(HubAddress::parse(&url_403).unwrap());
    e2.tell_reactions(&client2, &url_403, &["reactions".into()]).await.unwrap();
    assert!(s2.pending_reactions_for_hub(&url_403, i64::MAX).unwrap().is_empty());
    assert!(s2.message("m-2").unwrap().unwrap().reactions.is_empty());
    assert!(cap2.0.lock().unwrap().iter().any(|ev| matches!(ev, Event::ReactionFailed { .. })));
    t2.abort();
}

//! A forward's mark and first line (forward.rs), what a received message
//! keeps of them (questions.rs), and who the store says wrote it.
use super::*;
use crate::hub::{Envelope, RosterEntry};
use crate::questions::{incoming, shown, Meta, QuestionMeta};
use crate::store::Store;

const ALICE: &str = "alice.1a2b3c";
const BOB: &str = "bob.222222";
const ME: &str = "me.000000";
const HUB: &str = "http://h:7370";
/// 22 characters, as `new_salt` makes them.
const SALT: &str = "c2FsdHNhbHRzYWx0c2FsdA";

fn valid() -> Value {
    json!({ "v": 1, "salt": SALT, "who": who_of(SALT, ALICE), "at": "2026-11-29T14:02:11Z", "head": HEAD.len() })
}

#[test]
fn the_hash_of_an_address_is_the_one_orgtree_computes() {
    // the same vector is pinned in Orgtree's engine (domain/forward_tests.rs)
    assert_eq!(who_of("c2FsdA", ALICE), "Nhyt3b6Gt6aZ2VzpMM5gOO6GXiM-zB-0J9XgxHggw7w");
    assert_eq!(who_of("c2FsdA", "@net:Alice.1A2B3C "), who_of("c2FsdA", ALICE), "an address is taken without @net: and in lower case");
    assert_ne!(who_of("c2FsdB", ALICE), who_of("c2FsdA", ALICE), "another salt, another hash");
    assert_ne!(who_of("c2FsdA", BOB), who_of("c2FsdA", ALICE));
    let (a, b) = (new_salt(), new_salt());
    assert_eq!((a.len(), b.len()), (22, 22));
    assert_ne!(a, b, "a salt is made for each forward");
}

#[test]
fn a_received_mark_is_checked_part_by_part() {
    let ok = check(&valid()).unwrap();
    assert_eq!(ok.salt.as_deref(), Some(SALT));
    assert_eq!(ok.who, Some(who_of(SALT, ALICE)));
    assert_eq!(ok.at.as_deref(), Some("2026-11-29T14:02:11Z"));
    assert_eq!(ok.head, Some(19));
    assert_eq!(ok.from, None);
    // not a mark at all
    for bad in [json!("yes"), json!([1]), json!({ "v": 2 }), json!({ "v": "1" })] {
        assert_eq!(check(&bad), None, "{bad}");
    }
    // a mark with nothing in it is still a forward
    assert_eq!(check(&json!({})), Some(ForwardMeta::default()));
    // one bad part goes alone, and the hash never counts without its salt
    let with = |k: &str, v: Value| {
        let mut m = valid();
        m[k] = v;
        check(&m).unwrap()
    };
    for bad in [json!("short"), json!("x".repeat(65)), json!("has space in it!!"), json!(7), Value::Null] {
        let m = with("salt", bad.clone());
        assert_eq!((m.salt, m.who), (None, None), "salt {bad}");
        assert_eq!(m.head, Some(19), "the rest stands");
    }
    for bad in [json!("x".repeat(42)), json!("x".repeat(44)), json!(format!("{}=", "x".repeat(42))), json!(1)] {
        let m = with("who", bad.clone());
        assert_eq!((m.salt, m.who), (None, None), "who {bad}");
    }
    for bad in [json!("yesterday"), json!(1764424931), json!(format!("2026-11-29T14:02:11.{}Z", "0".repeat(30)))] {
        assert_eq!(with("at", bad.clone()).at, None, "at {bad}");
    }
    for bad in [json!(0), json!(201), json!(-3), json!("19"), json!(19.5)] {
        assert_eq!(with("head", bad.clone()).head, None, "head {bad}");
    }
    // an address is never read from the wire
    assert_eq!(with("from", json!(ALICE)).from, None);
}

#[test]
fn the_first_line_goes_only_when_it_is_one_whole_line() {
    assert!(head_ok("Forwarded message:\nHello", HEAD.len()));
    assert!(head_ok("Forwarded message:\n", HEAD.len()), "a forward of files alone");
    // another wording, another language: any one line that fits
    let de = "Weitergeleitete Nachricht für später:\nHallo";
    assert!(head_ok(de, de.find('\n').unwrap() + 1));
    for (body, n) in [
        ("Forwarded message:\nHello", 5),          // inside the line
        ("Forwarded message:\nHello", 24),         // the whole body, no line break at its end
        ("one\ntwo\nthree", 8),                    // two lines
        ("one\r\ntwo", 5),                         // a carriage return in it
        ("short", 19),                             // past the end
        ("é\nx", 1),                               // inside a character
        ("", 0),
    ] {
        assert!(!head_ok(body, n), "{body:?} {n}");
    }
    let long = format!("{}\nx", "a".repeat(200));
    assert!(!head_ok(&long, 201), "a first line longer than a mark may name");
    assert!(head_ok(&format!("{}\nx", "a".repeat(199)), 200));
}

#[test]
fn a_forward_shows_without_its_first_line_and_keeps_its_mark() {
    let meta = json!({ "forward": valid() });
    let (text, m) = incoming("Forwarded message:\nHello\nthere", None, None, Some(&meta));
    assert_eq!(text, "Hello\nthere");
    let f = m.forward.clone().unwrap();
    assert_eq!((f.who, f.at.as_deref(), f.head), (Some(who_of(SALT, ALICE)), Some("2026-11-29T14:02:11Z"), Some(19)));
    // what the column keeps reads back the same, and holds no address
    let stored = m.stored().unwrap();
    assert!(!stored.contains("alice"), "{stored}");
    assert_eq!(Meta::load(Some(&stored)), m);
    // a `from` someone wrote into the column or the wire is not believed
    let forged = Meta::load(Some(&format!(r#"{{"forward":{{"salt":"{SALT}","who":"{}","from":"{ALICE}"}}}}"#, who_of(SALT, BOB))));
    assert_eq!(forged.forward.unwrap().from, None);
    // a first line the body does not bear out stays, and it is a forward all the same
    let (text, m) = incoming("Hello\nthere", None, None, Some(&json!({ "forward": { "v": 1, "head": 19 } })));
    assert_eq!(text, "Hello\nthere");
    assert!(m.forward.is_some());
    // a long body: the first line goes from its preview and again from the whole
    let whole = format!("Forwarded message:\n{}", "x".repeat(500));
    let (preview, m) = incoming(&whole[..100], None, None, Some(&meta));
    assert_eq!(preview, &whole[19..100]);
    assert_eq!(shown(&whole, None, &m), &whole[19..]);
    // a mark that is not one leaves an ordinary message
    let (text, m) = incoming("Forwarded message:\nHello", None, None, Some(&json!({ "forward": { "v": 2, "head": 19 } })));
    assert_eq!((text.as_str(), m.is_empty()), ("Forwarded message:\nHello", true));
    // only the first line goes: what follows is the forwarded text, whatever it looks like
    let (text, _) = incoming("Forwarded message:\n> quoted\nmine", None, Some("x"), Some(&meta));
    assert_eq!(text, "> quoted\nmine");
}

#[test]
fn a_forward_goes_out_with_a_plain_first_line_and_a_mark() {
    let mark = ForwardMeta { salt: Some(SALT.into()), who: Some(who_of(SALT, ALICE)), at: Some("2026-11-29T14:02:11Z".into()), head: None, from: Some(ALICE.into()) };
    let (body, meta) = wire("Hello **there**", &mark, true);
    assert_eq!(body, "Forwarded message:\nHello **there**");
    let meta = meta.unwrap();
    assert_eq!(meta, json!({ "forward": { "v": 1, "salt": SALT, "who": who_of(SALT, ALICE), "at": "2026-11-29T14:02:11Z", "head": 19 } }));
    assert!(!meta.to_string().contains("alice") && !body.contains("alice"), "the author's address never travels");
    // the other side reads the text back
    assert_eq!(incoming(&body, None, None, Some(&meta)).0, "Hello **there**");
    // a hub without meta, or a client without the key: the first line says it
    assert_eq!(wire("Hello", &mark, false), ("Forwarded message:\nHello".to_string(), None));
    // files alone
    assert_eq!(wire("", &mark, true).0, "Forwarded message:\n");
    // no author to name: no salt, no hash
    let (_, meta) = wire("Hello", &ForwardMeta { at: mark.at.clone(), ..Default::default() }, true);
    assert_eq!(meta.unwrap(), json!({ "forward": { "v": 1, "at": "2026-11-29T14:02:11Z", "head": 19 } }));
    assert!(serde_json::to_vec(&wire("x", &mark, true).1).unwrap().len() < 300, "far inside the hub's 4096 bytes");
}

#[test]
fn a_new_mark_names_the_writer_and_a_forward_of_a_forward_keeps_the_first() {
    let m = mark(None, ALICE, &[None, Some("2026-11-29T14:02:11.523Z"), Some("2026-11-30T00:00:00Z")]);
    let salt = m.salt.clone().unwrap();
    assert_eq!(m.who, Some(who_of(&salt, ALICE)));
    assert_eq!(m.at.as_deref(), Some("2026-11-29T14:02:11Z"), "the first time that is one, to the second");
    assert_eq!((m.head, m.from.clone()), (None, None));
    assert_ne!(mark(None, ALICE, &[]).salt, m.salt);
    assert_eq!(mark(None, ALICE, &[Some("no time")]).at, None);
    // forwarded on by bob, who may not even know alice: the same salt, hash and time
    let received = ForwardMeta { head: Some(19), from: Some(ALICE.into()), ..m.clone() };
    let again = mark(Some(&received), BOB, &[Some("2026-12-01T09:00:00Z")]);
    assert_eq!((again.salt, again.who, again.at), (m.salt.clone(), m.who.clone(), m.at.clone()));
    assert_eq!((again.head, again.from), (None, None));
    // a forward that named nobody stays that way
    let anonymous = mark(Some(&ForwardMeta::default()), BOB, &[Some("2026-12-01T09:00:00Z")]);
    assert_eq!(anonymous, ForwardMeta::default());
}

#[test]
fn only_someone_holding_the_address_can_tell_the_author() {
    let m = check(&valid()).unwrap();
    assert_eq!(author(&m, [BOB, ALICE]), Some(ALICE.into()));
    assert_eq!(author(&m, ["@net:ALICE.1A2B3C"]), Some(ALICE.into()), "found however the book writes it, told plainly");
    assert_eq!(author(&m, [BOB, ME]), None);
    assert_eq!(author(&ForwardMeta::default(), [ALICE]), None);
}

#[test]
fn a_card_is_forwarded_as_its_text_and_options() {
    let q = QuestionMeta { options: vec!["Beta".into(), "Stable".into()], multiple: false };
    assert_eq!(text_of("Which channel?", Some(&q)), "Which channel?\n\nPick one:\n1. Beta\n2. Stable");
    assert_eq!(text_of("Anything else?", None), "Anything else?");
}

#[test]
fn a_notification_says_it_is_a_forward() {
    assert_eq!(notice("Hello there"), "Forwarded: Hello there");
    assert_eq!(notice(""), "Forwarded message");
}

#[test]
fn a_forwards_translation_loses_its_first_line_too() {
    use crate::hub_v2::Translation;
    let t = |body: &str| Translation { lang: "de".into(), status: "translated".into(), source_lang: Some("en".into()), body: Some(body.into()) };
    assert_eq!(t("Weitergeleitete Nachricht:\nHallo\nda").as_shown(None, false, true).unwrap().body.as_deref(), Some("Hallo\nda"));
    // no line to find: shown untranslated, never with the first line as text
    assert_eq!(t("Weitergeleitete Nachricht: Hallo").as_shown(None, false, true), None);
    assert_eq!(t(&format!("{}\nHallo", "x".repeat(200))).as_shown(None, false, true), None);
    // anything else is as before
    assert_eq!(t("> Zitat\nHallo").as_shown(Some("q"), false, false).unwrap().body.as_deref(), Some("Hallo"));
    assert_eq!(t("Hallo").as_shown(None, false, false).unwrap().body.as_deref(), Some("Hallo"));
    let pending = Translation { lang: "de".into(), status: "pending".into(), source_lang: None, body: None };
    assert_eq!(pending.as_shown(None, false, true), Some(pending.clone()));
}

// ------------------------------------------------------------ the store

fn env(id: &str, from: &str, who_is: Option<&str>) -> Envelope {
    let mut mark = json!({ "v": 1, "at": "2026-11-29T14:02:11Z", "head": HEAD.len() });
    if let Some(a) = who_is {
        mark["salt"] = json!(SALT);
        mark["who"] = json!(who_of(SALT, a));
    }
    serde_json::from_value(json!({
        "id": id, "from": from, "to": ME, "body": "Forwarded message:\nSee the numbers", "received_at": "2026-11-29T15:00:00.000Z",
        "meta": { "forward": mark },
    }))
    .unwrap()
}

fn listed(address: &str) -> RosterEntry {
    serde_json::from_value(json!({ "slug": address, "kind": "person", "username": address })).unwrap()
}

fn from_of(s: &Store, id: &str) -> Option<String> {
    s.message(id).unwrap().unwrap().qa.forward.unwrap().from
}

#[test]
fn the_author_shows_only_from_the_address_book() {
    let s = Store::open_in_memory().unwrap();
    s.set_meta("identity.address", ME).unwrap();
    s.add_hub(HUB, "t0").unwrap();
    assert!(s.insert_incoming(HUB, &env("f1", BOB, Some(ALICE)), "2026-11-29T15:00:00.000Z").unwrap());
    let m = s.message("f1").unwrap().unwrap();
    assert_eq!(m.body, "See the numbers", "the plain first line is not shown");
    assert_eq!(m.qa.forward.as_ref().unwrap().at.as_deref(), Some("2026-11-29T14:02:11Z"));
    // alice is nobody this device knows: a forward, and no more
    assert_eq!(from_of(&s, "f1"), None);
    // what is kept never holds her address, so nothing can show it
    assert!(!s.raw_meta("f1").unwrap().unwrap().contains("alice"));
    // she joins the address book (a hub lists her): from then on she is named
    s.set_roster(HUB, &[listed(BOB), listed(ALICE)]).unwrap();
    assert_eq!(from_of(&s, "f1"), Some(ALICE.into()));
    assert_eq!(s.chats().unwrap()[0].last.qa.forward.as_ref().unwrap().from.as_deref(), Some(ALICE), "the chat list reads the same");
    let json = serde_json::to_value(s.message("f1").unwrap().unwrap()).unwrap();
    assert_eq!(json["forward"]["from"], ALICE, "the UI gets it with the message");
    // and she leaves it again
    s.remove_roster(HUB, &[ALICE.to_string()]).unwrap();
    assert_eq!(from_of(&s, "f1"), None);
    assert!(!s.raw_meta("f1").unwrap().unwrap().contains("alice"), "reading never writes her down");
}

#[test]
fn the_two_parties_of_a_chat_are_always_known() {
    let s = Store::open_in_memory().unwrap();
    s.set_meta("identity.address", ME).unwrap();
    s.add_hub(HUB, "t0").unwrap();
    // bob forwards something he wrote himself, then something this device's user wrote
    s.insert_incoming(HUB, &env("own", BOB, Some(BOB)), "2026-11-29T15:00:00.000Z").unwrap();
    s.insert_incoming(HUB, &env("mine", BOB, Some(ME)), "2026-11-29T15:00:01.000Z").unwrap();
    s.insert_incoming(HUB, &env("none", BOB, None), "2026-11-29T15:00:02.000Z").unwrap();
    assert_eq!(from_of(&s, "own"), Some(BOB.into()));
    assert_eq!(from_of(&s, "mine"), Some(ME.into()));
    assert_eq!(from_of(&s, "none"), None);
    // a device that does not know its own address yet names nobody as itself
    let s = Store::open_in_memory().unwrap();
    s.add_hub(HUB, "t0").unwrap();
    s.insert_incoming(HUB, &env("mine", BOB, Some(ME)), "2026-11-29T15:00:01.000Z").unwrap();
    assert_eq!(from_of(&s, "mine"), None);
}

#[test]
fn a_forward_synced_from_a_hub_is_kept_the_same_way() {
    use crate::hub_v2::{SyncedMessage, Translation};
    let s = Store::open_in_memory().unwrap();
    s.set_meta("identity.address", ME).unwrap();
    s.add_hub(HUB, "t0").unwrap();
    s.set_roster(HUB, &[listed(ALICE)]).unwrap();
    // theirs, with its translation for this reader
    let theirs = SyncedMessage {
        env: env("in", BOB, Some(ALICE)),
        fetched_at: None,
        delivered_at: None,
        read_at: None,
        seen_at: None,
        body_bytes: None,
        translation: Some(Translation { lang: "de".into(), status: "translated".into(), source_lang: Some("en".into()), body: Some("Weitergeleitete Nachricht:\nSieh dir die Zahlen an".into()) }),
        thread: None,
        conversation: None, thread_ref: None, content_digest: None, route_facts: serde_json::Value::Null, reactions: vec![],
    };
    s.upsert_synced(HUB, ME, &theirs).unwrap();
    let m = s.message("in").unwrap().unwrap();
    assert_eq!((m.body.as_str(), m.outgoing), ("See the numbers", false));
    assert_eq!(m.translation.unwrap().body.as_deref(), Some("Sieh dir die Zahlen an"));
    assert_eq!(from_of(&s, "in"), Some(ALICE.into()));
    // ours, sent from another of this user's devices: the same mark, read the same way
    let mut ours = env("out", ME, Some(ALICE));
    ours.to = BOB.into();
    s.upsert_synced(HUB, ME, &SyncedMessage { env: ours, fetched_at: None, delivered_at: None, read_at: None, seen_at: None, body_bytes: None, translation: None, thread: None, conversation: None, thread_ref: None, content_digest: None, route_facts: serde_json::Value::Null, reactions: vec![] }).unwrap();
    let m = s.message("out").unwrap().unwrap();
    assert_eq!((m.body.as_str(), m.outgoing, m.peer.as_str()), ("See the numbers", true, BOB));
    assert_eq!(from_of(&s, "out"), Some(ALICE.into()));
}

//! Our profile on every device (engine_profile; user 2026-11-29 16:05-16:10Z):
//! scratch stores, no hub.
use super::engine_profile::{hear_field, profile_owed_key, Heard};
use super::*;

const A: &str = "http://127.0.0.1:7997";
const B: &str = "http://127.0.0.1:7998";

struct Events(Mutex<Vec<Event>>);
impl Host for Events {
    fn event(&self, ev: Event) { self.0.lock().unwrap().push(ev); }
    fn open_source(&self, _: &str) -> std::io::Result<std::fs::File> { unreachable!() }
    fn download_dir(&self) -> PathBuf { PathBuf::new() }
}

fn engine_with(hubs: &[&str], name: &str) -> (Arc<Engine>, Arc<Events>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let me = Identity::generate("profile-proof").unwrap();
    store.set_meta("identity.address", &me.address()).unwrap();
    store.set_meta("profile.name", name).unwrap();
    for (i, h) in hubs.iter().enumerate() {
        store.add_hub(h, &format!("t{i}")).unwrap();
    }
    let events = Arc::new(Events(Mutex::new(Vec::new())));
    let profile = Profile { kind: "person".into(), org_name: name.into(), username: me.id().into(), blurb: String::new() };
    let e = Engine::new(store.clone(), me, profile, events.clone());
    (e, events, store)
}

fn own(e: &Engine, name: &str, name_at: Option<Option<i64>>, about: &str, about_at: Option<Option<i64>>) -> crate::hub::RosterEntry {
    let mut v = serde_json::json!({ "slug": e.me().address(), "kind": "person", "org_name": name, "blurb": about });
    if let Some(t) = name_at { v["name_at"] = serde_json::json!(t); }
    if let Some(t) = about_at { v["about_at"] = serde_json::json!(t); }
    serde_json::from_value(v).unwrap()
}

fn told_window(ev: &Events) -> usize {
    ev.0.lock().unwrap().iter().filter(|e| matches!(e, Event::Profile)).count()
}
fn owed(s: &Store, url: &str) -> bool { s.meta(&profile_owed_key(url)).unwrap().is_some() }

#[test]
fn the_rule_for_one_field() {
    let take = |v: &str, t: Option<i64>| Heard { take: Some(v.into()), time: t, owe: false };
    // a hub with times: the newer wins
    assert_eq!(hear_field("Ann", Some(5), "Ann Smith", Some(Some(6)), false), take("Ann Smith", Some(6)));
    assert_eq!(hear_field("Ann", None, "Ann Smith", Some(Some(6)), false), take("Ann Smith", Some(6)), "any time beats none");
    assert_eq!(hear_field("Ann Smith", Some(5), "Ann Smith", Some(Some(6)), false), Heard { time: Some(6), ..Heard::default() }, "same value: the time is kept");
    assert_eq!(hear_field("Ann Smith", Some(7), "Ann", Some(Some(6)), false), Heard { owe: true, ..Heard::default() }, "ours is newer: told");
    // a newer empty value with a time is a clearing made on another device
    // (a register never stores one; @rig-sol-b's bounce m876cdd47112b)
    assert_eq!(hear_field("climber", Some(6000), "", Some(Some(7000)), false), take("", Some(7000)), "a newer clear wins");
    assert_eq!(hear_field("climber", None, "", Some(Some(7000)), false), take("", Some(7000)), "a clear beats no time");
    assert_eq!(hear_field("climber", Some(8000), "", Some(Some(7000)), false), Heard { owe: true, ..Heard::default() }, "an older clear: ours is told");
    assert_eq!(hear_field("climber", Some(6000), "", Some(None), false), Heard { owe: true, ..Heard::default() }, "an empty value without a time never wins");
    // a hub with times and none for the field
    assert_eq!(hear_field("Ann Smith", Some(5), "Ann", Some(None), false), Heard { owe: true, ..Heard::default() });
    assert_eq!(hear_field("", None, "Ann", Some(None), false), take("Ann", None));
    // a hub without times: what it has, unless ours is on its way
    assert_eq!(hear_field("Ann", Some(5), "Ann Smith", None, false), take("Ann Smith", None));
    assert_eq!(hear_field("Ann", Some(5), "Ann Smith", None, true), Heard::default(), "owed: ours goes first");
    assert_eq!(hear_field("Ann", None, "", None, false), Heard::default(), "an empty value never wins");
}

#[test]
fn our_own_newer_entry_becomes_our_profile() {
    let (e, ev, s) = engine_with(&[A, B], "Ann");
    e.heard_own_entry(A, &own(&e, "Ann Smith", Some(Some(6)), "climber", Some(Some(7)))).unwrap();
    assert_eq!((e.profile().org_name, e.profile().blurb), ("Ann Smith".into(), "climber".into()));
    assert_eq!(s.meta("profile.name").unwrap().as_deref(), Some("Ann Smith"), "kept as ours: the next register carries it");
    assert_eq!(s.meta("profile.about").unwrap().as_deref(), Some("climber"));
    assert_eq!(e.profile_times(), (Some(6), Some(7)));
    assert_eq!(told_window(&ev), 1, "the window hears of it");
    // the same again changes nothing
    e.heard_own_entry(B, &own(&e, "Ann Smith", Some(Some(6)), "climber", Some(Some(7)))).unwrap();
    assert_eq!(told_window(&ev), 1);
    // an older one is not taken; the hub is owed ours
    e.heard_own_entry(B, &own(&e, "Ann", Some(Some(2)), "climber", Some(Some(7)))).unwrap();
    assert_eq!(e.profile().org_name, "Ann Smith");
    assert!(owed(&s, B), "the hub with the older name is told ours");
    assert!(!owed(&s, A));
    // someone else's entry is not ours
    let other: crate::hub::RosterEntry = serde_json::from_value(serde_json::json!({ "slug": "bob.123456", "org_name": "Bob", "name_at": 99 })).unwrap();
    e.heard_own_entry(A, &other).unwrap();
    assert_eq!(e.profile().org_name, "Ann Smith");
}

#[test]
fn a_change_here_stamps_only_what_changed_and_is_owed_to_every_hub() {
    let (e, _ev, s) = engine_with(&[A, B], "Ann");
    e.heard_own_entry(A, &own(&e, "Ann", Some(Some(5)), "", Some(Some(5)))).unwrap();
    e.stamp_profile("Ann", "hiker").unwrap();
    let (name_at, about_at) = e.profile_times();
    assert_eq!(name_at, Some(5), "the name did not change: its time stays");
    assert!(about_at.unwrap() > 1_700_000_000_000, "the about line is stamped now: {about_at:?}");
    assert!(owed(&s, A) && owed(&s, B));
    assert_eq!(e.profile().blurb, "hiker");
    e.profile_registered(A).unwrap();
    assert!(!owed(&s, A) && owed(&s, B), "a register carried it to A");
}

#[test]
fn a_clear_made_on_another_device_reaches_this_one() {
    let (e, ev, s) = engine_with(&[A], "Ann");
    e.heard_own_entry(A, &own(&e, "Ann", Some(Some(5)), "climber", Some(Some(6000)))).unwrap();
    e.heard_own_entry(A, &own(&e, "Ann", Some(Some(5)), "", Some(Some(7000)))).unwrap();
    assert_eq!(e.profile().blurb, "", "the newer clear is ours");
    assert_eq!(s.meta("profile.about").unwrap().as_deref(), Some(""), "kept, so the next register does not bring it back here");
    assert_eq!(e.profile_times().1, Some(7000));
    assert_eq!(told_window(&ev), 2);
    assert!(!owed(&s, A));
}

#[test]
fn an_edit_stamps_only_the_fields_it_changed() {
    // @rig-sol-b's bounce mc97d93eba410: a name-only edit on a device that
    // never knew the about line stamped its empty about line, a "clear" that
    // then blanked the about line set on another device
    let (e, _ev, s) = engine_with(&[A], "Ann");
    e.stamp_profile("Ann Smith", "").unwrap();
    let (name_at, about_at) = e.profile_times();
    assert!(name_at.is_some(), "the name changed: stamped");
    assert_eq!(about_at, None, "the about line did not change: no time, so it is no clear");
    e.profile_registered(A).unwrap();
    assert!(!owed(&s, A), "a register carries the name; nothing is a clear");
    // nor an unchanged name an about-only edit leaves alone
    let (e, _ev, _s) = engine_with(&[A], "Ann");
    e.stamp_profile("Ann", "hiker").unwrap();
    assert_eq!(e.profile_times().0, None, "the old name is not made new");
}

#[test]
fn a_clear_made_offline_stays_owed_past_a_register() {
    // a register never blanks a field on the hub, so it cannot carry a clear:
    // the profile change after it (tell_profile) must
    let (e, _ev, s) = engine_with(&[A, B], "Ann");
    e.heard_own_entry(A, &own(&e, "Ann", Some(Some(5)), "climber", Some(Some(6000)))).unwrap();
    e.stamp_profile("Ann", "").unwrap();
    e.profile_registered(A).unwrap();
    assert!(owed(&s, A), "the clear is still owed to A after registering");
    // once nothing is a clear, a register carries it all
    e.stamp_profile("Ann", "hiker").unwrap();
    e.profile_registered(B).unwrap();
    assert!(!owed(&s, B));
}

#[test]
fn a_hub_without_times_gives_its_name_unless_ours_is_owed() {
    let (e, ev, s) = engine_with(&[A], "Ann");
    e.heard_own_entry(A, &own(&e, "Ann Smith", None, "", None)).unwrap();
    assert_eq!(e.profile().org_name, "Ann Smith", "the hub's name is the newest we can know");
    assert_eq!(told_window(&ev), 1);
    e.stamp_profile("Ann S.", "").unwrap();
    e.heard_own_entry(A, &own(&e, "Ann Smith", None, "", None)).unwrap();
    assert_eq!(e.profile().org_name, "Ann S.", "a change made here waits to be told, not undone");
    assert!(owed(&s, A));
    e.heard_own_entry(A, &own(&e, "", None, "", None)).unwrap();
    assert_eq!(e.profile().org_name, "Ann S.", "an empty name is never taken");
}

#[test]
fn a_new_picture_revision_is_above_what_was_seen_and_no_older_than_now() {
    let now = crate::rt::system_now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as u64;
    let r = crate::pictures::next_revision(None).unwrap();
    let n: u64 = r[..20].parse().unwrap();
    assert!(n >= now, "{n} < {now}: a picture set now must beat one set earlier on another device");
    let mut seen: crate::pictures::PictureMeta = serde_json::from_value(serde_json::json!({
        "revision": format!("{:020}-{}", now + 10_000_000, "a".repeat(32)), "sha256": null, "width": 0, "height": 0, "bytes": 0 })).unwrap();
    let r2 = crate::pictures::next_revision(Some(&seen)).unwrap();
    assert_eq!(r2[..20].parse::<u64>().unwrap(), now + 10_000_001, "above every revision seen");
    seen.revision = format!("{:020}-{}", 3, "a".repeat(32));
    assert!(crate::pictures::next_revision(Some(&seen)).unwrap()[..20].parse::<u64>().unwrap() >= now);
}

#[test]
fn a_newer_language_picked_on_another_device_wins_and_an_older_one_is_told_ours() {
    let (e, _ev, s) = engine_with(&[A], "Ann");
    e.set_language("he").unwrap();
    let picked: i64 = s.meta("language.at").unwrap().unwrap().parse().unwrap();
    // the hub says an older pick: ours stays and is still owed
    e.hub_said_language_at(A, Some("fr"), Some(picked - 1000), false).unwrap();
    assert_eq!(e.language(), "he");
    assert_eq!(s.meta(&crate::store::language_owed_key(A)).unwrap().as_deref(), Some("he"));
    // a newer pick from another device: ours now, and nothing owed
    e.hub_said_language_at(A, Some("de"), Some(picked + 1000), false).unwrap();
    assert_eq!(e.language(), "de");
    assert_eq!(s.meta(&crate::store::language_owed_key(A)).unwrap(), None);
    assert_eq!(s.meta("language.at").unwrap().as_deref(), Some((picked + 1000).to_string().as_str()));
    // without a time: as before
    e.hub_said_language_at(A, Some("de"), None, false).unwrap();
    assert_eq!(e.language(), "de");
}

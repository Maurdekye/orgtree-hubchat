//! Synthetic direct facts, two distinct sets of lookup handles, one content digest.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use orgtree_mailhub_routing::wire::{canonical, sha256};
use ring::signature::{Ed25519KeyPair, KeyPair};

const ID: &str = "m1";

fn pair(hub: &str) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[if hub == A { 11 } else { 12 }; 32]).unwrap()
}

fn enroll(s: &Store, hub: &str) {
    let key = URL_SAFE_NO_PAD.encode(pair(hub).public_key().as_ref());
    assert!(s
        .pin_route_key(hub, if hub == A { A_ID } else { B_ID }, "1", &key)
        .unwrap());
}

fn message(hub: &str, thread: bool) -> Value {
    let mut m = if thread {
        named(hub, "original")
    } else {
        copy(hub)
    };
    let handles = if hub == A { ["1", "2"] } else { ["3", "4"] };
    let file = |i: usize| {
        json!({"name":if i==0 {"x.bin"} else {"y.bin"},
         "bytes":2,"id":handles[i].repeat(32),"sha256":sha256(&[i as u8,1-i as u8])})
    };
    m["attachments"] = json!([file(0), file(1), file(0)]);
    m["received_at"] = json!("2026-12-20T00:00:08.000Z");
    m["thread_id"] = if thread {
        json!("review")
    } else {
        json!("opaque")
    };
    m["body"] = json!("full original body");
    let files: Vec<_> = m["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| json!([f["name"], f["bytes"], f["sha256"]]))
        .collect();
    let input = json!([
        "mailhub/content/v1",
        "b".repeat(64),
        "a".repeat(64),
        m["conversation"],
        ID,
        m["kind"],
        m["sent_at"],
        if thread {
            Value::Null
        } else {
            m["thread_id"].clone()
        },
        m["reply_to"],
        m["meta"],
        sha256(m["body"].as_str().unwrap().as_bytes()),
        files
    ]);
    let digest = sha256(&canonical(&input).unwrap());
    m["content_digest"] = json!(digest);
    let at = m["received_at"].clone();
    let f = &mut m["route_facts"]["facts"][0];
    f["accepted_at"] = at;
    f["content_digest"] = json!(digest);
    let fact = json!([
        "mailhub/fact/v1",
        f["hub_id"],
        f["name"],
        ID,
        f["from_owner"],
        f["to_owner"],
        digest,
        f["accepted_at"],
        "1"
    ]);
    f["signature"] =
        json!(URL_SAFE_NO_PAD.encode(pair(hub).sign(&canonical(&fact).unwrap()).as_ref()));
    m
}

fn prepare(s: &Store, me: &str) {
    setup(s);
    s.set_meta("identity.address", me).unwrap();
    enroll(s, A);
    enroll(s, B);
}

fn admit_copy(s: &Store, me: &str, hub: &str, v: Value) {
    let m = serde_json::from_value(v).unwrap();
    s.upsert_synced_authorized_for_test(hub, me, &m, 0, false)
        .unwrap();
    assert!(s.message_hubs(ID).unwrap().contains(&hub.to_owned()));
}

fn ids(s: &Store) -> Vec<String> {
    let m = s.message(ID).unwrap().unwrap();
    assert_eq!(m.attachments.len(), 3);
    m.attachments.into_iter().map(|a| a.local_id).collect()
}

fn bound(s: &Store, me: &str, hub: &str, local: &str) -> FileBinding {
    let RouteFile::Protected(p) = s.route_file(me, ID, local, hub).unwrap() else {
        panic!("no verified file")
    };
    p
}

#[test]
fn a_file_is_read_from_another_hub_that_has_the_same_one() {
    let s = Store::open_in_memory().unwrap();
    prepare(&s, ME);
    admit_copy(&s, ME, A, message(A, false));
    let local = ids(&s).remove(0);
    assert_eq!(s.move_file(ME, ID, &local, B).unwrap(), None, "that hub has no copy yet");
    admit_copy(&s, ME, B, message(B, false));

    s.begin_download(&local, "p", "d").unwrap();
    let job = s.download_job(&local).unwrap().unwrap();
    s.download_checkpoint(&local, job.attempt, &crate::download::DownloadCheckpoint { confirmed: 1, validator: Some("v".into()), updated_ms: 1 }).unwrap();
    let there = bound(&s, ME, B, &local);
    assert_eq!(s.move_file(ME, ID, &local, B).unwrap().as_ref(), Some(&there.handle));
    let a = s.message(ID).unwrap().unwrap().attachments.remove(0);
    assert_eq!((a.hub.as_deref(), a.hub_id.as_deref()), (Some(B), Some(there.handle.as_str())));
    let job = s.download_job(&local).unwrap().unwrap();
    assert_eq!((job.checkpoint.confirmed, job.checkpoint.validator), (0, None), "another hub's bytes don't continue");

    // a hub that no longer has the files isn't asked again; the others stay
    s.forget_files(ID, A).unwrap();
    assert_eq!(s.move_file(ME, ID, &local, A).unwrap(), None);
    assert!(s.move_file(ME, ID, &local, B).unwrap().is_some());
}

fn unavailable(s: &Store, hub: &str, local: &str) {
    assert!(matches!(
        s.route_file(ME, ID, local, hub).unwrap(),
        RouteFile::Unavailable
    ));
}

fn count(s: &Store) -> usize {
    s.with(|c| c.query_row("SELECT count(*) FROM route_file_proofs", [], |r| r.get(0)))
        .unwrap()
}

#[test]
fn routes_files_both_directions_keep_order_and_distinct_holder_handles_on_reopen() {
    for me in [ME, THEM] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("files.sqlite");
        let s = Store::open(&path).unwrap();
        prepare(&s, me);
        for hub in [A, B] {
            admit_copy(&s, me, hub, message(hub, false))
        }
        let locals = ids(&s);
        assert_ne!(locals[0], locals[2]);
        let original = bound(&s, me, A, &locals[0]);
        drop(s);
        let s = Store::open(&path).unwrap();
        assert!(original == bound(&s, me, A, &locals[0]));
        assert_eq!(count(&s), 2);
        for (i, local) in locals.iter().enumerate() {
            let a = bound(&s, me, A, local);
            let b = bound(&s, me, B, local);
            assert_eq!((a.position, b.position), (i, i));
            assert_eq!(a.handle, if i == 1 { "2" } else { "1" }.repeat(32));
            assert_eq!(b.handle, if i == 1 { "4" } else { "3" }.repeat(32));
            assert!(a.digest == b.digest && a.sha256 == b.sha256 && a.bytes == 2 && b.bytes == 2);
            assert!(
                a.uuid == A_ID
                    && b.uuid == B_ID
                    && a.hub == A
                    && b.hub == B
                    && a.fact_hash != b.fact_hash
            );
            assert!(
                a.local_id == *local
                    && b.local_id == *local
                    && a.account == me
                    && a.message_id == ID
            );
            assert_eq!(
                a.sha256,
                if i == 1 {
                    sha256(&[1, 0])
                } else {
                    sha256(&[0, 1])
                }
            );
        }
        assert!(
            s.owed_deliveries(A).unwrap().is_empty() && s.owed_deliveries(B).unwrap().is_empty()
        );
    }
}

#[test]
fn routes_files_replay_refreshes_stale_handles_only_from_verified_full_copy() {
    let s = Store::open_in_memory().unwrap();
    setup(&s);
    s.set_meta("identity.address", ME).unwrap();
    let m = message(A, false);
    // Unpinned hub defers into route_pending and cannot obtain custody.
    assert!(!s
        .upsert_synced(A, ME, &serde_json::from_value(m.clone()).unwrap())
        .unwrap());
    assert!(s.message(ID).unwrap().is_none());
    // Simulate a pre-existing unproved custody row before enrollment.
    s.with(|c| c.execute("DELETE FROM route_pending", []))
        .unwrap();
    enroll(&s, A);
    admit_copy(&s, ME, A, m.clone());
    s.with(|c| {
        c.execute_batch(
            "DELETE FROM route_file_proofs; DELETE FROM route_endpoints; DELETE FROM route_trust; DELETE FROM route_keys;",
        )
    })
    .unwrap();
    let local = &ids(&s)[0];
    unavailable(&s, A, local);
    enroll(&s, A);
    unavailable(&s, A, local);
    let mut preview = m.clone();
    preview["body_bytes"] = json!(18);
    preview["body"] = json!("full");
    s.upsert_synced_authorized_for_test(A, ME, &serde_json::from_value(preview).unwrap(), 0, false)
        .unwrap();
    unavailable(&s, A, local);
    admit_copy(&s, ME, A, m.clone());
    let first = bound(&s, ME, A, local);
    let mut changed = m.clone();
    for i in [0usize, 2] {
        changed["attachments"][i]["id"] = json!("e".repeat(32));
    }
    // A plausible same-length locator swap is invisible to Content::digest.
    s.with(|c| {
        c.execute(
            "UPDATE route_copies SET locators=?",
            [changed["attachments"].to_string()],
        )
    })
    .unwrap();
    unavailable(&s, A, local);
    let mut wrong = changed.clone();
    wrong["attachments"].as_array_mut().unwrap().swap(0, 1);
    s.upsert_synced_authorized_for_test(A, ME, &serde_json::from_value(wrong).unwrap(), 0, false)
        .unwrap();
    unavailable(&s, A, local);
    admit_copy(&s, ME, A, changed.clone());
    let next = bound(&s, ME, A, local);
    assert!(next != first && next.handle == "e".repeat(32) && next.digest == first.digest);
    changed["attachments"][0]["id"] = json!("../bad");
    admit_copy(&s, ME, A, changed);
    unavailable(&s, A, local);
    assert_eq!(count(&s), 0);
}

#[test]
fn routes_files_withdraw_forget_and_remove_release_only_one_holder() {
    for remove in 0..3 {
        let s = Store::open_in_memory().unwrap();
        prepare(&s, ME);
        for hub in [A, B] {
            admit_copy(&s, ME, hub, message(hub, false))
        }
        let local = &ids(&s)[0];
        if remove == 2 {
            // Option B: forget_hub_messages forgets ordinary messages on A
            // while preserving previously admitted routed_mail custody and proofs.
            let ord: SyncedMessage = serde_json::from_value(json!({
                "id": "ord-a",
                "from": THEM,
                "to": ME,
                "body": "ordinary",
                "sent_at": "2026-12-20T00:00:01Z",
                "received_at": "2026-12-20T00:00:01Z"
            }))
            .unwrap();
            assert!(s.upsert_synced(A, ME, &ord).unwrap());
            s.forget_hub_messages(A).unwrap();
            assert!(s.message("ord-a").unwrap().is_none());
            assert_eq!(count(&s), 2);
            assert_eq!(bound(&s, ME, A, local).handle, "1".repeat(32));
            assert_eq!(bound(&s, ME, B, local).handle, "3".repeat(32));
        } else {
            match remove {
                0 => {
                    s.remove_synced_copy(A, ID).unwrap();
                }
                _ => {
                    s.remove_hub(A).unwrap();
                }
            }
            unavailable(&s, A, local);
            assert_eq!(count(&s), 1);
            assert_eq!(bound(&s, ME, B, local).handle, "3".repeat(32));
        }
        s.forget_message(ID, &[], "now").unwrap();
        assert_eq!(count(&s), 0);
        unavailable(&s, A, local);
        unavailable(&s, B, local);
        assert!(!admit(&s, B, message(B, false)));
        assert_eq!(count(&s), 0);
    }
}

#[test]
fn routes_files_live_account_hub_owners_and_thread_are_required() {
    let s = Store::open_in_memory().unwrap();
    prepare(&s, ME);
    put(&s, A, "original");
    admit_copy(&s, ME, A, message(A, true));
    let local = &ids(&s)[0];
    let proof = bound(&s, ME, A, local);
    unavailable(&s, B, local);
    assert!(matches!(
        s.route_file(ME, "wrong", local, A).unwrap(),
        RouteFile::Unavailable
    ));
    unavailable(&s, A, "wrong");
    s.set_hub_enabled(A, false).unwrap();
    unavailable(&s, A, local);
    s.set_hub_enabled(A, true).unwrap();
    s.set_meta("identity.address", THEM).unwrap();
    unavailable(&s, A, local);
    assert!(matches!(
        s.route_file(THEM, ID, local, A).unwrap(),
        RouteFile::Unavailable
    ));
    s.set_meta("identity.address", ME).unwrap();
    assert!(bound(&s, ME, A, local) == proof);
    s.upsert_roster(
        A,
        &[serde_json::from_value(
            json!({"slug":THEM,"kind":"person","picture_owner":"e".repeat(64)}),
        )
        .unwrap()],
    )
    .unwrap();
    unavailable(&s, A, local);
    setup(&s);
    put(&s, A, "replacement");
    unavailable(&s, A, local);
    s.wipe().unwrap();
    assert_eq!(count(&s), 0);
    prepare(&s, ME);
    unavailable(&s, A, local);
}

#[test]
fn routes_files_missing_direct_proof_and_local_disagreement_fail_closed() {
    for sql in [
        "DELETE FROM route_file_proofs",
        "UPDATE route_file_proofs SET witness=x'00'",
        "UPDATE route_copies SET fact='{}'",
        "UPDATE route_copies SET accepted='different'",
        "UPDATE routed_mail SET digest='wrong'",
        "UPDATE route_copies SET uuid='other'",
        "UPDATE route_trust SET suspended=1",
        "DELETE FROM route_keys",
        "UPDATE route_endpoints SET confirmed=0",
        "UPDATE meta SET value='other' WHERE key LIKE 'hub.hub_id.%'",
        "DELETE FROM roster WHERE address='me.aaaaaa'",
        "UPDATE messages SET peer='other'",
        "UPDATE attachments SET position=2-position",
        "UPDATE attachments SET hub_id=NULL WHERE position=0",
        "UPDATE attachments SET bytes=3 WHERE position=2",
        "UPDATE attachments SET route_position=NULL",
        "INSERT INTO route_removed(id,uuid,hub) SELECT id,uuid,'' FROM route_copies",
        "DELETE FROM routed_mail",
    ] {
        let s = Store::open_in_memory().unwrap();
        prepare(&s, ME);
        admit_copy(&s, ME, A, message(A, false));
        let local = &ids(&s)[0];
        let _ = bound(&s, ME, A, local);
        s.with(|c| c.execute_batch(sql)).unwrap();
        assert!(
            matches!(
                s.route_file(ME, ID, local, A).unwrap(),
                RouteFile::Unavailable
            ),
            "{sql}"
        );
    }
}

#[test]
fn routes_files_rollback_legacy_and_query_error_are_distinct() {
    let s = Store::open_in_memory().unwrap();
    prepare(&s, ME);
    s.with(|c| {
        c.execute_batch(
            "CREATE TRIGGER refuse_proof BEFORE INSERT ON route_file_proofs
         BEGIN SELECT RAISE(ABORT,'fixture'); END;",
        )
    })
    .unwrap();
    let m: SyncedMessage = serde_json::from_value(message(A, false)).unwrap();
    assert!(s.upsert_synced_authorized_for_test(A, ME, &m, 0, false).is_err());
    assert!(s.message(ID).unwrap().is_none() && s.route_evidence(ID).unwrap().is_empty());
    assert!(s.message_hubs(ID).unwrap().is_empty() && count(&s) == 0);
    let mut legacy = m;
    legacy.content_digest = None;
    legacy.conversation = None;
    legacy.route_facts = Value::Null;
    assert!(s.upsert_synced(A, ME, &legacy).unwrap());
    let local = &ids(&s)[0];
    assert!(matches!(
        s.route_file(ME, ID, local, A).unwrap(),
        RouteFile::Legacy
    ));
    s.with(|c| c.execute_batch("ALTER TABLE attachments RENAME COLUMN route_position TO absent"))
        .unwrap();
    assert!(s.route_file(ME, ID, local, A).is_err());
}

#[test]
fn routes_files_v44_existing_path_is_not_a_verified_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upgrade.sqlite");
    let m = message(A, false);
    {
        let c = legacy_schema_fixture(&path, 44);
        c.execute("INSERT INTO messages(id,peer,outgoing,hub,body,created_at,state) VALUES(?,?,0,?,'display only','now','received')",
            [ID,THEM,A]).unwrap();
        c.execute(
            "INSERT INTO routed_mail(id,sender,recipient,digest,anchor) VALUES(?,?,?,?,'now')",
            params![ID, THEM, ME, m["content_digest"].as_str().unwrap()],
        )
        .unwrap();
        c.execute("INSERT INTO message_hubs(id,hub) VALUES(?,?)", [ID, A])
            .unwrap();
        for i in 0..3usize {
            let f = &m["attachments"][i];
            c.execute("INSERT INTO attachments(local_id,message_id,position,hub_id,hub,name,bytes,state,local_path)
                VALUES(?,?,?,?,?,?,2,'done','previous')",params![i.to_string(),ID,i as i64,f["id"].as_str(),A,f["name"].as_str()]).unwrap();
        }
    }
    let s = Store::open(&path).unwrap();
    prepare(&s, ME);
    assert_eq!(count(&s), 0);
    unavailable(&s, A, "0");
    admit_copy(&s, ME, A, m);
    let p = bound(&s, ME, A, "0");
    assert_eq!(p.position, 0);
    assert_eq!(p.handle, "1".repeat(32));
}

#[test]
fn routes_files_recompute_content_and_refuse_a_carried_or_aliased_source() {
    let s = Store::open_in_memory().unwrap();
    prepare(&s, ME);
    let mut a = message(A, false);
    let b = message(B, false);
    a["route_facts"]["facts"]
        .as_array_mut()
        .unwrap()
        .push(b["route_facts"]["facts"][0].clone());
    admit_copy(&s, ME, A, a);
    let local = &ids(&s)[0];
    assert_eq!(s.signed_acceptances(ID).unwrap().len(), 2);
    assert_eq!(count(&s), 1);
    unavailable(&s, B, local);
    s.set_hub_feeds(B, Some(A_ID), false, None).unwrap();
    assert!(s
        .pin_route_key(
            B,
            A_ID,
            "1",
            &URL_SAFE_NO_PAD.encode(pair(A).public_key().as_ref())
        )
        .unwrap());
    unavailable(&s, B, local);
    let _ = bound(&s, ME, A, local);
    let raw: Vec<u8> = s
        .with(|c| c.query_row("SELECT witness FROM route_file_proofs", [], |r| r.get(0)))
        .unwrap();
    let mut witness: Value = serde_json::from_slice(&raw).unwrap();
    assert!(witness.get("body").is_none());
    assert_eq!(witness["body_sha256"], sha256(b"full original body"));
    witness["body_sha256"] = json!(sha256(b"another body"));
    let altered = canonical(&witness).unwrap();
    s.with(|c| c.execute("UPDATE route_file_proofs SET witness=?", [altered]))
        .unwrap();
    unavailable(&s, A, local);
}

#[test]
fn routes_files_storage_bound_and_wrong_endpoint_never_select_legacy() {
    let s = Store::open_in_memory().unwrap();
    prepare(&s, ME);
    let mut m = message(A, false);
    // A handle is opaque, so its shape is checked in addition to Content.
    m["attachments"][1]["id"] = json!("0".repeat(65537));
    admit_copy(&s, ME, A, m);
    let local = &ids(&s)[0];
    unavailable(&s, A, local);
    unavailable(&s, "https://not-a-holder.invalid", local);
    assert_eq!(count(&s), 0);
    admit_copy(&s, ME, A, message(A, false));
    assert!(s
        .with(|c| c.execute("UPDATE route_file_proofs SET witness=zeroblob(65537)", []))
        .is_err());
    let _ = bound(&s, ME, A, local);
}

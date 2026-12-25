//! What one hub event costs in reads from the database file (ticket
//! hubchat-uses-too-many-resources-laggier-recently). A message, a receipt or a contact that comes online makes the
//! window, the tray, the taskbar and the launcher read their lists again, so none of those reads may grow with the text
//! of the messages kept here. Counted in pages SQLite had to fetch from the file, which no other load changes.
use super::*;

const HUB: &str = "http://scratch.invalid:7370";
const ME: &str = "me.000000";
/// Beyond one page, as an agent's longer message is: its text goes on in pages of its own.
const LONG: usize = 9_000;

/// `chats` chats (every third a thread) of `each` messages, the newest `unread` of each unread; one feed likewise.
fn filled(dir: &tempfile::TempDir, chats: usize, each: usize, unread: usize, text: usize) -> Store {
    let s = Store::open(&dir.path().join("cost.sqlite3")).unwrap();
    s.add_hub(HUB, "2026-10-19T00:00:00.000Z").unwrap();
    let body = "x".repeat(text);
    s.with(|c| {
        let tx = c.transaction()?;
        for p in 0..chats {
            let contact = format!("p{p}.abcdef");
            tx.execute("INSERT INTO roster(address, hub, kind, username) VALUES(?,?,'org',?)", params![contact, HUB, contact])?;
            let peer = if p % 3 == 2 { format!("{contact}/work") } else { contact.clone() };
            if p % 3 == 2 {
                tx.execute("INSERT INTO threads(hub, contact, thread, id, open) VALUES(?,?,'work',?,1)", params![HUB, contact, format!("t{p}")])?;
            }
            for i in 0..each {
                let out = i % 2 == 0;
                let new = !out && i >= each.saturating_sub(unread * 2);
                tx.execute(
                    "INSERT INTO messages(id, peer, outgoing, hub, body, received_at, created_at, state, seen) VALUES(?1,?2,?3,?4,?5,?6,?6,?7,?8)",
                    params![format!("m{p}-{i}"), peer, out, HUB, body, format!("2026-12-01T{:02}:{:02}:{:02}.000Z", i / 3600, i / 60 % 60, i % 60),
                            if out { "read" } else { "received" }, !new],
                )?;
            }
        }
        tx.execute("INSERT INTO feeds(hub_id, slug, hub, mode, listed) VALUES('h1','news',?,'subscribe',1)", [HUB])?;
        for i in 0..each {
            tx.execute(
                "INSERT INTO feed_posts(hub_id, slug, id, seq, sender, author_ref, at, body, read) VALUES('h1','news',?1,?2,'p0.abcdef','p0.abcdef',?3,?4,?5)",
                params![format!("f{i}"), i as i64 + 1, format!("2026-12-01T00:{:02}:{:02}.000Z", i / 60 % 60, i % 60), body, i + unread < each],
            )?;
        }
        tx.commit()
    })
    .unwrap();
    s
}

/// The pages `read` fetched from the file, starting with nothing kept in memory.
fn pages<T>(s: &Store, read: impl FnOnce(&Store) -> Result<T>) -> (T, i32) {
    let misses = |reset: bool| {
        s.with(|c| {
            let (mut now, mut high) = (0, 0);
            // SAFETY: the connection is open and held by `with` for the call; both out-pointers are valid.
            unsafe {
                if reset { rusqlite::ffi::sqlite3_db_release_memory(c.handle()); }
                rusqlite::ffi::sqlite3_db_status(c.handle(), rusqlite::ffi::SQLITE_DBSTATUS_CACHE_MISS, &mut now, &mut high, reset as i32);
            }
            Ok(now)
        })
        .unwrap()
    };
    misses(true);
    let out = read(s).unwrap();
    (out, misses(false))
}

type Read = (&'static str, fn(&Store) -> Result<()>);
const READS: &[Read] = &[
    ("chats", |s| s.chats().map(drop)),
    ("tray_overview", |s| s.tray_overview().map(drop)),
    ("taskbar_attention", |s| s.taskbar_attention().map(drop)),
    ("taskbar_counts", |s| s.taskbar_counts().map(drop)),
    ("shortcut_contacts", |s| s.shortcut_contacts(true, None).map(drop)),
    ("unread", |s| s.unread("p0.abcdef").map(drop)),
    ("mark_seen", |s| s.mark_seen("p1.abcdef", "2026-12-02T00:00:00.000Z").map(drop)),
    ("newest_unread_incoming", |s| s.newest_unread_incoming("p0.abcdef").map(drop)),
    ("directory", |s| s.directory().map(drop)),
    ("threads", |s| s.threads().map(drop)),
    ("feeds", |s| s.feeds(ME).map(drop)),
    ("transfer_page", |s| s.transfer_page("").map(drop)),
    ("chat_50", |s| s.chat("p0.abcdef", None, None, 50).map(drop)),
];

#[test]
#[ignore = "measurement"]
fn measure_event_cost() {
    let dir = tempfile::tempdir().unwrap();
    // about the size of a real one (38 MB)
    let s = filled(&dir, 40, 300, 1, 2_600);
    println!("file {} KB", std::fs::metadata(dir.path().join("cost.sqlite3")).unwrap().len() / 1024);
    for (name, read) in READS {
        let t = std::time::Instant::now();
        let (_, n) = pages(&s, |s| read(s));
        println!("COST {name}: {n} pages, {} KB, {:.1} ms", n * 4, t.elapsed().as_secs_f64() * 1000.0);
    }
}

/// The same reads with ten times the messages, and with texts eighteen times as long, fetch the same pages, give or take
/// a level of an index. Before, the chat list and the tray's each read every page of every message at each event.
#[test]
fn what_an_event_reads_does_not_grow_with_the_history_or_its_texts() {
    let cost = |each: usize, text: usize| -> Vec<(&'static str, i32)> {
        let dir = tempfile::tempdir().unwrap();
        let s = filled(&dir, 12, each, 1, text);
        READS.iter().map(|(name, read)| (*name, pages(&s, |s| read(s)).1)).collect()
    };
    let small = cost(30, 500);
    for (what, now) in [("ten times the messages", cost(300, 500)), ("long texts", cost(300, LONG))] {
        for ((name, was), (_, now)) in small.iter().zip(&now) {
            // one message row is read for each chat and each unread message, with its text; `chat_50` reads 50 of them
            let rows = match *name { "chats" => 24, "chat_50" => 50, "mark_seen" | "newest_unread_incoming" => 4, "feeds" => 2, _ => 0 };
            let most = was + 40 + rows * 3;
            assert!(*now <= most, "{name} with {what}: {now} pages, {was} with a short history (at most {most})");
        }
    }
}

/// The chat list, the tray's and the unread count of a chat say what they said when they were counted row by row.
#[test]
fn the_lists_and_counts_are_those_counted_row_by_row() {
    let s = Store::open_in_memory().unwrap();
    s.add_hub(HUB, "2026-10-19T00:00:00.000Z").unwrap();
    let mut seed = 7u32;
    let mut roll = |n: u32| { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345); (seed >> 16) % n };
    let peers = ["a.111111", "a.111111/one", "a.111111/two", "b.222222", "b.222222/gone", "c.333333/only", "ab.444444", "d.555555"];
    s.with(|c| {
        for t in ["one", "two"] {
            c.execute("INSERT INTO threads(hub, contact, thread, id, open) VALUES(?1,'a.111111',?2,?2,?3)", params![HUB, t, t == "one"])?;
        }
        c.execute("INSERT INTO threads(hub, contact, thread, id, open) VALUES(?1,'c.333333','only','o',1)", [HUB])?;
        c.execute("INSERT INTO closed_dms(peer) VALUES('d.555555')", [])?;
        for (peer, n) in [("a.111111", 3), ("a.111111/one", 2), ("a.111111/two", 5), ("b.222222/never-loaded", 4), ("z.999999", 6)] {
            c.execute("INSERT INTO history_marks(hub, peer, old_unread) VALUES(?,?,?)", params![HUB, peer, n])?;
        }
        for i in 0..400 {
            let out = roll(2) == 0;
            c.execute(
                "INSERT INTO messages(id, peer, outgoing, body, created_at, state, seen) VALUES(?,?,?,'t',?,'received',?)",
                params![format!("m{i}"), peers[roll(8) as usize], out, format!("2026-12-01T00:{:02}:{:02}.{i:03}Z", roll(60), roll(60)), out || roll(4) > 0],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let rows = |sql: &str| -> Vec<(String, u64)> {
        s.with(|c| c.prepare(sql)?.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?.collect()).unwrap()
    };
    let by_row = rows(
        "SELECT peer, SUM(CASE WHEN outgoing=0 AND seen=0 THEN 1 ELSE 0 END)
             + (SELECT COALESCE(SUM(h.old_unread), 0) FROM effective_unread h WHERE h.peer=messages.peer), MAX(created_at) AS last
           FROM messages WHERE NOT EXISTS(SELECT 1 FROM closed_dms d WHERE d.peer=messages.contact) GROUP BY peer ORDER BY last DESC",
    );
    assert_eq!(by_row.len(), 7, "every open chat");
    assert_eq!(s.chats().unwrap().into_iter().map(|c| (c.peer, c.unread)).collect::<Vec<_>>(), by_row);
    for (peer, n) in &by_row {
        assert_eq!(s.unread(peer).unwrap(), *n, "{peer}");
    }
    let counted = store_taskbar::counted;
    let tray = rows(&format!(
        "SELECT contact, SUM(CASE WHEN outgoing=0 AND seen=0 AND {} THEN 1 ELSE 0 END)
             + (SELECT COALESCE(SUM(old_unread),0) FROM effective_unread h
                 WHERE (h.peer=m.contact OR substr(h.peer,1,length(m.contact)+1)=m.contact||'/') AND {})
           FROM messages m WHERE NOT EXISTS(SELECT 1 FROM closed_dms d WHERE d.peer=m.contact)
          GROUP BY contact ORDER BY MAX(created_at) DESC, contact ASC",
        counted("m.peer"), counted("h.peer")
    ));
    assert_eq!(s.tray_overview().unwrap().0.into_iter().map(|t| (t.peer, t.unread)).collect::<Vec<_>>(), tray);
    assert_eq!(s.shortcut_contacts(true, None).unwrap().into_iter().map(|r| r.peer).collect::<Vec<_>>(), tray.into_iter().map(|t| t.0).collect::<Vec<_>>());
}

//! Taskbar attention uses persisted chat state, independent of loaded UI pages.
use super::*;

/// Whether the chat `peer` (an SQL expression: a chat's key) is one the totals count. The window shows a thread
/// only while it is open (user 2026-12-04: "closed threads should just disappear"; "a thread should only be
/// visible in hubchat if its open"), so the tray, the taskbar and their dots must not count what is in a thread
/// that is closed, or that no hub of ours holds: the badge would point at nothing that can be opened. A main
/// conversation (a key with no `/`) always counts; a thread counts while a hub holds it open.
pub(crate) fn counted(peer: &str) -> String {
    format!("(instr({peer}, '/') = 0 OR EXISTS (SELECT 1 FROM threads tc WHERE tc.open = 1 AND tc.contact || '/' || tc.thread = {peer}))")
}

fn attention_sql() -> String {
    format!(
        "SELECT EXISTS(SELECT 1 FROM messages WHERE outgoing=0 AND seen=0 AND {})
            OR EXISTS(SELECT 1 FROM effective_unread history_marks WHERE old_unread>0 AND {})
            OR EXISTS(SELECT 1 FROM taskbar_questions WHERE pending=1 AND {})",
        counted("messages.peer"),
        counted("history_marks.peer"),
        counted("taskbar_questions.peer")
    )
}

/// One incoming question card still waiting for an answer (the Jump List's "Needs attention" entries).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingQuestion {
    pub id: String,
    pub peer: String,
    pub body: String,
}

impl Store {
    /// The pending questions of every chat the dot counts (closed DMs too), newest first, at most `limit`: the
    /// taskbar rule itself, read from `taskbar_questions`.
    pub fn pending_questions(&self, limit: usize) -> Result<Vec<PendingQuestion>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT m.id, m.peer, m.body FROM taskbar_questions t JOIN messages m ON m.id=t.id
                  WHERE t.pending=1 ORDER BY m.created_at DESC, m.id DESC LIMIT ?",
            )?;
            let rows = st.query_map([limit as i64], |r| Ok(PendingQuestion { id: r.get(0)?, peer: r.get(1)?, body: r.get(2)? }))?;
            rows.collect()
        })
    }

    /// What the taskbar dot says: (unread messages including history-only unread, unanswered incoming questions),
    /// of the chats the window shows (`counted`: not of a closed thread).
    pub fn taskbar_counts(&self) -> Result<(u64, u64)> {
        self.with(|c| {
            c.query_row(
                &format!(
                    "SELECT (SELECT COUNT(*) FROM messages WHERE outgoing=0 AND seen=0 AND {})
                          + (SELECT COALESCE(SUM(old_unread), 0) FROM effective_unread history_marks WHERE old_unread>0 AND {}),
                            (SELECT COUNT(*) FROM taskbar_questions WHERE pending=1 AND {})",
                    counted("messages.peer"),
                    counted("history_marks.peer"),
                    counted("taskbar_questions.peer")
                ),
                [],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
            )
        })
    }

    pub fn taskbar_attention(&self) -> Result<bool> {
        self.with(|c| c.query_row(&attention_sql(), [], |r| r.get(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HUB: &str = "http://scratch.invalid:7370";
    const ME: &str = "me.000000";
    const PEER: &str = "pat.4d5e6f";
    fn store() -> Store {
        let s = Store::open_in_memory().unwrap();
        s.add_hub(HUB, "2026-10-19T00:00:00.000Z").unwrap();
        s
    }
    fn add(s: &Store, id: &str, outgoing: bool, peer: &str, extra: serde_json::Value) {
        let (from, to) = if outgoing { (ME, peer) } else { (peer, ME) };
        let mut v = serde_json::json!({"id":id,"from":from,"to":to,"body":"", "received_at":"2026-10-19T00:00:00.000Z","read_at":"2026-10-19T00:01:00.000Z"});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s.upsert_synced(HUB, ME, &serde_json::from_value(v).unwrap()).unwrap();
    }
    #[test]
    fn taskbar_counts_and_chat_needs_answer_follow_the_taskbar_rule() {
        let s = store();
        assert_eq!(s.taskbar_counts().unwrap(), (0, 0));
        add(&s, "u1", false, PEER, serde_json::json!({"read_at":null}));
        add(&s, "q1", false, PEER, serde_json::json!({"kind":"question"}));
        add(&s, "q2", false, "kim.abcdef", serde_json::json!({"kind":"question"}));
        s.set_old_unread(HUB, "remote.abcdef", 3, None).unwrap();
        assert_eq!(s.taskbar_counts().unwrap(), (4, 2), "unread incl. history-only, and pending questions");
        let by = |s: &Store, p: &str| s.chats().unwrap().into_iter().find(|c| c.peer == p).map(|c| c.needs_answer);
        assert_eq!(by(&s, PEER), Some(1));
        let first = |s: &Store, p: &str| s.chats().unwrap().into_iter().find(|c| c.peer == p).and_then(|c| c.first_question);
        assert_eq!(first(&s, PEER).as_deref(), Some("q1"), "the click target is the pending card");
        assert_eq!(by(&s, "kim.abcdef"), Some(1));
        add(&s, "ans", true, PEER, serde_json::json!({"reply_to":"q1"}));
        assert_eq!(s.taskbar_counts().unwrap().1, 1);
        assert_eq!(by(&s, PEER), Some(0), "answered: no marker");
        assert_eq!(first(&s, PEER), None);
        add(&s, "later", true, "kim.abcdef", serde_json::json!({"received_at":"2026-10-19T00:05:00.000Z"}));
        assert_eq!(by(&s, "kim.abcdef"), Some(0), "a later outgoing message settles it, the same rule as the dot");
        assert_eq!(s.taskbar_attention().unwrap(), true, "the rule itself is unchanged: unread still lights it");
        assert_eq!(s.taskbar_counts().unwrap().1, 0);
    }
    #[test]
    fn pending_questions_list_what_the_dot_counts_newest_first_and_follow_settlement() {
        let s = store();
        assert!(s.pending_questions(10).unwrap().is_empty());
        add(&s, "q1", false, PEER, serde_json::json!({"kind":"question","body":"first?","received_at":"2026-10-19T00:01:00.000Z"}));
        add(&s, "q2", false, "kim.abcdef", serde_json::json!({"kind":"question","body":"second?","received_at":"2026-10-19T00:02:00.000Z"}));
        add(&s, "note", false, PEER, serde_json::json!({"body":"not a question","received_at":"2026-10-19T00:03:00.000Z"}));
        add(&s, "mine", true, "lee.abcdef", serde_json::json!({"kind":"question","received_at":"2026-10-19T00:04:00.000Z"}));
        let ids = |s: &Store, n: usize| s.pending_questions(n).unwrap().into_iter().map(|q| q.id).collect::<Vec<_>>();
        assert_eq!(ids(&s, 10), ["q2", "q1"], "newest first; no ordinary or outgoing messages");
        assert_eq!(s.pending_questions(10).unwrap()[0], PendingQuestion { id: "q2".into(), peer: "kim.abcdef".into(), body: "second?".into() });
        assert_eq!(ids(&s, 1), ["q2"], "the limit");
        assert_eq!(ids(&s, 10).len() as u64, s.taskbar_counts().unwrap().1, "the same set the dot counts");
        s.close_dm(PEER).unwrap();
        assert_eq!(ids(&s, 10), ["q2", "q1"], "a closed chat still lights the dot, so it is still listed");
        add(&s, "ans", true, PEER, serde_json::json!({"reply_to":"q1","received_at":"2026-10-19T00:05:00.000Z"}));
        assert_eq!(ids(&s, 10), ["q2"], "settled: gone");
    }
    #[test]
    fn taskbar_unread_includes_closed_and_history_only_chats_and_clears() {
        let s = store();
        assert!(!s.taskbar_attention().unwrap());
        add(&s, "unread", false, PEER, serde_json::json!({"read_at":null}));
        s.close_dm(PEER).unwrap();
        assert!(s.chats().unwrap().is_empty());
        assert!(s.taskbar_attention().unwrap());
        s.mark_seen(PEER, "2026-10-19T00:02:00.000Z").unwrap();
        assert!(!s.taskbar_attention().unwrap());
        s.set_old_unread(HUB, "remote.abcdef", 3, None).unwrap();
        assert!(s.taskbar_attention().unwrap());
        s.set_old_unread(HUB, "remote.abcdef", 0, None).unwrap();
        assert!(!s.taskbar_attention().unwrap());
    }
    #[test]
    fn taskbar_read_incoming_question_needs_attention_until_an_outgoing_answer() {
        let s = store();
        add(&s, "q", false, PEER, serde_json::json!({"kind":"question"}));
        assert_eq!(s.unread(PEER).unwrap(), 0);
        s.close_dm(PEER).unwrap();
        assert!(s.taskbar_attention().unwrap(), "read/closed is not answered");
        add(&s, "self", false, PEER, serde_json::json!({"reply_to":"q"}));
        add(&s, "wrong-chat", true, "kim.abcdef", serde_json::json!({"reply_to":"q"}));
        assert!(s.taskbar_attention().unwrap(), "only the other side in this chat settles a question");
        add(&s, "skip", true, PEER, serde_json::json!({"reply_to":"q","body":""}));
        assert!(!s.taskbar_attention().unwrap(), "empty skip settles just as card_answers does");
        add(&s, "second-answer", true, PEER, serde_json::json!({"reply_to":"q"}));
        s.delete_message("skip").unwrap();
        assert!(!s.taskbar_attention().unwrap(), "another retained answer still settles the card");
        s.delete_message("second-answer").unwrap();
        assert!(s.taskbar_attention().unwrap(), "deleted answer reopens the card");
        s.delete_message("q").unwrap();
        assert!(!s.taskbar_attention().unwrap());
    }
    #[test]
    fn taskbar_multi_reply_and_other_device_answers_clear_all_questions() {
        let s = store();
        add(&s, "ours", true, PEER, serde_json::json!({"kind":"question"}));
        assert!(!s.taskbar_attention().unwrap(), "our questions await somebody else");
        for id in ["q1", "q2"] { add(&s, id, false, PEER, serde_json::json!({"kind":"question"})); }
        assert!(s.taskbar_attention().unwrap());
        add(&s, "answer", true, PEER, serde_json::json!({"reply_to":"q1","meta":{"replies":["q1","q2"]}}));
        assert!(!s.taskbar_attention().unwrap());
        s.delete_message("answer").unwrap();
        assert!(s.taskbar_attention().unwrap());
        s.wipe().unwrap();
        assert!(!s.taskbar_attention().unwrap(), "identity wipe clears every reason");
    }
    #[test]
    fn taskbar_queued_answer_uses_the_same_settlement_as_cards() {
        let s = store();
        add(&s, "q", false, PEER, serde_json::json!({"kind":"question"}));
        assert!(s.taskbar_attention().unwrap());
        s.queue_outgoing(&NewOutgoing {id:"local".into(),peer:PEER.into(),body:"answer".into(),kind:None,reply_to:Some("q".into()),attachments:vec![]}, "2026-10-19T00:03:00.000Z").unwrap();
        assert_eq!(s.card_answers(PEER, &["q".into()]).unwrap().len(), 2);
        assert!(!s.taskbar_attention().unwrap());
    }
    #[test]
    fn taskbar_upgrade_backfills_existing_read_questions_and_answers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.sqlite3");
        let s = Store {con:std::sync::Mutex::new(legacy_schema_fixture(&path,18)),attach_queries:Default::default(),before_each:Default::default()};
        s.add_hub(HUB, "2026-10-19T00:00:00.000Z").unwrap();
        // Seed the historical schema with its own columns. The current
        // ingestion path requires later custody tables, absent in v18.
        s.with(|c| c.execute_batch(
            "INSERT INTO messages(id,peer,outgoing,body,kind,reply_to,created_at,state,read_at,seen)
              VALUES ('answered','pat.4d5e6f',0,'','question',NULL,'2026-10-19T00:00:00.000Z','received','2026-10-19T00:01:00.000Z',1),
                     ('answer','pat.4d5e6f',1,'',NULL,'answered','2026-10-19T00:00:00.001Z','read','2026-10-19T00:01:00.000Z',1),
                     ('pending','pat.4d5e6f',0,'','question',NULL,'2026-10-19T00:00:01.000Z','received','2026-10-19T00:01:00.000Z',1);"
        )).unwrap();
        // Reopen the genuine version18 schema with its retained message data.
        drop(s);
        let s = Store::open(&path).unwrap();
        assert!(s.taskbar_attention().unwrap());
        s.delete_message("pending").unwrap();
        assert!(!s.taskbar_attention().unwrap(), "already answered history was backfilled as settled");
        // Answers can precede the question in a historical import too.
        add(&s, "ahead-answer", true, PEER, serde_json::json!({"reply_to":"later-card"}));
        add(&s, "later-card", false, PEER, serde_json::json!({"kind":"question"}));
        assert!(!s.taskbar_attention().unwrap());
    }
    #[test]
    fn taskbar_reads_only_active_reason_indexes_without_loading_history() {
        let s = store();
        let plan: Vec<String> = s.with(|c| {
            let mut q = c.prepare(&format!("EXPLAIN QUERY PLAN {}", attention_sql()))?;
            let rows = q.query_map([], |r| r.get(3))?.collect();
            rows
        }).unwrap();
        for index in ["messages_unread", "taskbar_old_unread", "taskbar_questions_pending"] {
            assert!(plan.iter().any(|line|line.contains(index)), "{index}: {plan:?}");
        }
    }

    fn at(s: &Store, id: &str, outgoing: bool, peer: &str, second: u8, question: bool) {
        add(s, id, outgoing, peer, serde_json::json!({
            "received_at":format!("2026-10-19T00:00:{second:02}.000Z"),
            "kind":if question {Some("question")} else {None},
        }));
    }
    #[test]
    fn taskbar_later_ordinary_message_settles_every_earlier_question_in_its_chat() {
        let s = store();
        at(&s,"q1",false,PEER,1,true);
        at(&s,"q2",false,PEER,2,true);
        at(&s,"incoming",false,PEER,3,false);
        at(&s,"wrong-chat",true,"kim.abcdef",4,false);
        assert!(s.taskbar_attention().unwrap());
        let before=s.taskbar_attention().unwrap();
        at(&s,"ordinary",true,PEER,5,false);
        assert!(!s.taskbar_attention().unwrap(),"a later ordinary message deals with both questions");
        let after=s.taskbar_attention().unwrap();
        assert_eq!(s.card_answers(PEER,&["q1".into()]).unwrap().len(),1,"attention does not invent a structured answer");
        at(&s,"future",false,PEER,6,true);
        assert!(s.taskbar_attention().unwrap(),"earlier outgoing messages do not settle newer questions");
        if let Ok(path)=std::env::var("HUBCHAT_TASKBAR_CASES") {
            std::fs::write(path,serde_json::to_vec(&serde_json::json!([
                ["Read questions awaiting reply",before],
                ["Later message sent: cleared",after],
                ["Newer question: attention",s.taskbar_attention().unwrap()]
            ])).unwrap()).unwrap();
        }
    }
    #[test]
    fn taskbar_queued_later_message_clears_and_deletion_reopens_only_without_another_answer() {
        let s = store();
        at(&s,"q",false,PEER,1,true);
        s.queue_outgoing(&NewOutgoing{id:"queued".into(),peer:PEER.into(),body:"".into(),kind:None,reply_to:None,attachments:vec![]},"2026-10-19T00:00:02.000Z").unwrap();
        assert!(!s.taskbar_attention().unwrap(),"even an attachment-only/empty later send settles attention");
        s.delete_message("queued").unwrap();
        assert!(s.taskbar_attention().unwrap());
        at(&s,"ordinary",true,PEER,3,false);
        add(&s,"explicit",true,PEER,serde_json::json!({"reply_to":"q"}));
        s.delete_message("ordinary").unwrap();
        assert!(!s.taskbar_attention().unwrap(),"an explicit answer still settles regardless of timestamp");
        s.delete_message("explicit").unwrap();
        assert!(s.taskbar_attention().unwrap());
    }
    #[test]
    fn taskbar_history_import_and_retiming_keep_later_message_settlement_correct() {
        let s = store();
        at(&s,"later",true,PEER,5,false);
        at(&s,"old-question",false,PEER,2,true);
        assert!(!s.taskbar_attention().unwrap(),"a question imported after its later outgoing message stays settled");
        at(&s,"later",true,PEER,1,false);
        assert!(s.taskbar_attention().unwrap(),"sync retimes the outgoing message before the question");
        at(&s,"old-question",false,PEER,0,true);
        assert!(!s.taskbar_attention().unwrap(),"retiming a question refreshes its attention too");
    }
    #[test]
    fn taskbar_later_send_does_not_clear_unread_and_reply_link_removal_retains_later_settlement() {
        let s = store();
        at(&s,"q",false,PEER,1,true);
        add(&s,"unread",false,PEER,serde_json::json!({"read_at":null}));
        at(&s,"ordinary",true,PEER,5,false);
        s.with(|c| {c.execute("INSERT INTO reply_links(target,message_id) VALUES('q','ordinary')",[])?;
            c.execute("DELETE FROM reply_links WHERE target='q'",[])?;Ok(())}).unwrap();
        assert!(s.taskbar_attention().unwrap(),"unread stays an independent reason");
        s.mark_seen(PEER,"2026-10-19T00:01:00.000Z").unwrap();
        assert!(!s.taskbar_attention().unwrap(),"removing a reply link cannot undo later-message settlement");
    }
    #[test]
    fn taskbar_version19_upgrade_clears_existing_later_replies() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("legacy.sqlite3");
        let c=legacy_schema_fixture(&path,19);
        for i in 0..18 {
            c.execute("INSERT INTO messages(id,peer,outgoing,body,kind,state,created_at,seen)
                VALUES(?1,?2,0,'','question','received','2026-10-19T00:00:01.000Z',1)",params![format!("q{i}"),format!("peer{i}")]).unwrap();
            c.execute("INSERT INTO messages(id,peer,outgoing,body,state,created_at,seen)
                VALUES(?1,?2,1,'','sent','2026-10-19T00:00:02.000Z',1)",params![format!("a{i}"),format!("peer{i}")]).unwrap();
        }
        let pending:u64=c.query_row("SELECT count(*) FROM taskbar_questions WHERE pending=1",[],|r|r.get(0)).unwrap();
        assert_eq!(pending,18,"real version19 triggers reproduce the stuck attention");drop(c);
        let s=Store::open(&path).unwrap();
        assert!(!s.taskbar_attention().unwrap(),"upgrade backfills all eighteen without changing read state");
        at(&s,"new-question",false,PEER,3,true);assert!(s.taskbar_attention().unwrap());
    }
}

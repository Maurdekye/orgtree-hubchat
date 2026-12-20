//! Tray chat metadata: no message body or attachment leaves this query.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct TrayChat {
    pub peer: String,
    pub unread: u64,
    /// Its newest message, either direction (RFC 3339): where it stands among the feeds (`merge_recent`).
    pub at: String,
}

/// A feed of the list as a row of the recent lists: the tray, the Jump List and Android's shortcuts (K20).
#[derive(Clone, Debug, PartialEq)]
pub struct RecentFeed {
    /// The feed key (`#<hub_id>/<slug>`), the row's `peer`.
    pub key: String,
    /// The display name, or `#slug`.
    pub name: String,
    /// Subscribed feeds only: an inspected feed is a row that counts nothing (K20).
    pub unread: u64,
    /// Of those, what would alert (5b): `unread`, or the unread references
    /// under `references_only`. The tray or taskbar dot counts this; the row
    /// keeps `unread` (K56 point 2).
    pub alerting: u64,
    /// `Feed::sort_at`: the time of the row's post (a subscribed feed's newest, an inspected one's last shown;
    /// the visit while none is cached, K67).
    pub at: Option<String>,
}

/// Chats and the list's feeds in one recent order, newest first (K20): a chat by its newest message, a feed by
/// its `sort_at`, on the one RFC 3339 clock. A feed with no time goes after every timed row; on a tie a chat
/// goes first, and each side keeps its own order.
pub fn merge_recent<T>(chats: Vec<(String, T)>, feeds: Vec<(Option<String>, T)>) -> Vec<T> {
    let when = |at: &str| humantime::parse_rfc3339_weak(at).ok();
    let mut all: Vec<(Option<std::time::SystemTime>, u8, usize, T)> = chats.into_iter().enumerate().map(|(i, (at, t))| (when(&at), 0, i, t)).collect();
    all.extend(feeds.into_iter().enumerate().map(|(i, (at, t))| (at.as_deref().and_then(when), 1, i, t)));
    all.sort_by(|a, b| {
        let by_time = match (a.0, b.0) {
            (Some(x), Some(y)) => y.cmp(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        by_time.then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2))
    });
    all.into_iter().map(|(_, _, _, t)| t).collect()
}

impl Store {
    /// The list's feeds as recent rows (K20). `me`: our own address (own posts are never unread).
    /// A `pending_create` feed is left out (K60, option a): `Store::feeds` holds it while a post waits in it, but
    /// the entry's link (the tray, the Jump List, Android's shortcuts) opens a feed without the create step, so it
    /// would find no feed on the hub; it joins these lists once the hub has taken its first post (K20, K60).
    pub fn recent_feeds(&self, me: &str) -> Result<Vec<RecentFeed>> {
        Ok(self
            .feeds(me)?
            .into_iter()
            .filter(|f| !f.pending_create)
            .map(|f| RecentFeed {
                // as the window names it (`f.name || "#" + f.slug`): the Jump List checks the name it renders
                name: f.name.filter(|n| !n.is_empty()).unwrap_or_else(|| format!("#{}", f.slug)),
                unread: if f.state == "subscribed" { f.unread } else { 0 },
                alerting: match (f.state == "subscribed", f.references_only) {
                    (false, _) => 0,
                    (true, false) => f.unread,
                    (true, true) => f.unread_references,
                },
                at: f.sort_at,
                key: f.key,
            })
            .collect())
    }

    /// A recent row's picture word (the tray, the Jump List, Android's shortcuts): a feed key's from its row
    /// (the write path keeps `feeds.picture_meta` current, K29), a chat's from its contact's picture.
    pub fn recent_picture_meta(&self, owner: &str, peer: &str) -> Result<Option<crate::pictures::PictureMeta>> {
        match super::feed_of(peer) {
            Some((hub_id, slug)) => Ok(self.feed_picture_kept(owner, hub_id, slug)?.row.and_then(|(meta, _)| meta)),
            None => self.picture_meta(peer),
        }
    }

    /// A recent row's picture bytes as kept here: a feed's as the write path keeps them for `owner`
    /// (`feedPicture`), a chat's contact's picture. Fetching is `Engine::recent_picture_fetch`.
    pub fn recent_picture(&self, owner: &str, peer: &str) -> Result<Option<crate::pictures::PictureRecord>> {
        match super::feed_of(peer) {
            Some((hub_id, slug)) => Ok(self.feed_picture_kept(owner, hub_id, slug)?.kept.map(|(record, _)| record)),
            None => self.picture(peer),
        }
    }
}

impl Store {
    /// Open chats, newest message in either direction first, independent of
    /// receipt/update timestamps. The dot also covers closed/history-only chats.
    /// One entry per contact: its open threads count with it (every message once). What is in a closed thread,
    /// or in one no hub holds, is not counted and does not light the dot (`store_taskbar::counted`).
    pub fn tray_overview(&self) -> Result<(Vec<TrayChat>, bool)> {
        self.with(|c| {
            let counted = super::store_taskbar::counted;
            let any: bool = c.query_row(&format!("SELECT EXISTS(SELECT 1 FROM messages WHERE outgoing=0 AND seen=0 AND {})
                OR EXISTS(SELECT 1 FROM effective_unread history_marks WHERE old_unread>0 AND {})", counted("messages.peer"), counted("history_marks.peer")), [], |r| r.get(0))?;
            let mut q = c.prepare(&format!("SELECT contact, SUM(CASE WHEN outgoing=0 AND seen=0 AND {} THEN 1 ELSE 0 END)
                + (SELECT COALESCE(SUM(old_unread),0) FROM effective_unread h
                    WHERE (h.peer=m.contact OR substr(h.peer,1,length(m.contact)+1)=m.contact||'/') AND {})
                , MAX(created_at)
                FROM messages m WHERE NOT EXISTS(SELECT 1 FROM closed_dms d WHERE d.peer=m.contact)
                GROUP BY contact ORDER BY MAX(created_at) DESC, contact ASC", counted("m.peer"), counted("h.peer")))?;
            let rows = q.query_map([], |r| Ok(TrayChat { peer: r.get(0)?, unread: r.get::<_, i64>(1)?.max(0) as u64, at: r.get(2)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((rows, any))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// K20: chats and feeds in one order by time; a feed with no time last; a chat first on a tie.
    #[test]
    fn chats_and_feeds_merge_by_time_newest_first() {
        let chats = vec![("2026-12-17T10:03:00.000Z".to_string(), "c3"), ("2026-12-17T10:01:00.000Z".to_string(), "c1")];
        let feeds = vec![
            (Some("2026-12-17T10:02:00.000Z".to_string()), "f2"),
            (None, "fnone"),
            (Some("2026-12-17T10:01:00.000Z".to_string()), "f1"),
            (Some("2026-12-17T10:04:00.000Z".to_string()), "f4"),
        ];
        assert_eq!(merge_recent(chats, feeds), ["f4", "c3", "f2", "c1", "f1", "fnone"]);
        // a time at another precision is the same clock
        let chats = vec![("2026-12-17T10:00:00Z".to_string(), "c")];
        let feeds = vec![(Some("2026-12-17T10:00:00.500Z".to_string()), "f")];
        assert_eq!(merge_recent(chats, feeds), ["f", "c"]);
    }

    #[test]
    fn recent_chat_order_ignores_direction_and_receipt_activity_and_counts_all_unread() {
        let s = Store::open_in_memory().unwrap();
        // Existing schema's required message fields, without constructing wire messages.
        s.with(|c| {
            for i in 0..8 {
                c.execute("INSERT INTO messages(id,peer,outgoing,body,kind,state,created_at,seen)
                    VALUES(?1,?2,?3,'','message','received',?4,?5)",
                    params![format!("m{i}"), format!("p{i}"), i % 2, format!("2026-10-14T00:00:0{i}Z"), i != 0])?;
            }
            Ok(())
        }).unwrap();
        let (rows, any) = s.tray_overview().unwrap();
        assert_eq!(rows.iter().map(|r|r.peer.as_str()).collect::<Vec<_>>(), vec!["p7","p6","p5","p4","p3","p2","p1","p0"]);
        assert!(any);
        s.with(|c| { c.execute("UPDATE messages SET seen=1", [])?; Ok(()) }).unwrap();
        assert!(!s.tray_overview().unwrap().1);
    }

    #[test]
    fn recent_chat_scroll_can_reach_every_open_chat_beyond_ten() {
        let s = Store::open_in_memory().unwrap();
        s.with(|c| {
            for i in 0..16 {
                c.execute("INSERT INTO messages(id,peer,outgoing,body,state,created_at,seen)
                    VALUES(?1,?2,?3,'','read',?4,1)",
                    params![format!("m{i}"), format!("p{i:02}"), i % 2, format!("2026-10-19T00:00:{i:02}Z")])?;
            }
            // A receipt arriving later must not move an old chat to the top.
            c.execute("UPDATE messages SET read_at='2026-10-20T00:00:00Z' WHERE id='m0'", [])?;
            c.execute("INSERT INTO closed_dms(peer) VALUES('p14')", [])?;
            Ok(())
        }).unwrap();
        let (rows, any) = s.tray_overview().unwrap();
        let expected: Vec<_> = (0..16).rev().filter(|i| *i != 14).map(|i|format!("p{i:02}")).collect();
        assert_eq!(rows.iter().map(|r|r.peer.clone()).collect::<Vec<_>>(), expected);
        assert!(!any);
    }

    #[test]
    fn closed_chats_stay_hidden_but_keep_the_notice_dot() {
        let s = Store::open_in_memory().unwrap();
        s.with(|c| {
            c.execute("INSERT INTO messages(id,peer,outgoing,body,kind,state,created_at,seen)
                VALUES('m','closed',0,'','message','received','2026-10-14T00:00:00Z',0)", [])?;
            c.execute("INSERT INTO closed_dms(peer) VALUES('closed')", [])?;
            Ok(())
        }).unwrap();
        let (rows, any) = s.tray_overview().unwrap();
        assert!(rows.is_empty() && any);
    }

    #[test]
    fn history_only_unread_lights_the_dot_without_inventing_a_recent_row() {
        let s = Store::open_in_memory().unwrap();
        s.with(|c| { c.execute("INSERT INTO hubs(url,name,added_at) VALUES('http://scratch.invalid','fixture','2026-10-14T00:00:00Z')", [])?; Ok(()) }).unwrap();
        s.set_old_unread("http://scratch.invalid", "remote", 4, None).unwrap();
        let (rows,any) = s.tray_overview().unwrap(); assert!(rows.is_empty() && any);
        s.set_old_unread("http://scratch.invalid", "remote", 0, None).unwrap();
        assert!(!s.tray_overview().unwrap().1);
    }
}

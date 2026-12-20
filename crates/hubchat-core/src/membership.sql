-- Per-hub counters remain the fallback and the input to existing receipt
-- paging. Never add a hub's whole list count to its completed ID partition.
ALTER TABLE history_marks ADD COLUMN member_status TEXT;
ALTER TABLE history_marks ADD COLUMN member_scope TEXT;
ALTER TABLE history_marks ADD COLUMN member_water TEXT;
ALTER TABLE history_marks ADD COLUMN member_due INTEGER NOT NULL DEFAULT 0;
ALTER TABLE history_marks ADD COLUMN member_ticket TEXT;
CREATE INDEX member_due ON history_marks(hub,member_due,peer) WHERE old_unread>0;
CREATE TABLE unread_members (
    hub TEXT NOT NULL,
    peer TEXT NOT NULL,
    id TEXT NOT NULL,
    identity_key TEXT NOT NULL,
    digest TEXT,
    cleared INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(hub,peer,id),
    FOREIGN KEY(hub,peer) REFERENCES history_marks(hub,peer) ON DELETE CASCADE
);
CREATE INDEX unread_by_id ON unread_members(id);
CREATE INDEX unread_identity ON unread_members(peer,id,identity_key);
CREATE TRIGGER invalidate_member_scan AFTER UPDATE OF old_unread,listed_id ON history_marks
WHEN OLD.member_ticket IS NOT NULL BEGIN
    UPDATE history_marks SET member_ticket=NULL WHERE hub=NEW.hub AND peer=NEW.peer;
END;
CREATE VIEW effective_unread AS
    SELECT peer,old_unread FROM history_marks INDEXED BY taskbar_old_unread
      WHERE old_unread>0 AND member_scope IS NULL
    UNION ALL
    SELECT m.peer, 1 AS old_unread FROM unread_members m
      JOIN history_marks h USING(hub,peer)
      WHERE h.old_unread>0 AND m.cleared=0
        AND NOT EXISTS(SELECT 1 FROM messages l WHERE l.id=m.id
            AND (m.digest IS NOT NULL OR l.hub=m.hub OR EXISTS(
               SELECT 1 FROM message_hubs x WHERE x.id=m.id AND x.hub=m.hub)))
        AND NOT EXISTS(SELECT 1 FROM routed_mail r WHERE r.id=m.id AND m.digest IS NOT NULL)
        AND NOT EXISTS(SELECT 1 FROM pending_deletes d WHERE d.hub=m.hub AND d.id=m.id)
        AND NOT EXISTS(SELECT 1 FROM unread_members q JOIN history_marks s USING(hub,peer)
            WHERE q.peer=m.peer AND q.id=m.id AND q.identity_key=m.identity_key
            AND (q.cleared=1 OR (q.cleared=0 AND s.old_unread>0 AND q.rowid<m.rowid)));

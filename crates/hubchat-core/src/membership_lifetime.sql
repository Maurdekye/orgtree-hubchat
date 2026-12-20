-- Disposable per-holder snapshots can disappear in any order. A proven
-- logical read survives replacement of every one of those snapshots.
CREATE TABLE membership_reads(
    id TEXT NOT NULL,
    identity_key TEXT NOT NULL,
    digest TEXT NOT NULL,
    PRIMARY KEY(id,identity_key,digest)
);
INSERT OR IGNORE INTO membership_reads
    SELECT id,identity_key,digest FROM unread_members WHERE digest IS NOT NULL AND cleared=1;
CREATE TRIGGER remember_member_read AFTER UPDATE OF cleared ON unread_members
WHEN NEW.cleared=1 AND NEW.digest IS NOT NULL BEGIN
    INSERT OR IGNORE INTO membership_reads VALUES(NEW.id,NEW.identity_key,NEW.digest);
END;

ALTER TABLE history_marks ADD COLUMN member_preview TEXT;
CREATE INDEX member_preview ON history_marks(hub,listed_id) WHERE member_preview IS NOT NULL;
CREATE TRIGGER retire_member_preview AFTER DELETE ON route_pending BEGIN
    UPDATE history_marks SET member_preview=NULL,member_ticket=NULL
        WHERE hub=OLD.hub AND listed_id=OLD.id AND member_preview=OLD.digest;
END;
-- Losing provenance detaches only this endpoint. Never restore the raw
-- counter for the old scope or propagate a read through the old membership.
CREATE TRIGGER detach_members AFTER UPDATE OF member_status ON history_marks
WHEN NEW.member_status='detached' AND OLD.member_status IS NOT 'detached' BEGIN
    DELETE FROM unread_members WHERE hub=NEW.hub AND peer=NEW.peer;
    UPDATE history_marks SET member_scope=NULL,member_water=NULL,member_ticket=NULL,
        member_due=0 WHERE hub=NEW.hub AND peer=NEW.peer;
END;
CREATE TRIGGER detach_suspended AFTER UPDATE OF confirmed ON route_endpoints WHEN NEW.confirmed=0 BEGIN
    UPDATE history_marks SET member_status='detached',member_preview=NULL,member_ticket=NULL WHERE hub=NEW.hub AND
        (member_scope IS NOT NULL OR member_ticket IS NOT NULL OR member_preview IS NOT NULL);
END;
CREATE TRIGGER detach_thread AFTER DELETE ON threads BEGIN
    UPDATE history_marks SET member_status='detached',member_preview=NULL,member_ticket=NULL WHERE hub=OLD.hub AND peer=OLD.contact||'/'||OLD.thread
        AND (member_scope IS NOT NULL OR member_ticket IS NOT NULL OR member_preview IS NOT NULL);
END;
CREATE TRIGGER detach_thread_change AFTER UPDATE OF stale,id,peer_owner ON threads
WHEN NEW.stale<>0 OR NEW.id<>OLD.id OR NEW.peer_owner IS NOT OLD.peer_owner BEGIN
    UPDATE history_marks SET member_status='detached',member_preview=NULL,member_ticket=NULL WHERE hub=OLD.hub AND peer=OLD.contact||'/'||OLD.thread
        AND (member_scope IS NOT NULL OR member_ticket IS NOT NULL OR member_preview IS NOT NULL);
END;
-- Reject stale v41 estimates on upgrade. The new read ledger above is
-- independent. Refresh via a new authenticated, scope-checked pass.
UPDATE history_marks SET member_status='detached' WHERE member_scope IS NOT NULL OR member_ticket IS NOT NULL;

DROP TRIGGER member_removed;
CREATE TRIGGER member_removed BEFORE DELETE ON messages BEGIN
    UPDATE unread_members SET cleared=2 WHERE id=OLD.id AND peer=OLD.peer
        AND digest IS NULL AND (hub=OLD.hub OR hub IN (SELECT hub FROM message_hubs WHERE id=OLD.id));
    UPDATE history_marks SET member_ticket=NULL WHERE peer=OLD.peer AND member_ticket IS NOT NULL;
END;
-- A local legacy row or mismatching admitted copy cannot silently
-- consume an existing routed estimate simply by reusing its ID.
CREATE TRIGGER member_collision AFTER INSERT ON messages
WHEN EXISTS(SELECT 1 FROM unread_members WHERE id=NEW.id) BEGIN
    UPDATE history_marks SET member_status='incomplete',member_ticket=NULL,member_due=0
    WHERE (hub,peer) IN (
        SELECT u.hub,u.peer FROM unread_members u LEFT JOIN routed_mail r ON r.id=u.id
        WHERE u.id=NEW.id AND (u.peer<>NEW.peer OR u.digest IS NOT r.digest
          OR (u.digest IS NOT NULL AND (json_extract(u.identity_key,'$[0]')<>r.recipient
             OR coalesce(json_extract(u.identity_key,'$[4]'),'')<>r.thread_of))));
END;

DROP VIEW effective_unread;
-- Eliminate withdrawals before deduplication so a withdrawn earlier
-- holder never shadows a later survivor. A bare ordering anchor is not
-- a loaded or hidden message. Keep legacy identities local to one hub.
CREATE VIEW live_members AS
    SELECT m.peer,m.id,m.identity_key,m.digest FROM unread_members m
    JOIN history_marks h USING(hub,peer)
    WHERE (h.old_unread>0 OR h.member_preview IS NOT NULL) AND m.cleared=0
      AND NOT EXISTS(SELECT 1 FROM membership_reads d
        WHERE d.id=m.id AND d.identity_key=m.identity_key AND d.digest=m.digest)
      AND NOT EXISTS(SELECT 1 FROM messages l WHERE l.id=m.id AND l.peer=m.peer AND m.digest IS NULL
        AND (l.hub=m.hub OR EXISTS(SELECT 1 FROM message_hubs x WHERE x.id=m.id AND x.hub=m.hub)))
      AND NOT EXISTS(SELECT 1 FROM routed_mail r WHERE r.id=m.id AND r.digest=m.digest
        AND r.recipient=json_extract(m.identity_key,'$[0]')
        AND r.thread_of=coalesce(json_extract(m.identity_key,'$[4]'),'')
        AND (r.hidden OR r.read_kind IS NOT NULL
            OR EXISTS(SELECT 1 FROM messages l WHERE l.id=m.id AND l.peer=m.peer)))
      AND NOT EXISTS(SELECT 1 FROM route_removed r WHERE r.id=m.id AND r.uuid=json_extract(h.member_scope,'$.hub_id') AND r.hub IN ('',m.hub) AND m.digest IS NOT NULL)
      AND NOT EXISTS(SELECT 1 FROM pending_deletes d WHERE d.hub=m.hub AND d.id=m.id);
CREATE VIEW effective_unread AS
    SELECT peer,old_unread FROM history_marks INDEXED BY taskbar_old_unread
      WHERE old_unread>0 AND member_scope IS NULL AND member_status IS NOT 'detached'
    UNION ALL
    SELECT peer,1 FROM live_members GROUP BY peer,id,identity_key,digest
    UNION ALL
    SELECT h.peer,1 FROM history_marks h WHERE h.member_preview IS NOT NULL
      AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.id=h.listed_id AND m.peer=h.peer)
      AND NOT EXISTS(SELECT 1 FROM unread_members u WHERE u.id=h.listed_id AND u.peer=h.peer AND u.digest=h.member_preview)
    GROUP BY h.peer,h.listed_id,h.member_preview;

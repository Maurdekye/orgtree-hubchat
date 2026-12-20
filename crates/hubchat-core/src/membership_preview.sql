-- A list preview outlives a snapshot, including feature loss. Carry its
-- own proven scope and apply the same eligibility rules to both sources.
ALTER TABLE history_marks ADD COLUMN preview_scope TEXT;
ALTER TABLE route_pending ADD COLUMN preview_seen INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER forget_preview_scope AFTER UPDATE OF member_preview ON history_marks
WHEN NEW.member_preview IS NULL AND NEW.preview_scope IS NOT NULL BEGIN
    UPDATE history_marks SET preview_scope=NULL WHERE hub=NEW.hub AND peer=NEW.peer;
END;

DROP VIEW effective_unread;
DROP VIEW live_members;
CREATE VIEW member_candidates AS
    SELECT m.hub,m.peer,m.id,m.identity_key,m.digest,json_extract(h.member_scope,'$.hub_id') AS uuid
    FROM unread_members m JOIN history_marks h USING(hub,peer)
    WHERE (h.old_unread>0 OR h.member_preview IS NOT NULL) AND m.cleared=0
    UNION ALL
    SELECT hub,peer,listed_id,coalesce(json_extract(preview_scope,'$.identity'),json_array(NULL,hub,peer)),
        member_preview,json_extract(preview_scope,'$.hub_id') FROM history_marks
    WHERE member_preview IS NOT NULL;
CREATE VIEW live_members AS
    SELECT m.peer,m.id,m.identity_key,m.digest FROM member_candidates m
    WHERE NOT EXISTS(SELECT 1 FROM membership_reads d
        WHERE d.id=m.id AND d.identity_key=m.identity_key AND d.digest=m.digest)
      AND NOT EXISTS(SELECT 1 FROM messages l WHERE l.id=m.id AND l.peer=m.peer AND m.digest IS NULL
        AND (l.hub=m.hub OR EXISTS(SELECT 1 FROM message_hubs x WHERE x.id=m.id AND x.hub=m.hub)))
      AND NOT EXISTS(SELECT 1 FROM routed_mail r WHERE r.id=m.id AND r.digest=m.digest
        AND r.recipient=json_extract(m.identity_key,'$[0]')
        AND r.thread_of=coalesce(json_extract(m.identity_key,'$[4]'),'')
        AND (r.hidden OR r.read_kind IS NOT NULL
            OR EXISTS(SELECT 1 FROM messages l WHERE l.id=m.id AND l.peer=m.peer)))
      AND NOT EXISTS(SELECT 1 FROM route_removed r WHERE r.id=m.id AND r.uuid=m.uuid AND r.hub IN ('',m.hub) AND m.digest IS NOT NULL)
      AND NOT EXISTS(SELECT 1 FROM pending_deletes d WHERE d.hub=m.hub AND d.id=m.id);
CREATE VIEW effective_unread AS
    SELECT peer,old_unread FROM history_marks INDEXED BY taskbar_old_unread
      WHERE old_unread>0 AND member_scope IS NULL AND member_status IS NOT 'detached'
    UNION ALL
    SELECT peer,1 FROM live_members GROUP BY peer,id,identity_key,digest;

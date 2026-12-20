-- A complete holder partition supersedes its own estimate. A newer
-- list can still introduce a pending ID while a refresh is incomplete.
-- A surviving sibling remains eligible even if this holder withdraws.
DROP VIEW member_candidates;
CREATE VIEW member_candidates AS
    SELECT m.hub,m.peer,m.id,m.identity_key,m.digest,json_extract(h.member_scope,'$.hub_id') AS uuid
    FROM unread_members m JOIN history_marks h USING(hub,peer)
    WHERE (h.old_unread>0 OR h.member_preview IS NOT NULL) AND m.cleared=0
      AND NOT EXISTS(SELECT 1 FROM route_pending p WHERE p.hub=m.hub AND p.id=m.id
        AND p.digest=m.digest AND p.preview_seen=1
        AND (p.uuid='' OR p.uuid=json_extract(h.member_scope,'$.hub_id'))
        AND json_extract(p.envelope,'$.to')=json_extract(m.identity_key,'$[0]')
        AND json_extract(p.envelope,'$.from')=substr(m.peer,1,instr(m.peer||'/','/')-1)
        AND json_extract(p.envelope,'$.thread_ref') IS json_extract(h.member_scope,'$.thread_ref')
        AND (p.thread_of IS NULL OR p.thread_of=json_extract(m.identity_key,'$[4]')))
    UNION ALL
    SELECT h.hub,h.peer,h.listed_id,coalesce(json_extract(h.preview_scope,'$.identity'),json_array(NULL,h.hub,h.peer)),
        h.member_preview,json_extract(h.preview_scope,'$.hub_id') FROM history_marks h
    WHERE h.member_preview IS NOT NULL AND (h.member_scope IS NULL OR
        (h.member_status='incomplete' AND NOT EXISTS(
            SELECT 1 FROM unread_members m WHERE m.hub=h.hub AND m.peer=h.peer
              AND m.id=h.listed_id AND m.digest=h.member_preview)));

-- Repair v43 marks. An absent estimate must not tie legacy counts to a roster.
UPDATE history_marks SET preview_scope=NULL WHERE member_preview IS NULL AND preview_scope IS NOT NULL;
UPDATE history_marks AS h SET member_preview=NULL
    WHERE h.member_preview IS NOT NULL AND h.member_status IN ('exact','provisional')
      AND h.member_scope IS NOT NULL AND NOT EXISTS(
        SELECT 1 FROM unread_members m WHERE m.hub=h.hub AND m.peer=h.peer
          AND m.id=h.listed_id AND m.digest=h.member_preview);

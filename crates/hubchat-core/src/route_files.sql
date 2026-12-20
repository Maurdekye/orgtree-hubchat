-- Mark even unpinned and older copies. A replay must still prove the
-- original ordered content before any of these rows can be resolved.
ALTER TABLE attachments ADD COLUMN route_position INTEGER;
UPDATE attachments SET route_position=position
 WHERE message_id IN (SELECT id FROM routed_mail);
CREATE TRIGGER mark_routed_file AFTER INSERT ON attachments
 WHEN EXISTS (SELECT 1 FROM routed_mail WHERE id=NEW.message_id)
 BEGIN
   UPDATE attachments SET route_position=NEW.position WHERE local_id=NEW.local_id;
 END;

-- Tied to current possession, unlike the historical acceptance ledger.
-- Forgetting a hub, withdrawing its copy or removing the visible message
-- discards that holder's witness without affecting another holder.
CREATE TABLE route_file_proofs (
    id TEXT NOT NULL,
    hub TEXT NOT NULL,
    witness BLOB NOT NULL CHECK(length(witness) BETWEEN 1 AND 65536),
    PRIMARY KEY (id,hub),
    FOREIGN KEY (id,hub) REFERENCES message_hubs(id,hub) ON DELETE CASCADE,
    FOREIGN KEY (id,hub) REFERENCES route_copies(id,hub) ON DELETE CASCADE
);

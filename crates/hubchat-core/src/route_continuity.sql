-- Independent progress for devices sharing a database. Preserve any
-- partial scan at the cutover.
ALTER TABLE route_cursors RENAME TO route_cursors_v39;
CREATE TABLE route_cursors (
    hub TEXT NOT NULL,
    scope TEXT NOT NULL,
    cursor TEXT NOT NULL DEFAULT '',
    high_water TEXT,
    through_id TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(hub,scope)
);
INSERT INTO route_cursors SELECT * FROM route_cursors_v39;
DROP TABLE route_cursors_v39;
-- Suspension invalidates every alias until individually checked again.
ALTER TABLE route_endpoints ADD COLUMN confirmed INTEGER NOT NULL DEFAULT 1;
-- Empty hub denotes an instance-wide withdrawal. New unkeyed observations
-- may speak only for the endpoint on which they were obtained.
ALTER TABLE route_removed RENAME TO route_removed_v39;
CREATE TABLE route_removed (
    id TEXT NOT NULL,
    uuid TEXT NOT NULL,
    hub TEXT NOT NULL,
    PRIMARY KEY(id,uuid,hub)
);
INSERT INTO route_removed SELECT id,uuid,'' FROM route_removed_v39;
DROP TABLE route_removed_v39;
-- A just-promoted preview may have missed either incremental updates or
-- a complete reset. Fetch the latest manifest independently of that cursor.
ALTER TABLE route_copies ADD COLUMN refresh_due INTEGER;
CREATE INDEX route_refresh ON route_copies(hub,uuid,refresh_due,id) WHERE refresh_due IS NOT NULL;

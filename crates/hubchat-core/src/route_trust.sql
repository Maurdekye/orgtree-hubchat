-- Enrollment is local. A peer cannot install a key, URL or permission.
CREATE TABLE route_endpoints (
    hub TEXT PRIMARY KEY,
    uuid TEXT NOT NULL
);
CREATE TABLE route_keys (
    uuid TEXT NOT NULL,
    version TEXT NOT NULL,
    public_key TEXT NOT NULL,
    PRIMARY KEY(uuid,version)
);
CREATE TABLE route_trust (
    uuid TEXT PRIMARY KEY,
    active TEXT NOT NULL,
    suspended INTEGER NOT NULL DEFAULT 0
);
-- High water becomes the cursor only when all retained IDs are reconciled.
CREATE TABLE route_cursors (
    hub TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    cursor TEXT NOT NULL DEFAULT '',
    high_water TEXT,
    through_id TEXT NOT NULL DEFAULT ''
);

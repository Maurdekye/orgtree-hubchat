-- Intentionally independent of the visible row. A reset, local delete or
-- final cancellation must not lose the logical anchor or re-arm an alert.
CREATE TABLE routed_mail (
    id TEXT PRIMARY KEY,
    sender TEXT NOT NULL,
    recipient TEXT NOT NULL,
    digest TEXT NOT NULL,
    anchor TEXT NOT NULL,
    hidden INTEGER NOT NULL DEFAULT 0,
    read_kind TEXT,
    read_time TEXT
);
-- Only observations made directly on an authenticated holder. The manifest
-- includes third-party reports, which confer neither trust nor custody.
CREATE TABLE route_copies (
    id TEXT NOT NULL REFERENCES routed_mail(id) ON DELETE CASCADE,
    hub TEXT NOT NULL,
    uuid TEXT NOT NULL,
    accepted TEXT NOT NULL,
    fact TEXT NOT NULL,
    manifest TEXT NOT NULL,
    locators TEXT NOT NULL,
    fetched TEXT,
    delivered TEXT,
    public_read TEXT,
    private_seen TEXT,
    ack_at TEXT,
    ack_rr INTEGER,
    ack_sent INTEGER NOT NULL DEFAULT 0,
    read_sent INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (id,hub)
);
CREATE INDEX route_copies_by_hub ON route_copies(hub,id);
CREATE TABLE route_removed (
    id TEXT NOT NULL,
    uuid TEXT NOT NULL,
    PRIMARY KEY (id,uuid)
);

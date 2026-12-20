-- Evidence never authorizes a request to a new endpoint. The worker only
-- retries on the original configured connection with its original UUID.
CREATE TABLE route_pending (
    hub TEXT NOT NULL REFERENCES hubs(url) ON DELETE CASCADE,
    id TEXT NOT NULL,
    uuid TEXT NOT NULL,
    token TEXT NOT NULL,
    digest TEXT NOT NULL,
    envelope TEXT NOT NULL,
    received_offset INTEGER NOT NULL,
    live INTEGER NOT NULL,
    ack_at TEXT,
    public_reads INTEGER NOT NULL,
    latch INTEGER NOT NULL,
    notify INTEGER NOT NULL,
    quiet INTEGER NOT NULL,
    retry_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (hub,id)
);
CREATE INDEX route_pending_due ON route_pending(retry_at, hub, id);

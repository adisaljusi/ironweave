-- An on-disk database from version one before durable cancellation or graph-step state.
CREATE TABLE checkpoints (
    tenant TEXT NOT NULL,
    thread TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    PRIMARY KEY (tenant, thread, revision)
);
INSERT INTO checkpoints VALUES ('shop','support',1,
'{"revision":1,"run":"old-run","graph":{"graph":"orders/1","schema":"order-state/1"},"next":["review"],"completed":{"read":{"id":"A-104"}},"interrupt":{"interrupt":"review-one","revision":1,"call":{"id":"write","tool":"change","arguments":{},"resource_version":1}},"effects":{}}');
PRAGMA user_version=1;

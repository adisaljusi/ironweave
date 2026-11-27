CREATE TABLE checkpoints (
    tenant TEXT NOT NULL,
    thread TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    PRIMARY KEY (tenant, thread, revision)
);
PRAGMA user_version = 1;

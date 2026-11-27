CREATE TABLE iw_threads (
    tenant text NOT NULL, thread text NOT NULL, head bigint NOT NULL DEFAULT 0,
    managed boolean NOT NULL DEFAULT false, PRIMARY KEY (tenant, thread)
);
CREATE TABLE iw_checkpoints (
    tenant text NOT NULL, thread text NOT NULL, revision bigint NOT NULL,
    format integer NOT NULL DEFAULT 1, snapshot jsonb NOT NULL,
    PRIMARY KEY (tenant, thread, revision),
    FOREIGN KEY (tenant, thread) REFERENCES iw_threads
);
CREATE TABLE iw_runs (
    tenant text NOT NULL, run text NOT NULL, thread text NOT NULL,
    request_key text, submission jsonb NOT NULL, revision bigint NOT NULL,
    status text NOT NULL CHECK (status IN ('queued','running','paused','completed','cancelled','failed')),
    epoch bigint NOT NULL DEFAULT 0, worker text, expires timestamptz,
    last_cursor bigint NOT NULL DEFAULT 0,
    queued_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant, run), UNIQUE (tenant, request_key),
    FOREIGN KEY (tenant, thread) REFERENCES iw_threads
);
CREATE UNIQUE INDEX iw_live_thread ON iw_runs (tenant,thread) WHERE status IN ('queued','running','paused');
CREATE TABLE iw_events (
    cursor bigint NOT NULL,
    tenant text NOT NULL, run text NOT NULL, revision bigint NOT NULL, payload jsonb NOT NULL,
    PRIMARY KEY (tenant, run, cursor),
    FOREIGN KEY (tenant, run) REFERENCES iw_runs
);
CREATE TABLE iw_memory (
    tenant text NOT NULL, subject text NOT NULL, key text NOT NULL, value jsonb NOT NULL,
    PRIMARY KEY (tenant, subject, key)
);

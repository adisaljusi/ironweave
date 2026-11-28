CREATE UNLOGGED TABLE iw_live_frames (
    tenant text NOT NULL,
    run text NOT NULL,
    epoch bigint NOT NULL,
    slot bigint NOT NULL,
    sequence bigint NOT NULL,
    frame jsonb NOT NULL,
    PRIMARY KEY (tenant, run, epoch, slot)
);
CREATE UNIQUE INDEX iw_live_sequence ON iw_live_frames (tenant, run, epoch, sequence);

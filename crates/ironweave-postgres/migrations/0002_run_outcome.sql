ALTER TABLE iw_runs
    ADD COLUMN error jsonb,
    ADD COLUMN pause_reason text;

UPDATE iw_runs AS run
SET pause_reason = CASE
    WHEN cp.snapshot->'interrupt' IS DISTINCT FROM 'null'::jsonb
         AND cp.snapshot ? 'interrupt' THEN 'awaiting_approval'
    ELSE 'reconciliation'
END
FROM iw_checkpoints AS cp
WHERE run.status = 'paused'
  AND (cp.tenant, cp.thread, cp.revision) = (run.tenant, run.thread, run.revision);

-- Existing revisions predate host cancellation and fork provenance.
UPDATE checkpoints SET payload = json_set(payload, '$.cancelled', json('false'), '$.parent', NULL, '$.state', json('{}'), '$.step', 0);
UPDATE checkpoints SET payload = json_set(payload, '$.interrupt.run', json_extract(payload, '$.run'))
WHERE json_type(payload, '$.interrupt') = 'object';
PRAGMA user_version = 2;

-- Recover ownership from the authoritative storage key of each historical revision.
UPDATE checkpoints SET payload = json_set(payload, '$.owner', json_object('tenant',tenant,'thread',thread));
UPDATE checkpoints SET payload = json_set(payload, '$.interrupt.owner', json_extract(payload,'$.owner'))
WHERE json_type(payload,'$.interrupt')='object';
PRAGMA user_version = 3;

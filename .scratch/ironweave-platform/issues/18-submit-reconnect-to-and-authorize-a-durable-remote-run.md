# 18. Submit, reconnect to and authorize a durable remote run

Status: ready-for-agent

Blocked by: 16, 14, 10, 13

Let an authenticated caller submit, cancel, inspect and resume tenant-owned work through the versioned HTTP API. Persist committed events, resume SSE using a run-local cursor, and offer authorized snapshot resynchronization. Workers continue independently of an HTTP connection.

## Acceptance criteria

- [x] After a committed submission loses its reply, retrying returns the same run ID. Disconnect SSE, restart the server and reconnect by cursor. One pending approval is visible and the run resumes to the expected final state. An expired cursor gives an authorized resync path.
- [x] A second tenant with known IDs cannot read state, events, checkpoints, memory or traces, decide an interrupt or cancel the owner’s run. Conflicting submission bodies and stale decisions fail. Owner cancellation reaches child work.
- [x] A self-hosting operator can check health and readiness and follow the runbook for ingress TLS, credential rotation, migration, worker restart and recovery.

[Spec](../spec.md) · [Plan task 18](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 18 evidence](../../../.omo/evidence/ironweave-platform/task-18/)

[Implementation commit c6962c5](https://github.com/adisaljusi/ironweave/commit/c6962c5a02f075fdbed1a2517542f96e84fb8fc3)

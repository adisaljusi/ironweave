# 16. Recover queued work safely across two PostgreSQL workers

Status: ready-for-agent

Blocked by: 08, 10

Let another worker take over abandoned PostgreSQL work using a lease. Check both ownership epoch and expected checkpoint revision in the transaction that advances the run. Qualify checkpoint and namespaced memory operations through the shared storage contract.

## Acceptance criteria

- [x] Kill worker A at the dispatch barrier and advance the lease under a controlled database clock. Worker B takes over on another connection. The public run has one terminal transition and the independent receiver has one keyed mutation.
- [x] After B takes ownership, A’s stale checkpoint, approval and completion attempts fail. Concurrent submissions under one scoped request key give one run. An unkeyed effect with unknown outcome requires reconciliation.

[Spec](../spec.md) · [Plan task 16](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 16 evidence](../../../.omo/evidence/ironweave-platform/task-16/)

[Implementation commit b6b4bdd](https://github.com/adisaljusi/ironweave/commit/b6b4bddd0b8378e61d2d579f98fe35403d71af63)

# 10. Keep conversation history and cross-thread memory independently

Status: ready-for-agent

Blocked by: 08

Let a new turn recover the history of its thread while sharing only explicitly written facts across a customer’s threads. Support the same tenant- and subject-scoped preference operations in memory and in SQLite.

## Acceptance criteria

- [x] After reopening SQLite, a second thread for the same subject reads an explicitly saved preference and starts without the first transcript. A new turn on the original thread sees its own committed history.
- [x] Another subject or tenant with the same key cannot read the preference. A stale checkpoint update affects neither thread nor the stored preference.

[Spec](../spec.md) · [Plan task 10](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 10 evidence](../../../.omo/evidence/ironweave-platform/task-10/)

[Implementation commit 189fd28](https://github.com/adisaljusi/ironweave/commit/189fd285b0ad349454373d6c6594b399c12cbcb7)

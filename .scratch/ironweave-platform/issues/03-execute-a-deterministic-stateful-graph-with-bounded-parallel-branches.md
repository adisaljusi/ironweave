# 03. Execute a deterministic stateful graph with bounded parallel branches

Status: ready-for-agent

Blocked by: 01

Let a workflow author route committed state through sequential or parallel nodes. Apply declared reducers in stable dispatch order, enforce concurrency and run budgets, and let subscribers follow events or recover after lag.

## Acceptance criteria

- [x] Releasing B before A or A before B yields the same reduced state and route. At most two of three branches run concurrently at a limit of two.
- [x] Conflicting updates to a field without a reducer preserve the previous committed state. On cancellation or deadline, children terminate and the run emits one terminal event. A stalled subscriber receives a lag indication and can read the current snapshot.

[Spec](../spec.md) · [Plan task 3](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 3 evidence](../../../.omo/evidence/ironweave-platform/task-3/)

[Implementation commit b8bb77e](https://github.com/adisaljusi/ironweave/commit/b8bb77e167fda110e072f2205c3d09beac8b19b9)

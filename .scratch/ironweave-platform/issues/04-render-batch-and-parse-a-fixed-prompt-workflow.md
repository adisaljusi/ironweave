# 04. Render, batch and parse a fixed prompt workflow

Status: ready-for-agent

Blocked by: 03, 01

Let a caller bind variables and ordered history into a prompt, invoke or stream a model, and parse its output. Bounded batches and graph fan-out should give the author a separate result for each input.

## Acceptance criteria

- [x] Two history messages remain between the system and user messages. Three inputs finish out of order and return in input order with at most two in flight. Two graph branches render and parse independently.
- [x] Unknown or missing required bindings cause zero model calls. A parser failure identifies its input and leaves each successful batch result in place.

[Spec](../spec.md) · [Plan task 4](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 4 evidence](../../../.omo/evidence/ironweave-platform/task-4/)

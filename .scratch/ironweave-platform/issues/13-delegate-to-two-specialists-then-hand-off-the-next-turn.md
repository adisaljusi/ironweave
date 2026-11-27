# 13. Delegate to two specialists, then hand off the next turn

Status: ready-for-agent

Blocked by: 09

Let a parent delegate scoped inputs, tools and budgets to two child agents and route the next turn to one specialist. Support on-demand named instructions, an optional planning list and a caller-supplied workspace for offloaded context.

## Acceptance criteria

- [x] Two children of the same parent have distinct run IDs, receive their assigned inputs and return summaries. The chosen specialist supplies the next turn’s prompt and tools. Named instructions load on demand.
- [x] A child cannot access another workspace or call an undelegated tool. Cancelling the parent reaches both children. Their private working transcripts stay out of the parent result.

[Spec](../spec.md) · [Plan task 13](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 13 evidence](../../../.omo/evidence/ironweave-platform/task-13/)

[Implementation commit c6e65d9](https://github.com/adisaljusi/ironweave/commit/c6e65d9659d1f9704e024b9c313585dd48be9f23)

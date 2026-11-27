# 13. Delegate to two specialists, then hand off the next turn

Status: ready-for-agent

Blocked by: 09

Let a parent delegate scoped inputs, tools and budgets to two child agents and route the next turn to one specialist. Support on-demand named instructions, an optional planning list and a caller-supplied workspace for offloaded context.

## Acceptance criteria

- [ ] Two children of the same parent have distinct run IDs, receive their assigned inputs and return summaries. The chosen specialist supplies the next turn’s prompt and tools. Named instructions load on demand.
- [ ] A child cannot access another workspace or call an undelegated tool. Cancelling the parent reaches both children. Their private working transcripts stay out of the parent result.

[Spec](../spec.md) · [Plan task 13](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

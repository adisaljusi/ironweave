# 07. Return validated structured responses across both model strategies

Status: ready-for-agent

Blocked by: 05, 06

Let a caller require provider-native structured output or choose a tool-based fallback. Validate the schema on registration and the returned order locally. A correction can consume another attempt within the caller’s budget.

## Acceptance criteria

- [x] The native and tool strategies produce the same typed order record. If the first response is invalid, the tool strategy sends one validation feedback message and returns only the corrected record.
- [x] Refusal yields its own outcome. Repeated invalid output exhausts the budget. Requiring an unsupported native schema fails before a provider call.

[Spec](../spec.md) · [Plan task 7](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 7 evidence](../../../.omo/evidence/ironweave-platform/task-7/)

[Implementation commit 5054458](https://github.com/adisaljusi/ironweave/commit/50544589463b19c716b6a8b571f047ebbead57db)

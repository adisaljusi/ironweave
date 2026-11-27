# 09. Apply per-run middleware and typed decision policies

Status: ready-for-agent

Blocked by: 07, 06

Let an application wrap model and tool operations with ordered policies for prompts, model selection, budgets, fallback, summarization and redaction. Validate binary, categorical, ordinal and bounding-box decisions and enforce the effective tool set on each run.

## Acceptance criteria

- [x] The classifier routes to model B. Wrappers enter in registration order and exit in reverse. The summarizer receives old context, budgets hold and a subsequent run starts with the original tools.
- [x] Invalid scores, boxes or categories fail validation. Both a denied tool and a tool disabled mid-run record zero invocations. Only documented transient errors retry within budget.

[Spec](../spec.md) · [Plan task 9](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 9 evidence](../../../.omo/evidence/ironweave-platform/task-9/)

[Implementation commit 408858e](https://github.com/adisaljusi/ironweave/commit/408858edd23221c54989e5c51c8872286f9ef8f6)

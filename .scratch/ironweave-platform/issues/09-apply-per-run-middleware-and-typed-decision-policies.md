# 09. Apply per-run middleware and typed decision policies

Status: ready-for-agent

Blocked by: 07, 06

Let an application wrap model and tool operations with ordered policies for prompts, model selection, budgets, fallback, summarization and redaction. Validate binary, categorical, ordinal and bounding-box decisions and enforce the effective tool set on each run.

## Acceptance criteria

- [ ] The classifier routes to model B. Wrappers enter in registration order and exit in reverse. The summarizer receives old context, budgets hold and a subsequent run starts with the original tools.
- [ ] Invalid scores, boxes or categories fail validation. Both a denied tool and a tool disabled mid-run record zero invocations. Only documented transient errors retry within budget.

[Spec](../spec.md) · [Plan task 9](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

# 06. Run the order lookup agent on the graph executor

Status: ready-for-agent

Blocked by: 02, 03

Let the order-support agent look up an order using registered tools. The graph executor owns the model–tool loop. Hosts supply permissions privately, validate complete arguments before dispatch and correlate results by call ID.

## Acceptance criteria

- [x] Two interleaved tool calls finish in reverse order. The receiver records each lookup once and the next model step sees the correct ID/result pairs. Invoke and stream end in the same state and agent events follow graph conventions.
- [x] Invalid or incomplete arguments, an unknown tool and a denied tool each produce zero handler invocations. An unending scripted sequence stops at the configured model-call budget.

[Spec](../spec.md) · [Plan task 6](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 6 evidence](../../../.omo/evidence/ironweave-platform/task-6/)

[Implementation commit 72ce5e1](https://github.com/adisaljusi/ironweave/commit/72ce5e1d9d6cc86b3d955fa34973b0af0663214b)

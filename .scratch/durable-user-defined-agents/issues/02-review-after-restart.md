# 02. Review a proposed tool call after restarting the host

Status: ready-for-agent

Blocked by: 01

When the reservation agent proposes reserving two units, pause before dispatch. Reopen the pending review in a fresh process, show exactly what the reviewer will authorize, and feed the approved tool's result back to the model.

## Acceptance criteria

- [x] Persist the committed model turn and validated `reserve_stock` call. Read the tenant, thread, run, definition version, logical call, provider call ID, tool, arguments, interrupt and revision from the public review and checkpoint. The receiver audit has zero attempts.
- [x] Exit while approval is pending. Reopen the same run in another process, confirm the same proposal and revision, and verify zero new model requests and zero receiver attempts. Preserve tool restrictions and consumed model and tool allowances.
- [x] Accept the decision for that exact review and revision. Use the validated arguments for the approved call. Record its full result, including state updates. The next model request carries the receiver's original opaque receipt with the matching provider call ID. The independent audit shows one attempt and one reservation.
- [x] A stale revision or a decision targeting another call cannot authorize dispatch. A duplicate of the consumed decision cannot produce another attempt. Scope the logical call by committed turn so reuse of a provider call ID in a later turn cannot consume an earlier approval or receipt.

**Named acceptance checks** are `pending_review_survives_restart` and `stale_approval_cannot_dispatch`, in that order. Use the public decision interface and read the receiver's own counts before and after the decision.

[Acceptance scenario and test command](../spec.md#testing-decisions) · [Plan](../../../.omo/plans/durable-user-defined-agents.md)

The [pending review and receiver trace](../../../.omo/evidence/durable-user-defined-agents/02/pending_review_survives_restart.txt) and [stale decision and grant trace](../../../.omo/evidence/durable-user-defined-agents/02/stale_approval_cannot_dispatch.txt) record the exact commands, checkpoint revisions and receiver observations.

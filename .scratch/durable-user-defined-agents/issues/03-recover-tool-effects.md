# 03. Recover an approved tool call across the receiver commit

Status: ready-for-agent

Blocked by: 02

After the executing process dies, resume the same call using the evidence that survived. Each variation uses the reservation scenario with a fresh run and its own receiver ledger.

## Acceptance criteria

- [x] Stop after Ironweave has recorded the complete tool result but before the next step consumes it. A fresh host reuses that receipt. Its next model request carries the same opaque value once with the original provider call ID, the state update appears once, and the receiver still reports one dispatch attempt and one reservation.
- [x] In the second crash window, hold the receiver reply after its transaction commits. Confirm one attempted delivery and one applied reservation in the receiver's own audit and a dispatched intent with its key in Ironweave. Terminate the host at this barrier. Inspect both records before starting its replacement.
- [x] For a keyed receiver, dispatch again under the saved key. The receiver atomically stores the change with its original receipt and returns that value on redelivery. Assert two attempts, identical keys and one applied reservation. The model consumes one correlated result and reaches the expected final answer.
- [x] For a receiver that cannot establish a safe retry or return an authoritative result, expose the call, reviewed arguments, operation key and unknown outcome for reconciliation. Through another restart the run stays paused, the follow-up model request count stays zero, and the receiver still shows one attempt and one applied reservation.

**Named acceptance checks** are `recorded_receipt_is_reused`, `keyed_retry_reuses_operation_key` and `unknown_outcome_requires_reconciliation`, in that order. Capture receiver counts and the key sent on each attempt alongside the public checkpoint at each process boundary.

[Acceptance scenario and test command](../spec.md#testing-decisions) · [Plan](../../../.omo/plans/durable-user-defined-agents.md)

The [recorded receipt](../../../.omo/evidence/durable-user-defined-agents/03/recorded_receipt_is_reused.txt), [keyed redelivery](../../../.omo/evidence/durable-user-defined-agents/03/keyed_retry_reuses_operation_key.txt) and [reconciliation](../../../.omo/evidence/durable-user-defined-agents/03/unknown_outcome_requires_reconciliation.txt) traces record both ledgers, process barriers and final assertions.

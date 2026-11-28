# 05. Watch live output and recover committed state after reconnect

Status: ready-for-agent

Blocked by: 04

A remote client can opt in to live model text while a worker is running. After a disconnect, the client can rebuild the committed conversation and find the pending review, effect outcome or final answer.

## Acceptance criteria

- [x] Run the API, leased worker and authenticated client in separate processes. Hold the reservation model after it emits a fragment. Observe that fragment at the client before releasing model completion. Only the authorized tenant and run receive it, and a superseded worker lease cannot publish new output.
- [x] A live fragment carries no durable cursor. A slow or disconnected viewer can detach while the run continues. Existing journal consumers still receive consecutive run-local cursors for committed events.
- [x] Save the last applied durable cursor, disconnect across a commit, and reconnect. Verify the first replayed event follows that cursor, with a contiguous sequence thereafter. Use its referenced checkpoint revision to recover the exact proposal, decision and effect state as applicable. On success, recover the final committed message even when its live fragments were missed.
- [x] Expire the saved cursor. Fetch the authenticated snapshot for this run, replace the local state and continue strictly after the snapshot cursor. Compare the recovered state with direct run inspection. Interim model text can be lost or superseded before a message commits.

**Named acceptance checks** are `live_text_precedes_completion` and `reconnect_recovers_committed_state`, in that order. For final qualification with ticket 03, repeat inspection across the receiver crash, including the paused run whose outcome requires reconciliation.

[Acceptance scenario and test command](../spec.md#testing-decisions) · [Plan](../../../.omo/plans/durable-user-defined-agents.md)

The [live text trace](../../../.omo/evidence/durable-user-defined-agents/05/live_text_precedes_completion.txt) and [reconnect trace](../../../.omo/evidence/durable-user-defined-agents/05/reconnect_recovers_committed_state.txt) record client readiness, process identities, tenant and epoch fencing, contiguous replay, and snapshot replacement.

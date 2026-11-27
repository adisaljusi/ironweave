# 20. Inspect and review a durable run in Studio

Status: ready-for-agent

Blocked by: 18, 17

Let a reviewer inspect a tenant-owned graph, trace, step history, stream lag, thread state and experiment comparison in Studio. Make approve, edit, reject and reconnect accessible from the browser, using the server’s state after reload.

## Acceptance criteria

- [x] The authorized API returns the graph, trace, pending edit and experiment comparison. Edit one argument in a real browser, approve and reload. The same terminal run ID and exactly one receiver mutation are visible.
- [x] A stale tab cannot replay approval. Reconnect after a stream interruption to recover current state. Session expiry or denied access leaves no cached tenant data visible.
- [x] Verify tenant A can read its own graph and comparison. For tenant B compare status and public error content for known A IDs and nonexistent IDs on both routes. Each pair matches, without protected labels or results.
- [x] Exercise the real service from a browser, including keyboard approval, the cross-client fixture and a 390-pixel viewport. Retain the report, screenshots and trace.

[Spec](../spec.md) · [Plan task 20](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 20 evidence](../../../.omo/evidence/ironweave-platform/task-20/)

[Implementation commit 1aecc80](https://github.com/adisaljusi/ironweave/commit/1aecc8007876a1208d9fc3226ea4946cef69ff46)

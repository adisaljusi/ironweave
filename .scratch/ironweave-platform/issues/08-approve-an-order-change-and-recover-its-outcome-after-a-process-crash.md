# 08. Approve an order change and recover its outcome after a process crash

Status: ready-for-agent

Blocked by: 06

Let a reviewer approve, edit, reject or answer an interrupt and resume the same run after a process dies. Record intent before dispatch, reuse a deduplicating receiver’s operation key, and make unconfirmed effects available for reconciliation. A deliberate replay forks the run and requires fresh authorization for a new write.

## Acceptance criteria

- [x] After an edited approval and a kill between receiver commit and checkpoint acknowledgment, a fresh process reuses the operation key and sees exactly one mutation. Completed reads survive. Rejection, human answers and external completions retain their call IDs.
- [x] Repeated restarts against an unkeyed receiver preserve one dispatch attempt and a durable reconciliation state. Stale decisions, duplicate decisions, invalid edits and incompatible revisions cannot dispatch. A changed order revision requires fresh review.
- [x] Cancel through the run handle after receiver commit but before its reply. Reopen in another process. The keyed receiver yields a durable receipt under the original key. The unkeyed case stays in reconciliation through two recovery attempts. Both independent ledgers show exactly one mutation and the queued follow-up tool records zero invocations.
- [x] Opening a supported older checkpoint applies its explicit migration. An unknown future format fails without modifying its contents.

[Spec](../spec.md) · [Plan task 8](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 8 evidence](../../../.omo/evidence/ironweave-platform/task-8/)

[Implementation commit 3a56c29](https://github.com/adisaljusi/ironweave/commit/3a56c2982cbb95a0a1b2505f78a271db281df5d3)

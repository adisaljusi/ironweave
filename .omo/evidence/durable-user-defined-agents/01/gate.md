Ticket 01 received APPROVE with one nonblocking lineage finding. The independent execution receipts and severity review are in [the code review](../../durable-user-defined-agents-01-code-review.md).

Middleware now reads the parent run identity from the checkpoint on resume. The [parent-identity regression](middleware-parent.txt) and both named tests passed after the correction.

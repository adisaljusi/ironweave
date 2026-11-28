# Ticket 04 independent gate

**CLEAR · APPROVE.** No CRITICAL, HIGH, MEDIUM or LOW findings within ticket 04. The independent review used the current checkout and the repository CI PostgreSQL URL on loopback.

| Independent check | Result |
| --- | --- |
| Exact worker_runs_registered_definition | Passed. API PID 76443, original worker 76451 and replacement 76452. The independent receiver ledger remained empty across replacement at revision 4. Approval requeued that run. Revision 10 contained original receiver receipt bb128fd862f0804368e5922c7e790936. One delivery, one reservation, one logical charge. Follow-up submission retained conversation and reset run-local state. |
| Exact worker_rejects_wrong_definition | Passed. Missing and changed selectors, wrong worker schema, unauthorized inspection and approval, and injected internal input failed visibly. The wrong-definition run exposed incompatible_definition with the pinned graph and produced zero fallback, model or receiver operations. |
| Worker backend, exact keyed_retry_reuses_operation_key | Passed. Worker 76973 was killed and joined while parked. Approval requeued the run. Worker 76974 was killed and joined after independent receiver commit while checkpoint revision 6 still held Dispatched. Only that active epoch 3 lease was expired. Worker 76975 retried the same payload and key. The ledger showed two attempts and one mutation, and the final answer included original receipt b799fca805db99cb806bca2391ecc48b. |
| PostgreSQL leased_runs, exact explicit_retry_requeues_only_a_parked_keyed_delivery | Passed. Fenced retry requeues only an eligible paused keyed intent. |
| Server remote_runs | Both legacy integration cases passed. The ignored child-process entry point also executed in its own subprocess. Legacy response-loss recovery and protected tenant operations passed. |

The API and worker use the same definition factory. Public submissions accept user messages, initialize grants on the host, and compare the selector for idempotency. The worker resolves the checkpoint version before binding execution. Approval commits the typed decision and requeues under a tenant, epoch, run and revision fence. The explicit retry targets the previous recorded revision without charging a new logical tool.

The programming and remove-ai-slops checks found no violations. The worker tests independently read PostgreSQL state, adapter requests and the SQLite receiver ledger. Ticket 04 establishes durable event-stream readiness before fragment release. Live output subscription readiness is a ticket 05 verification requirement.

Original receipts are in [registered run](worker_runs_registered_definition.txt), [wrong definition](worker_rejects_wrong_definition.txt), [keyed takeover](worker-keyed_retry_reuses_operation_key.txt), [explicit retry](explicit-retry.txt), and [legacy compatibility](legacy-remote.txt).

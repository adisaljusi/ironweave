# Ticket 05 independent gate

**CLEAR · APPROVE.** No unresolved CRITICAL, HIGH, MEDIUM or LOW findings.

Both live read paths use transaction-local deadlines of 100 ms for locks and 250 ms for statements. Eight blocked head/poll reads released a four-connection pool while the live ring remained locked. A durable cursor read then succeeded through the same pool. The SQL query used to configure the deadlines also compiled in the asynchronous HTTP output route.

## Independent checks on the corrected checkout

| Check | Observation |
| --- | --- |
| Exact live_text_precedes_completion | One passed. API 81971 and worker 81975 served client 81970. Ready preceded release of the first fragment. The client saw attempt 1 text while checkpoint revision 2 remained at step 0. Raw SSE had no ID. Foreign-tenant and unrelated-run checks passed. Detaching viewers allowed the worker to reach pending review. |
| Exact reconnect_recovers_committed_state | One passed. Saved cursor 1 recovered revision 4 from snapshot cursor 5, and event 6 identified approval. Live reattachment skipped the earlier fragment and rebuilt 4101 UTF-8 bytes from 4095- and 6-byte pieces. Burst loss and takeover each produced a gap. The stale writer was fenced, and cursor 12 recovered terminal receipt 02531d02085485c68b41846db617a782 from the independent receiver. |
| PostgreSQL leased_runs live_ring | Three passed. Covered blocked subscribers, ring overwrite, revoked writers, tenant isolation, cleanup and durable progress with the volatile table unavailable. The contention case also passed individually with the exact filter. |

The relay uses the actual model reservation count, filters model text, batches at most 64 frames within observer capacity, and splits UTF-8 text at 4096 bytes. The lease guards writes and cleanup. The feature manifest runs in both Rust CI matrix jobs alongside the existing 42-case manifest.

The programming and remove-ai-slops review found no overfit tests or unnecessary production parsing. Related execution logs include [ring contention](ring-read-contention.txt), [live delivery](live_text_precedes_completion.txt) and [cursor recovery](reconnect_recovers_committed_state.txt).

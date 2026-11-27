# Ironweave platform pre-release code review

Reviewed the Task 21 working tree and the execution paths it exercises, at base `a0a5748`. This is the preflight decision on the inspected revision. Final F2 and the workspace qualification runs are separate.

| Severity | Finding |
| --- | --- |
| CRITICAL | None found in the reviewed paths. |
| HIGH | A worker crash can duplicate an order follow-up. `examples/order-support/src/recovery.rs:156` performs the receiver write before returning the node result. `examples/order-support/src/recovery/receiver.rs:67` inserts a fresh row each time. The executor saves the next work list after the node returns (`crates/ironweave-runtime/src/executor.rs:213`). Loss of the worker between those two commits leaves the follow-up eligible to execute again. Give each logical follow-up a stable receiver key and exercise a retry of that follow-up and a separate run. |
| MEDIUM | The cross-client harness can stop another qualification's database. `qa/order-support/run.py:87` probes the shared Compose service and registers a stop if the harness started it. A second run can join that database before the first exits. The first teardown then disconnects both and discards the `tmpfs` database (`compose.yaml:10`). Require the already documented caller-managed database and clean up only the per-run schema and processes. |
| LOW | None found in the reviewed paths. |

## Evidence and scope

Inspected `qa/ci/named-cases.sh`, `qa/ci/member-features.sh`, the workflow, the Chromium reporter's installed output-file precedence, both browser harnesses, public service and client docs, credential handling, tenant-scoped reads, fenced lease/step commits and the order receiver. The committed-step ordering above follows from the implementation. No crash was injected in this review.

The existing Task 21 cross-client [result](task-21-cross-client/result.json), [browser record](task-21-cross-client/studio.json) and [receiver ledger](task-21-cross-client/ledger.json) share a run ID and record one successful delivery-note mutation. The [named-case log](task-21/ci/named-cases.txt) records 42 passes. The post-write case interrupts the delivery-note receiver before its acknowledgment. Its later follow-up runs uninterrupted, which explains why that test passes with the crash defect present.

Consulted the `programming` and `remove-ai-slops` skills. The inspected Task 21 tests exercise public outcomes and independent receiver state. I found no deletion-only, tautological, prompt-text or implementation-inventory tests, or unnecessary production parsing. The two findings represent correctness and resource-ownership defects. Both have been referred to the implementation team. Their fixes need verification on the release revision.

**codeQualityStatus** BLOCK  
**recommendation** REQUEST_CHANGES  
**blockers** Duplicate follow-up after recovery and teardown of a shared temporary database.

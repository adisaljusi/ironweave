# Ticket 01 independent code review

WATCH · APPROVE. No blockers.

## Findings

- CRITICAL and HIGH — None.
- MEDIUM — On resume the runtime rebuilds the graph identity from the checkpoint, but middleware receives the replacement host's supplied parent. A child run reopened using the correct thread and run with an omitted parent will expose inconsistent lineage to policy and events. Use the committed identity for both. See crates/ironweave/src/middleware/allowance.rs:29 and crates/ironweave-runtime/src/checkpoint/run.rs:141.
- LOW — None.

## Verification

| Independent command | Observed |
| --- | --- |
| cargo test --locked -p reservation-agent --test acceptance -- --exact embedded_definition_streams_and_resumes --nocapture | One test passed. Viewer saw the fragment before completion. PIDs 67165 and 67176 held successive hosts. Revision 3 reopened with the original proposal, one adapter request and zero receiver attempts. |
| cargo test --locked -p reservation-agent --test acceptance -- --exact incompatible_definition_stops_before_io --nocapture | One test passed. Wrong-version, wrong-schema and missing-binding outcomes preserved revision 3 under retry and revision 2 without retry. The adapter recorded two and one total requests respectively. Reopening terminal failure kept its revision. |
| cargo check --locked -p ironweave --no-default-features --features agent | Exit 0. |
| cargo test --locked -p ironweave-runtime --test agent_checkpoint | Both race tests passed, covering a CAS conflict during commit and cancellation during charge. |

The independent run matched the original named logs in durable-user-defined-agents/01/. The fixture's adapter writes model.jsonl on entry before injecting failure, and the parent reads that file across child restarts. Each test uses a temporary directory, so those per-run files are ephemeral. The exception to the original trace is an additional terminal reopen in the latest failure case. Cargo.lock adds only the new workspace member.

The programming and remove-ai-slops passes inspected the public-path fixture and graph races. Their assertions exercise observable behavior and separate I/O observations. I found no violations of their test relevance or production-complexity criteria.

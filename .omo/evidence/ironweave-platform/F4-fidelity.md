# F4 ideal-state fidelity

**Recommendation — APPROVE** for IS-1 through IS-6 at product revision 61339a1. **Blockers — none.** The requested outcome was a downstream Rust application and a self-hosted service that can answer an order question from evidence, safely resume an approved change, and let operators inspect and evaluate the same work.

## User outcome review

Paths below are relative to this evidence directory. I checked the exact happy and failure case names against the individual logs in `task-21/ci/named/` for all 21 entries in `qa/ci/named-cases.sh`. Each receipt contains the expected case and one passed, zero failed and zero ignored. The runner count alone was insufficient.

| Criterion | Observable change and verification |
| --- | --- |
| IS-1 | The direct consumer gets a model result and refuses unsupported input before inference. I reran the consumer, composition and structured-output pairs. Reversed completion preserves batch input order and both strategies yield a locally checked value. Responses and Messages request/stream behavior is captured in named cases 2 and 5. I reran all seven model-cache integration cases, including changed scope, invalid output and concurrent misses. See named cases 1, 2, 4, 5, 7 and 15. |
| IS-2 | I reran the graph and order-agent pairs, including reversed branches, cancellation and correlated concurrent tool calls. F3's pg-takeover.txt, pg-fence.txt and sqlite-failure.txt show one receiver mutation despite a restart, stale worker rejection, and an unresolved unkeyed write held for reconciliation. The follow-up crash regression previously recorded three deliveries across two runs. The keyed receiver now deduplicates retries, and the same test passes (task-21/follow-up-retry/red.txt and green.txt). The public qualified example wrote one keyed follow-up in a fresh receiver database. |
| IS-3 | I ran the downstream source-id-consumer with CAFÉ in both insertion orders. Both source IDs were retained with bytes-0-28. The cited_answers pair exercised fixed and agent paths and empty evidence. The SQLite memory pair exercised reopened history, shared preferences, unauthorized access and stale writes. F3-cross-client/studio.json records the retrieved delivery policy, edition 1, chunk bytes-40-95. See task-11/task-11-downstream.txt and named pairs 10 and 11. |
| IS-4 | Reproduced routing, blocked dispatch and both specialist scenarios. Unavailable or denied operations leave handlers untouched. Child inputs, tools and return scope are bounded. I reran all three MCP integration cases with loopback access. The raw peer frames in named/12-elicited_result.txt under task-21/ci show form-81 answered with west and result correlated to order-call-97 over both transports. The qualified example trace links the policy model to its child graph and that graph to the parent run. |
| IS-5 | I ran order-support --qualified against a fresh directory and inspected the independent receiver database and trace JSON. The child model carried null token counts and cost. In task-14/otlp-requests.jsonl the receiver saw 12 input tokens, 3 output tokens and 7,500 nano-USD on the priced model, with parent span IDs. I rebuilt and reran both trace_export tests and the experiment pair, then reran task-17/inspect.py against the archived bytes. Two dataset revisions and three experiment records retained one order-delivery regression, replay score 0. See task-17/archive, task-21/task-21-trace.json and task-21/task-21-experiment.json. |
| IS-6 | F3-cross-client/terminal.txt records SDK submission of run 1d1d2c87-6579-4b74-a3ef-2a00dd55e7d0, Studio reconnect at revision 5, CLI approval, and revision 10 observed by CLI and SDK. studio.json and ledger.json match the run, order and note. The receiver recorded version 2 once and one follow-up. Named cases 18–20 cover lost submission reply, cursor recovery, invalid decisions and a stale browser view. task-20/task-20-failure.txt shows 409 on repeat approval with one mutation, and identical 404 bodies for foreign and absent graphs and experiment comparisons. I inspected the HTTP assertions in remote_runs.rs and studio_api.rs. |

## Baseline classification review

I compared the sixteen entries in docs/support-matrix.md with their named case pairs. The qualification for each row is as follows.

| Row | Qualified behavior | Named tasks |
| --- | --- | --- |
| 1 | Direct invocation, two wire adapters and SDK batching | 1, 2, 4, 5 |
| 2 | Ordered blocks, correlation, refusal and error distinctions | 1, 2, 5, 7 |
| 3 | Prompt binding, independent parses and deterministic graph join | 3, 4 |
| 4 | Native and tool structured output with local validation | 2, 5, 7 |
| 5 | Typed, host-supplied decision routes | 9 |
| 6 | Completed tools dispatched by ID, bounded agent loop | 3, 6 |
| 7 | Ordered middleware, scoped tools and bounded model retries | 9 |
| 8 | Provider deltas and graph/service event recovery | 2, 3, 5, 6, 18 |
| 9 | Thread checkpoints, versioned scoped preferences and worker leases | 8, 10, 16 |
| 10 | Embedded review and keyed remote order decisions | 8, 18–21 |
| 11 | MCP stdio/HTTP form and provider-hosted records | 2, 5, 12 |
| 12 | Scoped child graph, handoff and specialist cancellation | 13 |
| 13 | Deterministic chunk retrieval and replacement search fixture | 11 |
| 14 | Cited fixed/agent/hybrid workflows and empty-evidence behavior | 11, 21 |
| 15 | Scoped cache, redacted linked traces and pinned experiments | 2, 5, 14, 15, 17, 21 |
| 16 | Outside baseline for Python/classic APIs and exhaustive provider catalog | Documented exclusion |

## Evidence limits and review quality

Live model endpoints, hosted vector stores, production collectors and classic/Python interoperability remain unverified. F3 supplied the real Chromium/PostgreSQL run. I independently compared its persisted records. F2 owns hosted-runner and toolchain qualification.

The programming and remove-ai-slops checks covered the qualified-flow assertions, receiver follow-up fix, service isolation assertions and Python harness. Database state, archived values, HTTP status/body comparisons and recorded wire frames supply independent failure signals. I found no fidelity criterion compromised by excessive, removal-only, tautological or implementation-mirroring tests or by extra production parsing. F2-preflight.md explicitly covers those review perspectives. Its two findings have corresponding implementation changes in recovery/receiver.rs and qa/order-support/run.py.

A first exploratory run selected compiled test executables by modification time. That selected a trace executable which failed privacy checks, while restricted loopback prevented cache/MCP runs. I discarded those results and ran cargo test --locked for the exact trace_export, model_cache and mcp_flow targets from source. All 2, 7 and 3 cases respectively passed.

# Local qualification, 2026-11-28

Commands ran from the checkout with disposable PostgreSQL. Rust logs include the full invocations. All three toolchains exited successfully.

| Rust | Workspace default | Workspace all features | Isolated members | Evidence |
| --- | --- | --- | --- | --- |
| 1.85.0 | 105 passed | 107 passed | 17 minimal + 7 features | [1.85.0 log](1.85.0/workspace.txt), [member matrix](1.85.0/member-matrix.tsv), [dependency tree](1.85.0/sdk-tree.txt) |
| 1.100.0 | 105 passed | 107 passed | 17 minimal + 7 features | [1.100.0 log](1.100.0/workspace.txt), [member matrix](1.100.0/member-matrix.tsv), [dependency tree](1.100.0/sdk-tree.txt) |
| 1.98.0 (local stable alias) | 105 passed | 107 passed | 17 minimal + 7 features | [stable log](stable/workspace.txt), [member matrix](stable/member-matrix.tsv), [dependency tree](stable/sdk-tree.txt) |

Workspace counts sum libtest summaries, including documentation tests and child test processes. Each log includes formatting, strict Clippy, builds and tests under default/all features, strict rustdoc, isolated feature invocations and the minimal SDK dependency check. Rust 1.85 used the normal macOS debug profile.

| Scenario and invocation | Observable | Evidence |
| --- | --- | --- |
| Exact tests, `bash qa/ci/named-cases.sh` | 42 named scenarios passed from a fresh target directory and again on the final receiver implementation. Each Cargo invocation ran one selected top-level case. | [Fresh build](named-cases.txt), [final source](post-receiver/named-cases.txt) |
| Absent-test probe, substitute a missing first case and run task 1 | Cargo succeeded with zero passed. The runner exited nonzero. | [Probe](zero-case-probe.txt) |
| `actionlint .github/workflows/ci.yml`, Bash syntax check, compare the runner to plan and Rust declarations | Workflow parsed, all 42 descriptors matched. All 16 capability rows and relative file links resolved. | [Workflow lint](workflow-lint.txt), [manifest and links](manifest-check.txt) |
| Studio, `npx playwright test --project chromium` | Three passed, zero skipped, flaky or unexpected. Five screenshots document review and completion. | [Command](studio/command.txt), [report](studio/report.json), [screenshots](studio/results/) |
| Shared PostgreSQL, `python3 qa/order-support/run.py --scenario cross-client --evidence DIR` | SDK, CLI and Studio agreed on the completed run. The receiver recorded one mutation. The same container remained running after teardown. | [Command and container](shared-service.txt), [run](shared-service/result.json), [ledger](shared-service/ledger.json) |
| Missing PostgreSQL, same command with an unused Compose project | The harness exited nonzero and printed the database startup command. | [Diagnostic](missing-service.txt), [result](missing-service/result.json) |
| Rust 1.85, `cargo test --locked --workspace --all-features` | The original receiver setup failed the SQLx executor lifetime bound. Calling the transaction executor preserves the initialization SQL, builds and passes all tests. | [Original error](1.85.0/receiver-build-red.txt), [compiled tests](1.85.0/receiver-build.txt), [complete run](1.85.0/workspace.txt) |

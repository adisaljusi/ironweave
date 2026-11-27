# Task 13 verification

All commands ran from the repository root with local, credential-free model adapters. The parent is an in-memory harness invocation. Each child uses the graph-backed Agent and the host's configured ToolContext. A child allocation reserves model and tool calls for its lifetime. An unused reservation stays spent for the parent run.

| Scenario | Invocation | Binary observable | Captured output |
| --- | --- | --- | --- |
| Two specialists, distinct parent-linked identities, summary merge and stateful handoff | `cargo test --locked -p ironweave --test delegation -- --exact specialist_handoff --nocapture` | One named test passed. Exact captured requests contained only the assigned prompt and input. The returns handoff offered only the policy tool and loaded the holiday instruction once. The order tool's private output appeared in the child model request and was absent from parent history. | [Happy path](task-13-happy.txt) |
| Permission checks and cancellation during an active wait | `cargo test --locked -p ironweave --test delegation -- --exact restricted_child --nocapture` | One named test passed. An out-of-scope workspace key and a configured but undelegated refund tool returned denial. The refund handler ran zero times. Both active child graphs fired distinct terminal cancellation hooks before the parent wait returned. No result merged, and a later delegation was rejected. | [Failure path](task-13-failure.txt) |
| Cancellation after child completion and before merge | `cargo test --locked -p ironweave --test delegation -- --exact restrictions::cancel_before_merge --nocapture` | Before the fix, a cancelled parent merged the completed shipment summary. After the fix, wait returned cancellation and history remained empty. | [Red](red-cancel-before-merge.txt) · [Green](green-cancel-before-merge.txt) |
| Workspace and planning-list offload | `cargo test --locked -p ironweave --no-default-features --features agent --test delegation` | The writer saved a document and a two-step plan. The reader's two correlated tool results contained their exact values. Parent history contained only the child summaries. | [Agent-only suite, context::offloaded_context](agent-only.txt) |
| Call-budget propagation and reservation | `cargo test --locked -p ironweave --no-default-features --features agent --test delegation` | An over-allocated batch started zero model calls and left enough budget to run the valid assignment. The independent model limit stopped a second invocation and the tool limit stopped dispatch. | [Agent-only suite, context::allocated_child_budgets](agent-only.txt) |
| Runnable downstream shipping example | `cargo test --locked -p ironweave --doc harness -- --nocapture` | The rustdoc example ran the public handoff API against an exact-request scripted adapter and asserted the returned shipping summary and parent ID. | [Example](example.txt) |
| Stable and minimum Rust versions | `cargo test --locked -p ironweave -p ironweave-runtime --all-features` and the same invocation with `cargo +1.85.0` | Both affected package suites, including the five new delegation tests and runnable example, passed. | [Stable](stable.txt) · [Rust 1.85](msrv.txt) |
| Minimal facade | `cargo test --locked -p ironweave --no-default-features` | The minimal package suite passed. | [Minimal build](minimal.txt) |
| Formatting and Clippy | `cargo fmt -p ironweave -p ironweave-runtime -- --check` and `cargo clippy --locked -p ironweave -p ironweave-runtime --all-targets --all-features -- -D warnings` on stable and Clippy on 1.85 | All three commands exited zero. | [Formatting](fmt.txt) · [Stable Clippy](clippy.txt) · [Rust 1.85 Clippy](clippy-msrv.txt) |

The public routing, workspace, planning-list and parent-cancellation APIs were introduced through separate test-first cycles. Each original test compilation failed on the missing public interface. The corresponding single-test execution passed after implementation.

| Original command after `cargo test --offline --locked -p ironweave --test delegation -- --exact` | Red | Green |
| --- | --- | --- |
| `specialist_handoff --nocapture` | [Missing harness](red-routing.txt) | [Routing](green-routing.txt) |
| `restricted_child --nocapture` | [Missing workspace](red-workspace.txt) | [Workspace](green-workspace.txt) |
| `offloaded_context --nocapture` | [Missing planning list](red-plan.txt) | [Planning list](green-plan.txt) |
| `restricted_child --nocapture` | [Missing parent cancellation](red-parent-cancellation.txt) | [Parent cancellation](green-parent-cancellation.txt) |

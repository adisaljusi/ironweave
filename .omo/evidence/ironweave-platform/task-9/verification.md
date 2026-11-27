# Task 9 verification

The first line of each gate log records its command. The final documentation examples and MSRV Clippy ran against a temporary source copy that excluded the concurrent Task 14 workspace member. All fixtures ran locally without provider credentials.

| Public scenario | Captured artifact | Observed result |
| --- | --- | --- |
| Classifier route, local budget, ordered model and tool wrappers, summarization, redaction and independent grants | task-9-happy.txt | One named test passed. B generated the final response, the classifier consumed one call, two wrapper layers unwound in reverse, and the second invocation regained the edit tool. |
| Model retry/fallback and tool dispatch denial | task-9-failure.txt | One named test passed. Classification denial, dispatch-time revocation, a cached tool call and exhausted tool budget each invoked zero handlers. Transient errors retried within budget. Permanent errors reached only A once. |
| Binary, categorical, ordinal and normalized bounding box decisions | task-9-happy.txt and task-9-failure.txt | Valid outputs decoded with their declared types. Unknown categories, non-boolean judgments, fractional or out-of-range ranks, inverted or out-of-bounds boxes failed. |
| Owning-handle cancellation, existing graph ordering and tool validation | stable.txt and msrv.txt | The cancellation hook received terminal Cancelled exactly once after the owning handle was dropped. The legacy agent tests executed and passed on both toolchains. |
| Minimal SDK and agent-only SDK | minimal.txt and agent-only.txt | Both configurations passed. The policy suite executed in the agent-only build. |
| Public Rust documentation examples | doc-stable.txt and doc-msrv.txt | The decision and middleware examples compiled and passed on each toolchain. |
| Formatting and static checks | fmt.txt, clippy.txt and clippy-msrv.txt | Formatting passed. Clippy passed with warnings denied for all targets and features of both affected packages. |

The short-circuited model regression reached the graph step limit before the fix, and the summary regression passed user history to the summarizer without a system instruction. Their failing runs appear in `red-cached-call.txt` and `red-summary-prompt.txt`. The named happy and failure logs capture both fixed behaviors.

#!/usr/bin/env bash
# Run from the workspace root. An optional task number selects its two cases.
set -euo pipefail
if [[ $# -gt 1 || ( $# == 1 && ! $1 =~ ^([1-9]|1[0-9]|2[01])$ ) ]]; then
    echo "Usage: bash qa/ci/named-cases.sh [1–21]" >&2
    exit 2
fi
evidence=${IRONWEAVE_QA_LOG_DIR:-target/qualification}/named
mkdir -p "$evidence"
count=0
while read -r task package target happy failure; do
    if [[ $# == 1 && $task != "$1" ]]; then continue; fi
    for scenario in "$happy" "$failure"; do
        command=(cargo test --locked -p "$package" --test "$target" -- --exact "$scenario" --nocapture)
        log="$evidence/$task-$scenario.txt"
        printf '%s\n' "${command[*]}" | tee "$log"
        "${command[@]}" </dev/null 2>&1 | tee -a "$log"
        grep -Fxq "test $scenario ... ok" "$log"
        grep -Fq 'test result: ok. 1 passed; 0 failed; 0 ignored;' "$log"
        count=$((count + 1))
    done
done <<'CASES'
1 ironweave consumer customer_invokes_model unsupported_input
2 ironweave-openai responses_wire ordered_response broken_stream
3 ironweave-runtime graph_execution parallel_join conflict_and_cancel
4 ironweave composition ordered_batch invalid_binding
5 ironweave-anthropic messages_wire two_protocols unsupported_or_truncated
6 ironweave order_agent interleaved_tools invalid_or_incomplete
7 ironweave structured both_strategies refusal_or_exhaustion
8 ironweave-sqlite order_recovery resume_after_kill uncertain_effect
9 ironweave policy route_by_decision blocked_dispatch
10 ironweave-sqlite memory separate_history isolated_memory
11 ironweave-retrieval cited_answers cited_answers empty_evidence
12 ironweave-mcp mcp_flow elicited_result untrusted_result
13 ironweave delegation specialist_handoff restricted_child
14 ironweave-observe trace_export nested_trace failed_export
15 ironweave model_cache same_request changed_scope
16 ironweave-postgres leased_runs worker_takeover stale_fence
17 ironweave-eval experiment regression_detected evaluation_failure
18 ironweave-server remote_runs lost_reply_and_resume cross_tenant_denied
19 ironweave-cli remote_cli sdk_then_cli invalid_decision
20 ironweave-server studio_api inspect_pending stale_view
21 order-support qualified_flow complete_order release_boundaries
CASES
if ! [[ ( $# == 0 && $count == 42 ) || ( $# == 1 && $count == 2 ) ]]; then
    echo "Expected two scenarios for a task number 1–21, or all 42 with no argument; executed $count." >&2
    exit 1
fi
printf '%d named scenarios passed (one execution each).\n' "$count"

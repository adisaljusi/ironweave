#!/usr/bin/env bash
# Run every named feature case once per applicable backend, including both recovery matrices.
set -euo pipefail
: "${IRONWEAVE_TEST_POSTGRES_URL:?set the URL of a disposable PostgreSQL database}"
root=${IRONWEAVE_QA_LOG_DIR:-target/qualification}/durable-user-defined-agents
mkdir -p "$root"
root=$(cd "$root" && pwd -P)
results="$root/executed.tsv"
: > "$results"

run_case() {
    local backend=$1 scenario=$2
    local evidence="$root/$backend/$scenario"
    local log="$evidence/run.txt"
    local command=(cargo test --locked -p reservation-agent --test acceptance -- --exact "$scenario" --nocapture)
    mkdir -p "$evidence"
    echo "RESERVATION_HOST=$backend ${command[*]}" | tee "$log"
    RESERVATION_HOST="$backend" RESERVATION_EVIDENCE_DIR="$evidence" "${command[@]}" </dev/null 2>&1 | tee -a "$log"
    [[ $(grep -Fxc "test $scenario ... ok" "$log") == 1 ]]
    [[ $(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored;' "$log") == 1 ]]
    printf '%s\t%s\n' "$backend" "$scenario" >> "$results"
}

for scenario in embedded_definition_streams_and_resumes incompatible_definition_stops_before_io \
    pending_review_survives_restart stale_approval_cannot_dispatch; do
    run_case embedded "$scenario"
done
for backend in embedded worker; do
    for scenario in recorded_receipt_is_reused keyed_retry_reuses_operation_key unknown_outcome_requires_reconciliation; do
        run_case "$backend" "$scenario"
    done
done
for scenario in worker_runs_registered_definition worker_rejects_wrong_definition \
    live_text_precedes_completion reconnect_recovers_committed_state; do
    run_case worker "$scenario"
done
[[ $(sort -u "$results" | wc -l) -eq 14 ]]
[[ $(cut -f2 "$results" | sort -u | wc -l) -eq 11 ]]
[[ $(wc -l < "$results") -eq 14 ]]
echo 'All 11 durable agent cases passed across 14 case/backend runs.'

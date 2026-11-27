#!/bin/sh
# Run against the two started processes from docs/protocol/v1.md.
set -eu
base=${IRONWEAVE_URL:-http://127.0.0.1:8787}
config=${IRONWEAVE_CURL_CONFIG:?Set IRONWEAVE_CURL_CONFIG to the private curl credential file}
fixture=$(dirname "$0")
request() { curl --fail --silent --show-error --max-time 15 --config "$config" "$@"; }
await_status() {
  count=0
  while [ "$count" -lt 100 ]; do
    row=$(request "$base/v1/runs/$run")
    status=$(echo "$row" | jq -er .status)
    if [ "$status" = "$1" ]; then return; fi
    case "$status" in failed|cancelled|completed) echo "Unexpected status $status" >&2; exit 1;; esac
    count=$((count+1))
    sleep 0.1
  done
  echo "Timed out waiting for $1" >&2
  exit 1
}
request "$base/health"
request "$base/ready"
thread=$(request --json '{}' "$base/v1/threads" | jq -er .thread)
run=$(request --header "Idempotency-Key: smoke-$thread" --json "@$fixture/submit.json" "$base/v1/threads/$thread/runs" | jq -er .run)
await_status paused
review=$(request "$base/v1/runs/$run/checkpoint" | jq -ec .interrupt)
interrupt=$(echo "$review" | jq -er .interrupt)
echo "$review" | jq -c '{expected_revision:.revision,decision:{Edit:{order:"A-104",note:"side entrance"}}}' |
  request --json @- "$base/v1/runs/$run/interrupts/$interrupt/response" | jq -ce '{run,status,revision}'
await_status completed
request "$base/v1/runs/$run/snapshot" | jq -ce '{run:.checkpoint.run,status,cursor,receipt:.checkpoint.effects["change-1"].Receipt.result}'
request "$base/v1/runs/$run/trace" | jq -e '[.spans[]|select(.name=="change")]|length>0'

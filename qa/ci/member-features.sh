#!/usr/bin/env bash
# Each invocation must resolve the package's own features in isolation.
set -euo pipefail
evidence=${IRONWEAVE_QA_LOG_DIR:-target/qualification}
mkdir -p "$evidence"
cargo metadata --locked --no-deps --format-version 1 | jq -r '
    .workspace_members as $members
    | .packages | sort_by(.name)[] | select(.id | IN($members[]))
    | .name as $package | (["minimal", $package], ((.features | keys - ["default"])[] | ["feature", $package, .]))
    | @tsv' > "$evidence/member-matrix.tsv"
test -s "$evidence/member-matrix.tsv"
while read -r kind package feature; do
    command=(cargo test --locked -p "$package" --no-default-features)
    if [[ $kind == feature ]]; then command+=(--features "$feature"); fi
    printf '%s\n' "${command[*]}"
    "${command[@]}" </dev/null
done < "$evidence/member-matrix.tsv"

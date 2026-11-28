# Ticket 03 independent recovery review

**CLEAR · APPROVE.** The reviewer compared all 25 staged files byte for byte with the standalone ticket 03 export before running the commands below. The original failure is recorded in [sibling-preflight-red.txt](sibling-preflight-red.txt).

When sibling B lost its grant or its resource-version callback failed, A's original dispatched intent moved to reconciliation. The replacement persisted no receipt. A second replacement loaded the identical parked checkpoint, at revision 9 for grant loss and revision 8 for callback failure. In each fresh scenario the independent receiver database retained its original attempt, reservation, and opaque receipt. The adapter recorded only the original model request. [Acceptance trace](unknown_outcome_requires_reconciliation.txt)

CRITICAL, HIGH, MEDIUM, LOW — no outstanding findings. The programming and remove-ai-slops review found no violations in the correction. The regression exercises an actual process kill and observes durable state through public interfaces.

## Verified commands

```sh
cd /private/tmp/ironweave-durable-03-RPoY4p
export CARGO_TARGET_DIR=/Users/adis.aljusi/repos/personal/ironweave/target
cargo test --locked -p reservation-agent --test acceptance -- --exact unknown_outcome_requires_reconciliation --nocapture
cargo test --locked -p reservation-agent --test acceptance -- --exact recorded_receipt_is_reused --nocapture
cargo test --locked -p reservation-agent --test acceptance -- --exact keyed_retry_reuses_operation_key --nocapture
cargo clippy --locked -p reservation-agent -p ironweave -p ironweave-runtime --all-targets -- -D warnings
cargo fmt --all -- --check
```

Each exact command ran one passing test. Clippy and formatting exited successfully.

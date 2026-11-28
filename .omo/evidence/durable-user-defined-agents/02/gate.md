# Ticket 02 independent gate

**CLEAR · APPROVE.** No unresolved CRITICAL, HIGH, MEDIUM or LOW findings.

The decision now commits the intersection of restored and current grants with its recorded arguments and choice. A later host preserved the zero tool budget. Ordered dispatch rechecks each outstanding grant, and committing a receiver outcome persists restrictions applied by middleware. The graph recognizes a review already published by a version conflict and preserves its first public revision.

## Independent runs on the corrected checkout

| Command | Observation |
| --- | --- |
| cargo test --locked -p reservation-agent --test acceptance -- --exact pending_review_survives_restart --nocapture | One passed. PIDs 71128 and 71131 observed the same revision 4 with zero delivery attempts. Approval produced one attempt and one reservation in the separate receiver database. At revision 8 the matching tool result and state update appeared together. The final model answer contained the receiver's original receipt e029cf60b5abf6140ff0bfdcac658599. |
| cargo test --locked -p reservation-agent --test acceptance -- --exact stale_approval_cannot_dispatch --nocapture | One passed. Changed call and stale revision preserved the original review. A zero-budget decision, an invalid sibling and a revoked grant each produced zero delivery attempts. Reuse of a provider call ID required a fresh decision and produced two distinct receiver operation keys, two receipts, and exactly two attempts. |
| cargo test --locked -p ironweave-runtime --test review_boundaries | Both tests passed. They exercised receipt-time middleware restrictions and stability of the first published replacement review. |
| cargo test --locked -p ironweave --test policy -- --exact receipt_preserves_revoked_sibling_grant | One passed. |
| cargo test --locked -p reservation-agent --test acceptance | All four ticket 01 and 02 acceptance tests passed. |
| cargo fmt --all -- --check | Exit 0. |
| cargo check --locked -p ironweave --no-default-features --features agent | Exit 0. |

The programming and remove-ai-slops review passes found no violations. The fixture checks the receiver database and committed messages through distinct interfaces. The budget regression was observed before the correction in [the failing named run](stale_approval_cannot_dispatch-red.txt). The executor's [restart](pending_review_survives_restart.txt) and [stale approval](stale_approval_cannot_dispatch.txt) transcripts agree with these independent runs.

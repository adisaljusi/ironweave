# Final receiver recovery matrix

All six fresh runs passed on commit `b1dd1fd`. Each run first reached approval with one committed proposing turn and an empty receiver ledger. The replacement host loaded the same review, run, call and revision. On the worker the decision requeued the parked run. Only the later active-worker crash used forced lease expiry, after the killed process was joined.

| Host | Crash case | Approval → crash → final revision | Receiver attempts | Original receiver receipt | Follow-up model calls | Durable cursors |
| --- | --- | --- | ---: | --- | ---: | --- |
| embedded | [recorded](embedded/recorded_receipt_is_reused/acceptance.txt) | 4 → 7 → 10 | 1 | 8e29f6f121a34408e500ae1204ff8c71 | 1 | embedded observer |
| embedded | [keyed](embedded/keyed_retry_reuses_operation_key/acceptance.txt) | 4 → 6 → 10 | 2 | f4bf473f5adf5910d6ee9440d25fa12f | 1 | embedded observer |
| embedded | [unknown](embedded/unknown_outcome_requires_reconciliation/acceptance.txt) | 4 → 6 → 8 | 1 | fd4890047a64ded8448e75791ff55123 | 0 | embedded observer |
| worker | [recorded](worker/recorded_receipt_is_reused/acceptance.txt) | 4 → 7 → 10 | 1 | e0443b766638f152fad559c66ef35890 | 1 | 1 → 5 → 12 |
| worker | [keyed](worker/keyed_retry_reuses_operation_key/acceptance.txt) | 4 → 6 → 10 | 2 | 9c691340ead1bd6a2da3c816bb03725a | 1 | 1 → 5 → 12 |
| worker | [unknown](worker/unknown_outcome_requires_reconciliation/acceptance.txt) | 4 → 6 → 8 | 1 | b579e8287cb656e9a62856c6cce86ac0 | 0 | 1 → 5 → 10 |

Each receiver recorded one two-unit reservation. The recorded-receipt rows made no further delivery. Both deliveries in each keyed row used identical arguments and the same operation key. In each completed run the model received exactly one tool result containing the original receiver receipt and provider call ID. The unkeyed rows preserved the dispatched intent for reconciliation across another reopen and produced no follow-up model input.

The worker client acknowledged its live subscription and received the first text while the model was blocked. After disconnect it applied consecutive committed events and fetched the referenced run revisions. Each linked transcript identifies the processes and gates. Its directory contains the receiver extracts, model requests and public checkpoints for that run.

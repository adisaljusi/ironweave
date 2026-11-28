# Run one Rust agent definition embedded or on a worker

Status: ready-for-agent

## Problem statement

A Rust application can stream an agent that uses its own tools. To recover that agent after the process exits, or let a remote user approve one of its calls, the author must currently write a separate durable workflow. The two implementations can disagree about which tool the user approved and whether its receiver already applied the change.

## Solution

The author registers a named, versioned **agent definition** containing the model, typed tools and approval policy. An embedded application and a worker can execute that same definition. A run records its exact definition and state schema. A fresh host supplies the matching executable code and credentials, opens the run, and continues from its checkpoint.

## User stories

1. As an application author, I can use one definition in either host, so changing hosts preserves the agent's behavior.
2. As a viewer, I can see text while the model is producing it, so I can follow an unfinished turn.
3. As a reviewer, I can reopen a pending review after a restart, inspect the proposed tool and validated arguments, and authorize that particular call.
4. As a receiver operator, I can identify all deliveries of one approved change and find the original receipt when the receiver deduplicates them.
5. As a run owner, I can see which call needs reconciliation when the receiver's outcome is unknown, so I can investigate without triggering another change.
6. As a returning viewer, I can recover committed messages, review decisions, effect state and completion from a saved cursor or snapshot.

## Implementation decisions

- Both hosts use the shared graph executor. The checkpoint retains committed messages, execution position, restrictions and consumed allowances. The host reconstructs executable bindings and keeps credentials private. A missing or incompatible definition fails before model or tool I/O.
- Bind a logical call to its run and committed model turn. Retain the provider's call ID for the corresponding tool result. A later turn can reuse that provider ID for a different call. A decision consumes the exact interrupt at its displayed checkpoint revision for the owning tenant, thread and run.
- Record the intent and a stable operation key before dispatch. A keyed receiver stores the change and its original result atomically under that key. Ironweave's receipt preserves the complete tool result, including state updates. If only the intent survived and safe retry is unavailable, park the run for reconciliation. Only a known result can advance the conversation.
- Offer opted-in, best-effort live text. A fragment belongs to the current model attempt and may be superseded after a crash. Durable cursors identify committed events. A client reads the referenced checkpoint for content and replaces its local view with a snapshot if its cursor expires.

## Testing decisions

One downstream Rust crate, `reservation-agent`, supplies a scripted model and a typed `reserve_stock(sku, quantity)` tool. The model proposes reserving two units and requires the receiver's opaque receipt in its next request. Exercise the same scenario through the public embedded API with SQLite and through the authenticated client against separate API and leased PostgreSQL worker processes. Use independent runs and receiver databases for each crash variation.

1. Hold model completion until a connected viewer observes a fragment. Release it, read the validated proposal at its committed revision and confirm zero receiver attempts.
2. Exit while review is pending. A fresh host reopens the same run, presents the same call without repeating inference, and accepts one decision for the displayed revision.
3. Gate process exit at each boundary below. Read the receiver's own audit of attempts, keys, applied reservations and opaque receipts. Read Ironweave through its public run or checkpoint interface. Compare those two accounts before releasing recovery.

| State when execution stops | Recovery observed by the author or reviewer | Receiver totals after recovery |
| --- | --- | --- |
| Ironweave saved the receipt. Its next agent step is outstanding. | The next model request contains one correlated result with the original receipt. The tool's state update appears once. | One attempt, one reservation |
| Receiver committed, reply withheld, Ironweave shows only the dispatched intent. Receiver supports keyed retry. | The replacement host resends the original key and receives the original receipt. The model consumes one result. | Two attempts with the same key, one reservation |
| Same interruption, receiver offers neither deduplication nor an authoritative outcome lookup. | Inspection shows the call, arguments, key and unknown outcome. Reopening keeps the run paused and the follow-up model request outstanding. | One attempt, one reservation |

4. Disconnect the remote viewer across a commit. Reconnect after its saved cursor, inspect referenced revisions and verify the completed message or pending reconciliation. Repeat after cursor expiry and continue from the snapshot's cursor.

Extend this harness one public behavior at a time. Observe each named test fail for its intended reason, implement the behavior, then run it again. Use the existing gated model, independent order receiver, leased takeover and remote cursor tests as precedents. For each case named in a ticket, run `cargo test --locked -p reservation-agent --test acceptance "$case" -- --exact` with its name in `case`. Capture the named test result, reached process barrier and observed outcome. PostgreSQL cases require a running test database and an executed assertion.

## Out of scope

Dynamic code upload, a deployment service, a new scheduler, tools for resolving an uncertain effect, replay of every text fragment, Studio changes and additional provider adapters are separate work.

[Implementation plan](../../.omo/plans/durable-user-defined-agents.md) · [Shared graph executor decision](../../docs/adr/0001-shared-graph-executor.md)

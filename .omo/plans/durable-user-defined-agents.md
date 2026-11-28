# durable-user-defined-agents - Work Plan

## TL;DR (For humans)

A Rust developer writes a reservation agent once and can run it inside an application or on a worker. A reviewer sees the same proposed change after a restart. A connected viewer sees the answer as it is written and can recover the committed conversation later.

The host supplies executable code and credentials each time it starts. Ironweave saves the call and its outcome. Once Ironweave holds a receipt, the agent reuses it. If only the receiver holds the receipt, a receiver that recognizes the saved operation key can return the original result. An ambiguous delivery to a receiver without this guarantee pauses for reconciliation.

**Effort** — Large. **Risk** — High at the boundary between the receiver commit and Ironweave's receipt. Qualification deliberately kills the process there and compares records from both sides.

**Approved boundaries** — Host-registered versions, live-only text fragments, and cursor recovery for committed events. The scope covers showing uncertain outcomes to an operator. Building a reconciliation console is a separate capability.

**Planning status** — Ready for a separate execution request or an optional high-accuracy plan review.

## Scope

### Affected user and ideal state

A Rust application author defines an agent. A reviewer authorizes its proposed change. A client watches the run, and a receiver operator can independently account for the mutation. The [spec](../../.scratch/durable-user-defined-agents/spec.md) defines the public behavior. The [approval brief](../drafts/durable-user-defined-agents.md) records the accepted scope.

| Row | Desired outcome or current gap | Why it matters |
| --- | --- | --- |
| IS-1 | The same named and versioned Rust definition runs embedded or on a worker. | A deployment can rebuild the exact model, tools and policies for an existing run. |
| GAP-1 | `Agent::stream` builds a private graph with fixed revisions. The bundled worker builds the order-support workload. | An author currently has to implement the durable workflow separately. |
| IS-2 | A fresh process shows the same validated proposal at the same review revision before any dispatch. | The reviewer authorizes the change that the receiver will actually see. |
| GAP-2 | The agent holds policies, prepared callbacks and budget counters in process and directly dispatches a batch. | Reconstructing the agent from its initial request can lose call identity and authorization. |
| IS-3 | A completed tool result is consumed once. A receiver mutation is either confirmed or visibly uncertain. | A retry can cause another delivery attempt after the first mutation has already committed. |
| GAP-3 | The current agent path records tool outputs at the end of a batch and bypasses the runtime effect ledger. | A process can lose the result of an external write. |
| IS-4 | A connected viewer sees text before completion. A reconnecting viewer recovers committed progress and the exact review or outcome. | A user can follow a slow model live and later act on a durable state. |
| GAP-4 | The worker drops the graph observer. Remote SSE replays only database events. | An attached remote client cannot see in-flight text. |

### Must have

Follow [ADR 0001](../../docs/adr/0001-shared-graph-executor.md). Put the definition and its shared graph compilation in the SDK's agent feature. Keep adapters, runtime handles, principals, credentials and handler closures host-owned. Use the same Rust definition factory in both hosts. Add the accepted domain term to the root glossary with ticket 01. Version the definition separately from its state schema. Resolve the exact pair when rebuilding a run.

Use the [glossary](../../GLOSSARY.md) for the **run**, **thread**, **interrupt**, **approval**, **effect** and **effect receipt**. An **agent definition** names and versions the host's model, tools and policies. A provider tool-call ID correlates a message with its result within a turn. A durable call identity identifies one proposal across restarts. An operation key identifies one approved external action across delivery attempts. A durable event cursor identifies a position in one run's committed journal. None of these identifiers substitutes for an authorization check.

### Must NOT have (guardrails, anti-slop, scope boundaries)

Exclude code uploads, a second executor, a hosting service, a general reconciliation UI, durable token-by-token replay, changes to Studio, and unrelated items from the ecosystem gap analysis. Preserve direct model calls, the existing embedded agent API, existing checkpoints and the order-support workload. A host's arbitrary middleware or receiver can have effects of its own. The recovery guarantee covers effects dispatched using this contract.

## Verification strategy

### One reservation scenario

Create one consumer fixture in the new workspace member `examples/reservation-agent` (package `reservation-agent`). Its library exports the **only** definition of `reserve_stock(sku, quantity)`. Both hosts import it. Use a credential-free model whose first turn emits text, waits on a barrier, and requests two units of a known SKU. It logs observed model requests outside the executor process. Its follow-up accepts exactly one result with the original call ID and an opaque receipt generated by the receiver. Render the receipt in the final answer. A second SQLite database owned by the receiver exposes an audit of delivery attempts, operation keys, applied quantities and original receipts. Its transaction commits independently of Ironweave. A receiver mode without key support has the same tool signature and business effect.

| Observation in the same story | Independent proof |
| --- | --- |
| Live text and pending review | The client receives a fragment before the harness releases model completion. Save the proposal and cursor. Before and after restarting the executor at review there are zero delivery attempts, one committed proposing model turn, and identical tenant, thread, run, definition, call, arguments, interrupt and revision. |
| Result already recorded, continuation outstanding | Stop after the receipt CAS and before committing its tool message. A fresh process consumes the saved output and updates once. The ledger attempt count is unchanged at one. The next model request contains exactly one matching tool message. |
| Receiver committed, Ironweave has only dispatch intent | The receiver commits its transaction, signals the parent and holds the reply. Inspect the single reservation and `Dispatched` intent **before** killing and joining the executor. The replacement loads the same checkpoint. |
| Keyed receiver | Its two requests carry the same operation key and canonical payload. Exactly two units were reserved once. The repeated delivery returns the first opaque receipt. Ironweave records it and the next model step consumes it. |
| Unkeyed receiver | The attempt count stays at one through repeated observation/reopen. The public run is paused for reconciliation with the exact intent and unknown outcome. There is no successful tool message or subsequent model turn. |
| Disconnect | Disconnect with a saved durable cursor. Let a durable boundary pass while offline. Reconnect, follow consecutive events, inspect their referenced revisions, then separately force cursor expiry and replace local state from the advertised snapshot. Recover the committed message or paused state independently of any missed text. |

Use the public embedded API with SQLite and separate API/worker processes with real PostgreSQL. Each matrix row uses fresh state and a fresh run. Within a row, all restarts reuse the same logical run and receiver database. Use test-owned process/IPC barriers around real transactions and prove old processes exited. A store decorator can stop the embedded child **after** delegating a successful receipt CAS. For a leased worker, expose the same test-owned barrier through the example host's checkpoint adapter wrapping its genuine lease. Keep fault switches in the fixture. Use a fixture-scoped lease expiry after the old process exits, as in `crates/ironweave-postgres/tests/leased_runs/fixture.rs`. Do not rewind or synthesize checkpoints to simulate a crash.

### Commands and evidence

Use Matt Pocock's TDD loop at the approved seams. Start each behavior with a failing public assertion, make it pass, then extend the same story. Name each new case exactly as specified below. With `CASE` replaced by the listed name, the single-case invocation is:

```sh
cargo test --locked -p reservation-agent --test acceptance -- --exact "$CASE" --nocapture
```

Each ticket lists the actual case names. Capture the executed command, one exact `test <name> ... ok` and `1 passed; 0 failed; 0 ignored` for each positive and negative case. A filter matching zero tests, a missing process barrier or a silently skipped database test fails qualification. Use `.omo/evidence/durable-user-defined-agents/<ID>/<case>.txt` for green evidence and `<case>-red.txt` for the first intended failure. For remote tests use the disposable PostgreSQL fixture from `compose.yaml` and `IRONWEAVE_TEST_POSTGRES_URL` as defined in `.github/workflows/ci.yml`. Run `docker compose up -d --wait postgres` when starting that fixture. The acceptance claims concern the scripted provider and the named storage/receiver modes.

## Execution strategy

### Parallel execution waves

Work in the existing checkout on `master`. One agent stages and pushes. Run 01, then 02. After 02, 03 owns recovery and its embedded fault cases while 04 owns worker selection and its remote driver. Give the shared fixture one owner for each file. Run 05 after 04, then run F1–F4 after all five slices have landed. The numbers below are the local issue numbers, zero-padded in paths. The previous platform plan is complete and independent.

### Dependency matrix

| Wave | ID | Writes and ownership | Depends on | Unlocks |
| --- | --- | --- | --- | --- |
| 1 | 01 | Shared SDK definition/compiler, workspace member and base acceptance fixture | None | 02, 04 |
| 2 | 02 | Typed effect registration, review and ordered durable tool continuation, receiver fixture | 01 provides restartable embedded execution | 03, 04 |
| 3 | 03 | Receipt/uncertainty recovery, crash driver and recovery assertions | 02 provides the reviewed intent and receiver | Final recovery matrix |
| 3 | 04 | Registry, server, worker, submission client, remote fixture/driver | 01 supplies the definition and 02 supplies tool validation and the approval contract | 05 |
| 4 | 05 | Live transport, output client, remote observation assertions and protocol docs | 04 supplies an authenticated, separately hosted agent run | Final streaming matrix |
| Final | F1–F4 | Read-only acceptance, compatibility and evidence review | All five | Feature handoff |

01 assigns separate test modules under the common `acceptance` target to recovery, worker and output, with a shared host-driver interface. Land shared fixture/manifest edits once. Sequence any remaining edits to the same file through the staging agent.

## Todos

- [x] 1. Run a versioned Rust agent in an embedded application

  [Ticket 01](../../.scratch/durable-user-defined-agents/issues/01-embedded-definition.md) · Wave 1 · No blockers · GAP-1, GAP-4

  Recommended task executor category: deep-high — the public definition and persisted continuation must agree across two hosts.

  - Expose an additive `AgentDefinition` with a stable name, definition version, state schema version and host factory for model, registered tools and policies. Compile the existing agent nodes once through a shared builder. Keep `Agent::invoke` and `Agent::stream` as compatible ephemeral entry points. Give the definition start/resume/inspect operations taking the host checkpoint store and owner/run identity. Provide a durable return type with completed, pending approval, reconciliation, cancelled and failed outcomes. Return committed outcome/parked state on reopening that run. Dropping an observer only detaches it.
  - Pin definition identity in `GraphVersion` using an unambiguous encoding of name/version in the graph field and a separate schema version. Use the typed agent continuation inside the existing versioned JSON state. Store messages, selected model reference, allowed tool names, budgets/counters, turn and next work. Bind the committed model response before scheduling tools. A restart can repeat an interrupted, uncommitted provider attempt. Reserve each physical model attempt before I/O, including middleware-driven retries, and restore its consumed budget. Preserve restrictions on resume, intersecting them with current host grants. Reconstruct adapters by host reference. Persist attempt reservations and the effective allowance in optional, versioned checkpoint bookkeeping outside the node's committed input state. The existing commit hook compares that input for equality. Merge the latest bookkeeping into the next revision under CAS and decode older snapshots with the field absent. Reserve into the same ledger before any retry/fallback provider call. A run resumed after an interrupted provider call may have spent an attempt without a committed answer. Reject unsupported or missing binding/versions before I/O.
  - Create the shared fixture member, scripted model, shared definition factory, process supervisor and accepted test target. Expose test cases as root names so Cargo's exact filter matches. At this slice stop the reservation story at a committed proposing turn, then reopen and inspect it. A fresh process sees the saved turn and original call ID even if the provider is unavailable. Use separate modules/files for later slices.

  References include `crates/ironweave/src/agent.rs:138`, `crates/ironweave/src/agent/model.rs`, `crates/ironweave/src/middleware.rs:42`, `crates/ironweave-runtime/src/graph.rs`, `crates/ironweave-runtime/src/checkpoint/run.rs:32`, `crates/ironweave-runtime/src/executor.rs`, `crates/ironweave/tests/order_agent.rs:235`, `Cargo.toml`.

  Acceptance checks and evidence:

  - `cargo test --locked -p reservation-agent --test acceptance -- --exact embedded_definition_streams_and_resumes --nocapture`. The fragment precedes completion and the committed response can be reopened under the original run and revision. Save `01/embedded_definition_streams_and_resumes.txt` under the feature evidence directory.
  - `cargo test --locked -p reservation-agent --test acceptance -- --exact incompatible_definition_stops_before_io --nocapture`. Exercise a changed definition and a changed schema. Both fail with zero provider or receiver requests. Check that restarting also preserves a consumed model allowance. Save `01/incompatible_definition_stops_before_io.txt` under the feature evidence directory.

  Commit: `feat(agent): run a versioned definition against a checkpoint store`.

- [x] 2. Approve a typed tool call after restarting the embedded host

  [Ticket 02](../../.scratch/durable-user-defined-agents/issues/02-review-after-restart.md) · Wave 2 · Blocked by 01 · GAP-2, GAP-3

  Recommended task executor category: deep-high — the authorization and step-commit boundaries must agree.

  - Extend typed tool registration with an explicit review policy and receiver retry capability. Default uncertain dispatches to unsafe to retry. Supply the persisted operation key and approved call metadata to the actual typed handler via host-owned context, outside the model's argument schema. Reuse the registry's schema, typed decode and grants for proposal and decision validation. A tool may provide a receiver version precondition when its contract requires one. Represent absence explicitly for an unversioned tool, preserving decoding of historical numeric versions.
  - Preflight all calls in a committed assistant turn before dispatching any sibling. Use a collision-free durable identity based on committed turn and call position/ID, scoped by run. Retain the provider's call ID for the tool message. For the durable path, process calls in proposal order, presenting at most one interrupt at a time. Persist arguments, mapping and continuation. Publish the review and its next continuation together in the graph step's checkpoint CAS. Extend the common commit input with an optional pending review and construct its revision from the checkpoint being committed. A crash before the CAS reuses the committed proposal. A crash afterward reopens the same interrupt. Never construct a second proposal from another provider request.
  - Review decisions bind tenant/thread, run, call, arguments, interrupt and revision. Approve or validate edits through the selected tool, recheck current grants before dispatch, and return a correlated rejection without receiver I/O. Persist the decision kind and reviewed/effective arguments as part of the same atomic control transition so the public revision explains approve, edit or reject. The agent only accepts decision kinds valid for tool review. A stale resource version requires a new review. Preserve exact-revision/conflict behavior and fail closed if an argument or permission no longer validates.
  - Reserve the logical tool allowance once and persist dispatch intent before invoking the receiver through the runtime effect driver. Create the independent receiver fixture, including atomic stock update plus stored receipt and attempts ledger. Commit the full tool output and user state updates. `wait` and inspection surface a pending review distinctly from a completed run.

  References include `crates/ironweave-core/src/tool.rs:131`, `crates/ironweave/src/agent/tools.rs`, `crates/ironweave-runtime/src/interrupt.rs`, `crates/ironweave-runtime/src/effect.rs:39`, `crates/ironweave-runtime/src/checkpoint/run.rs`, `examples/order-support/src/recovery.rs`, `examples/order-support/src/recovery/receiver.rs`.

  Acceptance checks and evidence:

  - `cargo test --locked -p reservation-agent --test acceptance -- --exact pending_review_survives_restart --nocapture`. Kill and join the embedded host while review is pending. Compare identities, arguments and revision after restart, approve, then verify the final message contains the receiver's original receipt. Save `02/pending_review_survives_restart.txt` under the feature evidence directory.
  - `cargo test --locked -p reservation-agent --test acceptance -- --exact stale_approval_cannot_dispatch --nocapture`. Exercise wrong/stale review and duplicate responses. Check exact ledger counts at each decision. Include an invalid sibling and a revoked grant, each with zero dispatch for the denied batch or call. Save `02/stale_approval_cannot_dispatch.txt` under the feature evidence directory.

  Commit: `feat(agent): persist and review typed tool proposals`.

- [x] 3. Recover recorded and uncertain tool effects

  [Ticket 03](../../.scratch/durable-user-defined-agents/issues/03-recover-tool-effects.md) · Wave 3 · Blocked by 02 · GAP-3

  Recommended task executor category: deep-high — one crash window spans two independent transactions.

  - Drive receipts and pending operations using the existing effect state machine. A receipt or an existing non-dispatch result short-circuits the handler and its middleware. Rehydrate the full output and updates and append exactly one tool message in the step that advances its continuation. Use the durable call identity, including when a later turn reuses a provider call ID. Re-entering a partially completed group reuses successful siblings and merges updates in proposal order with existing conflict semantics.
  - Persist `Ready → Dispatched` before delivery. A keyed receiver checks its ledger by the saved operation key **before** validating the resource version or applying a write. In one receiver transaction, bind the key to canonical arguments, apply the reservation and save its original output. A repeated key with a different payload is an error. For a same-key resend, return that original output. Append the Ironweave receipt and its completed result atomically. Redelivery uses the saved intent and does not consume another logical tool allowance. Preserve lease fencing and cancellation behavior.
  - For an unkeyed `Dispatched` record, park with `Reconcile` and expose call, reviewed arguments, operation key and unknown outcome. Leave any following model step pending. A receiver that commits and loses its reply while the process survives enters the same recovery decision. For keyed receivers retain the retriable intent on transport failure and let the host resume it with the same key. Avoid a busy retry inside the graph and avoid finalizing the worker as failed while a delivery remains ambiguous. If retry capability differs from the saved intent, fail closed and surface the unresolved intent.
  - Build both deterministic crash gates in the fixture. Exercise a fallible preflight, multiple calls or reused provider call IDs as variants of the same reservation story. A failure in one sibling cannot turn a prior receipt into a new dispatch.

  References include `crates/ironweave-runtime/src/effect.rs`, `crates/ironweave-runtime/src/checkpoint.rs:53`, `crates/ironweave-runtime/tests/checkpoint_races.rs`, `crates/ironweave-postgres/tests/leased_runs.rs:32`, `examples/order-support/tests/qualified_flow/boundaries.rs:17`, `examples/order-support/src/recovery/receiver.rs`.

  Acceptance checks and evidence:

  - `cargo test --locked -p reservation-agent --test acceptance -- --exact recorded_receipt_is_reused --nocapture`. Exit after receipt persistence, before the tool-message step commits. Reopen and confirm one handler delivery, one transcript result, one set of updates and the exact receiver receipt. Save `03/recorded_receipt_is_reused.txt` under the feature evidence directory.
  - `cargo test --locked -p reservation-agent --test acceptance -- --exact keyed_retry_reuses_operation_key --nocapture`. Kill after receiver commit and before its reply. Read both ledgers at the gate. Two attempts share the same key and payload, one change is applied, and the stored receipt reaches the next model turn. Save `03/keyed_retry_reuses_operation_key.txt` under the feature evidence directory.
  - `cargo test --locked -p reservation-agent --test acceptance -- --exact unknown_outcome_requires_reconciliation --nocapture`. Repeat at the same gate in unkeyed mode. The run stays paused across reopen, with one receiver attempt, one change, zero successful tool results and zero follow-up model turns. Also exercise a lost reply with the process alive. Save `03/unknown_outcome_requires_reconciliation.txt` under the feature evidence directory.

  Commit: `feat(agent): recover tool results across the receiver commit boundary`.

- [x] 4. Host and approve the same named agent on a worker

  [Ticket 04](../../.scratch/durable-user-defined-agents/issues/04-host-on-worker.md) · Wave 3 · Blocked by 01 and 02 · GAP-1, GAP-2, GAP-3

  Recommended task executor category: unspecified-high — the worker and API can reuse the approved embedded definition adapter.

  - Add a host registry keyed by exact definition name and version, rejecting duplicate registrations. Keep the existing public Service construction and worker tick as single-workload adapters to their registered-host counterparts. Accept legacy clients' existing submission JSON. Introduce a registered-host API/worker entry point. A downstream binary wires the definition once and selects `serve` or `worker`. A registry lookup provides metadata, input and decision validation in the API process. Build execution bindings from the resolved host factory only in the execution process. The worker uses its actual `Lease` as the checkpoint store. Resolve identity before building or invoking anything, including after takeover.
  - Extend `POST /v1/threads/{thread}/runs` with an optional `agent: {name, version}` selector and add a Rust client method for the same submission. Agent input takes user messages, validated using the definition. Reject internal message roles/control state in client input. The legacy unselected workload keeps its old input behavior. Include the selector in idempotency comparison. A changed selector under the same request key conflicts. Validate the exact registered version at submission and the saved graph/schema at resume and decision. Unknown selectors fail visibly. If a claimed definition is unavailable, surface a structured incompatibility on that run without falling back or running the order fixture. Preserve the unresolved state if a previously dispatched operation exists.
  - On a subsequent run on a completed thread, retain committed conversation history, append the new caller messages and initialize fresh run-local counters, call mappings and control state. Reject a different pinned definition/schema on that thread. Build initial state from validated user data. Respect host credential selection, tenant authorization, approved tool identity and atomic requeue through the existing control transaction. Adapt the typed validator to receive the reviewed call and its definition. Keep submitted authority and stored grants apart.
  - Implement the remote test driver for the same downstream fixture. It launches two OS processes, uses tenant-authenticated public calls, restarts the actual worker and transfers its expired lease to the replacement. Public checkpoint, status and decision views must show awaiting approval versus unknown outcome and distinguish both from completion. Expose recorded decision and effect evidence at their journal revisions.

  References include `crates/ironweave-server/src/workload.rs:10`, `crates/ironweave-server/src/main.rs:14`, `crates/ironweave-server/src/worker.rs:48`, `crates/ironweave-server/src/api.rs:75`, `crates/ironweave-postgres/src/queue.rs`, `crates/ironweave-postgres/src/control.rs`, `crates/ironweave-postgres/src/lease.rs`, `crates/ironweave-client/src/lib.rs`, `crates/ironweave-server/tests/fixture/mod.rs`, `crates/ironweave-server/tests/remote_runs.rs:45`.

  Acceptance checks and evidence:

  - `cargo test --locked -p reservation-agent --test acceptance -- --exact worker_runs_registered_definition --nocapture`. Submit by name/version, restart the worker while the review is pending, approve via the Rust client, and compare the final receipt to the independent receiver. Repeat identical submission to recover the same run. Save `04/worker_runs_registered_definition.txt` under the feature evidence directory.
  - `cargo test --locked -p reservation-agent --test acceptance -- --exact worker_rejects_wrong_definition --nocapture`. Exercise missing selector registration, changed selector under the same idempotency key and a worker lacking the pinned version. Assert zero fallback/provider/receiver I/O. A different tenant cannot read or approve the run. Save `04/worker_rejects_wrong_definition.txt` under the feature evidence directory.

  Commit: `feat(server): host versioned Rust agent definitions on leased workers`.

- [ ] 5. Stream live worker text and recover committed progress

  [Ticket 05](../../.scratch/durable-user-defined-agents/issues/05-stream-and-reconnect.md) · Wave 4 · Blocked by 04 · GAP-4

  Recommended task executor category: unspecified-high — the live relay and client must preserve the existing replay protocol.

  - Keep `GET /v1/runs/{run}/events` and `RemoteClient::watch` as the durable cursor stream. Expose opt-in `GET /v1/runs/{run}/output` and `RemoteClient::live_output` for best-effort text. Subscribe at the live head. Send text with run, epoch, attempt and output/content position, and a gap notice on loss or takeover. Live frames carry no SSE event ID. Authenticate both endpoints, verify tenant/run ownership on every database access, and let a client discard tentative text on commit, gap or changed attempt. A disconnected subscriber recovers full committed messages from the checkpoint.
  - Retain the worker observer and drain only text-delta progress through a bounded task, concurrently with the existing run supervision and lease heartbeat. The worker and API are separate processes. Bridge them through a bounded PostgreSQL **unlogged** ring of live frames scoped to tenant/run/epoch, read by the API using its existing pool and event poll interval. Add a forward SQLx migration. Use short, lease-guarded writes under the current epoch. Start each subscription at the current high-water mark, and never use `iw_events`, its counter or `Last-Event-ID` for this ring. On database restart the ring may be empty. Reattach at the head and rely on the durable snapshot for recovery.
  - Bound the ring to the run's observer capacity (64 frames by default). Split text on UTF-8 boundaries at 4 KiB per piece, to bound the default text buffer at 256 KiB per active run. Frame sequence is local to the live epoch and detects overwritten slots. Surface lag in the worker observer or publisher queue as a gap as well. Keep one writer per run, batch when possible, and keep backpressure off model execution. Clear slots on pause, finish, cancellation and takeover, with lease fencing so an old writer cannot delete new output. Emit no tool arguments, secret bindings or full state on this endpoint. A lag or live-relay error leaves committed journal delivery and run progress intact.
  - Document the two remote subscriptions and durable inspection in `docs/protocol/v1.md`. Enter the named feature cases into both supported toolchain CI jobs via a feature-specific check, leaving the previous plan's 42-case manifest meaningful. Persist the feature's acceptance logs through the established artifact upload.

  References include `crates/ironweave-runtime/src/events.rs`, `crates/ironweave/src/agent/model.rs`, `crates/ironweave-server/src/worker.rs`, `crates/ironweave-server/src/events.rs:30`, `crates/ironweave-server/src/lib.rs`, `crates/ironweave-postgres/src/lease.rs`, `crates/ironweave-postgres/src/remote.rs`, `crates/ironweave-postgres/migrations/0001_storage.sql`, `crates/ironweave-client/src/watch.rs:62`, `docs/protocol/v1.md`, `qa/ci/named-cases.sh`, `.github/workflows/ci.yml`.

  Acceptance checks and evidence:

  - `cargo test --locked -p reservation-agent --test acceptance -- --exact live_text_precedes_completion --nocapture`. Attach before releasing the model gate, receive a text fragment in the separate client before model completion, then detach. Check the run continues and another tenant receives no text. Save `05/live_text_precedes_completion.txt` under the feature evidence directory.
  - `cargo test --locked -p reservation-agent --test acceptance -- --exact reconnect_recovers_committed_state --nocapture`. Disconnect with a durable cursor, let the run advance, replay contiguous records, then force expiry and recover from a consistent snapshot. Check that offline fragments are absent from live reattachment, lag/lease change is signalled, and terminal content is available. Save `05/reconnect_recovers_committed_state.txt` under the feature evidence directory.

  Commit: `feat(stream): deliver live worker text alongside cursor-based run recovery`.

## Final verification wave

After all five implementation tickets land, run the following four verifications independently. Record each verdict and the commands, assertions and observations behind it under the feature evidence directory. All four must pass. Report the results and obtain the user's final execution signoff.

- [ ] F1. Plan compliance audit

  Compare all five tickets and their dependencies against the landed diff, the spec, and the four success rows. Open each named case log. Confirm exactly one executed test per invocation and matching positive/negative evidence. Inspect the saved process IDs, stable identities and barrier observations. Reject skipped database work, recreated runs and assertions derived from Ironweave's own receipt alone. Save `F1/audit.md`.

- [ ] F2. Code quality review

  Run the workspace checks from `.github/workflows/ci.yml` on Rust stable and 1.85.0 with the disposable PostgreSQL service. Include `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, default and all-feature workspace builds/tests, `cargo doc --locked --workspace --all-features --no-deps`, `bash qa/ci/member-features.sh` and `bash qa/ci/named-cases.sh`. Check driver-free minimal SDK dependencies, old single-workload inputs/old checkpoint decoding and forward migration against a database created by the prior revision. Inspect CAS, lease and tenant boundaries. Save `F2/review.md` with command logs.

- [ ] F3. Real manual QA

  Operate the shipping public APIs through the shared fixture as an external caller. In fresh directories run all three 03 cases using the exact commands above, once with `RESERVATION_HOST=embedded` and once with `RESERVATION_HOST=worker`. The fixture must report and assert the selected backend, original and replacement PIDs and the matching run, call and receipt or unknown state. Each branch includes the restart at pending approval. In the complete fixture, attach the applicable observer, block on a real pre-completion text fragment, and disconnect/reconnect the remote client through review and completion or reconciliation. The driver uses the same Rust definition for each run. Compare attempts, mutations, exact receipts, checkpoint state and recorded model inputs at each gate. Keep ledger extracts, durable cursor transitions and the six named logs under `F3/<host>/<case>/`. An additional attempt with a saved Ironweave receipt fails this check even if a keyed receiver masks the extra delivery.

- [ ] F4. Ideal-state fidelity

  Reconcile F3 observations against each IS row, then inspect failure evidence for version mismatch, stale approval, unkeyed uncertainty and expired cursors. Confirm a caller can distinguish a pending approval, a terminal answer and a paused unknown outcome from public responses alone. Mark each row with the specific artifact that proves it. Save `F4/fidelity.md`. Any unmet row becomes an actionable repair and a rerun of its proof before handoff.

## Commit strategy

Commit each verified ticket as one independently demonstrable change, with checks and evidence for that ticket. Fast-forward push directly to `origin/master` from the existing checkout. Keep planning and execution commits distinct. The implementation commits listed above are proposed messages.

## Success criteria

| IS | Delivering todos | Public proof | Evidence under `.omo/evidence/durable-user-defined-agents/` |
| --- | --- | --- | --- |
| IS-1 | 01, 04 | One Rust definition runs in both hosts. Wrong-version submission or recovery has zero model/tool I/O. | `01/embedded_definition_streams_and_resumes.txt`, `04/worker_rejects_wrong_definition.txt`, `F3/` |
| IS-2 | 02, 04 | Identical pending review after executor replacement, stale response rejected, receiver observes zero attempts before valid approval. | `02/pending_review_survives_restart.txt`, `02/stale_approval_cannot_dispatch.txt`, `04/worker_runs_registered_definition.txt` |
| IS-3 | 02, 03, 04 | Compare the two stores at both crash points. Recorded receipt skips delivery, keyed replay mutates once, unknown outcome parks the run. | All three `03/` cases and both host runs in `F3/` |
| IS-4 | 01, 05 | Fragment arrives while the model is blocked. Reconnect from cursor and from expired-cursor snapshot yields the correct committed state. | `05/live_text_precedes_completion.txt`, `05/reconnect_recovers_committed_state.txt`, `F3/` |

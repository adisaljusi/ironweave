---
slug: durable-user-defined-agents
status: review-approved
intent: clear
review_required: true
pending-action: await a separate implementation request
plan_path: .omo/plans/durable-user-defined-agents.md
plan_sha256: 7b1cfb971bb68fc110a7e44838405a8a5357ad9dfc8fa702b144d4a6892da3af
review_round_id: r1-LYduslZl
review:
  momus: {status: approved, session: /root/momus_r1, result: OKAY, workspace_root: /Users/adis.aljusi/repos/personal/ironweave, runtime_home: null, launch_id: native-r1-LYduslZl}
  prior_cli: {status: blocked-before-launch, session: null, result: approval-review-rejected, workspace_root: /private/tmp/iw-plan-review.LYduslZl/workspace, runtime_home: /private/tmp/iw-plan-review.LYduslZl/runtime, launch_id: cli-r1-LYduslZl}
  independent: {status: approved, result: OKAY-with-notes, session: /root/independent_plan_review, mode: in-chat-subagent, workspace_root: /Users/adis.aljusi/repos/personal/ironweave, runtime_home: null, launch_id: subagent-r1-independent}
approach: Compile one host-registered Rust agent definition for the shared executor, bind each run to its definition version, and use checkpointed proposals and effect receipts to resume it.
---

# Draft: durable-user-defined-agents

## Affected user and ideal state
The Rust author supplies the model, tool and approval policy once. An application embeds the definition or submits work to a host that has registered it. A reviewer can see exactly what they are approving. A watching client can recover committed state after a disconnect. The receiver operator can account for the actual business change.

| Desired outcome | Current gap and consequence | Proposed slice |
| --- | --- | --- |
| IS-1. Both deployment modes run the same definition and exact revision. | GAP-1. The agent privately starts a graph. The worker reconstructs a separately authored workload. The two can execute different code. | 01, 04 |
| IS-2. A restart presents the same proposed call, arguments and approval on the same run. | GAP-2. The public agent dispatches validated calls from memory. Its host bindings and policy state disappear with the process. | 02 |
| IS-3. The model consumes the saved tool result once. One approved reservation produces one receiver mutation, or an explicit unknown outcome if the receiver cannot prove safe retry. | GAP-3. The agent tool path bypasses the effect ledger. Its batch writes results to graph state only after the dispatches return. | 02, 03 |
| IS-4. A connected caller sees a text fragment before the model finishes. After a disconnect it can recover committed messages, decisions, effect state and completion. | GAP-4. Embedded progress is transient. The worker drops the observer, and the remote watcher reads committed events only. | 01, 05 |

## Components (topology ledger)
All five proposed slices deliver user-observable behavior. The future plan and local tickets will use matching numeric IDs. Each ticket will name its own happy and failure checks.

| ID | Outcome | Blocked by | Public evidence |
| --- | --- | --- | --- |
| 01 | Start a registered definition in an embedded Rust app. Stream an early fragment and recover a committed model turn using SQLite. | None | Embedded run, observer, checkpoint |
| 02 | Review a typed tool call after a process restart. Approve it at the displayed revision and receive its recorded result. | 01 | Embedded review, decision, independent receiver ledger |
| 03 | Recover from a crash around the receiver commit. Reuse a receipt, deduplicate keyed delivery, or expose an unknown outcome for reconciliation. | 02 | Fresh process, saved call state, receiver audit and final model input |
| 04 | Submit the same definition by name and version to a separately running worker, then inspect and approve its call through the remote API. | 01, 02 | Downstream host binary, authenticated submission, review and checkpoint |
| 05 | Observe the worker's output before completion and reconnect to committed events or a snapshot. | 04 | Remote client in a separate process, saved cursor, snapshot |

Final qualification combines 03 and 05 through the single scenario below. Each slice should extend that fixture through its public entry point. The final plan will name exact checks and evidence paths.

## Open assumptions (announced defaults)
- Proposed public contract for approval: applications compile their tools into their own host. The API and worker register the same named definition and select its exact version. A missing or incompatible version fails visibly before model or tool I/O. Keep existing embedded calls and the default workload usable.
- Proposed output contract for approval: opt in to best-effort text deltas during execution. Keep durable cursors for committed events, including lifecycle and checkpoint revisions. This avoids requiring every token to survive a reconnect and preserves existing Rust clients that decode every ordinary event as a contiguous journal entry.
- Use the repository's credential-free scripted model, SQLite for the embedded host and independent receiver, and real PostgreSQL leases for the worker. The audience is a Rust application author and an authenticated run consumer. Use existing supported deployment and capacity limits. No paid provider run or new service is needed for this qualification.

## Findings (cited - path:lines)

- `crates/ironweave/src/agent.rs:138` builds and starts the model–tool graph inside `Agent::stream`. `crates/ironweave/src/agent/model.rs:46` checks call IDs within one response. `crates/ironweave/src/agent/tools.rs:9` validates and dispatches a batch, then appends correlated results. `crates/ironweave-core/src/tool.rs:95` includes state updates in a tool outcome. `crates/ironweave/src/middleware.rs:42` holds per-run allowances in memory.
- `crates/ironweave-runtime/src/checkpoint.rs:53` stores ownership, run, graph/schema versions, state, next nodes, interrupt, completed values and effects. `crates/ironweave-runtime/src/checkpoint/run.rs:32` verifies compatibility and fences step commits. `crates/ironweave-runtime/src/interrupt.rs:49` checks the exact review and revision. `crates/ironweave-runtime/src/effect.rs:39` persists dispatch intent, reuses its key, and records receipt or reconciliation.
- `crates/ironweave-server/src/workload.rs:10` accepts a lease-backed graph builder and a workload-wide argument validator. `crates/ironweave-server/src/api.rs:75` seeds the checkpoint from the sole workload and input map. `crates/ironweave-server/src/main.rs:14` installs the order workflow. `crates/ironweave-server/src/worker.rs:48` resumes the graph and drops its observer.
- `crates/ironweave-server/src/events.rs:30` replays persisted records and offers snapshot resynchronization. `crates/ironweave-client/src/watch.rs:62` expects consecutive cursor values. A live-output subscription needs to work across the worker/API process boundary and maintain tenant, run and lease isolation. A slow or absent viewer must be able to detach while the worker continues.
- Existing precedents include the gated model in `crates/ironweave/tests/order_agent.rs:235`, the independent ledger in `examples/order-support/src/recovery/receiver.rs`, the post-write process exit in `examples/order-support/tests/qualified_flow/boundaries.rs:17`, leased takeover in `crates/ironweave-postgres/tests/leased_runs.rs:32`, and remote pause/reconnect in `crates/ironweave-server/tests/remote_runs.rs:45`. These cover portions of an explicit workflow or an embedded agent. They do not qualify this proposed feature.

## Decisions (with rationale)

- Follow ADR 0001. Rebuild the graph, registered tool handlers, provider and credentials from host code. Persist definition and schema identity, approved call and validated arguments, committed messages, execution position and necessary policy/budget state. Resume must preserve restrictions and consumed allowances. Validate remote input using the definition and keep internal continuation state host-owned.
- Give each logical call an identity scoped to its committed model turn and run. Preserve the provider's call ID for conversation correlation, including when another turn uses the same ID. An approval refers to that specific call, owner, run, interrupt and checkpoint revision. Partial argument deltas cannot authorize a mutation.
- Persist the dispatch intent and operation key before crossing the receiver boundary. For keyed retries the receiver atomically records the business change and original result under that key. It consults the existing record on resend. Persist the full tool output, including host state updates. Once a receipt exists, reconstruct the tool message from it and apply the updates once.
- If the run has only a dispatched intent and the receiver offers no safe replay, expose a paused run requiring reconciliation with the call, arguments, operation key and unknown outcome. Do not issue another dispatch, invent a tool response, or advance the model. Showing that state is the requested reconciliation capability.
- Demonstrate live text on each host while a fixture holds model completion. Live output may be lost during disconnection or superseded after a failed model attempt. Clients resume after their last durable cursor, read the referenced checkpoint for committed content, and replace their local state from the snapshot if the cursor expires. The proposed live subscription carries no durable resume position. The current SSE standard defines the reconnect header in terms of the last delivered event ID. [HTML Standard](https://html.spec.whatwg.org/multipage/server-sent-events.html#the-last-event-id-header)

### One acceptance scenario

A downstream Rust crate defines a reservation agent and a typed `reserve_stock(sku, quantity)` tool. A scripted model streams text and proposes reserving two units. The receiver owns its own database and exposes an audit of dispatch attempts, applied reservations and the exact opaque reservation receipt. The model's follow-up requires that receipt. Compile the definition once in the downstream crate and exercise it in both an embedded SQLite host and an API/leased PostgreSQL worker deployment. Use independent runs and receiver state for the variations.

1. Observe a text fragment while model completion is blocked. Release it. A committed model response leads to review. Capture the owner, definition version, run, call, arguments, interrupt and revision. Assert zero receiver attempts.
2. Restart the executing process while approval is pending. Reopen through the public API. Verify the same proposal and zero attempts, approve exactly that revision, and reject a duplicate decision. No new model request is needed to reconstruct the proposal.
3. Use deterministic process barriers for the same scenario at two boundaries. With an Ironweave receipt already committed and the next agent step outstanding, restart and verify the next model turn receives the original result once with zero additional receiver attempts. In the other variation, terminate the executor after the receiver transaction commits and before Ironweave can record the result. Establish at that instant that the receiver has one reservation and Ironweave still shows a dispatched intent.
4. In keyed mode the replacement process sends the saved operation key. Two delivery attempts can be observed, with one applied reservation, one receipt value and one correlated tool result. In unkeyed mode a fresh process exposes the uncertain effect for reconciliation, the attempt and mutation counts stay at one, and the model has received no success result. The independent ledger proves what happened in the fixture even when Ironweave cannot know.
5. Disconnect a remote viewer, let execution cross a durable boundary, then reconnect using a saved cursor. Check contiguous committed events, recover the exact proposal, receipt or uncertainty via the referenced checkpoint, and exercise expired-cursor snapshot recovery. Check the final committed message on success. An offline viewer has no entitlement to intervening token fragments.

TDD proceeds one observable behavior at a time. The proposed seams are the downstream Rust API for embedded execution, the authenticated remote client and service for worker execution, and the receiver's own audit for external effects. Record proof that each named check actually ran and that each intended process boundary was reached.

## Scope IN

Definition and tool registration, checkpoint-backed agent execution, version-bound worker selection, approval, receipt reuse and uncertain outcomes, live text, cursor replay and snapshot recovery. Publish the approved spec and vertical tickets under the feature's own `.scratch/` directory using the repository tracker conventions when the planning workflow allows publication.

## Scope OUT (Must NOT have)

The completed platform plan is separate. Dynamic code upload, hosted deployments, a new scheduler, a generic reconciliation console, transcript-grade token replay, Studio redesign, new provider adapters and other ecosystem gaps are outside the proposal.

## Open questions

The user accepted the host registration and live-output contracts, the test seams and the five slice boundaries. The written plan incorporates the gap review on policy allowances, per-call identity, atomic review publication, ambiguous replies, thread reuse and the difference between paused and completed outcomes.

## Approval gate
status: approved

The user replied “yes” to the planning brief at commit `7ce29d1`. The source baseline was `022722a`. The [feature plan](../plans/durable-user-defined-agents.md), [spec](../../.scratch/durable-user-defined-agents/spec.md) and [five tickets](../../.scratch/durable-user-defined-agents/issues) are ready. Approval covered planning. Implementation and optional high-accuracy review each require a separate request.

## High-accuracy review

Round 1 targeted the complete plan at commit `24a31d4` and the SHA-256 in the header. Native Momus returned **OKAY** with no blocking findings or notes. Its response echoed the target, hash, workspace, runtime, round and launch identity. The coordinator rechecked the plan digest using descriptor-relative reads after receiving the verdict.

Automatic approval review rejected the independent `codex exec --ephemeral --skip-git-repo-check -s read-only -m gpt-5.6-sol` invocation with xhigh reasoning before launch. It requires explicit authorization to use the existing private Codex authentication and send planning material to the Codex model service for review. No CLI session or verdict was produced. The user then selected an independent subagent in this chat to complete the second review.

The independent subagent reviewed the same plan digest with fresh context and returned **OKAY with notes**. It checked both crash gates against the effect driver, review identity against checkpoint CAS, and live output against the client's consecutive durable cursor contract. Both reviewers approved in round 1. There are no blockers or plan revisions.

Two implementation notes apply to the worker acceptance fixture.

- Establish live subscription readiness before the scripted model emits its first fragment. Holding only model completion leaves a race in which a subscriber can miss the fragment. Starting the worker after the client attaches is one deterministic sequence.
- A parked approval has already released its active lease. Restart the worker and submit the decision to requeue that run. Force lease expiry only when the old worker died with an active lease at a crash gate.

The coordinator verified the final plan digest against both reviews. Implementation awaits a separate request.

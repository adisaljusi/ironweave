# ironweave-platform - Work Plan

## TL;DR (For humans)
<!-- Fill this LAST, after the detailed plan below is written, so it summarizes the REAL plan. -->
<!-- Plain English for a non-engineer: NO file paths, NO todo numbers, NO wave/agent/tool names. -->

**Who this is for and what changes for them:** A Rust developer can start with a model call, add tools, and run the same application inside a service. An operator can follow an order change from the customer’s request through approval and recovery.

**What you'll get:** A working order-support assistant, two provider integrations, durable workflows, retrieval, tracing and evaluation, plus a self-hosted server, command-line client and visual studio. Each supported capability comes with reproducible evidence.

**Why this approach:** A single engine gives agents and explicit workflows the same behavior when they pause, fail or restart. Delivering a runnable example early lets the developer experience shape the design.

**Scope limits:** Hosted infrastructure, paid provider qualification, compatibility with historical Python imports, and public package releases are separate decisions.

**Effort:** XL
<!-- Effort is exactly ONE band, never hours/days. Quick = single edit, minutes of agent work; Short = one focused change, a few files; Medium = multi-file feature in one session; Large = several waves, one long session; XL = multi-session or architectural work. A written duration is rewritten to a band. -->
**Risk:** High. A worker can die after an external system accepts an order change and before the local record is saved. Recovery must preserve that uncertainty or demonstrate that a retry is safe.
**Approved decisions:** Start inside a Rust application, use one execution engine, test the public behavior first, and prove each provider and storage backend separately.

Execution starts in the existing checkout when the owner requests it.

---

> XL effort, high recovery risk. Twenty-one delivery tasks across nine implementation waves, followed by four independent verification tasks.

## Scope
### Affected user and ideal state
<!-- From the draft ledger: who this touches and how they use the result, then one IS row per property with its reason, then one GAP row per difference with its reason. Every todo below closes a GAP row; ## Success criteria proves every IS row. -->
**Affected users.** Rust application developers, adapter authors, and the teams operating their agents. Today they have a design and no runnable Rust package. The reference application is a support assistant that looks up order A-104, cites the relevant policy, and requests approval before changing the order.

| Row | Statement | Reason |
| --- | --- | --- |
| IS-1 | Invoke a model directly or register typed tools from a consuming Rust application. | A provider change should preserve the application contract. |
| GAP-1 | No workspace, model contracts, adapters or consumer tests exist. | The proposed interfaces have never encountered two real wire formats. |
| IS-2 | Share a graph engine for agents and workflows, with predictable approvals, cancellation and recovery. | An interrupted order change can cost money or customer trust. |
| GAP-2 | No scheduler, checkpoint, durable effect ledger or restart checks exist. | An in-memory success cannot establish crash recovery. |
| IS-3 | Retrieve source-attributed evidence and share explicit user preferences across threads. | Conversation state and reusable facts have different lifetimes and access rules. |
| GAP-3 | No ingestion, retrieval, checkpoint history or user store exists. | Source identity and user isolation currently have no observable contract. |
| IS-4 | Compose model policies, tools and specialists with documented per-adapter support. | A provider extension should behave consistently through the SDK. |
| GAP-4 | The 16 behavior groups have design examples only. | A feature name alone cannot establish compatibility. |
| IS-5 | Inspect cost, failures and child operations, then reproduce a regression against a pinned dataset. | Operators need evidence while payload capture remains under host control. |
| GAP-5 | No trace export, evaluation target or experiment exists. | Diagnostics and scores cannot yet be independently verified. |
| IS-6 | Submit, inspect and resume one tenant-owned run across server, SDK, CLI and Studio. | The result should survive client disconnects and worker failure. |
| GAP-6 | No serving protocol, worker coordination or clients exist. | Retry, access isolation and replay are unproven. |

### Must have

- The embedded SDK runs inside a Rust `std` application with a caller-owned Tokio runtime. Direct model access uses no graph. Agent and workflow builders both use the same executor. Keep network, database and exporter dependencies out of core.
- Use typed messages, refusal and usage metadata, provider capabilities, schemas, cancellation and fallible interfaces as specified in the Rust standards. Provider choices are a scripted model, OpenAI Responses and Anthropic Messages. Carry provider-specific data without claiming portability for it.
- Use in-memory conformance, SQLite single-host recovery and PostgreSQL coordinated workers. Default cost and trace records to metadata. A missing price or usage yields unknown cost. Service authorization covers all objects under their tenant.
- Qualify the dated LangChain framework baseline feature by feature and the separate graph/platform requirements. Ship the support example, embedded and served, and the validation entry points described below.
- Work in the existing checkout and push verified changes directly to `origin/master`. OmO tracks execution, Matt Pocock's local spec and tickets capture behavior and blockers, and TDD verifies each slice through a public interface.
### Must NOT have (guardrails, anti-slop, scope boundaries)

Exclude Python import or expression-language compatibility, wholesale legacy chain/catalog replication, a second agent scheduler, automatic paid provider calls, SaaS provisioning, automatic crate publication, firmware support and unapproved changes to GitHub’s default branch. No worktrees, PR routing, forced pushes or unrelated file staging.

## Verification strategy
> Zero human intervention - all verification is agent-executed.
- Use Matt Pocock's behavior-first TDD. For each ticket write one failing public-interface check, observe the expected failure, implement the smallest change, then repeat. Use Rust integration tests, local fixture servers, real child processes and databases, plus browser tests where an interface is visible. Tests named below are **future deliverables**, not commands that currently pass.
- The two named Rust cases per ticket are exact top-level integration tests. Run each command and require one named test executed and passed, zero ignored, the correct target and exit code 0. Reject a successful command that ran zero tests. Additional cases may split the assertions into independently reported tests; both named scenarios remain runnable. Preserve the expected failure from the red step and the green transcript.
- In a loop session use its current attempt directory. For this execution, `E/` means `.omo/evidence/ironweave-platform/`. Each ticket stores its named test transcripts under `E/task-N/`. Shared browser captures, cross-client runs and final verifier reports live directly under `E/`. Save each named scenario's sanitized stdout, stderr, exit code and relevant fixture observations. Capture browser screenshots or traces for Studio. A real provider check is opt-in and may incur charges. Default CI uses synthetic messages, dummy keys and loopback endpoints.
- Database integration suites start a disposable real PostgreSQL instance using `docker compose up -d --wait postgres`, then use the project-scoped test connection created by task 16 and fresh schemas per run. SQLite restart tests open a temporary on-disk file in different processes. Kill at an acknowledged barrier; use fixture-controlled clocks, not sleep-based assumptions.
- Every approved feature retains the gates from the Rust standards: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, default/all-feature tests, documentation examples, stable and declared MSRV builds, and minimal/per-adapter tests. Inspect `cargo tree -e features` at the consumer boundary. Task 1 commits the workspace lockfile and CI; later tasks extend the applicable matrix.
- All Rust packages live at `crates/<package>`, except the `order-support` consumer at `examples/order-support`. A test named `--test TARGET` lives at that package’s `tests/TARGET.rs`. File and command names below are execution targets to create. In a minimal core-only build, dependency-tree output must exclude provider clients, SQL drivers and telemetry exporters.

**Reference key for all tasks.** A is the [architecture proposal](../../docs/architecture/README.md), especially component ownership (line 39), behavior contracts (line 53), and planning decisions (line 67). S is the [Rust engineering standard](../../docs/architecture/rust-standards.md), with libraries (line 7), public interfaces (line 23) and workspace checks (line 32). L is the [LangChain capability baseline](../../docs/architecture/langchain-capabilities.md), numbered by table order 1–16, starting at lines 11, 21 and 33. G is the [graph and platform design](../../docs/architecture/graph-and-platform.md), particularly interruption semantics (line 17) and public scenarios (line 23). T comprises the [tracker](../../docs/agents/issue-tracker.md), [labels](../../docs/agents/triage-labels.md) and [domain conventions](../../docs/agents/domain.md).

**Protocol and library sources.** Use the source that owns the wire format when recording fixtures. Preserve the source date, asserted subset and model/protocol identifiers. [OpenAI Responses](https://platform.openai.com/docs/api-reference/responses) · [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create) · [MCP specification](https://modelcontextprotocol.io/specification) · [SQLx](https://github.com/transact-rs/sqlx) · [Axum](https://docs.rs/axum/latest/axum/)

## Execution strategy

**Order fixture and checkpoints.** Order `A-104` starts at revision 1 with status `processing`. The allowed reference write changes its delivery note and increments the revision. Lookups and policy searches are read-only. The receiver fixture owns a database separate from the checkpointer and can list accepted changes, keys and invocations. Offer both a keyed receiver and one without a deduplication or status endpoint. The approval binds the proposed order revision, canonical validated arguments, tool, interrupt ID and checkpoint revision. An edited delivery note is revalidated. A changed underlying order requires fresh review. Persist completed results before progressing a node. Validate stored schema versions on read, support reopening a known older fixture through an explicit migration, and reject unknown future versions without touching their contents.

**Public execution semantics.** A run belongs to a tenant and thread, with an optional parent run. Stream envelopes contain protocol version, run ID, monotonic sequence, event kind and typed payload. Token deltas can be transient; document the retained committed event kinds. A reconnect resumes committed events after the supplied cursor. If transient data is unavailable, return a lag/resync indication with an authorized snapshot. A slow exporter or remote disconnect cannot cancel the writer. Host-requested cancellation prevents new dispatch; an already accepted external write follows the same receipt/reconciliation rule as crash recovery.

**Serving contract.** Use `POST /v1/threads`, `POST /v1/threads/{id}/runs`, `GET /v1/runs/{id}`, `GET /v1/runs/{id}/events`, `POST /v1/runs/{id}/cancel`, and `POST /v1/runs/{id}/interrupts/{interrupt}/response`. Provide scoped reads for graph, checkpoints, traces, memory and experiments. Use a run-local SSE sequence in `id` and honor `Last-Event-ID`. Use the same idempotency key and payload for submission retries, conflict on a reused key with changed input, and scope lookup to the authenticated tenant. Unknown and foreign object IDs have equivalent responses. A decision consumes its interrupt at most once. Keep secrets out of command arguments and trace fields. Bind the demo server to loopback by default. The self-hosting guide covers TLS at the ingress, credential rotation, migrations, worker restart and recovery.

**Dependency decisions.** Prefer the Rust standards' type, schema, runtime and transport libraries. Add SQLx with driver-specific features for the two durable adapters, Axum for HTTP and SSE, the upstream Rust MCP SDK behind the MCP adapter, an optional OpenTelemetry exporter, and Playwright only for browser verification. Pin resolved versions in the applicable lockfiles at the first consuming slice and verify compatibility against the supported toolchain. Use isolated fixture model names in local QA. Live conformance takes an explicitly configured, available model from the operator.

### Parallel execution waves
> Two todos share a wave unless one reads what the other produces or both write the same file, generated artifact, schema, port or branch; shared setup (install, codegen, fixture, test server) is ONE todo the others depend on; every edge names its reason.

- **Wave 1** — 1 (Call a scripted model from a downstream Rust application).
- **Wave 2** — 2 (Stream an OpenAI response through the public model interface), 3 (Execute a deterministic stateful graph with bounded parallel branches).
- **Wave 3** — 4 (Render, batch and parse a fixed prompt workflow), 5 (Qualify a second provider before stabilizing the model contract), 6 (Run the order lookup agent on the graph executor).
- **Wave 4** — 7 (Return validated structured responses across both model strategies), 8 (Approve an order change and recover its outcome after a process crash), 11 (Retrieve cited evidence from both an explicit workflow and an agent), 14 (Inspect a run and its cost without exposing payloads).
- **Wave 5** — 9 (Apply per-run middleware and typed decision policies), 10 (Keep conversation history and cross-thread memory independently), 12 (Call a discovered MCP tool and answer its request for input), 15 (Cache equivalent model requests without sharing private results), 17 (Turn a failed support run into an offline regression experiment).
- **Wave 6** — 13 (Delegate to two specialists, then hand off the next turn), 16 (Recover queued work safely across two PostgreSQL workers).
- **Wave 7** — 18 (Submit, reconnect to and authorize a durable remote run).
- **Wave 8** — 19 (Operate the same remote run from Rust and the CLI), 20 (Inspect and review a durable run in Studio).
- **Wave 9** — 21 (Qualify the full order-support workflow and publish the capability matrix).

Waves group dependency-ready tasks in the existing checkout. A single integrator serializes workspace registration, shared module exports, lockfile changes and direct pushes. Work that would edit the same file concurrently is queued within its wave. Assign distinct fixture ports using ephemeral listeners. The final verification wave follows wave 9.

### Dependency matrix
| Todo | Writes (files, shared state) | Depends on (reason) | Blocks |
| --- | --- | --- | --- |
| 1 | `crates/ironweave-core`, `crates/ironweave`, `crates/ironweave-testkit`, `examples/order-support`, `Cargo.toml`, `Cargo.lock`, `.github/workflows/ci.yml`, `GLOSSARY.md`, `docs/adr`, `.scratch/ironweave-platform` | None | 2, 3, 4 |
| 2 | `crates/ironweave-openai`, `fixtures/providers/openai` | 1 (portable types and fixture host) | 5, 6 |
| 3 | `crates/ironweave-runtime/src/{graph,state,executor,events}.rs and crates/ironweave-runtime/tests` | 1 (runtime-independent data contracts and controllable clock) | 4, 6 |
| 4 | `crates/ironweave/src/composition.rs and crates/ironweave/tests/composition.rs` | 3 (parallel graph execution), 1 (messages and scripted models) | 11, 21 |
| 5 | `crates/ironweave-anthropic`, `fixtures/providers/anthropic`, `crates/ironweave-testkit/src/model_contract.rs` | 2 (first wire fixtures and normalized model contract) | 7, 15 |
| 6 | `crates/ironweave-core/src/tool.rs`, `crates/ironweave/src/agent.rs`, `examples/order-support/src`, `crates/ironweave/tests/order_agent.rs` | 2 (model stream contract), 3 (graph scheduler and run events) | 7, 8, 9, 11, 14 |
| 7 | `crates/ironweave/src/structured.rs`, `crates/ironweave/tests/structured.rs` | 5 (second adapter capability profiles), 6 (agent tool strategy) | 9, 15, 21 |
| 8 | `crates/ironweave-runtime/src/{checkpoint,interrupt,effect}.rs`, `crates/ironweave-sqlite`, `examples/order-support/src/recovery.rs` | 6 (order agent, call identity and graph events) | 10, 12, 16 |
| 9 | `crates/ironweave/src/{middleware,decisions}.rs`, `crates/ironweave/tests/policy.rs` | 7 (typed model results), 6 (agent and tool hooks) | 13, 21 |
| 10 | `crates/ironweave-core/src/store.rs`, `crates/ironweave-sqlite/src/store.rs`, `crates/ironweave-sqlite/tests/memory.rs` | 8 (thread identity and SQLite/checkpoint fixtures) | 16, 18 |
| 11 | `crates/ironweave-retrieval`, `fixtures/orders/policies` | 4 (fixed prompt workflows), 6 (agent tool interface) | 17, 21 |
| 12 | `crates/ironweave-mcp`, `fixtures/mcp` | 8 (interrupted calls and external result correlation) | 21 |
| 13 | `crates/ironweave/src/harness`, `crates/ironweave/tests/delegation.rs` | 9 (policy wrappers and run-specific tool availability) | 18, 21 |
| 14 | `crates/ironweave-observe`, `fixtures/telemetry` | 6 (model/tool events on the shared scheduler) | 17, 18 |
| 15 | `crates/ironweave/src/cache.rs`, `crates/ironweave/tests/model_cache.rs` | 5 (two distinct model adapters), 7 (schema/strategy in the request) | 21 |
| 16 | `crates/ironweave-postgres`, `compose.yaml`, `crates/ironweave-postgres/migrations` | 8 (checkpoint, approvals and effect invariants), 10 (shared namespaced store contract and conformance cases) | 18 |
| 17 | `crates/ironweave-eval`, `fixtures/evals/order-support` | 14 (trace records as sampled production input), 11 (retrieval target and independent evidence) | 20, 21 |
| 18 | `crates/ironweave-server`, `docs/protocol/v1.md`, `fixtures/server` | 16 (transactional queue, checkpoint and memory adapters), 14 (trace and cost records), 10 (store namespace contract), 13 (shared cancellation handle for supervised runs) | 19, 20 |
| 19 | `crates/ironweave-client`, `crates/ironweave-cli` | 18 (versioned remote protocol and test service) | 21 |
| 20 | `studio`, `crates/ironweave-server/src/studio.rs`, `crates/ironweave-server/tests/studio_api.rs` | 18 (authorized HTTP and SSE interfaces), 17 (experiment and comparison shape) | 21 |
| 21 | `docs/support-matrix.md`, `README.md`, `examples/order-support`, `qa/order-support`, `.github/workflows/ci.yml` | 4 (composition), 7 (structured outputs), 9 (decision policies), 11 (cited retrieval), 12 (MCP), 13 (delegation), 15 (cache), 17 (experiments), 19 (SDK and CLI), 20 (Studio) | F1–F4 |

## Todos
> Implementation + Test = ONE todo. Never separate.
<!-- APPEND TASK BATCHES BELOW THIS LINE WITH edit/apply_patch - never rewrite the headers above. -->
- [x] 1. Call a scripted model from a downstream Rust application
  - Recommended task executor category: unspecified-high — Establishes the consumer contract and the shared test foundation.
  - Closes: GAP-1. Wave 1. Blocked by: none. Blocks: 2, 3, 4.
  - References: A §§ Component ownership, Contracts; S §§ Library choices, Workspace; L rows 1–2; T. Write paths: `crates/ironweave-core`, `crates/ironweave`, `crates/ironweave-testkit`, `examples/order-support`, `Cargo.toml`, `Cargo.lock`, `.github/workflows/ci.yml`, `GLOSSARY.md`, `docs/adr`, `.scratch/ironweave-platform`.
  - Deliverable: Create a Rust 2024 workspace, an external-consumer example package, and the core Message, ContentBlock, ModelRequest, ModelResponse, ModelCapabilities and typed error contracts. Expose a direct async model call. Add a scripted adapter, fake clock, bounded HTTP/SSE fixture server, synthetic order receiver with an independently readable ledger, and per-test temp directories in testkit as needed by their first consuming tests. Record accepted vocabulary, shared-executor decision, behavior spec and one local ticket per plan task with matching IDs and actual blockers. Establish workspace dependency management, a checked-in lockfile, stable/MSRV CI, formatter, lints and feature-isolation checks from S. Verify the proposed MSRV by resolving and building on the lowest supported toolchain. Scope initial CI to members that exist.
  - Acceptance and happy-path QA: The consuming application requests the status of A-104 from the scripted fixture and reads a response with model ID, ordered content and optional usage; building the core-only consumer pulls in neither HTTP nor SQL. Run `cargo test --locked -p ironweave --test consumer -- --exact customer_invokes_model --nocapture`. Evidence `E/task-1/task-1-happy.txt`.
  - Failure-path QA: A text-only model receives an image request, returns UnsupportedCapability, and the scripted handler records zero invocations. Missing configuration returns a typed error. Run `cargo test --locked -p ironweave --test consumer -- --exact unsupported_input --nocapture`. Evidence `E/task-1/task-1-failure.txt`.
  - Commit: Y | `feat(sdk): call a scripted model from a downstream Rust application`

- [x] 2. Stream an OpenAI response through the public model interface
  - Recommended task executor category: unspecified-high — Exercises a real wire format at the SDK boundary.
  - Closes: GAP-1. Wave 2. Blocked by: 1. Blocks: 5, 6.
  - References: S §§ Library choices, Public interfaces; L rows 1, 2, 8, 11; OpenAI Responses API. Write paths: `crates/ironweave-openai`, `fixtures/providers/openai`.
  - Deliverable: Implement the Responses API adapter with an injected pooled reqwest client, endpoint and host-supplied credentials. Cover JSON responses and SSE text/tool deltas, complete calls, refusals, provider-hosted tool outcomes, final usage, unsupported content and typed provider failures. Retain block ordering, correlation identifiers and namespaced provider metadata. Record sanitized wire examples, model configuration and source dates. Use loopback-only endpoint and dummy credentials in CI.
  - Acceptance and happy-path QA: Fixture observes the expected request and dummy auth header. Text/image input, usage and two call IDs round-trip, and the stream reconstructs the same final message as buffered invocation. Run `cargo test --locked -p ironweave-openai --test responses_wire -- --exact ordered_response --nocapture`. Evidence `E/task-2/task-2-happy.txt`.
  - Failure-path QA: Disconnect after one valid delta before completion. Consumer sees a terminal stream error, never a completed tool call. Distinct refusal, invalid response, 429 and transport fixtures retain distinct outcomes without leaking credentials. Run `cargo test --locked -p ironweave-openai --test responses_wire -- --exact broken_stream --nocapture`. Evidence `E/task-2/task-2-failure.txt`.
  - Commit: Y | `feat(openai): stream an OpenAI response through the public model interface`

- [x] 3. Execute a deterministic stateful graph with bounded parallel branches
  - Recommended task executor category: deep-high — State merging, cancellation and events share scheduler invariants.
  - Closes: GAP-2. Wave 2. Blocked by: 1. Blocks: 4, 6.
  - References: A §§ One execution engine, Contracts; G §§ Proposed responsibilities; S § Public interfaces. Write paths: `crates/ironweave-runtime/src/{graph,state,executor,events}.rs and crates/ironweave-runtime/tests`.
  - Deliverable: Compile named nodes and conditional edges with graph and state schema revisions. Execute serial or parallel branches against committed snapshots; apply reducers at a step barrier in stable dispatch order. Reject concurrent writes without a reducer before commit. Track run, thread, parent, step and event sequence; support bounded concurrency, step/deadline budgets and host cancellation. Emit ordered state/terminal events through a bounded subscription with an explicit lag notice. Disconnecting an observer detaches it. Explicit cancellation stops new dispatch, signals in-flight work and joins owned tasks.
  - Acceptance and happy-path QA: Release B before A at a barrier, then reverse them. Both runs produce the same reduced state and route. Three branches at concurrency two never exceed two active branches. Run `cargo test --locked -p ironweave-runtime --test graph_execution -- --exact parallel_join --nocapture`. Evidence `E/task-3/task-3-happy.txt`.
  - Failure-path QA: Two unmerged writes produce a typed conflict and preserve the previous state. Advance the fake clock or cancel during fan-out; children terminate and one terminal event is visible. Stall an observer past capacity and verify lag plus current snapshot. Run `cargo test --locked -p ironweave-runtime --test graph_execution -- --exact conflict_and_cancel --nocapture`. Evidence `E/task-3/task-3-failure.txt`.
  - Commit: Y | `feat(runtime): execute a deterministic stateful graph with bounded parallel branches`

- [x] 4. Render, batch and parse a fixed prompt workflow
  - Recommended task executor category: unspecified-high — Exposes one complete path from a prompt template to a typed result.
  - Closes: GAP-1, GAP-2. Wave 3. Blocked by: 3, 1. Blocks: 11, 21.
  - References: L rows 1, 3; A § Core types and models. Write paths: `crates/ironweave/src/composition.rs and crates/ironweave/tests/composition.rs`.
  - Deliverable: Implement named prompt bindings, an ordered history slot, direct and streamed model invocation, output parsing, and bounded batch with per-input results. Demonstrate fan-out with two renderings on the public graph. Add tests against concrete output and invocation counts.
  - Acceptance and happy-path QA: Two history messages stay between system and user input. Three inputs return in input order even under reversed completion, with at most two in flight. Two fan-out renderings parse independently. Run `cargo test --locked -p ironweave --test composition -- --exact ordered_batch --nocapture`. Evidence `E/task-4/task-4-happy.txt`.
  - Failure-path QA: An unknown or missing required binding fails before inference. A parse failure is attributable to its input and does not swap or discard successful batch results. Run `cargo test --locked -p ironweave --test composition -- --exact invalid_binding --nocapture`. Evidence `E/task-4/task-4-failure.txt`.
  - Commit: Y | `feat(composition): render, batch and parse a fixed prompt workflow`

- [x] 5. Qualify a second provider before stabilizing the model contract
  - Recommended task executor category: unspecified-high — Checks an independent wire protocol against the same contract.
  - Closes: GAP-1. Wave 3. Blocked by: 2. Blocks: 7, 15.
  - References: L rows 1–2, 8, 11, 16; A § Decisions for the first planning discussion; Anthropic Messages API. Write paths: `crates/ironweave-anthropic`, `fixtures/providers/anthropic`, `crates/ironweave-testkit/src/model_contract.rs`.
  - Deliverable: Implement Anthropic Messages HTTP and SSE. Normalize content blocks, tool_use/tool_result, provider stop reasons, refusals, usage and fragments by content block index and call ID. Run one shared supported-capability suite against both adapter crates. Require independent fixtures from the two protocols. Use per-model capability declarations, preserve unsupported fields in documented extensions and keep live checks explicit and off by default.
  - Acceptance and happy-path QA: Equivalent order conversations round-trip through separate fixture servers. A provider-hosted result remains inspectable; a local tool is never invoked for it. Run `cargo test --locked -p ironweave-anthropic --test messages_wire -- --exact two_protocols --nocapture`. Evidence `E/task-5/task-5-happy.txt`.
  - Failure-path QA: An unsupported modality or schema request gives a typed failure; a truncated Anthropic block, refusal and malformed JSON remain distinguishable. No success event follows an incomplete block. Run `cargo test --locked -p ironweave-anthropic --test messages_wire -- --exact unsupported_or_truncated --nocapture`. Evidence `E/task-5/task-5-failure.txt`.
  - Commit: Y | `feat(anthropic): qualify a second provider before stabilizing the model contract`

- [x] 6. Run the order lookup agent on the graph executor
  - Recommended task executor category: deep-high — Couples typed registration, correlation and streaming to a single scheduler.
  - Closes: GAP-1, GAP-2, GAP-4. Wave 3. Blocked by: 2, 3. Blocks: 7, 8, 9, 11, 14.
  - References: A §§ Contracts, One execution engine; L rows 6, 8; S § Library choices. Write paths: `crates/ironweave-core/src/tool.rs`, `crates/ironweave/src/agent.rs`, `examples/order-support/src`, `crates/ironweave/tests/order_agent.rs`.
  - Deliverable: Compile agent runs into model → tool → model graph nodes. Register typed handlers using Serde, schemars and reusable offline JSON Schema validators, inject host permissions privately, and make provider-hosted and external results explicit. Collect deltas by call ID, dispatch completed validated calls only, and correlate results even under reversed completion. Support per-run budgets, state updates and custom progress. Expose invoke and stream on the same plan.
  - Acceptance and happy-path QA: Interleave two calls, finish them in reverse and observe both independent receiver lookups exactly once. The next model step receives the correct ID/result pairs. Stream and invoke end at identical state; direct graph and agent report the same event conventions. Run `cargo test --locked -p ironweave --test order_agent -- --exact interleaved_tools --nocapture`. Evidence `E/task-6/task-6-happy.txt`.
  - Failure-path QA: Invalid arguments, a fabricated tool, an unauthorized tool and truncated streamed arguments call zero handlers. A scripted infinite sequence ends at its configured model-call budget. Run `cargo test --locked -p ironweave --test order_agent -- --exact invalid_or_incomplete --nocapture`. Evidence `E/task-6/task-6-failure.txt`.
  - Commit: Y | `feat(agent): run the order lookup agent on the graph executor`

- [x] 7. Return validated structured responses across both model strategies
  - Recommended task executor category: unspecified-high — Tests the typed result on both adapter paths.
  - Closes: GAP-1, GAP-4. Wave 4. Blocked by: 5, 6. Blocks: 9, 15, 21.
  - References: L rows 2, 4; A § Model capabilities; S § Tool and output schemas. Write paths: `crates/ironweave/src/structured.rs`, `crates/ironweave/tests/structured.rs`.
  - Deliverable: Expose required provider-native schema and explicit tool-fallback strategies. Validate the schema at registration and validate the result locally. Keep refusal, unsupported constraints, invalid data and transport failures separate. When tool fallback is selected, feed validation errors back within the caller's model budget.
  - Acceptance and happy-path QA: Native and tool-only fixtures produce the same typed order record. An invalid first response followed by a valid one gives one feedback message and only the valid record to the caller. Run `cargo test --locked -p ironweave --test structured -- --exact both_strategies --nocapture`. Evidence `E/task-7/task-7-happy.txt`.
  - Failure-path QA: A refusal returns its typed outcome. Repeated invalid outputs stop at budget and requiring unsupported native validation fails before a provider call. Run `cargo test --locked -p ironweave --test structured -- --exact refusal_or_exhaustion --nocapture`. Evidence `E/task-7/task-7-failure.txt`.
  - Commit: Y | `feat(structured): return validated structured responses across both model strategies`

- [x] 8. Approve an order change and recover its outcome after a process crash
  - Recommended task executor category: deep-high — Atomic checkpoint revisions and uncertain external effects must agree.
  - Closes: GAP-2, GAP-4. Wave 4. Blocked by: 6. Blocks: 10, 12, 16.
  - References: A §§ Checkpoints and effects, Approval and recovery; G § What survives an interruption; L rows 9–10. Write paths: `crates/ironweave-runtime/src/{checkpoint,interrupt,effect}.rs`, `crates/ironweave-sqlite`, `examples/order-support/src/recovery.rs`.
  - Deliverable: Provide in-memory and SQLite checkpoint adapters. Use transactional compare-and-swap revisions and versioned persisted graph/state IDs, next work, interrupts and effect receipts. Expose new invocation, resume and deliberate fork/replay distinctly; deliberate replay gets a new branch and fresh approval for a new write. Persist effect intent before dispatch; deduplicate using the receiver's operation key, or persist an unknown outcome and require reconciliation. Bind approve/edit/reject/direct-answer and external-tool completion to interrupt, validated arguments, call and revision. Recheck order version before applying a delayed change. Keep all fixtures synthetic.
  - Acceptance and happy-path QA: Approve an edit, kill a child process after an independent receiver has accepted the change and before checkpoint acknowledgment, reopen the same database, and continue. Receiver ledger records one mutation and the same key on retry. Completed read results survive. Exercise reject, human answer and headless result under the original call ID. Run `cargo test --locked -p ironweave-sqlite --test order_recovery -- --exact resume_after_kill --nocapture`. Evidence `E/task-8/task-8-happy.txt`.
  - Failure-path QA: On an unkeyed receiver repeated process restarts preserve one dispatch attempt and a reconciliation state. Stale/duplicate approvals, a mismatched graph or schema revision and invalid edits cannot dispatch. Re-read a changed order version and require a new decision. Run `cargo test --locked -p ironweave-sqlite --test order_recovery -- --exact uncertain_effect --nocapture`. Evidence `E/task-8/task-8-failure.txt`.
  - In the same `uncertain_effect` test, hold the reply after the receiver commits the write, cancel through the public run handle, then reopen the database in a fresh process. For the keyed receiver, resolve the accepted effect using its original key and verify a durable receipt. For the unkeyed receiver, verify a durable reconciliation state across two recovery attempts. In both cases inspect the receiver's independent ledger for exactly one mutation and the queued follow-up tool's invocation count for zero. Include both observations in `E/task-8/task-8-failure.txt`.
  - Commit: Y | `feat(recovery): approve an order change and recover its outcome after a process crash`

- [x] 9. Apply per-run middleware and typed decision policies
  - Recommended task executor category: unspecified-high — Tests application policy across model and tool calls.
  - Closes: GAP-4. Wave 5. Blocked by: 7, 6. Blocks: 13, 21.
  - References: L rows 5–7; A § Agent and middleware. Write paths: `crates/ironweave/src/{middleware,decisions}.rs`, `crates/ironweave/tests/policy.rs`.
  - Deliverable: Support before/after run and model hooks plus ordered model/tool wrappers. Cover dynamic prompts and models, per-run tool selection, bounded retry and fallback, call limits, summarization and payload redaction as policies. Inject a decision model for binary, category, ordinal and bounding-box answers. Route a model or deny a configured call using validated decisions. Recheck tool authorization after middleware narrows the effective set.
  - Acceptance and happy-path QA: A fixed classifier selects B, wrappers enter in registration order and exit reversed. A configured summarizer receives old context, limits still apply, and a subsequent run starts with its original tool set. Run `cargo test --locked -p ironweave --test policy -- --exact route_by_decision --nocapture`. Evidence `E/task-9/task-9-happy.txt`.
  - Failure-path QA: Out-of-range scores/boxes or unknown categories fail validation. A denied tool and a mid-run disabled tool both record zero invocations. Retry only a documented transient failure within budget. Run `cargo test --locked -p ironweave --test policy -- --exact blocked_dispatch --nocapture`. Evidence `E/task-9/task-9-failure.txt`.
  - Commit: Y | `feat(middleware): apply per-run middleware and typed decision policies`

- [x] 10. Keep conversation history and cross-thread memory independently
  - Recommended task executor category: unspecified-high — Separates two storage contracts through user-visible queries.
  - Closes: GAP-3. Wave 5. Blocked by: 8. Blocks: 16, 18.
  - References: L row 9; G § LangGraph persistence; A § Memory and retrieval. Write paths: `crates/ironweave-core/src/store.rs`, `crates/ironweave-sqlite/src/store.rs`, `crates/ironweave-sqlite/tests/memory.rs`.
  - Deliverable: Implement in-memory and SQLite namespaced key/value stores, with tenant and subject identifiers distinct from thread IDs. Supply an explicit store handle in host context. A new turn on an existing thread sees its committed history; sharing a user namespace across two threads shares only the memory explicitly written there.
  - Acceptance and happy-path QA: Persist a preference in thread A, reopen the database, and read it in a new thread B for the same user. B starts without A's transcript; a subsequent turn on A still sees A's history. Run `cargo test --locked -p ironweave-sqlite --test memory -- --exact separate_history --nocapture`. Evidence `E/task-10/task-10-happy.txt`.
  - Failure-path QA: A different subject or tenant with the same key reads no preference. A stale update to A's checkpoint cannot overwrite either thread or erase the shared store value. Run `cargo test --locked -p ironweave-sqlite --test memory -- --exact isolated_memory --nocapture`. Evidence `E/task-10/task-10-failure.txt`.
  - Commit: Y | `feat(memory): keep conversation history and cross-thread memory independently`

- [x] 11. Retrieve cited evidence from both an explicit workflow and an agent
  - Recommended task executor category: unspecified-high — Delivers ingestion through answer generation at the application seam.
  - Closes: GAP-3, GAP-4. Wave 4. Blocked by: 4, 6. Blocks: 17, 21.
  - References: L rows 13–14; A § Memory and retrieval. Write paths: `crates/ironweave-retrieval`, `fixtures/orders/policies`.
  - Deliverable: Provide document/chunk IDs, source metadata, text loading and splitting, deterministic fixture embeddings, an in-memory similarity index, a pluggable retriever and optional reranking. Use the same retriever in a fixed two-step workflow, an agent tool and a hybrid query-rewrite/evidence-validation path. Define empty evidence as a distinct result the caller can handle. Provide a fixture external-search adapter demonstrating replacement without indexing.
  - Acceptance and happy-path QA: With two policy documents, top-one returns the expected source and chunk. A fixed run retrieves exactly once; a scripted agent can skip retrieval or cite the same source. A fixture external retriever produces the same shape. Run `cargo test --locked -p ironweave-retrieval --test cited_answers -- --exact cited_answers --nocapture`. Evidence `E/task-11/task-11-happy.txt`.
  - Failure-path QA: An unknown query and a rewrite yielding invalid evidence return no supported answer or citation. Changing documents preserves provenance through chunking and ranking. Run `cargo test --locked -p ironweave-retrieval --test cited_answers -- --exact empty_evidence --nocapture`. Evidence `E/task-11/task-11-failure.txt`.
  - Commit: Y | `feat(retrieval): retrieve cited evidence from both an explicit workflow and an agent`

- [x] 12. Call a discovered MCP tool and answer its request for input
  - Recommended task executor category: unspecified-high — Exercises protocol negotiation and graph interrupts end to end.
  - Closes: GAP-4. Wave 5. Blocked by: 8. Blocks: 21.
  - References: L rows 10–11; G § Proposed responsibilities; MCP specification. Write paths: `crates/ironweave-mcp`, `fixtures/mcp`.
  - Deliverable: Implement an optional MCP client adapter for stdio and Streamable HTTP using an upstream Rust SDK behind the adapter. Negotiate and record the protocol version and advertised capabilities. Discover tools and their provenance, translate schemas, call tools and surface elicitation through graph interrupts. Use a spawned offline fixture executable and a loopback HTTP responder. Qualify only negotiated transport/features with recorded fixtures.
  - Acceptance and happy-path QA: Exercise discovery and a complete call on each transport. A request for more input pauses the agent, resumes with its answer, and reaches the model under the original call ID. Run `cargo test --locked -p ironweave-mcp --test mcp_flow -- --exact elicited_result --nocapture`. Evidence `E/task-12/task-12-happy.txt`.
  - Failure-path QA: Invalid schema/input, unknown correlation ID or failed negotiation fails the relevant call. A provider-hosted result takes the model-adapter path and produces zero local/MCP calls. Run `cargo test --locked -p ironweave-mcp --test mcp_flow -- --exact untrusted_result --nocapture`. Evidence `E/task-12/task-12-failure.txt`.
  - Commit: Y | `feat(mcp): call a discovered MCP tool and answer its request for input`

- [x] 13. Delegate to two specialists, then hand off the next turn
  - Recommended task executor category: unspecified-high — Checks composition and scope across parent and child runs.
  - Closes: GAP-4. Wave 6. Blocked by: 9. Blocks: 18, 21.
  - References: L row 12; G § Optional agent harness. Write paths: `crates/ironweave/src/harness`, `crates/ironweave/tests/delegation.rs`.
  - Deliverable: Compose child agents from the existing builder. Pass explicit input, tool set, bounded budget and result to each child; preserve parent IDs. Implement router, stateful handoff and on-demand named instructions. Demonstrate an optional planning list and a caller-injected scoped in-memory workspace for context offload. Keep the child's transcript private to its run. All of these use the existing executor.
  - Acceptance and happy-path QA: Two children receive only their assigned inputs, return summaries, and have distinct child IDs under one parent. The next turn uses the selected specialist's prompt and tools; named instructions load on demand. Run `cargo test --locked -p ironweave --test delegation -- --exact specialist_handoff --nocapture`. Evidence `E/task-13/task-13-happy.txt`.
  - Failure-path QA: A child cannot read outside its assigned workspace or call an undelegated tool. Parent cancellation reaches both children; the parent result excludes their internal transcript. Run `cargo test --locked -p ironweave --test delegation -- --exact restricted_child --nocapture`. Evidence `E/task-13/task-13-failure.txt`.
  - Commit: Y | `feat(harness): delegate to two specialists, then hand off the next turn`

- [x] 14. Inspect a run and its cost without exposing payloads
  - Recommended task executor category: unspecified-high — Turns the scheduler event stream into independently inspectable traces.
  - Closes: GAP-5. Wave 4. Blocked by: 6. Blocks: 17, 18.
  - References: G § LangSmith Observability; A §§ Runs and streams, Operations and privacy; S § Diagnostics. Write paths: `crates/ironweave-observe`, `fixtures/telemetry`.
  - Deliverable: Map structured run/model/tool events into local trace records and an optional OTLP exporter. Correlate tenant, run, parent and call IDs; track time, status and provider-reported usage. Compute cost only when usage and a versioned matching price exist, recording units and price provenance. Default to an allowlist of fields and make payload capture a host option. Keep subscribers and export configuration out of core.
  - Acceptance and happy-path QA: Observe a model step and a failed child tool through a public collector. Verify parent linkage, latency and an exact fixture cost; verify absent usage/price yields unknown. An OTLP test receiver sees the same IDs. Run `cargo test --locked -p ironweave-observe --test trace_export -- --exact nested_trace --nocapture`. Evidence `E/task-14/task-14-happy.txt`.
  - Failure-path QA: Inject a stalled or unavailable exporter and a distinctive secret. The run still finishes, bounded lag is visible, exported errors/traces exclude the secret, and running with observation disabled returns the same result. Run `cargo test --locked -p ironweave-observe --test trace_export -- --exact failed_export --nocapture`. Evidence `E/task-14/task-14-failure.txt`.
  - Commit: Y | `feat(observe): inspect a run and its cost without exposing payloads`

- [ ] 15. Cache equivalent model requests without sharing private results
  - Recommended task executor category: unspecified-high — The cache key must encode effective request semantics and scope.
  - Closes: GAP-1, GAP-4. Wave 5. Blocked by: 5, 7. Blocks: 21.
  - References: L row 15; A §§ Model capabilities, Operations and privacy. Write paths: `crates/ironweave/src/cache.rs`, `crates/ironweave/tests/model_cache.rs`.
  - Deliverable: Provide opt-in caching around model invocation. Key by tenant/context scope, effective model and provider, content/roles, tool definitions, strategy, schema and output-affecting options. Reuse complete successful responses; preserve refusal/error distinctions and avoid caching partial streams. Expose hit/miss via an observer.
  - Acceptance and happy-path QA: Invoke an identical request twice against a counting loopback adapter and observe one request, the same typed response and an observable cache hit. Run `cargo test --locked -p ironweave --test model_cache -- --exact same_request --nocapture`. Evidence `E/task-15/task-15-happy.txt`.
  - Failure-path QA: Change the tenant, tool schema or model config independently and observe a miss. Cancel a partial stream and retry: the receiver sees a fresh model call. Run `cargo test --locked -p ironweave --test model_cache -- --exact changed_scope --nocapture`. Evidence `E/task-15/task-15-failure.txt`.
  - Commit: Y | `feat(cache): cache equivalent model requests without sharing private results`

- [x] 16. Recover queued work safely across two PostgreSQL workers
  - Recommended task executor category: deep-high — Worker fencing, checkpoints and effect identity share a transaction boundary.
  - Closes: GAP-2, GAP-6. Wave 6. Blocked by: 8, 10. Blocks: 18.
  - References: G §§ Persistence adapters, Tool executor and application; A §§ Checkpoints and effects, Decisions; SQLx drivers. Write paths: `crates/ironweave-postgres`, `compose.yaml`, `crates/ironweave-postgres/migrations`.
  - Deliverable: Implement PostgreSQL checkpoint/effect/store and run queue adapters using SQLx migrations. Persist tenant/run, owner epoch, lease expiry and expected checkpoint revision. Claim work transactionally; each state transition verifies epoch and revision in the transaction. Make submission, terminal state and effect receipts idempotent within their scopes. Provide a test-only Postgres service with a health check and isolated disposable schemas. Drive expiry by fixture-controlled database timestamps. Qualify memory and checkpoint behavior using the shared storage contract.
  - Acceptance and happy-path QA: Use independent connections and subprocess workers against real PostgreSQL. Kill holder A at a dispatch barrier; advance the lease, B claims and completes. Public run state and receiver ledger show one terminal transition and one keyed mutation. Run `cargo test --locked -p ironweave-postgres --test leased_runs -- --exact worker_takeover --nocapture`. Evidence `E/task-16/task-16-happy.txt`.
  - Failure-path QA: Release the paused A after B takes ownership. Stale checkpoint, approval and completion attempts are rejected. Concurrent starts with the same scoped request key return one run; an unkeyed unknown effect cannot be retried silently. Run `cargo test --locked -p ironweave-postgres --test leased_runs -- --exact stale_fence --nocapture`. Evidence `E/task-16/task-16-failure.txt`.
  - Commit: Y | `feat(workers): recover queued work safely across two PostgreSQL workers`

- [x] 17. Turn a failed support run into an offline regression experiment
  - Recommended task executor category: unspecified-high — Links observable traces, versioned examples and independent scores.
  - Closes: GAP-5. Wave 5. Blocked by: 14, 11. Blocks: 20, 21.
  - References: G § LangSmith Evaluation; A § Observability and evaluation. Write paths: `crates/ironweave-eval`, `fixtures/evals/order-support`.
  - Deliverable: Define versioned datasets, examples, programmatic evaluator and optional model-evaluator interfaces, experiment results and per-example comparison. Allow offline invocation of an ordinary target and online scoring of sampled completed runs without blocking execution. Capture target configuration, dataset revision and evaluator version; distinguish evaluator failures from low scores. Permit promoting a redacted failure to a new immutable dataset version.
  - Acceptance and happy-path QA: Against two versioned targets on the same pinned dataset, identify exactly the synthetic order example whose cited answer regressed. Sample a failing run, redact it, promote it, and rerun the expanded dataset. Run `cargo test --locked -p ironweave-eval --test experiment -- --exact regression_detected --nocapture`. Evidence `E/task-17/task-17-happy.txt`.
  - Failure-path QA: Missing references or a failing evaluator produce an explicit incomplete/error result. Updating a dataset cannot change historic experiment inputs or scores. No live judge is required. Run `cargo test --locked -p ironweave-eval --test experiment -- --exact evaluation_failure --nocapture`. Evidence `E/task-17/task-17-failure.txt`.
  - Commit: Y | `feat(eval): turn a failed support run into an offline regression experiment`

- [x] 18. Submit, reconnect to and authorize a durable remote run
  - Recommended task executor category: deep-high — A consistent tenant boundary spans queue, recovery and streaming.
  - Closes: GAP-2, GAP-3, GAP-5, GAP-6. Wave 7. Blocked by: 16, 14, 10, 13. Blocks: 19, 20.
  - References: G §§ Agent Server, Deployment; A §§ Runs and streams, Operations and privacy; S § Workspace. Write paths: `crates/ironweave-server`, `docs/protocol/v1.md`, `fixtures/server`.
  - Deliverable: Expose an Axum JSON/HTTP API under /v1 for threads, submit/get/cancel runs, events via SSE, interrupt decisions, thread memory, checkpoints and trace inspection. Use a host-provided bearer credential resolver with a static config-backed implementation for self-hosting; derive tenant from auth. Support tenant-scoped Idempotency-Key, immutable run/interrupt IDs, expected revision and run-local event cursors. Same key with conflicting body returns conflict. Persist committed events for reconnect; expired cursors return an explicit resync response and an authorized snapshot path. Host SQLx-backed workers separately from the HTTP request lifecycle; supply a self-hosted runbook and health/readiness endpoints.
  - Acceptance and happy-path QA: Drop the first submission reply after commit, retry, and see the same run ID. Disconnect the SSE client, restart the server, reconnect by cursor, see a pending approval once, and resume to the expected final state. Exercise expired-cursor resync. Run `cargo test --locked -p ironweave-server --test remote_runs -- --exact lost_reply_and_resume --nocapture`. Evidence `E/task-18/task-18-happy.txt`.
  - Failure-path QA: Tenant B uses A's known IDs for state/events/checkpoint/memory/trace/decision/cancel; none reveal protected values or alter A's run. Conflicting submission payload or stale decision fails. Owner cancellation reaches child work. Run `cargo test --locked -p ironweave-server --test remote_runs -- --exact cross_tenant_denied --nocapture`. Evidence `E/task-18/task-18-failure.txt`.
  - Commit: Y | `feat(server): submit, reconnect to and authorize a durable remote run`

- [ ] 19. Operate the same remote run from Rust and the CLI
  - Recommended task executor category: unspecified-high — Exercises two client surfaces over the published protocol.
  - Closes: GAP-6. Wave 8. Blocked by: 18. Blocks: 21.
  - References: G § Deployment, SDK, CLI and studio; A § Server, CLI, and Studio. Write paths: `crates/ironweave-client`, `crates/ironweave-cli`.
  - Deliverable: Ship a reusable Rust HTTP client and a binary named ironweave. Provide run submit, status, watch, cancel and approve/edit/reject, with machine-readable JSON mode, stable exit status and caller-supplied endpoint/token. Support cursor resume through the client. Exercise a real CLI process against the fixture service. Document invocation and how to inject credentials outside arguments.
  - Acceptance and happy-path QA: Submit via Rust, inspect and approve via CLI, then await completion from the original client. CLI stdout contains the same durable ID and terminal state as the SDK. Run `cargo test --locked -p ironweave-cli --test remote_cli -- --exact sdk_then_cli --nocapture`. Evidence `E/task-19/task-19-happy.txt`.
  - Failure-path QA: Invalid edit returns nonzero and leaves a pending approval available for correction. Reusing a resolved interrupt cannot trigger another write. Captured command output and errors exclude the credential. Run `cargo test --locked -p ironweave-cli --test remote_cli -- --exact invalid_decision --nocapture`. Evidence `E/task-19/task-19-failure.txt`.
  - Commit: Y | `feat(cli): operate the same remote run from Rust and the CLI`

- [x] 20. Inspect and review a durable run in Studio
  - Recommended task executor category: visual-engineering — Requires browser interaction and real state across reconnects.
  - Closes: GAP-5, GAP-6. Wave 8. Blocked by: 18, 17. Blocks: 21.
  - References: G § LangSmith Studio; A § Server, CLI, and Studio. Write paths: `studio`, `crates/ironweave-server/src/studio.rs`, `crates/ironweave-server/tests/studio_api.rs`.
  - Deliverable: Serve a same-origin browser client from the self-hosted server. Show graph, step history, event lag, trace detail, thread state, pending approvals, and experiment comparisons. Use browser-native HTML/ES modules and accessible controls, with a small read/run API for tenant-owned experiment and graph views. Make approve, edit, reject and reconnect accessible from the UI. Keep auth ephemeral in the fixture session and make remote state authoritative. Configure Playwright for the real service/DB fixture, including keyboard and narrow-viewport runs.
  - Acceptance and happy-path QA: Studio API returns the compiled graph, trace, pending edit and experiment comparison for A's run. In a real browser edit one argument, approve, reload and observe a single successful mutation and the same terminal ID. Run `cargo test --locked -p ironweave-server --test studio_api -- --exact inspect_pending --nocapture`. Evidence `E/task-20/task-20-happy.txt`.
  - Failure-path QA: A stale tab cannot replay approval. Reconnect an interrupted stream, display recovered state, and handle an unauthorized/expired session without exposing cached tenant data. Test server routes and real browser interactions. Run `cargo test --locked -p ironweave-server --test studio_api -- --exact stale_view --nocapture`. Evidence `E/task-20/task-20-failure.txt`.
  - In `stale_view`, first confirm tenant A can read its graph and experiment comparison. With a valid tenant B credential, request both known A IDs and independently generated nonexistent IDs from the same routes. Compare HTTP status and public error content for each pair, and assert that neither protected graph labels nor experiment results appear. Record the paired responses in `E/task-20/task-20-failure.txt`.
  - Browser QA: from `studio/` run `npm ci` and `npx playwright test tests/review.spec.ts --project=chromium --trace on`. Include the cross-surface browser fixture, keyboard approval and a 390px viewport; retain the report and screenshots under `E/task-20-browser/`.
  - Commit: Y | `feat(studio): inspect and review a durable run in Studio`

- [ ] 21. Qualify the full order-support workflow and publish the capability matrix
  - Recommended task executor category: unspecified-high — Reconciles every capability claim with executable cross-surface evidence.
  - Closes: GAP-1, GAP-2, GAP-3, GAP-4, GAP-5, GAP-6. Wave 9. Blocked by: 4, 7, 9, 11, 12, 13, 15, 17, 19, 20. Blocks: F1–F4.
  - References: L rows 1–16; A § Contracts; G § Proposed responsibilities; S § Workspace; T. Write paths: `docs/support-matrix.md`, `README.md`, `examples/order-support`, `qa/order-support`, `.github/workflows/ci.yml`.
  - Deliverable: Demonstrate the same synthetic support workflow embedded and remotely. Populate the 16-row support matrix per model, adapter and deployment, with outcome, date, source, exact reproducer and limits. Separate scripted/HTTP fixture coverage from a dated live run for a named provider/model. Include opt-in live smoke commands, record absent credentials as unverified, and document unsupported legacy/catalog coverage explicitly. Wire exact per-target checks, all-feature/minimal/MSRV builds, PostgreSQL and browser suites into CI; publish evidence from a clean run. Update the README with usable commands and honest supported scope.
  - Acceptance and happy-path QA: An SDK run looks up A-104, cites a policy, obtains approval, applies one change and emits a trace used in an experiment. Repeat remotely: SDK submits, Studio inspects the pending decision, CLI approves, and all three read the same run and end state. Run `cargo test --locked -p order-support --test qualified_flow -- --exact complete_order --nocapture`. Evidence `E/task-21/task-21-happy.txt`.
  - Failure-path QA: Crash at the post-write barrier and recover without a second mutation. Withhold credentials, attempt cross-tenant reads and change a tool schema; the matrix cannot claim live success, tenant data stays isolated and the cache misses. Run `cargo test --locked -p order-support --test qualified_flow -- --exact release_boundaries --nocapture`. Evidence `E/task-21/task-21-failure.txt`.
  - Cross-surface QA: from the root run `python3 qa/order-support/run.py --scenario cross-client --evidence E/task-21-cross-client`. The harness starts real server and CLI processes, drives a real browser, and checks the independent receiver. A DOM assertion must identify the pending order before the CLI approves it.
  - Commit: Y | `feat(qualification): qualify the full order-support workflow and publish the capability matrix`

## Final verification wave
> Runs in parallel after ALL todos. ALL must APPROVE. Surface results and wait for the user's explicit okay before declaring complete.
- [ ] F1. Plan compliance audit
  - Independently map all 21 tickets to their commits, expected outputs, red/green evidence, both named integration tests and the 16-row support table. Read the underlying outputs. Check actual test counts and source dates; an absent case or unsupported claim fails. Record the commit and verdict in `E/F1-compliance.md`.
- [ ] F2. Code quality review
  - Review all workspace dependency directions and public privacy, ordering and failure contracts. Run the formatter, Clippy and tests from S on stable and the declared minimum where applicable, default/all features, plus `cargo test --locked -p PACKAGE --no-default-features` and each advertised optional feature separately. Replace PACKAGE by each real member identified with `cargo metadata --locked --no-deps --format-version 1`. Verify downstream examples and old-format migration fixtures. Retain commands and counts in `E/F2-quality.txt`.
- [ ] F3. Real manual QA
  - The verifier operates the normal surfaces itself. Run `cargo run --locked -p order-support -- --scripted` from the root. Start the disposable database and run `python3 qa/order-support/run.py --scenario cross-client --evidence E/F3-cross-client`. Inspect Studio with keyboard and narrow viewport, reconnect it, verify the CLI decision and the SDK result. Re-run the task 8 and 16 failure cases on fresh databases and compare their independent receiver ledgers. Save terminal output, screenshots and ledger excerpts in `E/F3-cross-client/`.
- [ ] F4. Ideal-state fidelity
  - Verify each of the six success rows below through an installed/downstream SDK consumer or deployed service interface. Compare before/after user-visible outcomes, including explicit cost unknowns, one-shot approvals and tenant isolation. Check the LangChain support matrix for all 16 classifications. Record any failed row with the exact reproducer and reopen the delivering ticket. Save `E/F4-fidelity.md`.

## Commit strategy

Run from the existing Ironweave checkout on `master`. Use a single integrator for Git changes and one behavior-sized commit per green ticket with its tests. Review and stage only that slice's intended files. Before a direct push, refresh `origin/master` and integrate any newer history while preserving local changes. Push verified commits with a normal fast-forward update to `origin/master`. Never create worktrees, force a push, or open a PR. The user's in-place workflow takes precedence over execution-tool defaults.

Use the local Markdown tracker under `.scratch/ironweave-platform/`. Keep `spec.md` focused on user stories, public-interface choices, observable outcomes and limits. Create one `issues/NN-<slug>.md` per numbered todo in dependency order from the approved plan; include `Blocked by:`, `Status: ready-for-agent` and behavior-based acceptance. Keep paths, executor hints and command details here, and reference the matching plan ID in the ticket. Add verification/commit references to ticket comments after delivery.

## Success criteria
> One row per IS row. The plan is complete only when every IS row has a delivering todo and a proving QA scenario; F4 checks the delivered behavior against these rows 1:1, and a shortfall becomes new `- [ ] N.` rows, never a note.
| IS | Delivering todo(s) | Proving QA scenario | Evidence |
| --- | --- | --- | --- |
| IS-1 | 1, 2, 4–7, 15, 21 | Downstream invocation, bounded batch, two wire protocols, independently validated results and cache isolation | `E/task-1/task-1-happy.txt`, `E/task-5/task-5-failure.txt`, `E/task-7/task-7-happy.txt`, `E/task-15/task-15-failure.txt` |
| IS-2 | 3, 6, 8, 16, 21 | Reverse branch order, correlate tool deltas, kill or cancel after the receiver commits, reconcile without a second mutation, reject a stale worker | `E/task-3/task-3-happy.txt`, `E/task-6/task-6-happy.txt`, `E/task-8/task-8-failure.txt`, `E/task-16/task-16-failure.txt` |
| IS-3 | 10, 11, 18 | Reopen conversation, see only scoped preferences, cite the correct policy through two retrieval paths | `E/task-10/task-10-happy.txt`, `E/task-10/task-10-failure.txt`, `E/task-11/task-11-happy.txt` |
| IS-4 | 6–9, 12, 13, 15, 21 | Denied dispatch yields zero calls, MCP elicitation resumes correctly, specialist handoff narrows context | `E/task-9/task-9-failure.txt`, `E/task-12/task-12-happy.txt`, `E/task-13/task-13-happy.txt`, `E/F1-compliance.md` |
| IS-5 | 14, 17, 20 | Inspect linked spans and known or unknown cost, promote a redacted failure and reproduce the regression | `E/task-14/task-14-happy.txt`, `E/task-14/task-14-failure.txt`, `E/task-17/task-17-happy.txt`, `E/task-20-browser/` |
| IS-6 | 16, 18–21 | Lose a submit reply, reconnect by cursor, inspect in Studio and decide in CLI, verify tenant isolation including graph and experiment reads | `E/task-18/task-18-happy.txt`, `E/task-18/task-18-failure.txt`, `E/task-20/task-20-failure.txt`, `E/task-21-cross-client/`, `E/F3-cross-client/` |

**Framework qualification crosswalk.** The row IDs follow L in source order. Task 21 records observed results per capability, provider/model, and deployment. Use fixture-verified, live-verified (dated), unsupported, or outside baseline as appropriate. Group membership alone confers no support.

| L row | Capability | Delivering tasks | Distinguishing evidence |
| --- | --- | --- | --- |
| 1 | Model invocation | 1, 2, 4, 5 | Two adapters, bounded batch, unsupported modality |
| 2 | Messages and model outcomes | 1, 2, 5, 7 | Ordered blocks, correlated calls, usage and typed refusal |
| 3 | Prompts and composition | 3, 4 | Role-preserving history, missing binding, parallel parse |
| 4 | Structured output | 7 | Native and tool-based strategy converge on validated value |
| 5 | Decisions | 9 | Typed classifier routes a model and denies a tool |
| 6 | Agent loop and tools | 6 | Reversed completion, private context, zero invalid handler calls |
| 7 | Middleware and context | 9 | Hook ordering, request-local overrides, scoped tools |
| 8 | Streaming | 2, 3, 5, 6 | Interleaved deltas, complete-call dispatch, terminal results |
| 9 | Memory | 8, 10, 16 | Thread recovery and separately namespaced user facts |
| 10 | Human review and external execution | 8, 18–20 | Validated edits, rejection, human answer and headless result |
| 11 | MCP and provider-hosted tools | 2, 5, 12 | Negotiated MCP transports and zero local calls for hosted tools |
| 12 | Multi-agent patterns | 13 | Child isolation, handoff, router, on-demand instructions |
| 13 | Ingestion and retrieval | 11 | Expected source ID and swappable search service |
| 14 | Retrieval-augmented generation | 11, 21 | Fixed, agent-selected and hybrid retrieval; empty-evidence behavior |
| 15 | Integration tests and instrumentation | 2, 5, 14, 15, 17, 21 | Fixture/live distinction, model-cache invalidation, observer independence |
| 16 | Classic packages and provider coverage | 21 | Legacy/catalog limits stated explicitly; per-model evidence for every support claim |

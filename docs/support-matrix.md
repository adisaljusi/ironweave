# Ironweave support matrix

Qualification date **2026-11-28**. The comparison baseline is Python LangChain 1.5.2, released 2026-11-18 and consulted 2026-11-27. Row numbers follow the source guides in the baseline. “Fixture-verified” means the listed behavior ran against synthetic inputs. Database, subprocess and Chromium checks use real local components. “Live-verified” requires a dated request to a named provider and model. [Capability definitions and upstream sources](architecture/langchain-capabilities.md) · [Qualification evidence](../.omo/evidence/ironweave-platform/task-21/)

## Model and protocol coverage

For the upstream comparison, outstanding live checks and recommended implementation order, see the [LangChain, LangGraph and LangSmith gap analysis](architecture/ecosystem-gap-analysis.md).

Hosts select a model ID, credentials and capabilities when constructing an adapter. An unsupported input or option fails before inference. A provider’s catalog, advertised features or model name alone cannot establish a capability.

| Adapter and model | Protocol and verification | Inputs exercised | Outputs exercised and limits |
| --- | --- | --- | --- |
| OpenAI Responses, requested `gpt-4.1`, returned `gpt-4.1-2025-04-14` in the fixture | Fixture-verified, loopback `POST /v1/responses`, JSON and SSE. Live **unverified**. | Ordered conversation, text, inline image, function declarations and results, native JSON schema, hosted tool declaration, output budget. | Ordered text, refusal, two calls with interleaved arguments, hosted search, opaque reasoning item, usage and native metadata. An incomplete stream has a terminal error. [Wire fixtures and sources, 2026-11-27](../fixtures/providers/openai/README.md) |
| Anthropic Messages, requested `claude-sonnet-4-5` | Fixture-verified, loopback `POST /v1/messages`, `anthropic-version: 2023-06-01`, JSON and SSE. Live **unverified**. | Text, base64 image, tool declarations and correlated results, hosted search, native `output_config.format.schema`. | Block-indexed text/tool deltas, refusal, native fields, server tool use/results and cumulative usage. Truncated or malformed blocks fail. [Wire fixtures and sources, 2026-11-27](../fixtures/providers/anthropic/README.md) |
| Scripted adapters (`fixture-status`, `orders`, `policy-fixture`, `scripted-order-policy` and task-local fixtures) | Fixture-verified, in-process Rust calls. The order-support server also uses the scripted workload. | Case-specific messages and declared capabilities. The text-only configuration rejects an image with zero calls. | Deterministic status, tool proposals, structured data, policy quotations and injected failures. These examples measure orchestration behavior. [Test kit](../crates/ironweave-testkit/src/lib.rs) · [Order support](../examples/order-support/src/) |
| MCP peer `warehouse` version `7` (fixture) | Fixture-verified MCP **2025-06-18** with advertised tools, over child-process stdio and Streamable HTTP POST (JSON or response-scoped SSE). | Discovered object input schema, explicitly registered tool, scoped grant. One flat elicitation form with string, boolean, integer or number fields per call. | Validates declared structured output. Form response needs its original live session and call ID. Discovery and calls use separate sessions and check the peer identity/capabilities. Other protocol revisions, nested forms and reconnecting a form after restart are unsupported. [Protocol implementation and fixture](../crates/ironweave-mcp/tests/mcp_flow.rs) |

Audio/video input, generated images and live hosted-tool execution have no qualification here. Protocol tests use a dummy credential and deterministic frames. Their results do not predict whether a particular deployed model will accept a schema or produce a correct answer.

### Opt-in live text check

**Live status on 2026-11-28: unverified for both providers.** CI requires no model keys. To send a billable request, supply the relevant key in the process environment, set `MODEL_ID` to an accessible deployment, then run the corresponding command. Each command sends text to the adapter’s fixed HTTPS endpoint and checks the response for A-104.

```sh
# OPENAI_API_KEY and MODEL_ID must be set
cargo run --locked -p order-support -- --live openai --model "$MODEL_ID"

# ANTHROPIC_API_KEY and MODEL_ID must be set
cargo run --locked -p order-support -- --live anthropic --model "$MODEL_ID"
```

When recording live results, retain the date, adapter, requested and returned model IDs and observed behavior. A successful text check qualifies only that text request. [Live check implementation](../examples/order-support/src/live.rs)

## Framework capabilities

Each **Check** number runs two exact Rust scenarios from the workspace root with `bash qa/ci/named-cases.sh N`. The [runner](../qa/ci/named-cases.sh) names the package, integration target, happy case and failure case in numeric task order. Each individual invocation records its command and test count. The [named-case logs](../.omo/evidence/ironweave-platform/task-21/ci/named/) use the same task numbers. Rows 1–15 are fixture-verified only on the surfaces shown.

| Row | Capability | Adapter, model or deployment exercised | Observed behavior and limit | Check |
| --- | --- | --- | --- | --- |
| 1 | Model invocation | Embedded scripted model, Responses, Messages | Direct invocation without a graph, buffered and streamed wire calls, capability rejection, ordered batch of three with concurrency two. Batching is an SDK operation. | 1, 2, 4, 5 |
| 2 | Messages and outcomes | Both wire adapters and scripted `orders` | Ordered roles and blocks, ID-correlated tool results, optional usage and native metadata. Refusals remain distinct from malformed responses, rate limits and transport errors. | 1, 2, 5, 7 |
| 3 | Prompts and composition | Embedded prompt workflow and graph executor | Role-preserving history insertion, ordered batch and independent parses, bounded fan-out, deterministic join. A bad binding fails before inference and per-input parse failures retain their input. | 3, 4 |
| 4 | Structured output | Scripted `orders` with native-schema and tool strategies; wire request encoding on both adapters | Both strategies return the same locally validated Rust value. Invalid tool output receives bounded corrective feedback, refusal is explicit, and required native validation fails on an unsupported model. | 2, 5, 7 |
| 5 | Decisions | Embedded host classifier with scripted routes A and B | Binary, category, ordinal and bounding-box validation; classifier selects B or denies a proposed tool. The host supplies the classifier. | 9 |
| 6 | Agent loop and tools | Embedded scripted `orders`, graph-backed agent | Two completed calls dispatched and returned by ID despite reversed completion. Incomplete arguments, invalid, fabricated and unauthorized tools invoke zero handlers. Model-call budgets stop loops. | 3, 6 |
| 7 | Middleware and context | Embedded scripted model and tool middleware | Ordered wrappers, run-local tool narrowing, bounded history summarization and retry/fallback. Retry applies to transport, rate limiting and HTTP 408/429/500/502/503/504, within the model budget. | 9 |
| 8 | Streaming | Responses and Messages SSE, runtime events, server v1 SSE | Correlated deltas and terminal results; local dispatch waits for completion. A lagging graph observer can recover its snapshot. A remote watcher resumes at a cursor or reloads the snapshot after expiry. | 2, 3, 5, 6, 18 |
| 9 | Memory | In-memory executor, SQLite single-host and PostgreSQL leased workers | Versioned thread history/checkpoint; named tenant/subject facts cross threads. Stale writers lose and other tenants/subjects cannot access the preference. | 8, 10, 16 |
| 10 | Human review and external execution | SQLite embedded and self-hosted PostgreSQL API, CLI and Studio | Approve, validate an edit, reject, and return an answer/headless result under its call ID in embedded runs. The bundled remote order workload accepts approve/edit/reject. Consumed, stale or foreign reviews cannot authorize a write. | 8, 18, 19, 20, 21 |
| 11 | MCP and provider-hosted tools | MCP stdio/HTTP plus Responses/Messages wire fixtures | Discover, register, call, present a validated form and resume on the original call ID. Provider-operated records remain inspectable with zero local/MCP dispatches. Session limits appear above. | 2, 5, 12 |
| 12 | Multi-agent patterns | Embedded scripted specialists and explicit graph | Isolated child inputs, tools and workspaces; parent/child IDs, summary-only return, cancellation, handoff, routing and on-demand named instructions. | 13 |
| 13 | Ingestion and retrieval | Embedded MemoryIndex and external search fixture | UTF-8 documents split into chunks; deterministic sparse term similarity, optional reranking, metadata and source/chunk IDs. A replacement retriever returns the same shape. A persistent vector database or hosted embedding model requires a new adapter. | 11 |
| 14 | Retrieval-augmented generation | Fixed workflow, scripted agent and hybrid rewrite/validation; bundled support workflow | Fixed retrieval queries once; the agent may skip or cite. Hybrid validation rejects irrelevant evidence. Empty evidence yields no supported answer. The delivery-note policy is identified by `delivery / bytes-40-95`. | 11, 21 |
| 15 | Integration tests and instrumentation | Wire fixtures, scoped in-memory model cache, local observer, OTLP/HTTP JSON loopback and offline experiment archive | Repeated requests reuse a complete result. Changed tool schema, model, tenant or incomplete stream requires a fresh call. Linked, redacted spans preserve unknown usage/cost; failed export leaves the run usable. A pinned dataset identifies a regression; missing references remain incomplete. | 2, 5, 14, 15, 17, 21 |
| 16 | Classic packages and provider coverage | Outside baseline across embedded and self-hosted deployments | Python imports, LCEL parsing, legacy chain classes, classic indexing/Hub APIs and full integration catalogs are outside scope. Additional providers, retrievers and models are unverified until individually qualified. | [Baseline boundaries](architecture/langchain-capabilities.md#retrieval-integrations-and-compatibility) |

## Storage and deployment

| Surface | Qualification and boundary | Reproduce from the workspace root |
| --- | --- | --- |
| Memory and SQLite | In-memory graph state is process-local. SQLite persists revisions, review decisions, scoped memory and effect records. A killed process can recover a keyed receiver write. An uncertain unkeyed effect remains in reconciliation across restarts. The migration test reads the checked-in older checkpoint format. | `bash qa/ci/named-cases.sh 8`, `bash qa/ci/named-cases.sh 10`, `cargo test --locked -p ironweave-sqlite --test migration` |
| PostgreSQL | Disposable PostgreSQL 16, independent worker processes/connections, atomic starts, leases and fences. A stale holder cannot commit; a successor reconciles keyed effects with the receiver. Database idempotency alone cannot deduplicate an arbitrary recipient. | Start the database below, then `bash qa/ci/named-cases.sh 16`. |
| Self-hosted API, Rust client, CLI and Studio | HTTP v1 + SSE, tenant token, keyed submission, cursor replay or snapshot, graph, trace and revision-bound decisions. Chromium covers keyboard editing, reload, stale review, reconnect and expired credentials. The separate SDK/Studio/CLI run checks one independent receiver mutation. The reference receiver is a local volume shared by workers. | Checks 18–21; [cross-client commands](../README.md#review-a-run-on-a-self-hosted-server), [service configuration](protocol/v1.md), [operator guide](protocol/remote-client.md) |
| Trace export and evaluations | OTLP/HTTP JSON spans to a loopback collector with IDs and outcomes. Usage or price can be absent; the local price fixture yields 7,500 nano-USD. Production collectors and the optional model judge need live qualification. Hosting and scheduling evaluators as a service requires implementation. | `cargo test --locked -p ironweave-observe --features otlp --test otlp_receiver`, checks 14 and 17. [Price and protocol source](../fixtures/telemetry/README.md) |

### Reproduce the Rust gate

Run from the checkout with Rust, Bash, jq, Python 3 and Docker Compose. All model traffic for these suites is local. The full named-case gate rejects zero matches and skipped cases.

```sh
docker compose up -d --wait postgres
export IRONWEAVE_TEST_POSTGRES_URL=postgres://ironweave:ironweave@127.0.0.1:55432/ironweave_test
bash qa/ci/named-cases.sh
bash qa/ci/member-features.sh
docker compose --profile test down
```

CI runs formatting, Clippy with warnings denied, default/all-feature builds and tests, warning-free rustdoc, and package-isolated minimal and individual feature tests on stable and Rust 1.85.0. A separate job runs Chromium against the self-hosted service and captures the browser report, screenshots and cross-client result. [CI workflow](../.github/workflows/ci.yml)

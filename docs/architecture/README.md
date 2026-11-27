# Ironweave architecture proposal

**Status:** Draft for review, 27 November 2026. Ironweave is at the design stage. The component names below describe ownership and dependency direction. Public Rust signatures, crate publication, and release scope are still open.

## What we want developers to be able to do

A Rust application should be able to call a model directly, add a typed tool and an agent loop, or take control of each step with a graph. A developer moving between those levels should keep their message types, provider adapters, cancellation rules, and traces. The same agent definition should run inside an application and, eventually, behind a service.

The comparison target is the documented behavior of the current **Python LangChain** ecosystem. A capability counts as supported when an application can demonstrate it through an Ironweave public interface. Separate checks establish support for each provider, storage adapter, and deployment mode that claims it. Python import paths and the number of available integrations are poor measures of what a Rust developer can actually build.

| Design input | What to review |
| --- | --- |
| [LangChain capability baseline](langchain-capabilities.md) | Current framework features, Rust equivalents, and observable examples of parity. |
| [Graph execution and platform scope](graph-and-platform.md) | Upstream orchestration, Deep Agents, tracing, evaluation, deployment, and Studio capabilities. |
| [Rust standards and library choices](rust-standards.md) | Dependency choices, public interface conventions, failure handling, compatibility, and verification. |

## One execution engine, two ways to author a run

**Recommendation:** Build a small stateful graph executor. The agent builder compiles a model–tool loop into its execution plan. A workflow author can supply a graph directly. A direct model call bypasses the executor entirely. LangChain itself exposes a high-level agent built on LangGraph. The reason to share an engine in Ironweave is that fixing cancellation, checkpointing, or event ordering once should fix it for both authoring styles. The cost is having to define step and state semantics early. [LangChain overview](https://docs.langchain.com/oss/python/langchain/overview)

```mermaid
flowchart TD
    App["Embedding Rust application"] --> Agent["Agent builder and middleware"]
    App --> Graph["Graph builder and executor"]
    App --> Model["Model interface"]
    Agent --> Graph
    Agent --> Model
    Agent --> Tool["Typed tools"]
    Graph --> Checkpoint["Checkpoint interface"]
    Tool --> Retrieval["Optional retrieval tools"]
    Server["Optional Agent Server"] --> Agent
    Server --> Graph
    Studio["Studio or remote client"] --> Server
    Graph -. run events .-> Observers["Tracing and evaluation"]
```

Arrows above show a caller or data flow. For Rust dependencies, the module that consumes an adapter owns its interface. The adapter depends inward. The host constructs concrete adapters and passes them in.

## Component ownership

| Module | Owns | Dependency rule |
| --- | --- | --- |
| Core types and models | Messages, content blocks, model requests, usage, capability descriptions, prompts, typed structured responses, and decision results. A standalone caller can invoke or stream a model. | Keep provider SDK types, HTTP clients, credential lookup, and database handles out of public data types. |
| Providers and tools | Provider adapters translate model requests, stream deltas, and failures. A tool exposes a name, input schema, validated call, and associated result. MCP is one way to supply tools. | Keep model selection and tool execution separate. Run a Rust tool directly or expose it to an agent through a registry. |
| Graph runtime | Typed application state, nodes, edges, conditional routing, fan-out and join, execution limits, cancellation, interrupts, and checkpoint coordination. | May run a workflow with zero models or tools. A compiled plan references explicit node and schema identities so durable state can be checked on resume. |
| Agent and middleware | The model–tool loop, tool availability per turn, context assembly, model selection, approval policy, and multi-agent composition. | Build graph nodes from the model and tool interfaces. Middleware can wrap these operations. The runtime owns execution and commit order. |
| Memory and retrieval | A namespaced store holds facts across threads. Retrieval accepts a query and returns ranked documents with source metadata. Loaders, splitters, embeddings, indexes, and rerankers can compose behind it. | Keep thread recovery in the graph checkpoint interface. A retriever can be an ordinary function, a graph node, or an agent tool. |
| Observability and evaluation | Translate run events into traces with model usage, timing, and errors. Evaluation runs versioned examples against a target and records evaluator scores and experiment metadata. | Observers consume events. Evaluators invoke the same public interface as a user. The SDK must run with both switched off. |
| Server, CLI, and Studio | Server authenticates callers, owns run submission, scheduling, and stream delivery. CLI and Studio inspect or operate runs over its versioned protocol. | Keep tenancy, worker leases, and network transport in the service. The server calls the same executor as the embedding host. |

**Proposed Cargo layout.** Start with one workspace. Use `ironweave-core` for model and tool contracts, `ironweave-runtime` for graph execution, and `ironweave` as the user-facing crate with the agent builder. Keep the first network provider in its own adapter crate so offline consumers can exclude its transport dependencies. Keep middleware as modules until it needs independent dependencies or a release cycle. Apply the same test before splitting retrieval, checkpoint drivers, or exporters.

## Contracts to settle before public APIs

| Contract | Proposed behavior |
| --- | --- |
| Model capabilities | An adapter declares support for tool calling, streaming, structured output, and content kinds per model. A caller can require a capability or opt into a documented fallback. A typed response is returned only after validation. Keep refusals, invalid responses, and transport failures distinguishable. |
| Typed and dynamic tools | A Rust author defines typed arguments once. Registration derives or accepts a matching schema and erases the concrete type for dynamic dispatch. Arguments from providers or MCP cross validation before the handler runs. The host supplies identity, credentials, and allowed tools separately from model-supplied arguments. |
| State and parallel work | Each step reads a committed state snapshot and returns an update. A join combines updates with declared reducers in a stable order. Concurrent writes to a field without a merge rule fail explicitly before commit. Limit branch concurrency and define step, time, and model-call budgets per run. |
| Runs and streams | A thread groups related runs. A run is one invocation and carries an ID plus parent IDs for nested work. Model deltas, completed tool calls, committed state updates, interrupts, and terminal outcomes are distinct events. Assemble tool arguments by call ID and require completion before dispatch. The host owns cancellation. A slow observer needs bounded buffering and an explicit lag signal. |
| Checkpoints and effects | Store the graph revision, state schema version, next work, pending interrupts, and completed effect results. Advance a thread checkpoint using its expected revision. A durable step records a stable effect ID before an external write. A crash after the remote write can leave an unknown result. Retry with the same ID if the receiver supports deduplication, otherwise pause for reconciliation. |
| Approval and recovery | Bind approval to an interrupt ID, tool, validated arguments, and checkpoint revision. Validate edited arguments again. A stale or duplicate response cannot dispatch a second call. Resume only with a compatible graph and state schema or an explicit migration. |
| Operations and privacy | Separate diagnostic traces from recovery data. Default trace exports to identifiers, timings, outcomes, and reported usage. Capturing payloads needs a host policy. At the server boundary, authorize thread, checkpoint, memory, and trace access under the same tenant identity. |

For example, a model might stream two lookup calls with interleaved argument fragments, then request a write that requires approval. Both lookup results must correlate to their original calls. After approval and a process restart, the runtime must identify the exact pending write and its last known outcome. This one scenario exercises the model adapter, tool registry, scheduler, checkpointer, and observer through their public interfaces.

## Decisions for the first planning discussion

An **embedded SDK** means the developer adds Ironweave as a Cargo dependency and calls an agent inside their existing Rust process. A **self-hosted service** means the team runs Ironweave as a separate server and applications submit work over the network. For example, a support application could call an order-lookup agent directly, or submit the same lookup to a server and reconnect later for its result. That second case gives the server responsibility for durable run IDs, recovery, and caller access.

| Decision | Proposed starting position | What would change it |
| --- | --- | --- |
| First consumer | An SDK embedded in a Rust application with an OS and `std`. Keep a self-hosted service in the architecture. | A first customer who needs shared durable runs across workers moves leases, authorization, and a database adapter into the first acceptance suite. Firmware or `no_std` would require a separate runtime design. |
| Provider coverage | Use a scripted adapter for deterministic tests and choose a real provider from the first application's model, modality, and deployment needs. Before stabilizing the model interface, exercise it with a second provider that differs in tool or stream semantics. | A local-only or specific cloud deployment can set the first provider and transport. |
| Durability | Keep checkpoint and effect identities in the design. Use in-memory execution for fast conformance tests, then require process-restart tests for any adapter advertised as durable. | If the first release promises multi-worker failover, transactional ownership and lease recovery become release criteria. |
| Breadth of parity | Use the LangChain capability map as the framework target. Qualify supported behavior feature by feature. Track platform capabilities and legacy compatibility separately. | A specific existing application can make a classic chain, provider feature, or LangSmith workflow a first-release requirement. |

The next planning input is one reference application and its deployment environment. It will tell us which rows need release guarantees first, which adapters must exist, and what must survive a crash. These design choices remain proposals until reviewed.

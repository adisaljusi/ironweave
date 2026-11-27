# Ironweave platform

Status: ready-for-agent

## Problem statement

A Rust application developer needs to look up order A-104, cite the applicable delivery policy and obtain approval before changing the delivery note. The hard case comes after approval. If the order service accepts the change and the worker crashes before recording its reply, the operator needs to determine what happened without applying the change twice.

## Solution

Deliver the same order-support workflow first as an embedded Rust application and then as a self-hosted service. A developer can start with a standalone model call, use an agent to choose tools, or author the graph directly. An operator can follow a run across clients, review the proposed change and inspect the receiver’s result. The following stories define planned behavior. The support matrix will identify what has been verified for each adapter, model and deployment.

## User stories

1. As an application developer, I want to ask a scripted model for A-104’s status through the public SDK so that I can run my first example offline.
2. As an adapter author, I want to exercise OpenAI Responses and Anthropic Messages against the same public model contracts so that switching providers preserves ordered content, refusals, usage and tool call identity.
3. As a workflow author, I want to fan out from a committed state and merge results in a defined order so that scheduling differences leave my route and final state predictable.
4. As an application developer, I want to render ordered conversation history, batch prompts and parse per-input results so that one malformed response can be handled independently.
5. As an agent author, I want only completed, validated and authorized tool calls to reach handlers so that two interleaved lookups return the correct results to the model.
6. As a caller, I want a typed order record using either native structured output or an explicitly selected tool strategy so that I can distinguish refusal, validation failure and exhausted attempts.
7. As a reviewer, I want to approve, edit or reject the proposed delivery note against the order revision I saw so that a changed order comes back for fresh review.
8. As an operator, I want recovery to reuse a receiver’s operation key or surface an uncertain effect for reconciliation so that restarting or cancelling a run cannot silently repeat the write.
9. As an agent author, I want per-run policies for model routing, context, budgets and tool permissions so that a decision on one run leaves the next run’s defaults intact.
10. As a customer, I want a new thread to share preferences I have saved and start with its own history so that continuing a prior conversation is a deliberate choice.
11. As a support agent, I want a policy citation from either a fixed workflow or an agent tool so that I can check the source and recognize an unsupported answer.
12. As an application developer, I want to discover MCP tools and answer requests for input so that the original model call receives the result.
13. As an agent author, I want to delegate to scoped specialists and hand off the next turn so that each specialist gets only its assigned context and tools.
14. As an operator, I want linked model and tool timings, failures and costs so that I can inspect a run while keeping customer payloads private and recognizing unknown costs.
15. As a model caller, I want equivalent requests to reuse a completed result within my scope so that a change to the tenant, tool schema or model configuration causes fresh inference.
16. As a service operator, I want a second worker to finish an abandoned run so that a stale worker cannot overwrite its checkpoint or repeat an accepted change.
17. As an evaluator, I want to promote a redacted failure into a versioned dataset and compare targets so that I can reproduce the particular answer that regressed.
18. As a remote caller, I want retryable submissions and resumable event streams so that a lost reply or a disconnected client still leads me to the same run.
19. As a reviewer, I want to inspect a pending edit in Studio and decide it from the CLI so that the submitting Rust client sees the same terminal state and one receiver mutation.
20. As a developer choosing an integration, I want a reproducible support matrix so that I can distinguish offline fixture results from live verification of a named provider and model.

## Implementation decisions

- The embedding application owns its asynchronous runtime. Direct model calls stand alone. Agents and explicit workflows share a graph executor. [Decision](../../docs/adr/0001-shared-graph-executor.md)
- Checkpoints identify the graph and state schema and preserve pending work and completed results. Keep conversation history scoped to its thread and share facts only through explicitly selected memory namespaces.
- Offer in-memory conformance, SQLite recovery on one host, and PostgreSQL coordination across workers. Record effect intent before dispatch and check ownership and revision before accepting a transition.
- The service derives tenant identity from authentication. Run IDs, one-shot interrupts and run-local event cursors let authorized SDK, CLI and Studio clients operate on the same state.
- Trace capture defaults to operational metadata. A cost estimate needs reported usage and a matching versioned price. Evaluation records target, dataset and evaluator versions.

## Testing decisions

Exercise each story through the interface its user operates. A downstream Rust package invokes the SDK, provider fixtures observe requests over loopback, and an independent order receiver records accepted mutations. Process-restart tests reopen durable storage at known dispatch boundaries. Remote tests use authenticated HTTP, real client processes and a browser. Observations include the receiver’s ledger and the public error or final state. Each ticket points to its named success and failure scenarios in the reviewed plan. [Implementation plan](../../.omo/plans/ironweave-platform.md#todos)

## Out of scope

Hosted infrastructure, automatic paid model calls, public package releases, firmware targets, Python import compatibility and wholesale legacy chain or integration catalogs are outside this delivery. Document fixture and live coverage separately. [Capability baseline](../../docs/architecture/langchain-capabilities.md)

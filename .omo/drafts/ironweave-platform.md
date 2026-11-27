---
slug: ironweave-platform
status: native-review-approved
intent: clear
review_required: true
review_scope: native-and-local
pending-action: await an explicit request to start implementation
approach: SDK-first Rust platform with one graph executor, delivered in runnable vertical slices across the full capability map
---

# Draft: ironweave-platform

## Affected user and ideal state
<!-- Who this output touches (a customer, another programmer, a program or agent consuming it - often more than one) and how each uses it today and will use it after. -->
<!-- IS-n | property of the ideal state: nothing snags, feels odd, regresses, or degrades for them | reason -->
<!-- GAP-n | difference between IS-n and today | reason | closed by todo(s) -->

| ID | Who and observable outcome | Gap today |
| --- | --- | --- |
| IS-1 / GAP-1 | A Rust developer can add the SDK, invoke a model directly, register a typed tool and consume validated, streamed output. An adapter author can qualify supported behavior with the same public tests. | Only prose contracts exist. There is no Cargo workspace, adapter, runnable example or working quality gate. |
| IS-2 / GAP-2 | A workflow author and an agent author share state transitions, event ordering, limits, approvals and cancellation. Both can recover a run without unknowingly repeating a write. | Graph, checkpoint and effect semantics have been proposed but have no executable behavior or restart evidence. |
| IS-3 / GAP-3 | An application can retrieve cited evidence and remember preferences across conversations while keeping each thread's execution state independent. | No ingestion, retrieval, store or thread-isolation implementation exists. |
| IS-4 / GAP-4 | An agent developer can adapt prompts, models, tools and middleware, use multi-agent patterns, and identify which current LangChain behaviors each adapter supports. | Sixteen capability rows have examples, but no conformance suite, implemented integrations or support matrix. |
| IS-5 / GAP-5 | An operator can trace a run and turn a failing example into a repeatable evaluation. Optional telemetry leaves embedded execution functional. | No event consumer, evaluator, dataset or experiment surface exists. |
| IS-6 / GAP-6 | A team can submit, inspect, approve and recover the same run via server, CLI and Studio under tenant isolation. | No remote protocol, worker, persistent coordination, CLI or Studio exists. |

## Components (topology ledger)
<!-- Lock the SHAPE before depth. One row per top-level component that can succeed or fail independently. -->
<!-- id | outcome (one line) | status: active|deferred | evidence path -->

| ID | Outcome | Status | Planning reference |
| --- | --- | --- | --- |
| C1 | Usable Rust SDK, provider and typed-tool contracts | Active | docs/architecture/rust-standards.md |
| C2 | Agent and graph execution with shared recovery semantics | Active | docs/architecture/README.md |
| C3 | Memory and source-attributed retrieval | Active | docs/architecture/langchain-capabilities.md |
| C4 | Middleware, integrations, decisions and multi-agent composition | Active | docs/architecture/langchain-capabilities.md |
| C5 | Tracing and evaluation | Active | docs/architecture/graph-and-platform.md |
| C6 | Self-hosted service, CLI and Studio | Active, sequenced after embedded use | docs/architecture/graph-and-platform.md |

## Open assumptions (announced defaults)
<!-- Record any default you adopt instead of asking, so the user can veto it at the gate. -->
<!-- assumption | adopted default | rationale | reversible? -->

- Audience and distribution: Rust developers on an OS with `std`, using a Cargo dependency first. Later, teams operate the same engine behind a self-hosted service. Hosted SaaS, registry publication, and firmware support carry separate release decisions.
- Reference application for approval: an order-support assistant retrieves an order and proposes a change. A human can reject, edit or approve the proposed change. The local fixture can record a write and its operation key independently of the agent.
- Provider choice for approval: a deterministic scripted model and OpenAI first, with Anthropic as a second distinct adapter before freezing public model contracts. No access to an account or paid quota is assumed. Credential-free HTTP fixtures run in CI; explicit opt-in live checks qualify claims about actual provider support.
- Storage: propose in-memory conformance, SQLite for restart on a single host, PostgreSQL for coordinated service workers. Record schema-version and compatibility rules when the actual persisted shape is designed.
- Test strategy for approval: Matt Pocock's behavior-first TDD at public seams, one failing behavior and one passing implementation at a time. SDK tests prove what a Rust caller sees. HTTP fixtures catch wire mismatches. Restart and receiver-side checks expose duplicated effects. Server protocol and UI checks cover remote operation. Each slice also has reproducible happy and failure QA with independent observations.
- Stack: the initial crate candidates and feature/MSRV rules are documented in the Rust standards. Release exact versions against actual dependency resolution. Scale: test bounded execution and concurrent-worker correctness. No throughput SLA, budget for hosted services or industry-specific compliance certification has been supplied.

## Findings (cited - path:lines)

- The eight scope areas in README.md and the capability-to-acceptance matrix in docs/architecture/langchain-capabilities.md cover framework, runtime and platform. The comparison is the November 2026 Python LangChain 1.5.2 snapshot plus expressly identified rolling docs.
- docs/architecture/README.md:19 describes the shared executor recommendation. The ownership table and the reference scenario describe what the SDK, graph, agent and hosts do. docs/architecture/graph-and-platform.md separates thread checkpoints, cross-thread storage, recovery and external effects. docs/architecture/rust-standards.md defines the future quality gates.
- Verified using local file inventory and Git read operations: there is no Rust workspace or existing test harness. The checkout is on master tracking origin/master. GitHub reports defaultBranchRef=master. Remote ref lookup found origin/master and no origin/main. README.md, AGENTS.md and docs/ were already uncommitted when this planning turn began.
- Official [LangChain runtime](https://docs.langchain.com/oss/python/langchain/runtime), [LangGraph checkpointers](https://docs.langchain.com/oss/python/langgraph/checkpointers) and [interrupts](https://docs.langchain.com/oss/python/langgraph/interrupts) distinguish continuing a thread, resuming a pending approval and replaying earlier steps. A durable effect may require receiver-side deduplication or reconciliation.

## Decisions (with rationale)

- Standing user direction for Ironweave until revoked: use this existing checkout for all work and push verified changes directly to `origin/main`. Do not create a worktree or route through a PR. Because remote main is currently absent, the first authorized delivery can create it from this checkout's history with a normal push. Leave changing the GitHub default branch or deleting master to a separate user request. Recheck the target immediately before pushing, integrate concurrent work, and preserve pre-existing changes.
- OmO owns the execution plan, dependency ordering, exact paths, verification commands and evidence. Use Matt Pocock's domain modeling for stable vocabulary and material decisions, to-spec for user stories and the testing contract, to-tickets for demoable vertical slices and blocking edges, and TDD for public-interface checks. The planning phase writes only under .omo. During separately started execution, record reviewed specs and tickets in .scratch using docs/agents/issue-tracker.md. Use shared IDs and references to keep the plan and tracker aligned.

## Scope IN

- One execution plan covering all six components. Start with reviewed domain contracts and test seams. Show an embedded model call before introducing the graph, then prove tools and agent behavior, recovery and parity, then remote operations. Build dependency branches for retrieval, observability and evaluation where the public contracts allow independent work.
- Carry all 16 capability rows forward, with supported behavior, representative fixtures, and explicitly identified integration limits. Preserve the distinction between capability-level compatibility, legacy package coverage and separate platform responsibilities.

## Scope OUT (Must NOT have)

- Product code, tracker publication, and branch mutations during this pre-approval consultation. No duplicate scheduler for agents, unconditional requirement for a service or a live provider key, inferred paid spend, worktrees, forced pushes, implicit repository default-branch changes, or unrelated edits.

## Open questions

The owner's explicit “yes” confirmed the order-support reference application, provider and persistence defaults, and test-first delivery through the proposed seams. No design questions remain for authoring the plan.

## Approval gate
status: approved
Plan authored at `.omo/plans/ironweave-platform.md`. Metis identified gaps in remote submission and reconnect, scale/spend evidence, uncertain writes and stale workers, provider qualification, and cross-client tenant isolation. Tasks 3, 5, 8, 12, 14, 16, 18 and 21 incorporate those findings. The owner subsequently chose native review and local checks. Execution awaits a separate request.
<!-- When exploration is exhausted and unknowns are answered, set status: awaiting-approval. -->
<!-- That durable record is the loop guard: on a later turn read it and resume at the gate instead of re-running exploration. -->

## Plan review

The owner requested **native Momus review and local checks only** after the independent CLI network request was denied. The CLI produced no verdict. The review scope below reflects that choice.

| Round | Reviewer | Plan SHA-256 | Result |
| --- | --- | --- | --- |
| 1 | Native Momus, `/root/momus_accuracy_r1` | `756a5bb97703a51964d987552a05157c6c430d86d2d8e2d93a626d5c292b26c9` | ITERATE. Accepted three findings: task 16 needs task 10, cancellation after an accepted write needs a recovery check, and Studio graph/experiment reads need cross-tenant coverage. |
| 1 | Isolated Codex CLI, `gpt-5.6-sol`, xhigh, read-only, `exec:95485` | `756a5bb97703a51964d987552a05157c6c430d86d2d8e2d93a626d5c292b26c9` | Inconclusive. DNS failed inside the sandbox, automatic approval denied network escalation, and the owner chose native review only. |
| 2 | Native Momus, `/root/momus_accuracy_r2` | `314752b9286f3a383dfc342efc8e8d1e1b94032cab49c3c1a2c425642b4e3d93` | OKAY. All three findings closed on the revised plan. |

Round-one native receipt: round `ca612e34-786c-4db1-875d-d43d487742c1`, launch `64639d75-81e1-4bd4-8c36-594160ba61ca`. The CLI had a separate isolated workspace and runtime, launch `70ebe6d7-25ba-4151-bcbd-da2987d6a892`. It exited without a model response.

Round two verified the three recorded fixes against `314752b9286f3a383dfc342efc8e8d1e1b94032cab49c3c1a2c425642b4e3d93`. Round `9abe8732-86b3-4200-a096-3ebb6cdadb50`, launch `881a709a-5ff2-4901-b267-c4802c27af13`, target `.omo/plans/ironweave-platform.md`, runtime home null. Native reviewer receipt `/root/momus_accuracy_r2`, verdict **OKAY**. All three findings were closed and no blockers remained.

Local checks independently verified all 21 task IDs, 40 dependencies and their reverse links, the nine-wave schedule, 42 named QA commands, four final verifiers, six outcome rows, 16 capability rows, and seven local document references. The revised plan was read and hashed again after the verdict. These checks validate the plan; product tests run during implementation.

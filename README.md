# Ironweave

Ironweave aims to bring the capabilities of LangChain, LangGraph, and LangSmith into one Rust-native ecosystem. Its goal is to give Rust developers a foundation for building, orchestrating, observing, evaluating, and deploying agentic AI applications.

## Planned capabilities

| Area | Scope |
| --- | --- |
| Core abstractions | LLMs, messages, prompts, structured outputs, tools, and model providers |
| Agent runtime | Autonomous agents, tool execution, reasoning loops, and multi-agent collaboration |
| Graph orchestration | Stateful workflows with conditional and parallel execution, checkpointing, and human-in-the-loop interaction |
| Memory and persistence | Conversation history, execution state, long-term memory, and retrieval |
| Observability | Distributed tracing, execution inspection, debugging, and monitoring of token usage, cost, and performance |
| Evaluation | Datasets, experiments, benchmarks, and regression tests for assessing agent quality |
| Deployment | APIs, streaming, durable execution, and scalable production infrastructure |
| Developer experience | SDKs, CLI tooling, and a visual studio for developing and debugging agents |

## Design principles

Ironweave takes the Rust programming model as its starting point. Type safety, memory safety, and explicit system boundaries should guide its interfaces. Asynchronous execution and concurrency should support high-performance runtimes.

Modular, composable interfaces should let developers extend the platform, choose model providers independently, and use the components their application needs. The intended deployment range spans embedded agent execution and distributed, enterprise-grade systems.

The [architecture proposal](docs/architecture/README.md) maps current LangChain capabilities to Ironweave components and describes the proposed Rust stack, coding standards, and open design decisions.

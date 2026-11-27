# Ironweave contributor instructions

## Working in this repository

Work in the existing checkout on `master`. Commit verified changes and push directly to `origin/master` with a fast-forward push. This applies even when a skill defaults to a separate worktree or pull request. When agents collaborate, one agent handles staging, commits, and pushes so each commit contains only its intended changes.

## Platform implementation

When the user starts implementation, use the [OmO platform plan](.omo/plans/ironweave-platform.md) for task order, dependencies, acceptance checks, and evidence. Keep the same task ID in the plan and the local ticket. Use Matt Pocock’s `to-spec` for the user-visible outcome, `to-tickets` for independently demonstrable slices, and `tdd` to drive one behavior at a time through its public interface.

- For a model, tool, agent, or graph change, consult the [architecture](docs/architecture/README.md). Direct model calls work on their own. Agents and explicit workflows share one graph executor.
- For checkpoint, recovery, or service changes, use the [graph and platform contracts](docs/architecture/graph-and-platform.md). For a LangChain compatibility claim, identify the behavior and acceptance example in the [capability baseline](docs/architecture/langchain-capabilities.md).
- For Rust dependencies, public interfaces, and workspace checks, follow the [Rust engineering standards](docs/architecture/rust-standards.md). Run the ticket’s named happy-path and failure-path tests and confirm both executed. Use credential-free fixtures by default and report live-provider verification separately.

## Library documentation

<!-- context7 -->
When the user asks about a library, framework, SDK, API, CLI, or cloud service, use Context7 to fetch current documentation before turning to web search. This includes setup, configuration, syntax, migrations, and library-specific debugging.

1. Call `resolve-library-id` with the library name and the user’s question. Skip resolution when the user supplies an exact `/org/project` ID.
2. Choose the closest name and description, weighing source reputation, snippet coverage, and benchmark score. Try an alternate name or query if the matches are poor. Use version-specific documentation when the user names a version.
3. Call `query-docs` with the selected ID and the user’s full question. Ground the answer in the returned documentation.

Skip this lookup for refactoring, writing scripts from scratch, debugging business logic, code review, and general programming concepts.
<!-- context7 -->

## Agent skills

### Issue tracker

Keep specs and issues in `.scratch/`. Follow the [local tracker conventions](docs/agents/issue-tracker.md) for ticket paths, dependencies, and Wayfinder questions.

### Triage labels

Set each implementation ticket’s `Status:` to one of the five [triage labels](docs/agents/triage-labels.md).

### Domain docs

Read the root `GLOSSARY.md` and relevant decisions in `docs/adr/` when present. Use the [domain guide](docs/agents/domain.md) when naming concepts or revisiting a decision.

# 01. Run a registered definition in an embedded Rust application

Status: ready-for-agent

Blocked by: None

Let an application start a named, versioned agent with its own model, tools and policy, observe text while the model is running, and reopen a committed model turn from SQLite. The application supplies its bindings again when it restarts.

## Acceptance criteria

- [x] In the downstream reservation harness, start the definition through the public Rust API. Keep the scripted model's response open after its first fragment. Confirm the observer receives that fragment before releasing model completion.
- [x] Commit the model turn, exit the host, and reopen the same run in another process. Verify the definition version, schema, conversation and execution position at the committed boundary. Recovery uses the saved turn with no additional request to produce it.
- [x] Resume with a missing definition, wrong version or incompatible schema. Return an inspectable compatibility failure before any new model request or tool dispatch. Retain the original checkpoint so the correct host can reopen it.
- [x] Preserve the public embedded invocation and streaming paths. The durable definition uses the graph executor shared with explicit workflows.

**Named acceptance checks** are `embedded_definition_streams_and_resumes` and `incompatible_definition_stops_before_io`, in that order. Exercise the true early-fragment and restart boundaries in separate processes as described in the spec.

[Acceptance scenario and test command](../spec.md#testing-decisions) · [Plan](../../../.omo/plans/durable-user-defined-agents.md)

The exact commands, process barriers and assertions are recorded in the [embedded restart trace](../../../.omo/evidence/durable-user-defined-agents/01/embedded_definition_streams_and_resumes.txt) and [compatibility and budget trace](../../../.omo/evidence/durable-user-defined-agents/01/incompatible_definition_stops_before_io.txt).

# 12. Call a discovered MCP tool and answer its request for input

Status: ready-for-agent

Blocked by: 08

Let a caller discover and invoke an MCP tool over stdio or Streamable HTTP, inspect its provenance and answer its request for input. Associate the negotiated capabilities and returned result with the original call.

## Acceptance criteria

- [x] Discovery and invocation complete against a subprocess and a loopback HTTP responder. An elicitation pauses the agent and resumes under the original call ID after the caller answers.
- [x] Invalid schemas or input, unknown correlation IDs and failed protocol negotiation fail the relevant call. A provider-hosted result produces zero local and MCP dispatches.

[Spec](../spec.md) · [Plan task 12](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 12 evidence](../../../.omo/evidence/ironweave-platform/task-12/)

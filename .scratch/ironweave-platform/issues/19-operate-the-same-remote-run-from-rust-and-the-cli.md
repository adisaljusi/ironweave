# 19. Operate the same remote run from Rust and the CLI

Status: ready-for-agent

Blocked by: 18

Let a Rust application and an operator share a durable run through the remote client and CLI. Support submission, status, event watching, cancellation and review, with cursor resume, JSON output and credentials supplied outside command arguments.

## Acceptance criteria

- [x] Submit through the Rust client, inspect and approve through a real CLI process, then await completion through the original client. The durable ID and terminal state agree across both clients.
- [x] An invalid edit exits nonzero and leaves the approval available for correction. Reusing a resolved interrupt causes no second write. Output and error text exclude the credential.

[Spec](../spec.md) · [Plan task 19](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 19 evidence](../../../.omo/evidence/ironweave-platform/task-19/)

[Implementation commit 04caf75](https://github.com/adisaljusi/ironweave/commit/04caf75599f4a7290ecc79ce70f6e840b2d3a144)

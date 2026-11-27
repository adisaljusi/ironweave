# 15. Cache equivalent model requests without sharing private results

Status: ready-for-agent

Blocked by: 05, 07

Let a caller opt into caching of equivalent, complete successful model responses. Scope entries to the tenant and context and compare the effective provider, model, ordered content, tools, schema, output strategy and options. Make hits and misses observable.

## Acceptance criteria

- [x] Two identical requests produce one request at the counting loopback provider, the same typed response and an observable cache hit.
- [x] Changing the tenant, tool schema or model configuration independently causes a cache miss. Cancelling a partial stream and retrying sends a fresh request.

[Spec](../spec.md) · [Plan task 15](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 15 evidence](../../../.omo/evidence/ironweave-platform/task-15/)

[Implementation commit c7f480b](https://github.com/adisaljusi/ironweave/commit/c7f480bf61df01e62ab6f8964cc331fcdb6d36c6)

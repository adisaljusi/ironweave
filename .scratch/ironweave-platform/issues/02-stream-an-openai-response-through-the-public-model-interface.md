# 02. Stream an OpenAI response through the public model interface

Status: ready-for-agent

Blocked by: 01

Let a caller invoke or stream OpenAI Responses using the same model request. Handle text, images, refusals, provider-hosted outcomes and tool deltas while retaining the order of blocks and the identity of each call.

## Acceptance criteria

- [x] A loopback fixture receives the expected request and dummy credentials. A text/image request round-trips with usage and two distinct call IDs. Stream assembly yields the buffered final message.
- [x] Disconnecting after one valid delta produces a terminal error and zero completed tool calls. Refusal, malformed response, rate limiting and transport failure remain distinguishable, and diagnostics exclude credentials.
- [x] Sanitized wire examples identify the model configuration, protocol source and date. Fixture verification uses dummy credentials and loopback endpoints.

[Spec](../spec.md) · [Plan task 2](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 2 evidence](../../../.omo/evidence/ironweave-platform/task-2/)

[Implementation commit e69be28](https://github.com/adisaljusi/ironweave/commit/e69be284774f0ce22d5d7688d749201ab00ea0e5)

# 05. Qualify a second provider before stabilizing the model contract

Status: ready-for-agent

Blocked by: 02

Let an application use Anthropic Messages through the model contract already exercised with OpenAI Responses. Qualify supported behavior with independent fixtures for each wire protocol and keep provider-specific extensions identifiable.

## Acceptance criteria

- [ ] Both adapter fixtures round-trip the same order conversation through the shared supported-capability checks. A provider-hosted result can be inspected and causes zero local tool calls.
- [ ] An unsupported modality or schema produces a typed failure. A truncated content block, model refusal and malformed JSON yield distinct outcomes. Incomplete blocks never produce a success event.

[Spec](../spec.md) · [Plan task 5](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

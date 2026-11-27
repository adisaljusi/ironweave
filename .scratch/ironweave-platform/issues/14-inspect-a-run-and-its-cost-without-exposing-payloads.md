# 14. Inspect a run and its cost without exposing payloads

Status: ready-for-agent

Blocked by: 06

Let an operator inspect a run through a local collector or optional OTLP exporter. Relate model and tool operations to their parent and show status, latency and usage. Calculate cost only with a matching versioned price and units. The host controls payload capture.

## Acceptance criteria

- [x] A collected model step and failed child tool show the correct parent IDs and latency. Reported usage and the fixture price give the expected cost. Missing usage or price gives unknown cost. An OTLP receiver sees the same IDs.
- [x] When export stalls or fails, the run finishes and signals bounded lag. Traces and errors omit a distinctive injected secret. Disabling observation produces the same run result.

[Spec](../spec.md) · [Plan task 14](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 14 evidence](../../../.omo/evidence/ironweave-platform/task-14/)

[Implementation commit ae3c278](https://github.com/adisaljusi/ironweave/commit/ae3c2789ded6344ec5229e61acc5fe7a8c809a57)

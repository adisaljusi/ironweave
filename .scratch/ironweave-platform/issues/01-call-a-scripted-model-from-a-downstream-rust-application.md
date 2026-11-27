# 01. Call a scripted model from a downstream Rust application

Status: ready-for-agent

Blocked by: None

Let a downstream Rust application ask for an order’s status through an asynchronous model interface. Supply a scripted adapter for offline use, expose ordered message content and capabilities, and give the consuming application control of its runtime.

## Acceptance criteria

- [x] A downstream caller receives the scripted status of A-104, the model ID, ordered content and optional usage. The minimal dependency tree excludes HTTP clients, SQL drivers and telemetry exporters.
- [x] A text-only model rejects an image with UnsupportedCapability before its handler runs. Missing configuration produces a typed error.
- [x] The workspace lockfile, stable and minimum-toolchain checks, formatter, lint and feature checks cover the current members. The glossary, shared-executor decision, spec and implementation tickets agree with the reviewed plan.

[Spec](../spec.md) · [Plan task 1](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 1 evidence](../../../.omo/evidence/ironweave-platform/task-1/)

[Implementation commit 4416391](https://github.com/adisaljusi/ironweave/commit/44163919b4e6b70a96559d4cc5c23fd6d933e2bc)

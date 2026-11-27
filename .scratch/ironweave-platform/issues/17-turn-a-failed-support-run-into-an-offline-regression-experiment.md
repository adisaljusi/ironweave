# 17. Turn a failed support run into an offline regression experiment

Status: ready-for-agent

Blocked by: 14, 11

Let an operator score sampled runs without delaying completion, promote a redacted failure to a new immutable dataset revision and compare two target configurations example by example. Record the evaluator version and distinguish scoring failure from a low score.

## Acceptance criteria

- [x] Comparing two targets on a pinned dataset identifies precisely the order example whose cited answer regressed. A sampled failure can be redacted, added to a new revision and rerun.
- [x] A missing reference or failed evaluator produces an explicit incomplete or error result. Historic experiment inputs and scores stay tied to the original dataset revision. The regression is reproducible offline.

[Spec](../spec.md) · [Plan task 17](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 17 evidence](../../../.omo/evidence/ironweave-platform/task-17/)

[Implementation commit 734ee2a](https://github.com/adisaljusi/ironweave/commit/734ee2a362a8c5d638936809c78d0bdb81c910da)

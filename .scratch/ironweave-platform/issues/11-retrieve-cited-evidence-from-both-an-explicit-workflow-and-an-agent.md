# 11. Retrieve cited evidence from both an explicit workflow and an agent

Status: ready-for-agent

Blocked by: 04, 06

Let the fixed workflow, agent tool and query-rewrite workflow retrieve policy passages through one interface. Preserve source and chunk identity through loading, splitting, ranking and optional reranking. A caller can substitute an external search adapter.

## Acceptance criteria

- [x] Of two policies the top match identifies the expected document and chunk. The fixed workflow retrieves exactly once. A scripted agent can skip retrieval or cite the same source. A replacement search adapter returns the same result shape.
- [x] An unknown query or a rewrite with invalid evidence yields an explicit empty-evidence result and no citation. Source attribution survives document changes, chunking and ranking.

[Spec](../spec.md) · [Plan task 11](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 11 evidence](../../../.omo/evidence/ironweave-platform/task-11/)

[Implementation commit 06ede90](https://github.com/adisaljusi/ironweave/commit/06ede908573a5abcc6baa96f36e78857693344b3)

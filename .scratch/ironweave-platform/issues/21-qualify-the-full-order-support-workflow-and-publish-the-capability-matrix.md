# 21. Qualify the full order-support workflow and publish the capability matrix

Status: ready-for-agent

Blocked by: 04, 07, 09, 11, 12, 13, 15, 17, 19, 20

Qualify the synthetic order-support workflow in embedded and self-hosted modes. Publish the outcomes of all 16 framework capability groups by model, adapter and deployment, with source dates, reproduction commands, coverage limits and opt-in live smoke checks.

## Acceptance criteria

- [x] The embedded example looks up A-104, cites the applicable policy, gets approval, applies one delivery-note change and emits a trace used in an experiment. In remote mode the SDK submits, Studio displays the pending order before the CLI approves, and all three clients see the same final run.
- [x] Recovery after the receiver commits leaves exactly one mutation. With credentials withheld, live coverage stays unverified. Foreign reads disclose no tenant data and a changed tool schema misses the cache.
- [x] Run the cross-client scenario with actual server and CLI processes, a real browser and an independent receiver. Publish reproducible matrix results and scope limits, the README entry points and clean CI evidence for the advertised build, database and browser checks.

[Spec](../spec.md) · [Plan task 21](../../../.omo/plans/ironweave-platform.md#todos)

## Comments

Verified through the public interface. [Task 21 evidence](../../../.omo/evidence/ironweave-platform/task-21/)

[Implementation commit 61339a1](https://github.com/adisaljusi/ironweave/commit/61339a11201b13e8d6328df461807ca7a85a5319)

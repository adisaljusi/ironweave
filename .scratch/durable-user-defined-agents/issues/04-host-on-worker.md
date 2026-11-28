# 04. Submit the same definition to a leased worker

Status: ready-for-agent

Blocked by: 01, 02

An application host registers the same downstream Rust reservation definition in its API and worker processes. A remote user selects its exact name and version at submission, inspects the pending review, authorizes the proposed reservation and reads the final result.

## Acceptance criteria

- [ ] Use the downstream definition from the embedded scenario and a real PostgreSQL lease. Start the API and worker in separate processes. Submit typed input with an authenticated client. Observe the requested definition on the run and the validated call at the displayed checkpoint revision.
- [ ] Terminate the worker while review is pending. On the same run, approve exactly that review and continue on a replacement worker. Confirm one model tool result matching the independent receiver receipt and one applied reservation. Use the existing leased commit and decision fences.
- [ ] A request for an unregistered definition fails visibly. A worker that lacks the exact version or compatible schema fails visibly before model or receiver I/O. The counted requests and audited receiver attempts stay unchanged. Caller-supplied input cannot overwrite host-owned continuation state or select unregistered executable code.
- [ ] Existing submissions for the bundled workload continue to resolve as before. Keep credentials and executable bindings in the hosts.

**Named acceptance checks** are `worker_runs_registered_definition` and `worker_rejects_wrong_definition`, in that order. Exercise authenticated submission, approval, inspection and mismatched worker registration over the public service.

[Acceptance scenario and test command](../spec.md#testing-decisions) · [Plan](../../../.omo/plans/durable-user-defined-agents.md)

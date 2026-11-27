# Share one graph executor between agents and workflows

The agent builder will compile its model–tool loop into an execution plan. An explicit workflow will supply a plan to the same graph executor. A caller that only needs a model can invoke it directly, without constructing a graph.

This decision makes the executor responsible for commit order, cancellation, interrupts and checkpoint recovery for both authoring styles. Separate schedulers would leave a fix for a repeated tool call or a stale approval to be implemented and verified twice. Sharing the executor requires us to define state transitions and step boundaries early enough for both callers. [Architecture proposal](../architecture/README.md#one-execution-engine-two-ways-to-author-a-run)

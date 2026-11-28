# Ironweave

Ironweave’s vocabulary describes model calls, agent and workflow execution, and the records a caller can inspect afterward.

## Model calls

**Message** — One contribution to a conversation, identified by role and containing ordered content blocks.

**Content block** — One piece of message content, such as text, an image, a tool call or a tool result.

**Model capability** — A behavior a particular model and provider adapter support, such as accepting images or returning a response constrained by a schema.

**Tool call** — A request to perform a named operation with arguments. Its call ID associates the completed request with its result, even when other calls finish first.

## Execution

**Agent** — A model–tool loop in which the model can request tools and use their results to decide what to do next.

**Agent definition** — The named, versioned model, tools and policies a host supplies to run an agent. Its state schema has a separate version.

**Workflow** — A graph whose author specifies the steps, their connections and the rules for routing or merging work.

**Run** — One invocation of an agent or workflow. A delegated run has its own identity and a parent run.

**Thread** — A sequence of related runs with shared conversation history and recoverable state.

**Step** — A unit of graph progress in which scheduled nodes read the same committed state and contribute updates to the next state.

**Checkpoint** — A revision of a thread’s execution state that identifies its graph and state schema, completed results, pending decisions and next work.

**Interrupt** — A request that pauses execution until the caller supplies a decision, an answer or an external tool result.

**Approval** — Authorization for a specific proposed tool call at a particular interrupt and revision. For an order change, this includes the validated arguments and the reviewed order revision.

**Effect** — An externally visible action such as a receiver accepting a change to an order. An effect’s operation key identifies that logical action across dispatch attempts.

**Effect receipt** — The recorded outcome of an effect whose result is known. An uncertain outcome requires reconciliation when the receiver cannot safely deduplicate the action.

## Memory, inspection and evaluation

**Cross-thread memory** — Facts explicitly stored under a tenant and subject, such as a customer’s delivery preference shared across conversations.

**Citation** — The source and chunk identity supporting a retrieved passage used in an answer.

**Trace** — A diagnostic record linking a run with its model, tool and child operations, including their timings and outcomes.

**Experiment** — An evaluation of a particular target configuration against a versioned dataset, with per-example outcomes and evaluator versions.

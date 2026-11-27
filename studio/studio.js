const byId = (id) => document.getElementById(id);
const pretty = (value) => JSON.stringify(value, null, 2);
const encoded = encodeURIComponent;
const terminal = (status) =>
  ["completed", "cancelled", "failed"].includes(status);
const say = (message) => {
  byId("message").textContent = message;
};
function element(tag, text) {
  const node = document.createElement(tag);
  node.textContent = text;
  return node;
}
let session;
byId("run-input").value = new URL(location.href).searchParams.get("run") ?? "";

function disconnect(message, forgetRun = true) {
  session?.abort.abort();
  session = undefined;
  if (forgetRun) {
    byId("run-input").value = "";
    const url = new URL(location.href);
    url.searchParams.delete("run");
    history.replaceState(null, "", url);
  }
  byId("workspace").replaceChildren();
  byId("workspace").hidden = true;
  byId("disconnect").hidden = true;
  byId("login").hidden = false;
  byId("token").value = "";
  byId("token").focus();
  say(message);
}

class HttpError extends Error {
  constructor(status) {
    super(
      {
        400: "The server rejected these arguments.",
        404: "Record not found.",
        409: "The record changed or is incompatible.",
      }[status] ?? "The server is unavailable.",
    );
    this.status = status;
  }
}

async function openDesk(token, run) {
  session?.abort.abort();
  const abort = new AbortController();
  session = { abort };
  const live = () => !abort.signal.aborted;
  const path = "/v1/runs/" + encoded(run);
  let stream,
    cursor = 0,
    head = 0,
    current,
    review,
    version = 0;
  const text = (id, value) => {
    byId(id).textContent = value;
  };
  async function request(url, options = {}) {
    const signal = options.signal ?? abort.signal;
    const response = await fetch(url, {
      ...options,
      signal,
      cache: "no-store",
      headers: {
        Authorization: "Bearer " + token,
        ...options.headers,
      },
    });
    signal.throwIfAborted();
    if (response.status === 401) {
      disconnect("Session expired. Enter an access token to reconnect.");
      throw new HttpError(401);
    }
    if (!response.ok) throw new HttpError(response.status);
    return response;
  }
  const json = async (url, options) => (await request(url, options)).json();
  const post = (url, body, headers = {}) =>
    json(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...headers },
      body: JSON.stringify(body),
    });
  function action(handler) {
    return async (event) => {
      event.preventDefault();
      try {
        await handler(event);
      } catch (error) {
        if (live()) say(error.message);
      }
    };
  }
  function lag() {
    text("lag", Math.max(0, head - cursor) + " events");
  }
  function showReview(next) {
    if (
      next?.interrupt === review?.interrupt &&
      next?.revision === review?.revision &&
      current
    )
      return;
    review = next;
    byId("review").hidden = !review;
    text("review-status", review ? "Pending review" : "No pending approval.");
    byId("call").replaceChildren();
    byId("arguments").value = review ? pretty(review.call.arguments) : "";
    if (review) {
      for (const [name, value] of Object.entries({
        Tool: review.call.tool,
        Call: review.call.id,
        Interrupt: review.interrupt,
        "Order version": review.call.resource_version,
      })) {
        byId("call").append(element("dt", name), element("dd", value));
      }
    }
  }
  async function refresh() {
    const seq = ++version;
    const [snap, graph, trace] = await Promise.all([
      json(path + "/snapshot"),
      json(path + "/graph").catch((e) => {
        if (e.status !== 409) throw e;
        return null;
      }),
      json(path + "/trace"),
    ]);
    if (!live() || seq !== version) return;
    const cp = snap.checkpoint;
    head = Math.max(head, snap.cursor);
    text("run-id", cp.run);
    text("thread-title", cp.owner.thread);
    text("run-status", snap.status);
    text("step", cp.step);
    text("revision", cp.revision);
    text("state", pretty(cp.state));
    text("receipts", pretty(cp.effects));
    showReview(snap.status === "paused" ? cp.interrupt : null);
    current = snap;
    text(
      "graph-name",
      graph ? graph.graph + " · " + graph.schema : "Waiting for worker",
    );
    const remaining = new Map(
      graph?.nodes.map((node) => [node.id, node]) ?? [],
    );
    const ordered = [];
    const queue = [graph?.entry];
    for (const id of queue) {
      const node = remaining.get(id);
      if (!node) continue;
      ordered.push(node);
      remaining.delete(id);
      queue.push(...node.edges);
    }
    byId("nodes").replaceChildren(
      ...[...ordered, ...remaining.values()].map((node) => {
        const row = element("li", node.id);
        row.append(
          element(
            "small",
            node.edges.length ? "→ " + node.edges.join(", ") : "Terminal node",
          ),
        );
        return row;
      }),
    );
    const steps = new Map();
    for (const span of trace.spans.filter((span) => span.kind === "node")) {
      if (!steps.has(span.step)) steps.set(span.step, []);
      steps.get(span.step).push(span.name);
    }
    byId("steps").replaceChildren(
      ...Array.from(steps, ([step, nodes]) =>
        element("li", "Step " + step + " · " + nodes.join(", ")),
      ),
    );
    byId("spans").replaceChildren(
      ...trace.spans.map((span) => {
        const row = element("details", "");
        row.append(
          element(
            "summary",
            span.name +
              " · " +
              span.kind +
              " · " +
              (span.duration_nanos / 1e6).toFixed(2) +
              " ms",
          ),
          element("pre", pretty(span)),
        );
        return row;
      }),
    );
    byId("run-detail").hidden = false;
    lag();
    return snap;
  }
  async function consume(signal) {
    const response = await request(path + "/events?after=" + cursor, {
      signal,
    });
    const reader = response.body
      .pipeThrough(new TextDecoderStream())
      .getReader();
    let buffer = "";
    try {
      while (true) {
        const { value, done } = await reader.read();
        signal.throwIfAborted();
        if (done) return;
        buffer += value;
        let boundary;
        let changed = false;
        while ((boundary = buffer.indexOf("\n\n")) >= 0) {
          const frame = buffer.slice(0, boundary);
          buffer = buffer.slice(boundary + 2);
          const lines = frame.split("\n");
          if (lines.includes("event: resync")) throw new HttpError(410);
          const data = lines.find((line) => line.startsWith("data:"));
          if (!data) continue;
          const event = JSON.parse(data.slice(5));
          if (event.cursor <= cursor) continue;
          const item = element(
            "li",
            "#" + event.cursor + "  " + event.payload.kind,
          );
          item.append(element("small", "Revision " + event.revision));
          const history = byId("events");
          history.prepend(item);
          if (history.children.length > 200) history.lastChild.remove();
          cursor = event.cursor;
          head = Math.max(head, cursor);
          changed = true;
        }
        if (changed) {
          lag();
          await refresh();
        }
      }
    } finally {
      await reader.cancel().catch(() => {});
    }
  }
  async function follow() {
    stream?.abort();
    stream = new AbortController();
    const signal = AbortSignal.any([abort.signal, stream.signal]);
    while (!signal.aborted) {
      try {
        text("stream-status", "Following committed events");
        await consume(signal);
        signal.throwIfAborted();
        const snap = await refresh();
        if (terminal((snap ?? current)?.status)) {
          text("stream-status", "Caught up · cursor " + cursor);
          return;
        }
      } catch (error) {
        if (signal.aborted) return;
        if (error.status === 410) {
          const snap = await refresh();
          if (signal.aborted) return;
          if (snap) {
            cursor = snap.cursor;
            byId("events").prepend(
              element("li", "History resumed at snapshot " + cursor),
            );
            lag();
          }
          continue;
        }
      }
      if (signal.aborted) return;
      text("stream-status", "Stream interrupted · reconnecting");
      await new Promise((resolve) => setTimeout(resolve, 1000));
    }
  }
  async function decide(reject) {
    if (!review) return;
    const seen = review;
    const decision = reject
      ? { Reject: "Rejected in Studio" }
      : byId("arguments").value === pretty(seen.call.arguments)
        ? "Approve"
        : { Edit: JSON.parse(byId("arguments").value) };
    const buttons = [byId("approve"), byId("reject")];
    buttons.forEach((button) => {
      button.disabled = true;
    });
    try {
      await post(
        path + "/interrupts/" + encoded(seen.interrupt) + "/response",
        { expected_revision: seen.revision, decision },
      );
      if (live()) say(reject ? "Review rejected." : "Approval recorded.");
    } catch (error) {
      if (error.status !== 409) throw error;
      if (live()) say("Review already changed. Loaded the current run.");
    } finally {
      if (live()) {
        try {
          await refresh();
        } finally {
          buttons.forEach((button) => {
            button.disabled = false;
          });
        }
      }
    }
  }
  say("");
  try {
    await json("/v1/threads");
    if (!live()) return;
    byId("workspace").replaceChildren(byId("desk").content.cloneNode(true));
    byId("workspace").hidden = false;
    byId("disconnect").hidden = false;
    byId("login").hidden = true;
    byId("new-run").onclick = action(async () => {
      const button = byId("new-run");
      button.disabled = true;
      try {
        const thread = await post("/v1/threads", {});
        const row = await post(
          "/v1/threads/" + encoded(thread.thread) + "/runs",
          { input: {} },
          { "Idempotency-Key": crypto.randomUUID() },
        );
        if (live()) await openDesk(token, row.run);
      } finally {
        button.disabled = false;
      }
    });
    byId("compare").onsubmit = action(async () => {
      const result = byId("comparison");
      result.replaceChildren();
      const query = new URLSearchParams({
        baseline: byId("baseline").value,
        candidate: byId("candidate").value,
      });
      const rows = await json("/v1/experiments/compare?" + query);
      const score = (assessment) =>
        assessment.score ?? assessment.reason ?? assessment.status;
      if (live())
        result.replaceChildren(
          ...rows.map((row) =>
            element(
              "p",
              row.example_id +
                " · " +
                row.change +
                " · " +
                score(row.baseline) +
                " → " +
                score(row.candidate),
            ),
          ),
        );
    });
    // Idle terminal views also observe credential rotation.
    let verifying = false;
    async function revalidate() {
      if (!live() || verifying) return;
      verifying = true;
      try {
        await request(run ? path : "/v1/threads");
      } catch (error) {
        if (live() && error.status === 404) disconnect(error.message);
      } finally {
        verifying = false;
      }
    }
    const timer = setInterval(revalidate, 15_000);
    window.addEventListener("focus", revalidate, { signal: abort.signal });
    abort.signal.addEventListener("abort", () => clearInterval(timer), {
      once: true,
    });
    if (!run) return;
    const url = new URL(location.href);
    url.searchParams.set("run", run);
    history.replaceState(null, "", url);
    byId("run-input").value = run;
    byId("reconnect").hidden = false;
    byId("reconnect").onclick = action(async () => {
      await refresh();
      if (live()) {
        say("Recovered current run state.");
        void follow().catch(report);
      }
    });
    byId("review").onsubmit = action(() => decide(false));
    byId("reject").onclick = action(() => decide(true));
    await refresh();
    if (live()) void follow().catch(report);
  } catch (error) {
    if (live()) disconnect(error.message);
  }
  function report(error) {
    if (live()) say(error.message);
  }
}
byId("connect").onsubmit = (event) => {
  event.preventDefault();
  const token = byId("token").value;
  byId("token").value = "";
  void openDesk(token, byId("run-input").value.trim());
};
byId("disconnect").onclick = () => disconnect("Disconnected.");
window.addEventListener("pagehide", () => disconnect("", false));

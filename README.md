# Ironweave

Ironweave is a Rust SDK and self-hosted service for running models, tool-calling agents and explicit workflows. A direct model call runs on the caller’s executor. An agent and an authored workflow use the same graph runtime for state, events and cancellation.

## Run the order-support example

From this checkout, use Rust 1.85 or later. The first Cargo build downloads the locked dependencies. The example then runs locally without provider credentials.

```sh
cargo run --locked -p order-support -- --scripted
cargo run --locked -p order-support -- --qualified "$(mktemp -d)"
```

The first command asks a scripted model for the status of order A-104. The second looks up the order, cites the delivery policy, approves the proposed delivery-note change using a fixture decision, and records one receiver mutation. Its output identifies the trace and scored experiment. Supply a fresh directory to keep the checkpoint database, independent receiver database, trace and evaluation archive for inspection.

For an embedded application, depend on `crates/ironweave` by path. Set `default-features = false` for direct model calls and prompt composition. Enable `agent` for the graph-backed tool loop and `structured` for validated output strategies. Add the provider, checkpoint store or observer your application uses. The consumer test shows the message, model configuration and return value for a direct call. [SDK consumer](crates/ironweave/tests/consumer.rs) · [Agent example](examples/order-support/src/agent.rs) · [Qualified workflow](examples/order-support/src/qualification.rs)

## Review a run on a self-hosted server

The API and worker are separate processes sharing PostgreSQL. The bundled order workload also needs a shared local volume for its tenant-scoped SQLite receiver. Studio is served by the API at `/studio`. Its static assets are embedded in the binary.

1. Start the disposable database with `docker compose up -d --wait postgres`. Build the binaries with `cargo build --locked -p ironweave-server -p ironweave-cli`. Set the database URL and create the credential file using the [service setup](docs/protocol/v1.md#run-the-service).
2. Start `target/debug/ironweave-server serve` and `target/debug/ironweave-server worker` with the same data directory and database. Give the client its tenant token using the [operator setup](docs/protocol/remote-client.md).
3. Run `cargo run --locked -p ironweave-client --example submit_watch -- order-request-001`. Open `http://127.0.0.1:8787/studio?run=<printed-run-id>`, enter the token and inspect the pending call. From another shell, use `target/debug/ironweave run status <run-id>` and approve using the interrupt ID and revision you reviewed. The SDK waiter, CLI and Studio show the completed run. [Review, edit, reject and watch commands](docs/protocol/remote-client.md#submit-in-rust-and-review-from-the-cli)

To reproduce the automated review, start the disposable database as above and run the following commands from the workspace root. This uses the locked Studio dependencies, Chromium, the Rust SDK and separate API, worker and CLI processes.

```sh
npm --prefix studio ci
(cd studio && npx playwright install chromium)
python3 qa/order-support/run.py --scenario cross-client --evidence target/cross-client
```

The harness checks the pending order in the browser before CLI approval and verifies the resulting write against the independent receiver. Stop the disposable database with `docker compose --profile test down` when finished. On a Linux machine missing browser system libraries, install Chromium with `npx playwright install --with-deps chromium` from `studio/`.

## Supported scope

The support matrix lists the 16 framework capabilities, adapter protocols and model IDs, embedded and server deployment limits, and the commands that exercise them. OpenAI Responses and Anthropic Messages have credential-free HTTP fixture coverage. Live-model results are unverified. [Support matrix and opt-in smoke checks](docs/support-matrix.md) · [Architecture](docs/architecture/README.md) · [Service operation and recovery](docs/protocol/v1.md#operate-and-recover)

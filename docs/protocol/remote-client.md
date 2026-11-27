# Operate an Agent Server run from Rust and the CLI

Start an API and worker using the [v1 service instructions](v1.md). Build the operator binary with `cargo build --locked -p ironweave-cli`. Set `IRONWEAVE_URL` to the server origin (default `http://127.0.0.1:8787`). Use HTTPS for remote connections. Supply the client’s credential through either `IRONWEAVE_TOKEN_FILE`, pointing to a private file containing the raw token, or `IRONWEAVE_TOKEN` in a private process environment. The token file accepts a trailing newline.

For the disposable credentials generated in the v1 service instructions, extract the demo tenant’s token into a private file in the same shell.

```sh
umask 077
export IRONWEAVE_TOKEN_FILE="$IRONWEAVE_DATA_DIR/demo.token"
jq -er 'to_entries[] | select(.value == "demo") | .key' \
  "$IRONWEAVE_CREDENTIALS" > "$IRONWEAVE_TOKEN_FILE"
```

## Submit in Rust and review from the CLI

Run the SDK example. It prints the submitted run record immediately, waits for a reviewer, then prints the terminal record. Use a fresh request key for each invocation of the example, which creates a new thread.

```sh
cargo run --locked -p ironweave-client --example submit_watch -- order-request-001
```

In another shell with the same client environment, set `run` to the printed run ID. Inspect the proposal once the status reaches `paused`. Take both the interrupt ID and revision from the proposal you reviewed.

```sh
cli=target/debug/ironweave
review=$("$cli" run status "$run")
echo "$review" | jq .interrupt
interrupt=$(echo "$review" | jq -er .interrupt.interrupt)
revision=$(echo "$review" | jq -er .interrupt.revision)
"$cli" run approve "$run" --interrupt "$interrupt" --revision "$revision"
"$cli" run watch "$run" --cursor-file ./order.cursor
```

You can inspect the same proposal at `/studio?run=<run-id>` on the server. Enter the credential in **Access token**.

To edit or reject the proposal, choose one of the following commands in place of approval. The order fixture validates edited arguments. An invalid edit leaves the proposal open. A successful decision consumes it.

```sh
"$cli" run edit "$run" --interrupt "$interrupt" --revision "$revision" \
  --args '{"order":"A-104","note":"side entrance"}'
"$cli" run reject "$run" --interrupt "$interrupt" --revision "$revision" \
  --reason 'Customer withdrew the request'
```

## Submit, cancel and watch from the CLI

```sh
"$cli" run submit --key request-002 --input '{"question":"change my delivery note"}'
"$cli" run submit --thread "$thread" --revision "$current_revision" --key next-turn
"$cli" run cancel "$run" --revision "$current_revision"
"$cli" run watch "$run" --after 4
```

Without `--thread`, the CLI creates a tenant-scoped thread named from the SHA-256 hash of the request key. Retrying the same submission addresses the same thread and run. With an existing thread, use its current revision for a new submission. Preserve the original revision, input, thread and key when retrying a submission. For cancellation, use the revision observed by `run status`.

Commands write JSON records to stdout. Watch emits newline-delimited records with `type` equal to `event` or `snapshot`. The optional trailing `--json` selects this same format. Watch follows through review to a terminal run state. A cursor file belongs to one run and one watcher. The CLI flushes each update to stdout before atomically saving its cursor. A process that stops between output and save may replay that update. A snapshot replaces the consumer’s accumulated state and resumes at its cursor. Reconnecting at the terminal cursor succeeds with empty output.

Errors write a single JSON object on stderr. Exit code 0 means the command succeeded, including a successful watch of a failed or cancelled run. Code 1 indicates an HTTP, transport, protocol, output or cursor-write error. Code 2 indicates usage, configuration or cursor-read errors. Codes 3, 4, 5 and 6 indicate invalid requests, authentication failure, missing resources and conflicts respectively.

## Embed the client

`RemoteClient::new(endpoint, token)` accepts credentials from the host application. `RemoteClient::from_env()` uses the CLI environment described above. A clone shares the connection pool. Call `create_thread` to allocate a thread, then call `submit` with that ID or an existing thread. Save the thread and submission key before retrying. The return value includes the durable run ID.

Consume `client.watch(&run, cursor)` to apply individual updates. Persist each cursor after applying its update. On stream failure, resume from the last saved cursor. Dropping the observer detaches it. Use `client.cancel(&run, revision)` to request cancellation. Call `client.await_terminal(&run)` when only the final record matters. The [runnable example](../../crates/ironweave-client/examples/submit_watch.rs) shows submission and completion.

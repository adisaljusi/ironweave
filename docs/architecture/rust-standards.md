# Rust engineering standards

Proposed conventions for the first Cargo workspace. The checks below become executable once that workspace exists.

An embedded Ironweave application runs in a host process with the Rust standard library. The host owns the Tokio runtime, credentials and telemetry configuration. A developer implementing a tool or reading a saved message should be able to work with those types without linking an HTTP client or database driver.

## Library choices

Declare each dependency only in the component that uses it. Share version requirements through the workspace dependency table.

| Responsibility | Default | How to use it |
| --- | --- | --- |
| Async execution | Tokio | Use Tokio timers, bounded channels and task supervision inside the runtime. Accept the caller's execution context. Keep scheduling handles out of message and checkpoint types. [Channels](https://tokio.rs/tokio/tutorial/channels) · [Shutdown](https://tokio.rs/tokio/topics/shutdown) |
| Streaming | `futures_core::Stream` from `futures-core` | Expose a pull-based stream of typed results. The adapter owns framing and buffering. An invalid frame yields a typed error and ends the stream. [Stream](https://docs.rs/futures-core/latest/futures_core/stream/trait.Stream.html) |
| Serialized data | Serde and `serde_json` | Derive serialization on explicit wire or persisted types. Use `serde_json::Value` where the schema belongs to the caller, such as tool arguments. Validate those arguments against the tool contract before invocation. [Serde](https://serde.rs/) · [Serde JSON](https://docs.rs/serde_json/latest/serde_json/) |
| Tool and output schemas | `schemars` and `jsonschema` | Derive schemas from the Rust input types, including Serde field names. For dynamic tool definitions, compile the declared schema once at registration with locally supplied references. Validate each call before decoding its arguments and invoking the handler. Each provider adapter must test which schema constraints its API accepts. [Schemars](https://docs.rs/schemars/latest/schemars/) · [JSON Schema validation](https://docs.rs/jsonschema/latest/jsonschema/) |
| Provider HTTP | `reqwest` with rustls | Reuse a pooled async client per adapter configuration. Select the TLS backend explicitly, keep certificate verification enabled and configure request deadlines. Translate status codes and provider payloads inside the adapter. [Client](https://docs.rs/reqwest/latest/reqwest/struct.Client.html) · [TLS backends](https://docs.rs/reqwest/latest/reqwest/tls/) |
| Library errors | `thiserror` | Define errors callers can match, such as invalid input, cancellation and rate limiting. Preserve underlying causes through `std::error::Error::source` and keep HTTP and driver types private. [thiserror](https://docs.rs/thiserror/latest/thiserror/) |
| Diagnostics | `tracing` | Instrument futures with spans and record run IDs, duration, outcome and usage when available. Hosts install subscribers and choose exporters. Allowlist recorded fields so credentials, prompts and tool arguments stay out of default traces. [tracing](https://docs.rs/tracing/latest/tracing/) |

Use an in-memory implementation for local execution and contract tests. Evaluate SQLite when a single process must recover after restart, and PostgreSQL when multiple workers need transactional coordination. Select the driver after testing the required transaction semantics. HTTP server, CLI, Studio and telemetry exporter libraries belong to their respective applications or adapters. Choose them when the transport, interface or export requirements are known.

## Public interfaces and execution

- Use small traits at replaceable provider, tool and storage boundaries. Use concrete structs and enums for messages, state transitions and capability descriptions. Use distinct types for identifiers that could be confused, and accept borrows when an operation only reads a value.
- For a provider selected at runtime, use a dyn-compatible trait with a boxed, pinned future, such as `Pin<Box<dyn Future<Output = Result<Response, ProviderError>> + Send + '_>>`. This permits heterogeneous providers at the cost of an allocation per call. Use native async methods for concrete or statically dispatched calls. Put generic typed-output helpers outside the dynamic interface. [Rust Reference on dyn compatibility](https://doc.rust-lang.org/reference/items/traits.html#dyn-compatibility)
- Bound concurrent work and queue capacity. Propagate cancellation and deadlines to child tasks, retain their join handles and finish cleanup before reporting shutdown. Document whether dropping a stream cancels its request or only detaches an observer. Isolate blocking operations from executor threads.
- Return typed errors for invalid input, failed I/O and unsupported capabilities. Reserve panics for internal invariant violations. Prefer safe Rust. An unsafe block requires a documented safety invariant and a test for the safe interface that depends on it.
- Version persisted formats independently of Rust crate versions. Treat changes to serialized field names, enum tags and defaults as compatibility changes. Read fixtures produced by earlier supported formats and document the migration or rejection rule for incompatible data.
- Document public traits with a working implementation or call example. Explain failure, cancellation and ordering guarantees where callers rely on them.

## Workspace and verification

Use stable Rust, the 2024 edition and a shared minimum supported Rust version (MSRV). At workspace creation, set `workspace.package.rust-version` to the lowest toolchain verified against the edition and selected dependencies, and inherit it in every member. Check changes on the declared minimum and current stable. Announce an MSRV increase with the release that requires it. [Edition guide](https://doc.rust-lang.org/edition-guide/rust-2024/index.html) · [Cargo rust-version](https://doc.rust-lang.org/cargo/reference/rust-version.html)

Keep provider, database and exporter dependencies opt-in. Cargo unifies features, so design them to compose. Test each optional adapter independently to catch accidental dependencies on another adapter's features. Inspect changes in enabled features with `cargo tree -e features`. [Cargo features](https://doc.rust-lang.org/cargo/reference/features.html) · [Cargo tree](https://doc.rust-lang.org/cargo/commands/cargo-tree.html)

| Check in a Rust workspace | Acceptance criterion |
| --- | --- |
| `cargo fmt --all -- --check` | Workspace source matches rustfmt. |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | Libraries, binaries, examples and tests compile cleanly with all supported features together. |
| `cargo test --workspace` and `cargo test --workspace --all-features` | Default and combined feature sets pass unit, integration and documentation tests. |
| Per feature-bearing crate, `cargo test -p <crate> --no-default-features`, then repeat with `--features <adapter>` for each advertised adapter feature | The minimal crate and each advertised adapter work in isolation. |

Run provider contract tests against a scripted local endpoint so credentials and live model behavior cannot affect the result. Include an interrupted response after one valid chunk. Exercise checkpoint adapters by saving, reopening and resuming through their public interface. Use a controllable clock to test timeouts and retries. Assert observable outcomes such as the terminal error, restored state or number of tool invocations.

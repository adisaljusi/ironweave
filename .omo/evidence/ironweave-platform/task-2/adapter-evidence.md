# Task 2 verification

The test process connects only to a real listener on `127.0.0.1` using a dummy bearer token. The fixture reads and compares the HTTP request before sending its response. This qualifies the checked-in Responses wire subset. Live-provider verification was outside this run.

| Scenario | Invocation | Observable | Captured output |
| --- | --- | --- | --- |
| Ordered JSON and incremental SSE | `cargo test --locked -p ironweave-openai --test responses_wire -- --exact ordered_response --nocapture` | Exactly one test passes. Both POST bodies and authentication match the independent request example. The server withholds the final bytes until the consumer receives its first delta. Distinct interleaved call IDs, ordered hosted and provider-specific items, and usage survive in the final response. | `task-2-happy.txt` |
| Disconnect, refusal, malformed wire, provider and transport errors | `cargo test --locked -p ironweave-openai --test responses_wire -- --exact broken_stream --nocapture` | Exactly one test passes. A disconnect produces one correlated delta, one terminal error and zero completed calls. The test also checks inconsistent final identity, malformed JSON/UTF-8/arguments, failed or incomplete provider events, typed refusal, HTTP 429/401, transport failure, unsupported input and redaction. | `task-2-failure.txt` |
| Minimum Rust version | `cargo +1.85.0 test --locked -p ironweave-openai` | Both named tests and the public configuration doctest pass. | `adapter-msrv.txt` |
| Stable doctest and generated docs | `cargo test --locked -p ironweave-openai --doc` and `cargo doc --locked -p ironweave-openai --no-deps` | The configuration example runs and Cargo generates the adapter documentation. | `adapter-doctest.txt`, `adapter-doc.txt` |
| Formatting and lints | `cargo fmt -p ironweave-openai -p ironweave-testkit -- --check` and `cargo clippy --locked -p ironweave-openai -p ironweave-testkit --all-features --all-targets -- -D warnings` | Both commands exit zero. | `adapter-fmt.txt`, `adapter-clippy.txt` |

The first buffered tracer failed to compile before the adapter existed (`task-2-red-happy.txt`), then passed over loopback (`buffered-green.txt`). The disconnect test failed against the unsupported default stream implementation (`task-2-red-failure.txt`) and passed after streaming was implemented (`stream-green.txt`). The inconsistent-call reproducer failed against the adapter that trusted the final item identity (`correlation-red.txt`), then passed in the final named failure suite.

# Task 7 verification

| Scenario | Invocation | Observed result | Captured artifact |
| --- | --- | --- | --- |
| both_strategies | `cargo test --locked -p ironweave --test structured -- --exact both_strategies --nocapture` | test both_strategies ... ok | [task-7-happy.txt](task-7-happy.txt) |
| refusal_or_exhaustion | `cargo test --locked -p ironweave --test structured -- --exact refusal_or_exhaustion --nocapture` | test refusal_or_exhaustion ... ok | [task-7-failure.txt](task-7-failure.txt) |
| Registration, malformed data, call IDs, and typed decoding | `cargo test --locked -p ironweave --test structured -- --nocapture` | 4 passed; 0 failed | [task-7-structured.txt](task-7-structured.txt) |
| OpenAI native and Anthropic tool adapters on loopback | `cargo run --locked --offline --manifest-path .omo/evidence/ironweave-platform/task-7/wire/Cargo.toml --target-dir target` | both typed records = Order { id: "A-3", quantity: 2 } | [task-7-wire.txt](task-7-wire.txt) |
| SDK without default features | `cargo test --locked -p ironweave --no-default-features` | test customer_invokes_model ... ok | [task-7-minimal.txt](task-7-minimal.txt) |
| Standalone structured feature | `cargo test --locked -p ironweave --no-default-features --features structured` | test both_strategies ... ok | [task-7-feature.txt](task-7-feature.txt) |
| Agent feature without structured output | `cargo test --locked -p ironweave --no-default-features --features agent` | test result: ok. | [task-7-agent.txt](task-7-agent.txt) |
| All SDK features on stable | `cargo test --locked -p ironweave --all-features` | test both_strategies ... ok | [task-7-stable.txt](task-7-stable.txt) |
| Facade and core Clippy with all features | `cargo clippy --locked -p ironweave -p ironweave-core --all-targets --all-features -- -D warnings` | Finished | [task-7-clippy.txt](task-7-clippy.txt) |
| Facade and core rustfmt | `cargo fmt -p ironweave -p ironweave-core -- --check` | exit_code=0 | [task-7-fmt.txt](task-7-fmt.txt) |
| Rust 1.85 structured-only consumer | `cargo +1.85.0 test --locked -p ironweave --no-default-features --features structured` | test both_strategies ... ok | [task-7-msrv.txt](task-7-msrv.txt) |
| Minimal normal/build dependency tree | `cargo tree --locked -p ironweave --no-default-features --target all -e normal,build,features --prefix none` | Tree excludes graph runtime, schema compiler, HTTP and SQL dependencies. | [task-7-tree.txt](task-7-tree.txt) |

The wire example uses synthetic records, dummy credentials and a loopback fixture. Live provider behavior is unverified.

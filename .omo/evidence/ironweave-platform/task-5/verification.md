# Task 5 provider qualification

All HTTP checks ran against ephemeral loopback fixture servers with fake credentials. The shared scenario sends the same initial question and uses actual returned IDs to send the second request. The Messages adapter pins API version 2023-06-01. Source references, fixture date, model IDs and covered protocol behavior are recorded in fixtures/providers/anthropic/README.md and fixtures/providers/openai/README.md.

| Scenario | Command | Observable | Captured output in this directory |
| --- | --- | --- | --- |
| Two provider contracts before the Messages implementation | `cargo test --locked -p ironweave-anthropic --test messages_wire -- --exact two_protocols --nocapture` | OpenAI completed both turns. Anthropic failed with an unsupported streaming option. | red-happy.txt |
| Equivalent conversations, independent wire protocols | Same command | Exactly one test passed. Each server accepted a streaming request and a follow-up carrying two tool outputs correlated by ID. The final answer was A-104 shipped. Both reported 41/19 tokens for the first turn and 63/7 for the final turn. Provider-hosted blocks were inspected and only lookup and track were dispatched locally. | task-5-happy.txt |
| Refusal before normalization | `cargo test --locked -p ironweave-anthropic --test messages_wire -- --exact unsupported_or_truncated --nocapture` | Exactly one test failed. Empty content was returned where a typed refusal was required. | red-failure.txt |
| Capability and stream failure behavior | Same command | Exactly one test passed. Unsupported image and schema requests failed preflight. Disconnect, premature stop, malformed tool input and malformed SSE JSON ended the stream after one valid fragment with zero successful completions. Buffered and streamed empty-content refusals produced a typed refusal. | task-5-failure.txt |
| Preserve unrecognized tool fields | `cargo test --locked -p ironweave-anthropic --test messages_wire -- --exact native::tool_use_retains_provider_caller_metadata` | Missing native caller metadata failed the assertion. | native-fields-red.txt |
| Native model options, partial refusals, metadata and HTTP redirects | `cargo test --locked -p ironweave-anthropic --test messages_wire native:: -- --nocapture` | All four tests passed. The receiver observed the image and schema, retained native fields and typed refusal explanations, and surfaced HTTP 307 directly. | native.txt |
| OpenAI compatibility after sharing SSE framing | `cargo test --locked -p ironweave-openai --test responses_wire -- --nocapture` | Both wire tests passed, including delivery of an incremental event before the server sent the final bytes. | openai-regression.txt |
| Rust 1.85 provider suites | `cargo +1.85.0 test --locked -p ironweave-anthropic -p ironweave-sse -p ironweave-testkit -p ironweave-openai --all-features` | Six Messages tests, two Responses tests and both adapter documentation examples passed. | msrv-tests.txt |

For the following checks, T was each of `stable` and `1.85.0`, and the package arguments P were `-p ironweave-anthropic -p ironweave-sse -p ironweave-testkit -p ironweave-openai`.

| Check | Command | Observable | Captured output |
| --- | --- | --- | --- |
| Formatting | `cargo +T fmt P -- --check` | Exit 0 on both toolchains. | fmt-stable.txt, fmt-1.85.0.txt |
| Strict lints | `cargo +T clippy --locked P --all-targets --all-features -- -D warnings` | Exit 0 on both toolchains. | clippy-stable.txt, clippy-1.85.0.txt |
| Documentation | `RUSTDOCFLAGS='-D warnings' cargo +T doc --locked P --all-features --no-deps` | Both builds generated four crate documentation sets. | doc-stable.txt, doc-1.85.0.txt |
| Documentation examples | `cargo +T test --locked P --all-features --doc` | The Anthropic and OpenAI example each passed on both toolchains. | doctest-stable.txt, doctest-1.85.0.txt |

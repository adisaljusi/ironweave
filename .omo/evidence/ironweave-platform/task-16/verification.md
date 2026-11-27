# PostgreSQL worker verification

The tests use PostgreSQL 16 in compose project `ironweave`, service `postgres`, container `ironweave-postgres-1`. Start it from the repository root with `docker compose -p ironweave up -d --wait postgres`. The test-only password and loopback port belong to this container. The worker tests require the DSN and create an isolated schema for each scenario.

```sh
export IRONWEAVE_TEST_POSTGRES_URL=postgres://ironweave:ironweave@127.0.0.1:55432/ironweave_test
```

| Scenario | Invocation | Observable | Capture |
| --- | --- | --- | --- |
| Keyed receiver survives holder death | `cargo test --locked -p ironweave-postgres --test leased_runs -- --exact worker_takeover --nocapture` | A blocks after the independent receiver commits. A is killed. The fixture expires the database lease. B claims epoch 2 and completes. Two dispatches share one operation key, one receiver mutation and one terminal event. A later turn starts event cursor 1. | [task-16-happy.txt](task-16-happy.txt) |
| Stale owner, duplicate submissions and unknown unkeyed effects | `cargo test --locked -p ironweave-postgres --test leased_runs -- --exact stale_fence --nocapture` | Released A cannot update a checkpoint, approve, append an event, renew or finish, even at B’s current revision. A concurrent scoped request key gives one run, a changed body conflicts, another tenant can reuse the key. Recovery leaves the unkeyed effect in reconciliation with only one dispatch attempt. | [task-16-failure.txt](task-16-failure.txt) |
| Shared storage conformance | `cargo test --locked -p ironweave-postgres --test leased_runs -- --exact storage_contract --nocapture` | Both shared testkit contracts execute. Namespaced nulls and values remain isolated. A stale writer cannot overwrite historical thread state. | [conformance.txt](conformance.txt) |
| Independent public consumer | `bash .omo/evidence/ironweave-platform/task-16/manual.sh` | The consumer rejects a stale completion and returns completed at revision 2. Independent psql queries show epoch 1, cursor 3 and two immutable revisions. The script drops its generated demo schema. | [manual.txt](manual.txt) |
| Stable and MSRV | `cargo +stable test --locked -p ironweave-postgres --all-features` and `cargo +1.85.0 test --locked -p ironweave-postgres --all-features` | Each suite passed three scenarios. The ignored helper executes explicitly in subprocesses. | [stable.txt](stable.txt), [msrv.txt](msrv.txt) |
| Formatting, static checks and documentation | `cargo fmt -p ironweave-postgres -- --check`, `cargo clippy --locked -p ironweave-postgres --all-targets --all-features -- -D warnings`, `RUSTDOCFLAGS='-D warnings' cargo doc --locked -p ironweave-postgres --all-features --no-deps` | Each command exits successfully. | [fmt.txt](fmt.txt), [clippy.txt](clippy.txt), [doc.txt](doc.txt) |

The behavioral red checks captured a receipt inherited by a new submission and the second run starting at cursor 7. The passing happy-path scenario checks both fixes. [red-turn.txt](red-turn.txt) · [red-cursor.txt](red-cursor.txt)

After the checks, PostgreSQL reported zero scenario schemas. The project container remains available for dependent service tasks. Its data directory is a tmpfs. Final teardown from this checkout uses `docker compose -p ironweave --profile test down`. [schema-cleanup.txt](schema-cleanup.txt) · [compose.txt](compose.txt)

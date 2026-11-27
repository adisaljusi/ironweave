#!/usr/bin/env bash
set -euo pipefail
: "${IRONWEAVE_TEST_POSTGRES_URL:?Set to the disposable compose database}"
project_root=$(pwd)
demo_dir=$(mktemp -d)
mkdir "$demo_dir/src"
cp Cargo.lock "$demo_dir/Cargo.lock"
cat > "$demo_dir/Cargo.toml" <<TOML
[package]
name = "ironweave-postgres-consumer-check"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
[dependencies]
ironweave-postgres = { path = "$project_root/crates/ironweave-postgres" }
ironweave-runtime = { path = "$project_root/crates/ironweave-runtime" }
tokio = { version = "1", features = ["rt", "macros"] }
TOML
cat > "$demo_dir/src/main.rs" <<'RUST'
use ironweave_postgres::{PgStore,RunStatus};
use ironweave_runtime::{Checkpoint,CheckpointStore,ThreadKey,GraphVersion,RecoveryError};
use std::time::Duration;
#[tokio::main(flavor="current_thread")]
async fn main()->Result<(),Box<dyn std::error::Error>> {
    let db=PgStore::connect(&std::env::var("MANUAL_URL")?).await?;
    let key=ThreadKey::new("manual-tenant","manual-thread");
    let cp=Checkpoint::new_input(key.clone(),"demo",GraphVersion::new("manual","v1"),vec![]);
    let queued=db.submit(&cp,Some("request-1")).await?;
    assert_eq!(queued.status,RunStatus::Queued);
    let lease=db.claim("demo-worker",Duration::from_secs(60)).await?.ok_or("expected lease")?;
    let cp=lease.load(&key).await?;
    let mut next=cp.advance()?;
    next.state.insert("answer".into(),"stored".into());
    lease.compare_and_swap(&key,cp.revision,&next).await?;
    assert!(matches!(lease.complete(cp.revision).await,Err(RecoveryError::Conflict)));
    lease.complete(next.revision).await?;
    let record=db.run("manual-tenant","demo").await?;
    assert_eq!(record.status,RunStatus::Completed);
    println!("public run {record:?}");
    for event in db.events("manual-tenant","demo",0).await? {
        println!("cursor={} revision={} event={}",event.cursor,event.revision,event.payload);
    }
    Ok(())
}
RUST
psql_fixture() {
    docker compose -p ironweave exec -T postgres psql -v ON_ERROR_STOP=1 -U ironweave -d ironweave_test "$@"
}
schema=$(psql_fixture -Atc "SELECT 'iw_demo_' || replace(gen_random_uuid()::text,'-','')")
[[ "$schema" =~ ^iw_demo_[0-9a-f]{32}$ ]]
psql_fixture -c "CREATE SCHEMA $schema"
trap 'psql_fixture -c "DROP SCHEMA $schema CASCADE"' EXIT
export MANUAL_URL="${IRONWEAVE_TEST_POSTGRES_URL}?options=-csearch_path%3D${schema}"
CARGO_TARGET_DIR="$project_root/target" cargo run --offline --manifest-path "$demo_dir/Cargo.toml"
psql_fixture -c "SELECT run, status, revision, epoch, last_cursor FROM $schema.iw_runs"
psql_fixture -c "SELECT revision,snapshot->'state' AS state FROM $schema.iw_checkpoints ORDER BY revision"

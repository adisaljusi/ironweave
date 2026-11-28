mod review_host;
use ironweave::agent::{AgentDefinition, AgentError, DurableAgentOutcome, EventKind};
use ironweave_runtime::{Checkpoint, CheckpointStore, RecoveryError, StoreResult, ThreadKey};
use ironweave_sqlite::SqliteCheckpoints;
use reservation_agent::*;
use std::{error::Error, fs, path::PathBuf, sync::Arc};

struct CommitGate {
    dir: PathBuf,
    store: SqliteCheckpoints,
}
impl CheckpointStore for CommitGate {
    async fn load(&self, key: &ThreadKey) -> StoreResult<Checkpoint> {
        self.store.load(key).await
    }
    async fn load_revision(&self, key: &ThreadKey, revision: u64) -> StoreResult<Checkpoint> {
        self.store.load_revision(key, revision).await
    }
    async fn compare_and_swap(
        &self,
        key: &ThreadKey,
        expected: u64,
        next: &Checkpoint,
    ) -> StoreResult<()> {
        self.store.compare_and_swap(key, expected, next).await?;
        if next.step == 1 && next.next == ["tools"] {
            fs::write(self.dir.join("committed-turn"), [])
                .map_err(|e| RecoveryError::Storage(Box::new(e)))?;
            std::future::pending::<()>().await;
        }
        Ok(())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or("missing host mode")?;
    let dir = PathBuf::from(args.next().ok_or("missing fixture directory")?);
    let def = definition(&dir, VERSION, SCHEMA);
    let store = SqliteCheckpoints::open(dir.join("checkpoint.db")).await?;
    if mode == "review" || mode == "reopen-review" {
        review_host::run(&dir, def, store, mode.to_str().ok_or("invalid mode")?).await?;
    } else if mode == "inspect" {
        let cp = def.inspect(&store, &thread(), RUN).await?;
        fs::write(dir.join("inspected.json"), serde_json::to_vec(&cp)?)?;
    } else if mode == "resume" {
        match def
            .resume(Arc::new(store), thread(), config())
            .await?
            .wait()
            .await?
        {
            DurableAgentOutcome::Failed(reason) => fs::write(dir.join("failure"), reason)?,
            other => return Err(format!("expected failed run, got {other:?}").into()),
        }
    } else if mode == "wrong-version" || mode == "wrong-schema" || mode == "missing-binding" {
        let replacement = if mode == "wrong-version" {
            definition(&dir, "2", SCHEMA)
        } else if mode == "wrong-schema" {
            definition(&dir, VERSION, "reservation-state-2")
        } else {
            AgentDefinition::new("reservation", VERSION, SCHEMA, |_| {
                Err(RecoveryError::Incompatible.into())
            })
        };
        match replacement
            .resume(Arc::new(store), thread(), config())
            .await
        {
            Err(AgentError::Recovery(RecoveryError::Incompatible)) => (),
            Err(error) => return Err(error.into()),
            Ok(_) => return Err("incompatible host accepted the checkpoint".into()),
        }
    } else if mode == "start" {
        let store = Arc::new(CommitGate {
            dir: dir.clone(),
            store,
        });
        let mut config = config();
        config.model_call_budget = if dir.join("with-retry").exists() {
            2
        } else {
            1
        };
        let mut run = def.start(store, thread(), request()?, config).await?;
        let observer = run.observer().ok_or("missing observer")?;
        while let Some(event) = observer.recv().await? {
            if let EventKind::Custom { payload, .. } = event.kind {
                if payload["kind"] == "text_delta" && payload["delta"] == FRAGMENT {
                    let temporary = dir.join("observed-fragment.tmp");
                    fs::write(&temporary, FRAGMENT)?;
                    fs::rename(temporary, dir.join("observed-fragment"))?;
                }
            }
        }
        run.wait().await?;
    } else {
        return Err("unknown host mode".into());
    }
    Ok(())
}

//! Run the shared reservation definition in a local HTTP API or a leased worker process.
use ironweave::{
    ModelId, ToolContext,
    agent::{AgentConfig, RunIdentity},
};
use ironweave_postgres::PgStore;
use ironweave_runtime::Checkpoint;
use ironweave_server::{
    registered_router, registry::Registry, static_credentials, worker::tick_registered_with,
};
use reservation_agent::{MODEL, SCHEMA, VERSION, definition, gates::ReceiptGate};
use std::{env, fs, path::PathBuf, sync::Arc, time::Duration};

fn config(cp: &Checkpoint) -> AgentConfig {
    let identity = RunIdentity {
        run: cp.run.clone(),
        thread: cp.owner.thread.clone(),
        parent: cp.parent.clone(),
    };
    let mut config = AgentConfig::new(
        identity,
        ToolContext::new(cp.owner.tenant.clone(), ["reserve_stock"]),
    );
    config.model_call_budget = 4;
    config.tool_call_budget = 2;
    config
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mode = args.next().ok_or("expected serve or worker")?;
    let dir = PathBuf::from(args.next().ok_or("expected reservation data directory")?);
    let store = PgStore::connect(&env::var("IRONWEAVE_DATABASE_URL")?).await?;
    let legacy = dir.join("legacy");
    fs::create_dir_all(&legacy)?;
    let mut registry =
        Registry::new().with_default(Arc::new(ironweave_server::workload::OrderSupport(legacy)));
    let version = env::var("RESERVATION_VERSION").unwrap_or_else(|_| VERSION.into());
    let schema = env::var("RESERVATION_SCHEMA").unwrap_or_else(|_| SCHEMA.into());
    registry.register(
        definition(&dir, &version, &schema),
        ModelId::from_config(Some(MODEL))?,
        config,
    )?;
    if let Ok(extra) = env::var("RESERVATION_EXTRA_VERSION") {
        registry.register(
            definition(&dir, &extra, &schema),
            ModelId::from_config(Some(MODEL))?,
            config,
        )?;
    }
    match mode.as_str() {
        "serve" => {
            let credentials =
                serde_json::from_slice(&fs::read(env::var("IRONWEAVE_CREDENTIALS")?)?)?;
            let resolver = static_credentials(credentials)?;
            let window = env::var("IRONWEAVE_EVENT_WINDOW")
                .unwrap_or_else(|_| "256".into())
                .parse()?;
            let listener = tokio::net::TcpListener::bind(
                env::var("IRONWEAVE_BIND").unwrap_or_else(|_| "127.0.0.1:0".into()),
            )
            .await?;
            let temporary = dir.join("endpoint.tmp");
            fs::write(&temporary, format!("http://{}", listener.local_addr()?))?;
            fs::rename(temporary, dir.join("endpoint"))?;
            axum::serve(
                listener,
                registered_router(store, resolver, Arc::new(registry), window),
            )
            .await?;
        }
        "worker" => {
            let worker = format!("worker-{}", std::process::id());
            loop {
                let retain =
                    dir.join("probe-lease").exists() && !dir.join("retained-lease").exists();
                let mut retained = None;
                let worked = tick_registered_with(&store, &registry, &worker, |lease| {
                    if retain {
                        retained = Some(lease.clone());
                    }
                    Arc::new(ReceiptGate::new(lease, &dir))
                })
                .await?;
                if let Some(old) = retained {
                    fs::write(dir.join("retained-lease"), old.epoch().to_string())?;
                    while !dir.join("check-old-writer").exists() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let attempted = old
                        .publish_live(
                            std::num::NonZeroUsize::MIN,
                            &[ironweave_postgres::LiveFrame::Text {
                                attempt: 1,
                                output_index: 0,
                                content_index: 0,
                                delta: "stale text".into(),
                            }],
                        )
                        .await;
                    if !matches!(attempted, Err(ironweave_runtime::RecoveryError::Conflict)) {
                        return Err(format!("superseded lease could publish: {attempted:?}").into());
                    }
                    fs::write(dir.join("stale-publish-fenced"), old.epoch().to_string())?;
                    std::future::pending::<()>().await;
                }
                if !worked {
                    tokio::time::sleep(Duration::from_millis(15)).await;
                }
            }
        }
        _ => return Err("expected serve or worker".into()),
    }
    Ok(())
}

use ironweave_postgres::PgStore;
use ironweave_server::{
    Service, router, static_credentials, studio, worker, workload::OrderSupport,
};
use std::{env, error::Error, num::NonZeroU32, path::PathBuf, sync::Arc, time::Duration};
#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mode = env::args()
        .nth(1)
        .ok_or("usage: ironweave-server serve|worker")?;
    let store = PgStore::connect(&env::var("IRONWEAVE_DATABASE_URL")?).await?;
    let directory =
        PathBuf::from(env::var_os("IRONWEAVE_DATA_DIR").unwrap_or_else(|| "ironweave-data".into()));
    let workload = Arc::new(OrderSupport(directory.clone()));
    match mode.as_str() {
        "serve" => {
            let resolver = static_credentials(serde_json::from_reader(std::fs::File::open(
                env::var("IRONWEAVE_CREDENTIALS")?,
            )?)?)?;
            let event_window = env::var("IRONWEAVE_EVENT_WINDOW")
                .unwrap_or_else(|_| "1024".into())
                .parse::<NonZeroU32>()?;
            let s = Service {
                store,
                resolver,
                workload,
                event_window,
            };
            let addr = env::var("IRONWEAVE_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
            let listener = tokio::net::TcpListener::bind(addr).await?;
            let api = router(s, studio::comparisons(directory.join("experiments")));
            axum::serve(listener, api.merge(studio::assets())).await?;
        }
        "worker" => {
            std::fs::create_dir_all(directory)?;
            let id = uuid::Uuid::new_v4().to_string();
            loop {
                if !worker::tick(&store, workload.as_ref(), &id).await? {
                    tokio::time::sleep(Duration::from_millis(75)).await
                }
            }
        }
        _ => return Err("usage: ironweave-server serve|worker".into()),
    }
    Ok(())
}

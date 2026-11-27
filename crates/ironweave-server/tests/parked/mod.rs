use ironweave_postgres::{Lease, PgStore};
use ironweave_runtime::{Decision, DiagnosticSink, GraphBuilder, GraphVersion, StoreResult};
use ironweave_server::{
    worker,
    workload::{Build, Workload},
};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};
struct Parked(PathBuf);
struct Mark(PathBuf);
impl Drop for Mark {
    fn drop(&mut self) {
        std::fs::write(self.0.join("joined"), "child dropped").unwrap()
    }
}
impl Workload for Parked {
    fn version(&self) -> GraphVersion {
        order_support::recovery::graph_version()
    }
    fn entry(&self) -> &str {
        "lookup"
    }
    fn validate(&self, v: &Value) -> StoreResult<Value> {
        Ok(v.clone())
    }
    fn allow_decision(&self, _: &Decision) -> StoreResult<()> {
        Ok(())
    }
    fn build(&self, _: Arc<Lease>, diag: DiagnosticSink) -> Build<'_> {
        let dir = self.0.clone();
        Box::pin(async move {
            let version = self.version();
            let mut graph = GraphBuilder::new(version.graph, version.schema);
            graph.diagnostics(diag);
            graph
                .node("lookup", [], move |_| {
                    let dir = dir.clone();
                    async move {
                        let _mark = Mark(dir.clone());
                        std::fs::write(dir.join("started"), "child running").unwrap();
                        std::future::pending().await
                    }
                })
                .unwrap();
            Ok(graph.compile("lookup").unwrap())
        })
    }
}
#[tokio::test]
#[ignore = "child process entry point for cross_tenant_denied"]
async fn worker_process() {
    let pg = PgStore::connect(&std::env::var("IW_WORKER_DSN").unwrap())
        .await
        .unwrap();
    let graph = Parked(std::env::var_os("IW_WORKER_DIR").unwrap().into());
    assert!(worker::tick(&pg, &graph, "parked-worker").await.unwrap());
    assert!(graph.0.join("joined").exists());
    assert!(worker::tick(&pg, &graph, "parked-worker").await.unwrap());
}

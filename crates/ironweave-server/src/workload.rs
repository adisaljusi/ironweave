//! A deployment supplies the same workload definition to its API and workers.
use ironweave_postgres::Lease;
use ironweave_runtime::{
    Decision, DiagnosticSink, Graph, GraphVersion, RecoveryError, StoreResult,
};
use order_support::recovery::{self, OrderReceiver};
use serde_json::Value;
use std::{fmt::Write, future::Future, path::PathBuf, pin::Pin, sync::Arc};
pub type Build<'a> = Pin<Box<dyn Future<Output = StoreResult<Graph<Value>>> + Send + 'a>>;
pub trait Workload: Send + Sync {
    fn version(&self) -> GraphVersion;
    fn entry(&self) -> &str;
    fn build(&self, lease: Arc<Lease>, diagnostics: DiagnosticSink) -> Build<'_>;
    fn validate(&self, args: &Value) -> StoreResult<Value>;
    fn allow_decision(&self, decision: &Decision) -> StoreResult<()>;
}
pub struct OrderSupport(pub PathBuf);
impl Workload for OrderSupport {
    fn version(&self) -> GraphVersion {
        recovery::graph_version()
    }
    fn entry(&self) -> &str {
        "lookup"
    }
    fn build(&self, lease: Arc<Lease>, diagnostics: DiagnosticSink) -> Build<'_> {
        Box::pin(async move {
            // Tenant bytes are encoded so arbitrary host identifiers cannot traverse directories.
            let mut tenant = String::with_capacity(lease.thread().tenant.len() * 2);
            for byte in lease.thread().tenant.bytes() {
                write!(tenant, "{byte:02x}").expect("writing to a String is infallible");
            }
            let receiver = OrderReceiver::open(self.0.join(format!("{tenant}.db")), true).await?;
            recovery::observed_workflow(
                lease,
                receiver.clone(),
                Arc::new(receiver),
                Some(diagnostics),
            )
            .map_err(|e| RecoveryError::Storage(Box::new(e)))
        })
    }
    fn validate(&self, args: &Value) -> StoreResult<Value> {
        recovery::validate(args)
    }
    fn allow_decision(&self, decision: &Decision) -> StoreResult<()> {
        match decision {
            Decision::Approve | Decision::Edit(_) | Decision::Reject(_) => Ok(()),
            Decision::ExternalResult(_) | Decision::Answer(_) => {
                Err(RecoveryError::Invalid("expected approval decision".into()))
            }
        }
    }
}

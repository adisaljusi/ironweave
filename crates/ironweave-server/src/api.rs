use crate::{Api, ApiError, Hosts, SharedService as Service, Tenant};
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use ironweave_core::{MemoryNamespace, MemoryStore, SubjectId, TenantId};
use ironweave_postgres::RunRecord;
use ironweave_runtime::{Checkpoint, CheckpointStore, Decision, RecoveryError, ThreadKey};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    thread: Option<String>,
}
fn invalid() -> ApiError {
    RecoveryError::Invalid("invalid request".into()).into()
}
pub(super) async fn threads(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
) -> Api<Json<Vec<String>>> {
    Ok(Json(s.store.threads(&t.0).await?))
}
pub(super) async fn create(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Json(body): Json<Create>,
) -> Api<(StatusCode, Json<Value>)> {
    let thread = body.thread.unwrap_or_else(|| Uuid::new_v4().to_string());
    if thread.is_empty()
        || thread.len() > 128
        || !thread
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        || matches!(thread.as_str(), "." | "..")
    {
        return Err(invalid());
    }
    s.store.create_thread(&ThreadKey::new(t.0, &thread)).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"thread":thread,"revision":0})),
    ))
}
pub(super) async fn thread(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(thread): Path<String>,
) -> Api<Json<Value>> {
    let revision = s.store.thread_head(&ThreadKey::new(t.0, &thread)).await?;
    Ok(Json(json!({"thread":thread,"revision":revision})))
}
pub(super) async fn runs(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(thread): Path<String>,
) -> Api<Json<Vec<RunRecord>>> {
    let key = ThreadKey::new(t.0, thread);
    s.store.thread_head(&key).await?;
    Ok(Json(s.store.runs(&key).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Submission {
    agent: Option<crate::registry::Selector>,
    #[serde(default)]
    input: BTreeMap<String, Value>,
    #[serde(default)]
    expected_revision: u64,
}
pub(super) async fn submit(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(thread): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Api<Json<RunRecord>> {
    let key = ThreadKey::new(t.0, &thread);
    s.store.thread_head(&key).await?;
    let id = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .ok_or_else(invalid)?;
    let req: Submission = serde_json::from_value(body.clone()).map_err(|_| invalid())?;
    let run = Uuid::new_v4().to_string();
    let request = json!({"thread":thread,"body":body});
    let revision = req.expected_revision.checked_add(1).ok_or_else(invalid)?;
    if let Some(selector) = req.agent {
        let Hosts::Registered(registry) = &s.hosts else {
            return Err(RecoveryError::Incompatible.into());
        };
        let host = registry.select(&selector)?;
        let input: crate::registry::Input =
            serde_json::from_value(json!(req.input)).map_err(|_| invalid())?;
        let mut cp = Checkpoint::new_input(
            key,
            run,
            host.definition.graph_version().clone(),
            vec!["model".into()],
        );
        cp.revision = revision;
        return Ok(Json(
            s.store
                .submit_initialized(&cp, id, request, |fresh| {
                    host.definition
                        .initialize_input(fresh, input.messages, &host.model, &(host.config)(fresh))
                        .map_err(crate::registry::agent_error)
                })
                .await?,
        ));
    }
    let work = s.hosts.default_workload()?;
    let mut cp = Checkpoint::new_input(key, run, work.version(), vec![work.entry().into()]);
    cp.revision = revision;
    cp.state = req.input;
    Ok(Json(s.store.submit_input(&cp, id, request).await?))
}
pub(super) async fn run(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
) -> Api<Json<RunRecord>> {
    Ok(Json(s.store.run(&t.0, &run).await?))
}
#[derive(Deserialize)]
pub(super) struct Revision {
    revision: Option<u64>,
}
pub(super) async fn load(s: &Service, row: &RunRecord, at: Option<u64>) -> Api<Checkpoint> {
    let cp = s
        .store
        .load_revision(
            &ThreadKey::new(&row.tenant, &row.thread),
            at.unwrap_or(row.revision as u64),
        )
        .await?;
    if cp.run != row.run {
        return Err(RecoveryError::Missing.into());
    }
    Ok(cp)
}
pub(super) async fn checkpoint(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
    Query(q): Query<Revision>,
) -> Api<Json<Checkpoint>> {
    let row = s.store.run(&t.0, &run).await?;
    Ok(Json(load(&s, &row, q.revision).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cancel {
    expected_revision: i64,
}
pub(super) async fn cancel(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
    Json(body): Json<Cancel>,
) -> Api<Json<RunRecord>> {
    let row = s.store.run(&t.0, &run).await?;
    if row.revision != body.expected_revision {
        return Err(RecoveryError::Conflict.into());
    }
    s.store.cancel(&row).await?;
    Ok(Json(s.store.run(&t.0, &run).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Response {
    expected_revision: i64,
    decision: Decision,
}
pub(super) async fn decide(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path((run, id)): Path<(String, String)>,
    Json(body): Json<Response>,
) -> Api<Json<RunRecord>> {
    let row = s.store.run(&t.0, &run).await?;
    if row.revision != body.expected_revision || row.status != ironweave_postgres::RunStatus::Paused
    {
        return Err(RecoveryError::Conflict.into());
    }
    let cp = load(&s, &row, None).await?;
    let review = cp
        .interrupt
        .as_ref()
        .filter(|i| i.interrupt == id)
        .ok_or(RecoveryError::Conflict)?;
    let registered = match &s.hosts {
        Hosts::Registered(registry) => registry.resolve(&cp.graph),
        Hosts::Legacy(_) => None,
    };
    if let Some(host) = registered {
        s.store
            .decide_with(&row, |current| {
                host.definition
                    .review_decision(&current, &(host.config)(&current), review, body.decision)
                    .map_err(crate::registry::agent_error)
            })
            .await?;
    } else {
        let work = s.hosts.default_workload()?;
        if cp.bookkeeping.is_some() || work.version() != cp.graph {
            return Err(RecoveryError::Incompatible.into());
        }
        work.allow_decision(&body.decision)?;
        s.store
            .decide(&row, review, body.decision, |args| work.validate(args))
            .await?;
    }
    Ok(Json(s.store.run(&t.0, &run).await?))
}
pub(super) async fn graph(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
) -> Api<Json<Value>> {
    let mut graphs = s.store.run_artifacts(&t.0, &run, "graph").await?;
    Ok(Json(graphs.pop().ok_or(RecoveryError::Conflict)?))
}
pub(super) async fn trace(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path(run): Path<String>,
) -> Api<Json<Value>> {
    let batches = s.store.run_artifacts(&t.0, &run, "trace").await?;
    Ok(Json(
        json!({"run":run,"spans":batches.iter().filter_map(Value::as_array).flatten().collect::<Vec<_>>()}),
    ))
}
async fn namespace(s: &Service, t: Tenant, thread: String) -> Api<MemoryNamespace> {
    s.store.thread_head(&ThreadKey::new(&t.0, &thread)).await?;
    Ok(MemoryNamespace::new(
        TenantId::new(t.0),
        SubjectId::new(thread),
    ))
}
pub(super) async fn memory(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path((thread, key)): Path<(String, String)>,
) -> Api<Json<Value>> {
    let ns = namespace(&s, t, thread).await?;
    Ok(Json(
        s.store
            .get(&ns, &key)
            .await
            .map_err(|e| RecoveryError::Storage(Box::new(e)))?
            .ok_or(RecoveryError::Missing)?,
    ))
}
pub(super) async fn put_memory(
    State(s): State<Service>,
    Extension(t): Extension<Tenant>,
    Path((thread, key)): Path<(String, String)>,
    Json(value): Json<Value>,
) -> Api<StatusCode> {
    let ns = namespace(&s, t, thread).await?;
    s.store
        .put(&ns, &key, &value)
        .await
        .map_err(|e| RecoveryError::Storage(Box::new(e)))?;
    Ok(StatusCode::NO_CONTENT)
}

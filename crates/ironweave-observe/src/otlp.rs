//! OTLP/HTTP JSON trace exporter. The endpoint is the complete traces URL.
use crate::{ExportError, ExportQueue, Outcome, Span};
use reqwest::{
    Client, Url,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue},
};
use serde_json::{Value, json};
use std::{num::NonZeroUsize, time::Duration};

#[derive(Clone)]
pub struct OtlpHttp {
    client: Client,
    url: Url,
}
impl OtlpHttp {
    /// Bearer credentials require HTTPS. Redirects are disabled and remote messages stay private.
    pub fn new(endpoint: &str, bearer: Option<&str>) -> Result<Self, ExportError> {
        let url = Url::parse(endpoint).map_err(|_| ExportError::Configuration)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ExportError::Configuration);
        }
        let mut headers = HeaderMap::new();
        if let Some(secret) = bearer {
            if url.scheme() != "https" || secret.trim().is_empty() {
                return Err(ExportError::Configuration);
            }
            let mut value = HeaderValue::from_str(&format!("Bearer {secret}"))
                .map_err(|_| ExportError::Configuration)?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .default_headers(headers)
            .build()
            .map_err(|_| ExportError::Configuration)?;
        Ok(Self { client, url })
    }
    pub fn queue(self, capacity: NonZeroUsize, deadline: Duration) -> ExportQueue {
        ExportQueue::spawn(capacity, deadline, move |span| {
            let exporter = self.clone();
            async move { exporter.export(&span).await }
        })
    }
    pub async fn export(&self, span: &Span) -> Result<(), ExportError> {
        let body = json!({"resourceSpans":[{
            "resource":{"attributes":[{"key":"service.name","value":{"stringValue":"ironweave"}}]},
            "scopeSpans":[{"scope":{"name":"ironweave-observe"},"spans":[wire_span(span)]}]
        }]});
        let mut response = self
            .client
            .post(self.url.clone())
            .json(&body)
            .send()
            .await
            .map_err(|_| ExportError::Unavailable)?;
        let status = response.status();
        if status != reqwest::StatusCode::OK {
            return Err(if status.is_server_error() || status.as_u16() == 429 {
                ExportError::Unavailable
            } else {
                ExportError::Rejected
            });
        }
        if !response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(ExportError::Protocol);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ExportError::Unavailable)?
        {
            if chunk.len() > 65536 - bytes.len() {
                return Err(ExportError::Protocol);
            }
            bytes.extend_from_slice(&chunk);
        }
        let reply: Value = serde_json::from_slice(&bytes).map_err(|_| ExportError::Protocol)?;
        let reply = reply.as_object().ok_or(ExportError::Protocol)?;
        if let Some(partial) = reply.get("partialSuccess") {
            let partial = partial.as_object().ok_or(ExportError::Protocol)?;
            if let Some(rejected) = partial.get("rejectedSpans") {
                let n = rejected
                    .as_u64()
                    .or_else(|| rejected.as_str()?.parse().ok())
                    .ok_or(ExportError::Protocol)?;
                if n > 0 {
                    return Err(ExportError::Rejected);
                }
            }
        }
        Ok(())
    }
}
fn wire_span(span: &Span) -> Value {
    let string = |key: &str, value: &str| json!({"key":key,"value":{"stringValue":value}});
    let integer = |key: &str, value: u64| {
        // OTLP intValue is signed. Preserve oversized host counters without truncation.
        if i64::try_from(value).is_ok() {
            json!({"key":key,"value":{"intValue":value.to_string()}})
        } else {
            string(key, &value.to_string())
        }
    };
    let mut attrs = vec![
        string("ironweave.tenant", &span.tenant),
        string("ironweave.thread.id", &span.thread),
        string("ironweave.run.id", &span.run),
        integer("ironweave.step", span.step),
        json!({"key":"ironweave.operation","value":{"stringValue":span.kind}}),
        json!({"key":"ironweave.outcome","value":{"stringValue":span.outcome}}),
    ];
    for (key, v) in [
        ("ironweave.parent_run.id", &span.parent_run),
        ("gen_ai.tool.call.id", &span.call_id),
    ] {
        if let Some(v) = v {
            attrs.push(string(key, v));
        }
    }
    for (key, v) in [
        ("gen_ai.usage.input_tokens", span.input_tokens),
        ("gen_ai.usage.output_tokens", span.output_tokens),
    ] {
        if let Some(v) = v {
            attrs.push(integer(key, v));
        }
    }
    if let Some(cost) = &span.cost {
        attrs.extend([
            integer("ironweave.cost.nanos", cost.nanos),
            string("ironweave.cost.currency", &cost.currency),
            string("ironweave.price.version", &cost.price_version),
            string("ironweave.price.source", &cost.source),
        ]);
    }
    if let Some(payload) = &span.payload {
        attrs.push(string("ironweave.progress.payload", &payload.to_string()));
    }
    let mut record = json!({"traceId":span.trace_id,"spanId":span.span_id,"name":span.name,"kind":1,
        "startTimeUnixNano":span.start_unix_nanos.to_string(),"endTimeUnixNano":span.start_unix_nanos.saturating_add(span.duration_nanos).to_string(),
        "attributes":attrs,"status":{"code":if span.outcome==Outcome::Succeeded {1} else {2}}});
    if let Some(parent) = &span.parent_span_id {
        record["parentSpanId"] = json!(parent);
    }
    record
}

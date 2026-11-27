use crate::fixture::{Provider, answer, request};
use ironweave::{
    TenantId,
    cache::ModelCache,
    structured::{StructuredError, StructuredOutput, StructuredStrategy},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{num::NonZeroUsize, sync::Arc};

#[derive(Debug, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct Order {
    #[serde(deserialize_with = "order_id")]
    pub order: String,
}

fn order_id<'de, D: serde::Deserializer<'de>>(source: D) -> Result<String, D::Error> {
    let id = String::deserialize(source)?;
    if id.starts_with("A-") {
        Ok(id)
    } else {
        Err(serde::de::Error::custom("unrecognized order ID"))
    }
}

#[tokio::test]
async fn failed_schema_validation_and_strategy_changes_trigger_fresh_calls() {
    fn replies(id: usize, body: Value) -> (u16, String) {
        let mut response: Value = serde_json::from_str(&answer(id, body.clone()).1).unwrap();
        if body["text"]["format"]["type"] == "json_schema" {
            let text = match id {
                1 => r#"{"order":123}"#,
                2 => r#"{"order":"unknown"}"#,
                _ => r#"{"order":"A-104"}"#,
            };
            response["output"][0]["content"][0]["text"] = text.into();
        } else if body["tools"][0]["name"] == "order" {
            let call = |call_id: &str, order| {
                json!({
                    "type":"function_call","call_id":call_id,"name":"order",
                    "arguments":json!({"order":order}).to_string()
                })
            };
            response["output"] = match id {
                4 => json!([]),
                5 => json!([
                    call("call-a", json!("A-104")),
                    call("call-b", json!("A-105"))
                ]),
                6 => json!([call("call-a", json!(false))]),
                _ => json!([call("call-a", json!("A-104"))]),
            };
        } else {
            return (400, "{}".into());
        }
        (200, response.to_string())
    }
    let provider = Provider::start(replies).await;
    let cache = ModelCache::new(
        Arc::new(provider.model("fixture-model")),
        NonZeroUsize::new(2).unwrap(),
    );
    let model = cache.scoped(TenantId::new("retail"), "support").unwrap();
    let output = StructuredOutput::<Order>::new("order").unwrap();
    for (strategy, invalid_attempts) in [
        (StructuredStrategy::RequireNative, 2),
        (StructuredStrategy::Tool, 3),
    ] {
        for _ in 0..invalid_attempts {
            let invalid = output
                .invoke(&model, request(), strategy, 1)
                .await
                .unwrap_err();
            assert!(matches!(
                (strategy, invalid),
                (
                    StructuredStrategy::RequireNative,
                    StructuredError::Invalid(_)
                ) | (
                    StructuredStrategy::Tool,
                    StructuredError::Exhausted { calls: 1, .. }
                )
            ));
        }
        for _ in 0..2 {
            let record = output.invoke(&model, request(), strategy, 1).await.unwrap();
            assert_eq!(record.order, "A-104");
        }
    }
    assert_eq!(provider.calls(), 7);
}

#[tokio::test]
async fn stricter_typed_caller_rejects_a_previously_cached_raw_response() {
    let provider = Provider::start(|id, body| {
        let mut response: Value = serde_json::from_str(&answer(id, body).1).unwrap();
        if id == 1 {
            response["output"][0]["content"][0]["text"] = r#"{"order":"unknown"}"#.into();
        }
        (200, response.to_string())
    })
    .await;
    let cache = ModelCache::new(Arc::new(provider.model("fixture-model")), NonZeroUsize::MIN);
    let model = cache.scoped(TenantId::new("retail"), "support").unwrap();
    let mut raw_request = request();
    raw_request.options.output_schema = Some(ironweave::OutputSchema {
        name: "order".into(),
        strict: true,
        schema: schemars::schema_for!(Order).to_value(),
    });
    let raw = ironweave::invoke(&model, &raw_request).await.unwrap();
    assert_eq!(raw, ironweave::invoke(&model, &raw_request).await.unwrap());
    assert_eq!(provider.calls(), 1);
    let output = StructuredOutput::<Order>::new("order").unwrap();
    for _ in 0..2 {
        let record = output
            .invoke(&model, request(), StructuredStrategy::RequireNative, 1)
            .await
            .unwrap();
        assert_eq!(record.order, "A-104");
    }
    assert_eq!(provider.calls(), 2);
}

use crate::fixture::{DELTA, Provider, answer, request};
use futures_util::TryStreamExt;
use ironweave::{
    ContentBlock, ModelError, ModelEvent, TenantId, cache::ModelCache, invoke, stream,
};
use serde_json::{Value, json};
use std::{num::NonZeroUsize, sync::Arc};

#[tokio::test]
async fn refused_failed_and_truncated_responses_are_retried() {
    let provider = Provider::start(|id, body| match id {
        1 => (429, "{}".into()),
        2 => {
            let mut refusal: Value = serde_json::from_str(&answer(id, body).1).unwrap();
            refusal["output"][0]["content"][0] = json!({"type":"refusal","refusal":"declined"});
            (200, refusal.to_string())
        }
        3 => (200, DELTA.into()),
        _ => answer(id, body),
    })
    .await;
    let cache = ModelCache::new(Arc::new(provider.model("fixture-model")), NonZeroUsize::MIN);
    let model = cache.scoped(TenantId::new("retail"), "support").unwrap();
    let request = request();
    assert!(matches!(
        invoke(&model, &request).await,
        Err(ModelError::RateLimited)
    ));
    assert_eq!(
        invoke(&model, &request).await.unwrap().content,
        [ContentBlock::Refusal("declined".into())]
    );
    let mut broken = stream(&model, &request).unwrap();
    assert!(matches!(
        broken.try_next().await.unwrap(),
        Some(ModelEvent::TextDelta { .. })
    ));
    assert!(matches!(
        broken.try_next().await,
        Err(ModelError::InvalidResponse { .. })
    ));
    assert!(broken.try_next().await.unwrap().is_none());
    let recovered = invoke(&model, &request).await.unwrap();
    assert_eq!(recovered.provider_metadata["openai"]["id"], "response-4");
    assert_eq!(provider.calls(), 4);
}

#[tokio::test]
async fn clearing_during_a_stream_and_eviction_force_fresh_calls() {
    let provider = Provider::start(answer).await;
    let cache = ModelCache::new(Arc::new(provider.model("fixture-model")), NonZeroUsize::MIN);
    let model = cache.scoped(TenantId::new("retail"), "support").unwrap();
    let request = request();
    let mut pending = stream(&model, &request).unwrap();
    assert!(matches!(
        pending.try_next().await.unwrap(),
        Some(ModelEvent::TextDelta { .. })
    ));
    cache.clear();
    assert!(matches!(
        pending.try_next().await.unwrap(),
        Some(ModelEvent::Completed(_))
    ));
    let after_clear = invoke(&model, &request).await.unwrap();
    assert_eq!(after_clear.provider_metadata["openai"]["id"], "response-2");

    let mut other = request.clone();
    other.options.max_output_tokens = Some(12);
    invoke(&model, &other).await.unwrap();
    let after_eviction = invoke(&model, &request).await.unwrap();
    assert_eq!(
        after_eviction.provider_metadata["openai"]["id"],
        "response-4"
    );

    let replacement = Provider::start(answer).await;
    let cache = ModelCache::new(
        Arc::new(replacement.model("fixture-model")),
        NonZeroUsize::MIN,
    );
    let model = cache.scoped(TenantId::new("retail"), "support").unwrap();
    let replaced = invoke(&model, &request).await.unwrap();
    assert_eq!(replaced.provider_metadata["openai"]["id"], "response-1");
    assert_eq!((provider.calls(), replacement.calls()), (4, 1));
}

#[tokio::test]
async fn concurrent_misses_keep_the_first_completed_response() {
    let provider = Provider::start(answer).await;
    let cache = ModelCache::new(Arc::new(provider.model("fixture-model")), NonZeroUsize::MIN);
    let model = cache.scoped(TenantId::new("retail"), "support").unwrap();
    let request = request();
    let mut first = stream(&model, &request).unwrap();
    assert!(matches!(
        first.try_next().await.unwrap(),
        Some(ModelEvent::TextDelta { .. })
    ));
    let mut second = stream(&model, &request).unwrap();
    assert!(matches!(
        second.try_next().await.unwrap(),
        Some(ModelEvent::TextDelta { .. })
    ));
    let second_result = second.try_next().await.unwrap().unwrap();
    let first_result = first.try_next().await.unwrap().unwrap();
    assert_ne!(first_result, second_result);
    assert_eq!(
        ModelEvent::Completed(invoke(&model, &request).await.unwrap()),
        second_result
    );
    assert_eq!(provider.calls(), 2);
}

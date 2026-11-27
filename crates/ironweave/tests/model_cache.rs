#[path = "model_cache/fixture.rs"]
mod fixture;
#[path = "model_cache/lifecycle.rs"]
mod lifecycle;
#[cfg(feature = "structured")]
#[path = "model_cache/structured.rs"]
mod structured;

use fixture::{Provider, answer, request};
use futures_util::TryStreamExt;
use ironweave::{
    ModelEvent, TenantId, Usage,
    cache::{CacheEvent, ModelCache},
    invoke, stream,
};
use std::{
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

#[tokio::test]
async fn same_request() {
    let provider = Provider::start(answer).await;
    let cache = ModelCache::new(Arc::new(provider.model("fixture-model")), NonZeroUsize::MIN);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let model = cache
        .scoped(TenantId::new("retail"), "support")
        .unwrap()
        .with_observer(move |event| sink.lock().unwrap().push(event));
    #[cfg(feature = "structured")]
    let request = {
        use ironweave::structured::{StructuredOutput, StructuredStrategy};
        let output = StructuredOutput::<structured::Order>::new("order").unwrap();
        let mut request = request();
        for _ in 0..2 {
            let typed = output
                .invoke(
                    &model,
                    request.clone(),
                    StructuredStrategy::RequireNative,
                    1,
                )
                .await
                .unwrap();
            assert_eq!(typed.order, "A-104");
        }
        request.options.output_schema = Some(ironweave::OutputSchema {
            name: "order".into(),
            schema: schemars::schema_for!(structured::Order).to_value(),
            strict: true,
        });
        request
    };
    #[cfg(not(feature = "structured"))]
    let request = request();

    let first = invoke(&model, &request).await.unwrap();
    let second = invoke(&model, &request).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(first.provider_metadata["openai"]["id"], "response-1");
    assert_eq!(
        first.usage,
        Some(Usage {
            input_tokens: 17,
            output_tokens: 8
        })
    );
    assert_eq!(
        stream(&model, &request)
            .unwrap()
            .try_collect::<Vec<_>>()
            .await
            .unwrap(),
        [ModelEvent::Completed(first)]
    );
    assert_eq!(provider.calls(), 1);
    let mut expected = vec![CacheEvent::Miss];
    expected.extend(std::iter::repeat_n(
        CacheEvent::Hit,
        if cfg!(feature = "structured") { 4 } else { 2 },
    ));
    assert_eq!(*events.lock().unwrap(), expected);
    println!(
        "provider requests = {}, observed {:?}",
        provider.calls(),
        events.lock().unwrap()
    );
}

#[tokio::test]
async fn changed_scope() {
    use fixture::{DELTA, Models};
    use ironweave::{ContentBlock, Message, ModelId, Role, ToolDefinition};
    use serde_json::json;
    let provider = Provider::start(|id, body| {
        if body["stream"] == true && id == 1 {
            (200, DELTA.into())
        } else {
            answer(id, body)
        }
    })
    .await;
    let models = Models(
        provider.model("fixture-model"),
        provider.model("second-model"),
    );
    let cache = ModelCache::new(Arc::new(models), NonZeroUsize::new(32).unwrap());
    let events = Arc::new(Mutex::new(Vec::new()));
    let scoped = |tenant, context| {
        let sink = events.clone();
        cache
            .scoped(TenantId::new(tenant), context)
            .unwrap()
            .with_observer(move |event| sink.lock().unwrap().push(event))
    };
    let model = scoped("retail", "support");
    let mut base = request();
    base.messages.push(Message {
        role: Role::User,
        content: vec![
            ContentBlock::text("photo"),
            ContentBlock::Image {
                media_type: "image/png".into(),
                data: vec![0x89, 0x50],
            },
        ],
    });
    base.options.tools.push(ToolDefinition {
        name: "lookup".into(),
        description: "Find order".into(),
        strict: true,
        parameters: json!({"type":"object","properties":{"id":{"type":"string"}}}),
    });

    let mut partial = stream(&model, &base).unwrap();
    assert!(matches!(
        partial.try_next().await.unwrap(),
        Some(ModelEvent::TextDelta { .. })
    ));
    drop(partial);
    let fresh = stream(&model, &base)
        .unwrap()
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    let replay = invoke(&model, &base).await.unwrap();
    assert_eq!(fresh.last(), Some(&ModelEvent::Completed(replay.clone())));
    assert_eq!(replay.provider_metadata["openai"]["id"], "response-2");
    assert_eq!(provider.calls(), 2);
    assert_eq!(
        *events.lock().unwrap(),
        [CacheEvent::Miss, CacheEvent::Miss, CacheEvent::Hit]
    );
    println!(
        "cancelled after delta, retried to completion, replayed: {} HTTP requests",
        provider.calls()
    );

    let mut equivalent = base.clone();
    equivalent.options.tools[0].parameters = serde_json::from_str(
        r#"{ "properties": { "id": { "type": "string" } }, "type": "object" }"#,
    )
    .unwrap();
    assert_eq!(invoke(&model, &equivalent).await.unwrap(), replay);
    assert_eq!(provider.calls(), 2);

    let vary = |edit: fn(&mut ironweave::ModelRequest)| {
        let mut request = base.clone();
        edit(&mut request);
        request
    };
    for (change, handle, request) in [
        ("tenant", scoped("another", "support"), base.clone()),
        ("context", scoped("retail", "other"), base.clone()),
        (
            "tool schema",
            model.clone(),
            vary(|r| r.options.tools[0].parameters["properties"]["id"]["type"] = "integer".into()),
        ),
        (
            "selected model",
            model.clone(),
            vary(|r| r.model = ModelId::from_config(Some("second-model")).unwrap()),
        ),
        (
            "max tokens",
            model.clone(),
            vary(|r| r.options.max_output_tokens = Some(17)),
        ),
        (
            "provider config",
            model.clone(),
            vary(|r| {
                r.options
                    .provider_options
                    .insert("openai".into(), json!({"temperature":0.5}));
            }),
        ),
        (
            "output schema",
            model.clone(),
            vary(|r| {
                r.options.output_schema = Some(ironweave::OutputSchema {
                    name: "order".into(),
                    strict: true,
                    schema: json!({"type":"object"}),
                });
            }),
        ),
        (
            "role",
            model.clone(),
            vary(|r| r.messages[0].role = Role::System),
        ),
        (
            "ordered blocks",
            model.clone(),
            vary(|r| r.messages[1].content.reverse()),
        ),
        (
            "image bytes",
            model.clone(),
            vary(|r| {
                let ContentBlock::Image { data, .. } = &mut r.messages[1].content[1] else {
                    panic!("fixture must supply an image")
                };
                data[1] ^= 1;
            }),
        ),
        (
            "message order",
            model.clone(),
            vary(|r| r.messages.reverse()),
        ),
    ] {
        let expected = provider.calls() + 1;
        let response = invoke(&handle, &request).await.unwrap();
        assert_eq!(provider.calls(), expected, "{change}");
        assert_eq!(
            response.provider_metadata["openai"]["id"],
            format!("response-{expected}"),
            "{change}"
        );
        assert_eq!(
            events.lock().unwrap().last(),
            Some(&CacheEvent::Miss),
            "{change}"
        );
        println!("{change}: miss, cumulative provider requests = {expected}");
    }
}

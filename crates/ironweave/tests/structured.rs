use ironweave::structured::{InvalidOutput, StructuredError, StructuredOutput, StructuredStrategy};
use ironweave::{ContentBlock, Message, ModelCapabilities, ModelError, OutputSchema, Role};
use ironweave_testkit::ScriptedModel;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[path = "structured/fixture.rs"]
mod fixture;
use fixture::{Conversation, call, request, response};

#[derive(Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Order {
    #[serde(rename = "orderId")]
    order_id: String,
    #[schemars(range(min = 1))]
    quantity: u16,
}

#[tokio::test]
async fn both_strategies() {
    let schema = StructuredOutput::<Order>::new("order").unwrap();
    let mut native_request = request();
    native_request.options.output_schema = Some(OutputSchema {
        name: "order".into(),
        schema: schemars::schema_for!(Order).to_value(),
        strict: true,
    });
    let native = ScriptedModel::new(
        ModelCapabilities {
            structured_output: true,
            ..ModelCapabilities::text_only()
        },
        native_request,
        response(vec![
            ContentBlock::text(r#"{"orderId":"A-3","#),
            ContentBlock::text(r#""quantity":2}"#),
        ]),
    );
    let order = schema
        .invoke(&native, request(), StructuredStrategy::RequireNative, 1)
        .await
        .unwrap();
    assert_eq!(
        order,
        Order {
            order_id: "A-3".into(),
            quantity: 2
        }
    );
    assert_eq!(native.invocations(), 1);
    println!("native schema → {order:?}");

    let invalid = call("bad-identity", json!({"orderId":"A-3","quantity":0}));
    let tool = Conversation::tool([
        Ok(response(vec![invalid.clone()])),
        Ok(response(vec![call(
            "corrected",
            json!({"orderId":"A-3","quantity":2}),
        )])),
    ]);
    let corrected = schema
        .invoke(&tool, request(), StructuredStrategy::Tool, 2)
        .await
        .unwrap();
    assert_eq!(corrected, order);
    let requests = tool.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for turn in requests.iter() {
        let [decl] = turn.options.tools.as_slice() else {
            panic!("expected one output tool")
        };
        assert_eq!(decl.name, "order");
        assert_eq!(decl.parameters["properties"]["quantity"]["minimum"], 1);
        assert!(turn.options.output_schema.is_none());
    }
    let [prompt, rejected, feedback] = requests[1].messages.as_slice() else {
        panic!("expected one correction")
    };
    assert_eq!(prompt, &request().messages[0]);
    assert_eq!(
        rejected,
        &Message {
            role: Role::Assistant,
            content: vec![invalid]
        }
    );
    assert_eq!(feedback.role, Role::Tool);
    let [ContentBlock::ToolResult { call_id, output }] = feedback.content.as_slice() else {
        panic!("missing feedback")
    };
    assert_eq!(call_id, "bad-identity");
    assert!(output.contains("/quantity"));
    println!("tool correction for {call_id}: {output}; returned {corrected:?}");
}

#[tokio::test]
async fn refusal_or_exhaustion() {
    let schema = StructuredOutput::<Order>::new("order").unwrap();
    for strategy in [StructuredStrategy::RequireNative, StructuredStrategy::Tool] {
        let mut model = Conversation::tool([Ok(response(vec![
            ContentBlock::text(r#"{"orderId":"ignored","quantity":1}"#),
            ContentBlock::Refusal("declined".into()),
        ]))]);
        model.caps.structured_output = true;
        let result = schema.invoke(&model, request(), strategy, 3).await;
        assert!(matches!(result, Err(StructuredError::Refusal(ref text)) if text == "declined"));
        assert_eq!(model.requests.lock().unwrap().len(), 1);
    }

    let invalid = call("immutable-order", json!({"orderId":"A-3","quantity":0}));
    let model = Conversation::tool([
        Ok(response(vec![invalid.clone()])),
        Ok(response(vec![invalid])),
    ]);
    let end = schema
        .invoke(&model, request(), StructuredStrategy::Tool, 2)
        .await
        .unwrap_err();
    assert!(matches!(
        end,
        StructuredError::Exhausted {
            calls: 2,
            last: Some(InvalidOutput::Validation(_))
        }
    ));
    assert_eq!(model.requests.lock().unwrap().len(), 2);
    println!("both strategies preserved refusal; {end}");

    let unsupported = Conversation::tool([]);
    let result = schema
        .invoke(
            &unsupported,
            request(),
            StructuredStrategy::RequireNative,
            1,
        )
        .await;
    assert!(matches!(
        result,
        Err(StructuredError::Model(ModelError::UnsupportedOption {
            option: "output_schema"
        }))
    ));
    assert!(matches!(
        schema
            .invoke(&unsupported, request(), StructuredStrategy::Tool, 0)
            .await,
        Err(StructuredError::Exhausted {
            calls: 0,
            last: None
        })
    ));
    println!(
        "unsupported native schema and zero budget: {} provider calls",
        unsupported.requests.lock().unwrap().len()
    );
    assert!(unsupported.requests.lock().unwrap().is_empty());

    let model = Conversation::tool([Err(ModelError::Transport)]);
    assert!(matches!(
        schema
            .invoke(&model, request(), StructuredStrategy::Tool, 2)
            .await,
        Err(StructuredError::Model(ModelError::Transport))
    ));
    assert_eq!(model.requests.lock().unwrap().len(), 1);
}

#[test]
fn registration_rejects_invalid_and_external_schemas() {
    #[derive(Deserialize, JsonSchema)]
    #[schemars(extend("type" = 123))]
    struct Invalid;
    #[derive(Deserialize, JsonSchema)]
    #[schemars(extend("$ref" = "file:///missing-order-schema.json"))]
    struct External;

    assert!(matches!(
        StructuredOutput::<Invalid>::new("order"),
        Err(StructuredError::Schema(_))
    ));
    assert!(matches!(
        StructuredOutput::<External>::new("order"),
        Err(StructuredError::Schema(_))
    ));
}

#[tokio::test]
async fn invalid_native_data_and_malformed_tool_calls() {
    let schema = StructuredOutput::<Order>::new("order").unwrap();
    let mut model = Conversation::tool([
        Ok(response(vec![ContentBlock::text("{")])),
        Ok(response(vec![ContentBlock::text(
            r#"{"orderId":"A-3","quantity":0}"#,
        )])),
    ]);
    model.caps.structured_output = true;
    assert!(matches!(
        schema
            .invoke(&model, request(), StructuredStrategy::RequireNative, 2)
            .await,
        Err(StructuredError::Invalid(InvalidOutput::Json(_)))
    ));
    assert!(matches!(
        schema
            .invoke(&model, request(), StructuredStrategy::RequireNative, 2)
            .await,
        Err(StructuredError::Invalid(InvalidOutput::Validation(_)))
    ));

    #[derive(Deserialize, JsonSchema)]
    struct NumericId {
        #[serde(rename = "id")]
        #[schemars(with = "String")]
        _id: u32,
    }
    let typed = StructuredOutput::<NumericId>::new("return_id").unwrap();
    let mut model = Conversation::tool([Ok(response(vec![ContentBlock::text(r#"{"id":"A"}"#)]))]);
    model.caps.structured_output = true;
    assert!(matches!(
        typed
            .invoke(&model, request(), StructuredStrategy::RequireNative, 1)
            .await,
        Err(StructuredError::Invalid(InvalidOutput::Decode(_)))
    ));

    let args = json!({"orderId":"A-3","quantity":2});
    for reply in [
        vec![call("", args.clone())],
        vec![call("repeat", args.clone()), call("repeat", args.clone())],
    ] {
        let model = Conversation::tool([Ok(response(reply))]);
        assert!(matches!(
            schema
                .invoke(&model, request(), StructuredStrategy::Tool, 2)
                .await,
            Err(StructuredError::Invalid(InvalidOutput::Shape(_)))
        ));
        assert_eq!(model.requests.lock().unwrap().len(), 1);
    }
}

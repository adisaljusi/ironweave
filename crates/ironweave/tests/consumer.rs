use ironweave::{
    ContentBlock, Message, ModelCapabilities, ModelError, ModelId, ModelRequest, ModelResponse,
    Usage, invoke,
};
use ironweave_testkit::ScriptedModel;

#[tokio::test]
async fn customer_invokes_model() -> Result<(), ModelError> {
    let model = ModelId::from_config(Some("fixture-status"))?;
    let fixture = ScriptedModel::new(
        ModelCapabilities::text_only(),
        ModelRequest {
            model: model.clone(),
            messages: vec![Message::user("Check order A-104")],
        },
        ModelResponse {
            model: model.clone(),
            content: vec![
                ContentBlock::text("A-104"),
                ContentBlock::text("processing"),
            ],
            usage: Some(Usage {
                input_tokens: 5,
                output_tokens: 2,
            }),
        },
    );
    let mut request = ModelRequest {
        model,
        messages: vec![Message::user("Check order A-104")],
    };

    let response = invoke(&fixture, &request).await?;
    assert_eq!(fixture.invocations(), 1);
    assert_eq!(response.model.as_str(), "fixture-status");
    assert_eq!(
        response.content,
        [
            ContentBlock::text("A-104"),
            ContentBlock::text("processing")
        ]
    );
    assert_eq!(
        response.usage,
        Some(Usage {
            input_tokens: 5,
            output_tokens: 2
        })
    );
    println!("A-104 response: {response:?}");

    request.messages = vec![Message::user("Check order B-999")];
    assert!(matches!(
        invoke(&fixture, &request).await,
        Err(ModelError::Adapter(_))
    ));
    Ok(())
}

#[tokio::test]
async fn unsupported_input() -> Result<(), ModelError> {
    use ironweave::{ContentKind, Role};

    let model = ModelId::from_config(Some("fixture-text"))?;
    let request = ModelRequest {
        model: model.clone(),
        messages: vec![
            Message::user("Check order A-104"),
            Message {
                role: Role::User,
                content: vec![
                    ContentBlock::text("Here is the order confirmation."),
                    ContentBlock::Image {
                        media_type: "image/png".into(),
                        data: vec![1, 2, 3],
                    },
                ],
            },
        ],
    };
    let reply = ModelResponse {
        model,
        content: vec![ContentBlock::text("received")],
        usage: None,
    };
    let fixture = ScriptedModel::new(
        ModelCapabilities::text_only(),
        request.clone(),
        reply.clone(),
    );

    let result = invoke(&fixture, &request).await;
    println!(
        "image request: {result:?}, handler invocations={}",
        fixture.invocations()
    );
    assert!(matches!(
        result,
        Err(ModelError::UnsupportedCapability {
            kind: ContentKind::Image
        })
    ));
    assert_eq!(fixture.invocations(), 0);

    // The same input can be dispatched when the model supports its content kinds.
    let multimodal = ScriptedModel::new(
        ModelCapabilities {
            input_kinds: vec![ContentKind::Text, ContentKind::Image],
        },
        request.clone(),
        reply,
    );
    assert_eq!(invoke(&multimodal, &request).await?.usage, None);
    assert_eq!(multimodal.invocations(), 1);

    for config in [None, Some("  ")] {
        let configured = ModelId::from_config(config);
        println!("model setting {config:?}: {configured:?}");
        assert!(matches!(
            configured,
            Err(ModelError::MissingConfiguration { field: "model" })
        ));
    }
    Ok(())
}

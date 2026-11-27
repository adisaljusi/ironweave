#[path = "composition/model.rs"]
mod model;

use futures_util::{StreamExt, pin_mut};
use ironweave::composition::{
    Binding, BindingError, Bindings, Prompt, PromptPart, PromptWorkflow, TextPart, WorkflowError,
    WorkflowEvent,
};
use ironweave::{ContentBlock, Message, ModelError, ModelEvent, ModelId, ModelResponse, Role};
use ironweave_runtime::{
    GraphBuilder, NodeOutput, RunError, RunIdentity, RunLimits, RunStatus, State,
};
use model::OrderModel;
use std::{
    num::{NonZeroUsize, ParseIntError},
    sync::{Arc, atomic::Ordering},
};

fn message(role: Role, text: &str) -> Message {
    Message {
        role,
        content: vec![ContentBlock::text(text)],
    }
}

fn template() -> Prompt {
    Prompt(vec![
        PromptPart::Text {
            role: Role::System,
            parts: vec![TextPart::Literal("Read the order".into())],
        },
        PromptPart::History("history".into()),
        PromptPart::Text {
            role: Role::User,
            parts: vec![
                TextPart::Literal("Order ".into()),
                TextPart::Variable("order".into()),
            ],
        },
    ])
}

fn input(order: &str) -> Bindings {
    Bindings::from([
        (
            "history".into(),
            Binding::Messages(vec![
                Message::user("Previous order"),
                message(Role::Assistant, "Delivered"),
            ]),
        ),
        ("order".into(), Binding::Text(order.into())),
    ])
}

#[tokio::test(start_paused = true)]
async fn ordered_batch() {
    let messages = template().render(&input("101")).unwrap();
    assert_eq!(
        messages,
        [
            message(Role::System, "Read the order"),
            Message::user("Previous order"),
            message(Role::Assistant, "Delivered"),
            Message::user("Order 101"),
        ]
    );
    println!("history and rendered input: {messages:?}");

    let model = OrderModel::default();
    let flow = workflow();
    let items = flow
        .batch(
            &model,
            &[input("101"), input("202"), input("303")],
            NonZeroUsize::new(2).unwrap(),
        )
        .await;
    let values = items.into_iter().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(values, [101, 202, 303]);
    let completion = model.completed.lock().unwrap().clone();
    assert_eq!(completion, ["202", "303", "101"]);
    assert_eq!(model.peak.load(Ordering::SeqCst), 2);
    assert_eq!(model.calls.load(Ordering::SeqCst), 3);
    println!("completion order {completion:?}, input-order results {values:?}, peak=2, calls=3");

    let bound = input("707");
    let events = flow.stream(&model, &bound).unwrap();
    pin_mut!(events);
    assert!(
        matches!(events.next().await, Some(Ok(WorkflowEvent::Delta(ModelEvent::TextDelta { delta, .. }))) if delta == "7")
    );
    assert!(matches!(
        events.next().await,
        Some(Ok(WorkflowEvent::Parsed(707)))
    ));
    assert!(events.next().await.is_none());
    assert_eq!(model.streams.load(Ordering::SeqCst), 1);
    assert_eq!(model.calls.load(Ordering::SeqCst), 3);
    println!("streamed text fragment 7, parsed completion 707, streams=1");
    graph_fan_out().await;
}

fn parse_order(response: ModelResponse) -> Result<u32, ParseIntError> {
    let [ContentBlock::Text(order)] = &response.content[..] else {
        panic!("expected text")
    };
    order.parse()
}

fn workflow() -> PromptWorkflow<impl Fn(ModelResponse) -> Result<u32, ParseIntError>> {
    PromptWorkflow {
        prompt: template(),
        model: ModelId::from_config(Some("orders")).unwrap(),
        options: Default::default(),
        parser: parse_order,
    }
}

#[tokio::test(start_paused = true)]
async fn invalid_binding() {
    let model = OrderModel::default();
    let flow = workflow();
    let mut missing = input("1");
    missing.remove("order");
    let mut unknown = input("2");
    unknown.insert("typo".into(), Binding::Text("oops".into()));
    let mut wrong = input("3");
    wrong.insert("history".into(), Binding::Text("flattened".into()));
    for (input, expected) in [
        (missing, BindingError::Missing("order".into())),
        (unknown, BindingError::Unknown("typo".into())),
        (wrong, BindingError::ExpectedHistory("history".into())),
    ] {
        assert!(
            matches!(flow.invoke(&model, &input).await, Err(WorkflowError::Binding(e)) if e == expected)
        );
        assert!(matches!(flow.stream(&model, &input), Err(e) if e == expected));
    }
    assert_eq!(model.calls.load(Ordering::SeqCst), 0);
    assert_eq!(model.streams.load(Ordering::SeqCst), 0);
    println!("missing, unknown and wrong-kind bindings: zero model calls");

    let results = flow
        .batch(
            &model,
            &[input("11"), input("bad"), input("33")],
            NonZeroUsize::new(2).unwrap(),
        )
        .await;
    assert!(matches!(
        &results[..],
        [Ok(11), Err(WorkflowError::Parse(_)), Ok(33)]
    ));
    assert_eq!(model.calls.load(Ordering::SeqCst), 3);
    println!("per-input results {results:?}, model calls=3");
    let bound = input("cut");
    let events = flow.stream(&model, &bound).unwrap();
    pin_mut!(events);
    assert!(matches!(
        events.next().await,
        Some(Ok(WorkflowEvent::Delta(_)))
    ));
    assert!(matches!(
        events.next().await,
        Some(Err(WorkflowError::Model(
            ModelError::InvalidResponse { .. }
        )))
    ));
    assert!(events.next().await.is_none());
    println!("incomplete stream returned a model error after the first delta");
}

async fn graph_fan_out() {
    let mut builder = GraphBuilder::new("order-prompt", "v1");
    builder
        .node("dispatch", ["first", "second"], |_| async {
            Ok(NodeOutput::route(["first", "second"]))
        })
        .unwrap();
    let model = Arc::new(OrderModel::default());
    let flow = Arc::new(workflow());
    for (name, order) in [("first", "41"), ("second", "82")] {
        let (model, flow) = (model.clone(), flow.clone());
        builder
            .node(name, [], move |_| {
                let (model, flow) = (model.clone(), flow.clone());
                async move {
                    let value = flow
                        .invoke(model.as_ref(), &input(order))
                        .await
                        .map_err(|e| RunError::Node(e.to_string()))?;
                    Ok(NodeOutput {
                        writes: State::from([(name.into(), value)]),
                        next: vec![],
                    })
                }
            })
            .unwrap();
    }
    let graph = builder.compile("dispatch").unwrap();
    let identity = RunIdentity {
        thread: "support".into(),
        run: "orders".into(),
        parent: None,
    };
    let limits = RunLimits {
        concurrency: NonZeroUsize::new(2).unwrap(),
        ..Default::default()
    };
    let snapshot = graph.start(identity, State::new(), limits).0.wait().await;
    assert_eq!(snapshot.status, RunStatus::Succeeded);
    assert_eq!(
        *snapshot.state,
        State::from([("first".into(), 41), ("second".into(), 82)])
    );
    assert_eq!(model.calls.load(Ordering::SeqCst), 2);
    println!("public graph fan-out parsed {:?}, calls=2", snapshot.state);
}

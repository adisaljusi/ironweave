A caller assigns the input and budget for each child. The returned records
contain the final summaries and the IDs of the graphs that produced them.

```rust
use ironweave::{agent::{Agent, RunIdentity}, harness::*, *};
use ironweave_testkit::ScriptedModel;
use std::{collections::BTreeMap, sync::Arc};

# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let model = ModelId::from_config(Some("support"))?;
let prompt = "Check the shipment";
let input = "Order 42";
let expected = ModelRequest {
    model: model.clone(),
    messages: vec![
        Message { role: Role::System, content: vec![ContentBlock::text(prompt)] },
        Message::user(input),
    ],
    options: Default::default(),
};
let adapter = ScriptedModel::new(
    ModelCapabilities {
        input_kinds: vec![ContentKind::Text],
        streaming: false, tool_calling: false, structured_output: false,
    },
    expected,
    ModelResponse { model: model.clone(), content: vec![ContentBlock::text("Delivered")],
        usage: None, provider_metadata: Default::default() },
);
let shipping = Specialist::new(Agent::new(Arc::new(adapter), ToolRegistry::default()),
    model, prompt, ToolContext::new("customer", [] as [&str; 0]));
let parent = RunIdentity { thread: "support".into(), run: "order-42".into(), parent: None };
let mut harness = Harness::new(parent, Budget::new(1, 0),
    BTreeMap::from([("shipping".into(), shipping)]));
harness.handoff("shipping")?;
let children = harness.next_turn(input, Budget::new(1, 0), None)?.wait().await?;
assert_eq!(children[0].summary, "Delivered");
assert_eq!(children[0].identity.parent.as_deref(), Some("order-42"));
# Ok(())
# }
```

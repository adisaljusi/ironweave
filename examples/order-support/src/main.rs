mod agent;
use std::{env, error::Error};

use ironweave::{
    ContentBlock, Message, ModelCapabilities, ModelError, ModelId, ModelRequest, ModelResponse,
    invoke,
};
use ironweave_testkit::ScriptedModel;

fn order_fixture(model: &ModelId) -> ScriptedModel {
    ScriptedModel::new(
        ModelCapabilities::text_only(),
        ModelRequest {
            model: model.clone(),
            messages: vec![Message::user("What is the status of order A-104?")],
            options: Default::default(),
        },
        ModelResponse {
            model: model.clone(),
            provider_metadata: Default::default(),
            content: vec![
                ContentBlock::text("Order A-104 is "),
                ContentBlock::text("processing."),
            ],
            usage: None,
        },
    )
}

async fn order_status(order: &str) -> Result<ModelResponse, ModelError> {
    let model = ModelId::from_config(Some("scripted-order-status"))?;
    let adapter = order_fixture(&model);
    let request = ModelRequest {
        model,
        options: Default::default(),
        messages: vec![Message::user(format!(
            "What is the status of order {order}?"
        ))],
    };
    invoke(&adapter, &request).await
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    if let [mode, path] = env::args_os().skip(1).collect::<Vec<_>>().as_slice() {
        if mode == "--recovery" {
            return order_support::recovery::demo(std::path::Path::new(path)).await;
        }
    }
    if env::args_os().skip(1).eq(["--agent"]) {
        return agent::run().await;
    }
    if !env::args_os().skip(1).eq(["--scripted"]) {
        return Err("usage: order-support --scripted | --agent | --recovery DIRECTORY".into());
    }
    let response = order_status("A-104").await?;
    println!("Model: {}", response.model.as_str());
    for block in response.content {
        match block {
            ContentBlock::Text(text) => print!("{text}"),
            ContentBlock::Image { media_type, .. } => print!("[{media_type}]"),
            ContentBlock::Refusal(reason) => print!("{reason}"),
            ContentBlock::ToolCall { name, .. } => print!("[tool call: {name}]"),
            ContentBlock::ToolResult { output, .. } => print!("{output}"),
            ContentBlock::HostedTool { provider, kind, .. }
            | ContentBlock::ProviderExtension { provider, kind, .. } => {
                print!("[{provider}/{kind}]")
            }
        }
    }
    println!();
    Ok(())
}

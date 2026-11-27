use ironweave::{
    ContentBlock, Message, ModelAdapter, ModelCapabilities, ModelId, ModelRequest, invoke,
};
use ironweave_anthropic::{AnthropicMessages, MessagesConfig};
use ironweave_openai::{OpenAiResponses, ResponsesConfig};
use std::error::Error;

pub async fn smoke(provider: &str, selected_model: &str) -> Result<(), Box<dyn Error>> {
    let model = ModelId::from_config(Some(selected_model))?;
    let credential = match provider {
        "openai" => "OPENAI_API_KEY",
        "anthropic" => "ANTHROPIC_API_KEY",
        _ => return Err("expected provider openai or anthropic".into()),
    };
    let key = std::env::var(credential)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("missing {credential}; live smoke was not run"))?;
    let capabilities = ModelCapabilities::text_only();
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    let adapter: Box<dyn ModelAdapter> = if provider == "openai" {
        Box::new(OpenAiResponses::new(
            client.build()?,
            ResponsesConfig {
                endpoint: "https://api.openai.com/v1/responses",
                api_key: &key,
                model: model.clone(),
                capabilities,
            },
        )?)
    } else {
        Box::new(AnthropicMessages::new(
            client,
            MessagesConfig {
                endpoint: "https://api.anthropic.com/v1/messages",
                api_key: &key,
                model: model.clone(),
                capabilities,
            },
        )?)
    };
    let request = ModelRequest {
        model,
        messages: vec![Message::user("Reply with the order identifier A-104.")],
        options: Default::default(),
    };
    let reply = invoke(adapter.as_ref(), &request).await?;
    if !reply
        .content
        .iter()
        .any(|block| matches!(block, ContentBlock::Text(s) if s.contains("A-104")))
    {
        return Err("live response omitted the requested order identifier".into());
    }
    println!(
        "Live text smoke succeeded for {provider}, requested {selected_model}, returned {}",
        reply.model.as_str()
    );
    Ok(())
}

use ironweave_core::{
    ContentBlock, Message, ModelAdapter, ModelCapabilities, ModelError, ModelFuture, ModelId,
    ModelRequest, ModelResponse, Role,
};
use serde_json::{Value, json};
pub struct LocalJudge(pub ModelCapabilities);
impl ModelAdapter for LocalJudge {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.0)
    }
    fn generate<'a>(&'a self, req: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async {
            let Some(Message {
                role: Role::User,
                content,
            }) = req.messages.last()
            else {
                return Err(ModelError::ProviderFailed);
            };
            let [ContentBlock::Text(text)] = content.as_slice() else {
                return Err(ModelError::ProviderFailed);
            };
            let task: Value = serde_json::from_str(text).unwrap();
            if task["input"] == "delivery note changes" {
                return Err(ModelError::RateLimited);
            }
            let score = if task["output"] == task["reference"] {
                100
            } else {
                0
            };
            Ok(ModelResponse {
                model: req.model.clone(),
                content: vec![ContentBlock::text(json!({"score":score}).to_string())],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}

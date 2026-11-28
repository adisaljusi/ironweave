use super::*;

/// Compress older history once on entry, consuming one model call. Retain the most
/// recent messages and keep tool results together with the assistant that requested them.
pub struct SummarizeHistory {
    keep_recent: usize,
    target: Target,
}
impl SummarizeHistory {
    pub fn new(keep_recent: usize, model: ModelId, adapter: Arc<dyn ModelAdapter>) -> Self {
        Self {
            keep_recent,
            target: (model, adapter),
        }
    }
}
impl Middleware for SummarizeHistory {
    fn before_run<'a>(
        &'a self,
        ctx: &'a PolicyContext,
        call: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        Box::pin(async move {
            let history = &mut call.request.messages;
            let mut end = history.len().saturating_sub(self.keep_recent);
            while end > 0 && history.get(end).is_some_and(|m| m.role == Role::Tool) {
                end -= 1;
            }
            if end == 0 {
                return Ok(());
            }
            let mut messages = vec![Message {
                role: Role::System,
                content: vec![ContentBlock::text(
                    "Summarize the following conversation for continuation. Preserve relevant facts, outstanding questions and completed actions.",
                )],
            }];
            messages.extend_from_slice(&history[..end]);
            let request = ModelRequest {
                model: self.target.0.clone(),
                messages,
                options: Default::default(),
            };
            ctx.reserve_model().await?;
            let response = invoke(self.target.1.as_ref(), &request).await?;
            if response.content.is_empty()
                || !response
                    .content
                    .iter()
                    .all(|b| matches!(b, ContentBlock::Text(_)))
            {
                return Err(ModelError::InvalidResponse {
                    reason: "expected a text summary",
                }
                .into());
            }
            history.splice(
                ..end,
                [Message {
                    role: Role::Assistant,
                    content: response.content,
                }],
            );
            Ok(())
        })
    }
}

/// Replace a configured literal in conversation text, tool-result text and JSON string
/// values before run entry and model dispatch. Binary image data and call IDs are preserved.
pub struct RedactText {
    literal: String,
    replacement: String,
}
impl RedactText {
    pub fn new(literal: &str, replacement: &str) -> Result<Self, ModelError> {
        if literal.is_empty() || replacement.contains(literal) {
            return Err(ModelError::InvalidRequest {
                reason: "redaction needs a nonempty literal absent from the replacement",
            });
        }
        Ok(Self {
            literal: literal.into(),
            replacement: replacement.into(),
        })
    }
    fn text(&self, text: &mut String) {
        if text.contains(&self.literal) {
            *text = text.replace(&self.literal, &self.replacement);
        }
    }
    fn json(&self, value: &mut Value) {
        match value {
            Value::String(text) => self.text(text),
            Value::Array(values) => values.iter_mut().for_each(|v| self.json(v)),
            Value::Object(map) => map.values_mut().for_each(|v| self.json(v)),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    fn apply(&self, call: &mut ModelCall) {
        for block in call
            .request
            .messages
            .iter_mut()
            .flat_map(|m| &mut m.content)
        {
            match block {
                ContentBlock::Text(text)
                | ContentBlock::Refusal(text)
                | ContentBlock::ToolResult { output: text, .. } => self.text(text),
                ContentBlock::ToolCall {
                    arguments: data, ..
                }
                | ContentBlock::HostedTool { data, .. }
                | ContentBlock::ProviderExtension { data, .. } => self.json(data),
                ContentBlock::Image { .. } => {}
            }
        }
    }
}
impl Middleware for RedactText {
    fn before_run<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        self.apply(call);
        Box::pin(async { Ok(()) })
    }
    fn before_model<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: &'a mut ModelCall,
    ) -> PolicyFuture<'a, ()> {
        self.apply(call);
        Box::pin(async { Ok(()) })
    }
}

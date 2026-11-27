//! Obtain a locally validated Rust value from a model.
use crate::{
    ContentBlock, Message, ModelAdapter, ModelError, ModelRequest, OutputSchema, Role, SchemaError,
    SchemaValidator, ToolDefinition,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{collections::BTreeSet, marker::PhantomData};

#[derive(Clone, Copy, Debug)]
pub enum StructuredStrategy {
    /// Require provider-enforced structured output.
    RequireNative,
    /// Request the record as a tool call, allowing validation feedback and correction.
    Tool,
}

#[derive(Debug, thiserror::Error)]
pub enum StructuredError {
    #[error("invalid output schema: {0}")]
    Schema(#[source] SchemaError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Invalid(#[from] InvalidOutput),
    #[error("model refused the structured response: {0}")]
    Refusal(String),
    #[error("structured output exhausted the budget after {calls} model calls")]
    Exhausted {
        calls: u64,
        #[source]
        last: Option<InvalidOutput>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum InvalidOutput {
    #[error("malformed JSON: {0}")]
    Json(#[source] serde_json::Error),
    #[error("validation failed: {0}")]
    Validation(#[source] SchemaError),
    #[error("could not decode the typed output: {0}")]
    Decode(#[source] serde_json::Error),
    #[error("{0}")]
    Shape(&'static str),
}

/// A compiled output schema that can be reused for multiple model calls.
///
/// ```
/// use ironweave::{ModelAdapter, ModelRequest};
/// use ironweave::structured::{StructuredError, StructuredOutput, StructuredStrategy};
/// use schemars::JsonSchema;
/// use serde::Deserialize;
///
/// #[derive(Deserialize, JsonSchema)]
/// #[serde(deny_unknown_fields)]
/// struct Order { id: String }
///
/// async fn order(model: &dyn ModelAdapter, request: ModelRequest) -> Result<Order, StructuredError> {
///     StructuredOutput::<Order>::new("order")?
///         .invoke(model, request, StructuredStrategy::Tool, 2)
///         .await
/// }
/// ```
pub struct StructuredOutput<T> {
    name: String,
    schema: Value,
    validator: SchemaValidator,
    output: PhantomData<fn() -> T>,
}

impl<T: JsonSchema + DeserializeOwned> StructuredOutput<T> {
    /// Derives the output schema from the Rust type and validates it before use.
    pub fn new(name: impl Into<String>) -> Result<Self, StructuredError> {
        let schema = schemars::schema_for!(T).to_value();
        Ok(Self {
            name: name.into(),
            validator: SchemaValidator::new(&schema).map_err(StructuredError::Schema)?,
            schema,
            output: PhantomData,
        })
    }

    /// Calls the selected model using the registered schema. A native response is final.
    /// The tool strategy can issue correction requests until the model-call budget is spent.
    /// Dropping this future drops the in-flight model call.
    pub async fn invoke(
        &self,
        adapter: &dyn ModelAdapter,
        mut request: ModelRequest,
        strategy: StructuredStrategy,
        model_call_budget: u64,
    ) -> Result<T, StructuredError> {
        if !request.options.tools.is_empty() || request.options.output_schema.is_some() {
            return Err(ModelError::InvalidRequest {
                reason: "structured output supplies its own tool or output schema",
            }
            .into());
        }
        match strategy {
            StructuredStrategy::RequireNative => {
                request.options.output_schema = Some(OutputSchema {
                    name: self.name.clone(),
                    schema: self.schema.clone(),
                    strict: true,
                });
            }
            StructuredStrategy::Tool => {
                request.options.tools.push(ToolDefinition {
                    name: self.name.clone(),
                    description: "Call this tool with the complete structured response.".into(),
                    parameters: self.schema.clone(),
                    strict: false,
                });
            }
        }
        let admit =
            |response: &crate::ModelResponse| self.parse(&response.content, strategy).is_ok();
        let mut last = None;
        for calls in 1..=model_call_budget {
            let response = crate::invoke_with_admission(adapter, &request, &admit).await?;
            match self.parse(&response.content, strategy) {
                Ok(value) => return Ok(value),
                Err(StructuredError::Invalid(error))
                    if matches!(strategy, StructuredStrategy::Tool) =>
                {
                    // Invalid call identities cannot be correlated with correction messages.
                    let reply = ToolReply::read(&response.content)?;
                    if calls < model_call_budget {
                        let correction =
                            reply.correction(format!("Call {} again. {}", self.name, error));
                        request.messages.extend([
                            Message {
                                role: Role::Assistant,
                                content: response.content,
                            },
                            correction,
                        ]);
                    }
                    last = Some(error);
                }
                Err(error) => return Err(error),
            }
        }
        Err(StructuredError::Exhausted {
            calls: model_call_budget,
            last,
        })
    }

    fn parse(
        &self,
        blocks: &[ContentBlock],
        strategy: StructuredStrategy,
    ) -> Result<T, StructuredError> {
        for block in blocks {
            if let ContentBlock::Refusal(reason) = block {
                return Err(StructuredError::Refusal(reason.clone()));
            }
        }
        let value = match strategy {
            StructuredStrategy::RequireNative => native_value(blocks)?,
            StructuredStrategy::Tool => ToolReply::read(blocks)?.arguments(&self.name)?.clone(),
        };
        Ok(self.decode(value)?)
    }

    fn decode(&self, value: Value) -> Result<T, InvalidOutput> {
        self.validator
            .validate(&value)
            .map_err(InvalidOutput::Validation)?;
        serde_json::from_value(value).map_err(InvalidOutput::Decode)
    }
}

pub(crate) fn native_value(blocks: &[ContentBlock]) -> Result<Value, InvalidOutput> {
    let mut text = String::new();
    for block in blocks {
        match block {
            ContentBlock::Text(part) => text.push_str(part),
            ContentBlock::HostedTool { .. } | ContentBlock::ProviderExtension { .. } => {}
            _ => {
                return Err(InvalidOutput::Shape(
                    "unexpected block in native structured output",
                ));
            }
        }
    }
    serde_json::from_str(&text).map_err(InvalidOutput::Json)
}

struct ToolCall<'a> {
    id: &'a str,
    name: &'a str,
    arguments: &'a Value,
}

struct ToolReply<'a>(Vec<ToolCall<'a>>);

impl<'a> ToolReply<'a> {
    fn read(blocks: &'a [ContentBlock]) -> Result<Self, InvalidOutput> {
        let mut calls = Vec::new();
        let mut ids = BTreeSet::new();
        for block in blocks {
            if let ContentBlock::ToolCall {
                call_id,
                name,
                arguments,
            } = block
            {
                if call_id.trim().is_empty() || !ids.insert(call_id) {
                    return Err(InvalidOutput::Shape(
                        "empty or duplicate output tool call ID",
                    ));
                }
                calls.push(ToolCall {
                    id: call_id,
                    name,
                    arguments,
                });
            }
        }
        Ok(Self(calls))
    }

    fn arguments(&self, expected_name: &str) -> Result<&'a Value, InvalidOutput> {
        match self.0.as_slice() {
            [call] if call.name == expected_name => Ok(call.arguments),
            [_] => Err(InvalidOutput::Shape("unexpected output tool name")),
            _ => Err(InvalidOutput::Shape(
                "expected exactly one output tool call",
            )),
        }
    }

    fn correction(self, feedback: String) -> Message {
        if self.0.is_empty() {
            return Message::user(feedback);
        }
        Message {
            role: Role::Tool,
            content: self
                .0
                .into_iter()
                .map(|call| ContentBlock::ToolResult {
                    call_id: call.id.to_owned(),
                    output: feedback.clone(),
                })
                .collect(),
        }
    }
}

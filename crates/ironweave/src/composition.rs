//! Render a fixed prompt from named text and message bindings.

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

use crate::{
    ContentBlock, Message, ModelAdapter, ModelError, ModelEvent, ModelId, ModelOptions,
    ModelRequest, ModelResponse, Role,
};
use futures_util::{Stream, StreamExt, stream};
use thiserror::Error;

pub type Bindings = BTreeMap<String, Binding>;

#[derive(Debug, Clone)]
pub enum Binding {
    Text(String),
    Messages(Vec<Message>),
}

#[derive(Debug, Clone)]
pub enum TextPart {
    Literal(String),
    Variable(String),
}

#[derive(Debug, Clone)]
pub enum PromptPart {
    Text {
        role: Role,
        parts: Vec<TextPart>,
    },
    /// Insert all messages from this binding in their original order.
    History(String),
}

#[derive(Debug, Clone)]
pub struct Prompt(pub Vec<PromptPart>);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BindingError {
    #[error("missing required binding {0}")]
    Missing(String),
    #[error("unknown binding {0}")]
    Unknown(String),
    #[error("expected a text binding for {0}")]
    ExpectedText(String),
    #[error("expected a message list for {0}")]
    ExpectedHistory(String),
}

impl Prompt {
    /// Substitutes each variable literally. Bound text is never reinterpreted as a template.
    pub fn render(&self, bindings: &Bindings) -> Result<Vec<Message>, BindingError> {
        let mut unused: BTreeSet<_> = bindings.keys().collect();
        let mut lookup = |name: &String| {
            unused.remove(name);
            bindings
                .get(name)
                .ok_or_else(|| BindingError::Missing(name.clone()))
        };
        let mut messages = Vec::new();
        for part in &self.0 {
            match part {
                PromptPart::History(name) => match lookup(name)? {
                    Binding::Messages(history) => messages.extend_from_slice(history),
                    Binding::Text(_) => return Err(BindingError::ExpectedHistory(name.clone())),
                },
                PromptPart::Text { role, parts } => {
                    let mut text = String::new();
                    for part in parts {
                        match part {
                            TextPart::Literal(literal) => text.push_str(literal),
                            TextPart::Variable(name) => match lookup(name)? {
                                Binding::Text(value) => text.push_str(value),
                                Binding::Messages(_) => {
                                    return Err(BindingError::ExpectedText(name.clone()));
                                }
                            },
                        }
                    }
                    messages.push(Message {
                        role: *role,
                        content: vec![ContentBlock::Text(text)],
                    });
                }
            }
        }
        if let Some(name) = unused.first() {
            return Err(BindingError::Unknown((*name).clone()));
        }
        Ok(messages)
    }
}

/// A fixed prompt, model configuration and caller-supplied response parser.
pub struct PromptWorkflow<P> {
    pub prompt: Prompt,
    pub model: ModelId,
    pub options: ModelOptions,
    pub parser: P,
}

/// The provider's incremental events, followed by the parser's terminal result.
#[derive(Debug)]
pub enum WorkflowEvent<T> {
    Delta(ModelEvent),
    Parsed(T),
}

#[derive(Debug, Error)]
pub enum WorkflowError<E> {
    #[error(transparent)]
    Binding(#[from] BindingError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("response parser failed: {0}")]
    Parse(#[source] E),
}

impl<P, T, E> PromptWorkflow<P>
where
    P: Fn(ModelResponse) -> Result<T, E>,
{
    fn request(&self, bindings: &Bindings) -> Result<ModelRequest, BindingError> {
        Ok(ModelRequest {
            messages: self.prompt.render(bindings)?,
            model: self.model.clone(),
            options: self.options.clone(),
        })
    }

    /// Renders before dispatch and parses the completed response.
    pub async fn invoke(
        &self,
        adapter: &dyn ModelAdapter,
        input: &Bindings,
    ) -> Result<T, WorkflowError<E>> {
        let response = crate::invoke(adapter, &self.request(input)?).await?;
        (self.parser)(response).map_err(WorkflowError::Parse)
    }

    /// Validates the bindings immediately and starts inference on the first poll.
    /// Dropping the stream drops the underlying model stream. A parse or model error is terminal.
    pub fn stream<'a>(
        &'a self,
        adapter: &'a dyn ModelAdapter,
        input: &Bindings,
    ) -> Result<
        impl Stream<Item = Result<WorkflowEvent<T>, WorkflowError<E>>> + use<'a, P, T, E>,
        BindingError,
    > {
        let request = self.request(input)?;
        Ok(async_stream::try_stream! {
            let mut events = crate::stream(adapter, &request)?;
            loop {
                let event = events.next().await.ok_or(ModelError::InvalidResponse {
                    reason: "model stream ended before completion",
                })??;
                match event {
                    ModelEvent::Completed(response) => {
                        yield WorkflowEvent::Parsed((self.parser)(response).map_err(WorkflowError::Parse)?);
                        break;
                    }
                    delta => yield WorkflowEvent::Delta(delta),
                }
            }
        })
    }

    /// Returns one outcome at each input's original index. A failed item does not cancel siblings.
    /// Dropping the batch drops its in-flight calls and leaves queued inputs undispatched.
    pub async fn batch(
        &self,
        adapter: &dyn ModelAdapter,
        inputs: &[Bindings],
        concurrency: NonZeroUsize,
    ) -> Vec<Result<T, WorkflowError<E>>> {
        let mut results = stream::iter(inputs.iter().enumerate())
            .map(|(index, input)| async move { (index, self.invoke(adapter, input).await) })
            .buffer_unordered(concurrency.get())
            .collect::<Vec<_>>()
            .await;
        results.sort_unstable_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, result)| result).collect()
    }
}

use crate::{Chunk, Citation, Metadata};
use ironweave::{
    ContentBlock, ModelAdapter, ModelId, ModelResponse, Role,
    composition::{Binding, Bindings, Prompt, PromptPart, PromptWorkflow, TextPart, WorkflowError},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CitedAnswer {
    Supported {
        citation: Citation,
        quote: String,
        metadata: Metadata,
    },
    EmptyEvidence,
    InvalidEvidence,
}

#[derive(Deserialize)]
struct Selection {
    citation: Citation,
    quote: String,
}

pub(crate) async fn answer(
    model: (&dyn ModelAdapter, &ModelId),
    question: &str,
    passages: &[Chunk],
) -> Result<CitedAnswer, WorkflowError<serde_json::Error>> {
    if passages.is_empty() {
        return Ok(CitedAnswer::EmptyEvidence);
    }
    if passages.iter().any(|p| !p.has_provenance()) {
        return Ok(CitedAnswer::InvalidEvidence);
    }
    let prompt = Prompt(vec![
        PromptPart::Text {
            role: Role::System,
            parts: vec![TextPart::Literal(
                "Answer the question by selecting a verbatim quote from one of the supplied passages. Return JSON with its citation and quote. Return null if unsupported.".into(),
            )],
        },
        PromptPart::Text { role: Role::User, parts: vec![TextPart::Variable("question".into())] },
        PromptPart::Text { role: Role::User, parts: vec![TextPart::Variable("passages".into())] },
    ]);
    let bindings = Bindings::from([
        ("question".into(), Binding::Text(question.into())),
        (
            "passages".into(),
            Binding::Text(serde_json::to_string(passages).map_err(WorkflowError::Parse)?),
        ),
    ]);
    let generate = PromptWorkflow {
        prompt,
        model: model.1.clone(),
        options: Default::default(),
        parser: |response: ModelResponse| -> Result<Option<Selection>, serde_json::Error> {
            match response.content.as_slice() {
                [ContentBlock::Text(text)] => Ok(serde_json::from_str(text).ok().flatten()),
                _ => Ok(None),
            }
        },
    };
    let Some(selection) = generate.invoke(model.0, &bindings).await? else {
        return Ok(CitedAnswer::InvalidEvidence);
    };
    let mut cited = passages
        .iter()
        .filter(|chunk| chunk.citation == selection.citation);
    let Some(chunk) = cited.next() else {
        return Ok(CitedAnswer::InvalidEvidence);
    };
    if cited.next().is_some()
        || selection.quote.trim().is_empty()
        || !chunk.text.contains(&selection.quote)
    {
        return Ok(CitedAnswer::InvalidEvidence);
    }
    Ok(CitedAnswer::Supported {
        citation: chunk.citation.clone(),
        quote: selection.quote,
        metadata: chunk.metadata.clone(),
    })
}

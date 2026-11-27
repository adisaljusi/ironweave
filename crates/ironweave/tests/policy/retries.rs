use super::*;
use std::{collections::VecDeque, sync::Mutex};
struct Replies {
    capabilities: ModelCapabilities,
    replies: Mutex<VecDeque<Result<(), ModelError>>>,
    attempts: Mutex<Vec<ModelId>>,
}
impl ModelAdapter for Replies {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.capabilities)
    }
    fn generate<'a>(&'a self, req: &'a ModelRequest) -> ModelFuture<'a> {
        self.attempts.lock().unwrap().push(req.model.clone());
        Box::pin(async move {
            self.replies
                .lock()
                .unwrap()
                .pop_front()
                .expect("extra call")?;
            Ok(ModelResponse {
                model: req.model.clone(),
                content: vec![ContentBlock::text(req.model.as_str())],
                usage: None,
                provider_metadata: Default::default(),
            })
        })
    }
}
pub(super) async fn run() {
    for (name, replies, budget, expected) in [
        (
            "rate limited then success",
            vec![Err(ModelError::RateLimited), Ok(())],
            2,
            vec!["A", "A"],
        ),
        (
            "fallback after retries",
            vec![
                Err(ModelError::Transport),
                Err(ModelError::ProviderStatus { status: 503 }),
                Ok(()),
            ],
            3,
            vec!["A", "A", "B"],
        ),
        (
            "no fallback budget",
            vec![Err(ModelError::RateLimited), Err(ModelError::Transport)],
            2,
            vec!["A", "A"],
        ),
        (
            "no retry budget",
            vec![Err(ModelError::RateLimited)],
            1,
            vec!["A"],
        ),
        (
            "auth failure",
            vec![Err(ModelError::ProviderStatus { status: 401 })],
            5,
            vec!["A"],
        ),
        (
            "invalid response",
            vec![Err(ModelError::InvalidResponse {
                reason: "bad reply",
            })],
            5,
            vec!["A"],
        ),
    ] {
        let model = Arc::new(Replies {
            capabilities: ModelCapabilities::text_only(),
            replies: Mutex::new(replies.into()),
            attempts: Mutex::default(),
        });
        let agent = Agent::new(model.clone(), ToolRegistry::default()).with_middleware(Arc::new(
            RetryModel::new(1).with_fallback(id("B"), model.clone()),
        ));
        let mut cfg = config();
        cfg.model_call_budget = budget;
        let outcome = agent.invoke(request("A"), cfg).await;
        match name {
            "rate limited then success" | "fallback after retries" => {
                let outcome = outcome.unwrap();
                assert_eq!(outcome.model_calls, budget);
                assert_eq!(
                    outcome.messages.last().unwrap().content,
                    [ContentBlock::text(*expected.last().unwrap())]
                );
            }
            "auth failure" => assert!(matches!(
                outcome,
                Err(AgentError::Model(ModelError::ProviderStatus {
                    status: 401
                }))
            )),
            "invalid response" => assert!(matches!(
                outcome,
                Err(AgentError::Model(ModelError::InvalidResponse { .. }))
            )),
            _ => assert!(matches!(outcome, Err(AgentError::ModelCallBudget))),
        }
        assert_eq!(
            *model.attempts.lock().unwrap(),
            expected.iter().map(|s| id(s)).collect::<Vec<_>>(),
            "{name}"
        );
        println!("{name}: budget {budget}, actual model attempts {expected:?}");
    }
}

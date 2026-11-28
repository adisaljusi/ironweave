use super::*;

pub(super) async fn run() {
    use ironweave_runtime::{MemoryCheckpoints, ThreadKey};

    struct Hold;
    impl Middleware for Hold {
        fn before_run<'a>(
            &'a self,
            _: &'a PolicyContext,
            _: &'a mut ModelCall,
        ) -> PolicyFuture<'a, ()> {
            Box::pin(std::future::pending())
        }
    }

    struct Parent;
    impl Middleware for Parent {
        fn before_model<'a>(
            &'a self,
            ctx: &'a PolicyContext,
            call: &'a mut ModelCall,
        ) -> PolicyFuture<'a, ()> {
            call.request
                .messages
                .push(Message::user(ctx.identity().parent.as_deref().unwrap()));
            Box::pin(async { Ok(()) })
        }
    }

    let mut expected = request("A");
    expected.messages.push(Message::user("original-parent"));
    let response = ModelResponse {
        model: id("A"),
        content: vec![ContentBlock::text("matched parent")],
        usage: None,
        provider_metadata: Default::default(),
    };
    let model = Arc::new(ironweave_testkit::ScriptedModel::new(
        ModelCapabilities::text_only(),
        expected,
        response,
    ));
    let definition = AgentDefinition::new("orders", "1", "1", move |_| {
        Ok(Agent::new(model.clone(), ToolRegistry::default()))
    });
    let store = Arc::new(MemoryCheckpoints::default());
    let key = ThreadKey::new("tenant", "orders");
    let mut first = config();
    first.identity.parent = Some("original-parent".into());
    first.middleware.push(Arc::new(Hold));
    let run = definition
        .start(store.clone(), key.clone(), request("A"), first)
        .await
        .unwrap();
    assert!(matches!(
        run.wait_until(async {}).await,
        Err(AgentError::Run(ironweave_runtime::RunError::Cancelled))
    ));

    let mut replacement = config();
    replacement.identity.parent = Some("replacement-parent".into());
    replacement.middleware.push(Arc::new(Parent));
    let outcome = definition
        .resume(store, key, replacement)
        .await
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert!(
        matches!(outcome, DurableAgentOutcome::Completed(_)),
        "{outcome:?}"
    );
}

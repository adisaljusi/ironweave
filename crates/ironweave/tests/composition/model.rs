use futures_util::stream;
use ironweave::{
    ContentBlock, ModelAdapter, ModelCapabilities, ModelError, ModelEvent, ModelFuture, ModelId,
    ModelRequest, ModelResponse, ModelStream,
};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

pub(super) struct OrderModel {
    pub(super) calls: AtomicUsize,
    pub(super) streams: AtomicUsize,
    active: AtomicUsize,
    pub(super) peak: AtomicUsize,
    pub(super) completed: Mutex<Vec<String>>,
    capabilities: ModelCapabilities,
}

impl Default for OrderModel {
    fn default() -> Self {
        Self {
            calls: Default::default(),
            streams: Default::default(),
            active: Default::default(),
            peak: Default::default(),
            completed: Default::default(),
            capabilities: ModelCapabilities {
                streaming: true,
                ..ModelCapabilities::text_only()
            },
        }
    }
}

fn response(request: &ModelRequest) -> ModelResponse {
    let [ContentBlock::Text(query)] = &request.messages.last().unwrap().content[..] else {
        panic!("expected text");
    };
    let order = query.strip_prefix("Order ").unwrap();
    ModelResponse {
        model: request.model.clone(),
        content: vec![ContentBlock::text(order)],
        usage: None,
        provider_metadata: Default::default(),
    }
}

impl ModelAdapter for OrderModel {
    fn capabilities(&self, _: &ModelId) -> Result<&ModelCapabilities, ModelError> {
        Ok(&self.capabilities)
    }

    fn generate<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let reply = response(request);
            let [ContentBlock::Text(order)] = &reply.content[..] else {
                panic!("expected text")
            };
            self.peak.fetch_max(
                self.active.fetch_add(1, Ordering::SeqCst) + 1,
                Ordering::SeqCst,
            );
            // Tokio's paused clock advances only once all ready work has been polled.
            let delay = match order.as_str() {
                "101" => 30,
                "202" => 2,
                _ => 1,
            };
            tokio::time::sleep(Duration::from_millis(delay)).await;
            self.active.fetch_sub(1, Ordering::SeqCst);
            self.completed.lock().unwrap().push(order.clone());
            Ok(reply)
        })
    }

    fn stream<'a>(&'a self, request: &'a ModelRequest) -> Result<ModelStream<'a>, ModelError> {
        self.streams.fetch_add(1, Ordering::SeqCst);
        let reply = response(request);
        let mut events = vec![Ok(ModelEvent::TextDelta {
            output_index: 0,
            content_index: 0,
            delta: "7".into(),
        })];
        if reply.content != [ContentBlock::text("cut")] {
            events.push(Ok(ModelEvent::Completed(reply)));
        }
        Ok(Box::pin(stream::iter(events)))
    }
}

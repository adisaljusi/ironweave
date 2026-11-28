//! The graph's bounded observer detaches execution from database backpressure.
use ironweave_postgres::{LIVE_BATCH_LIMIT, LIVE_TEXT_BYTES, Lease, LiveFrame};
use ironweave_runtime::{Event, EventKind, Lagged, Observer, RecoveryError};
use serde_json::Value;
use std::{num::NonZeroUsize, time::Duration};

pub(super) async fn relay(lease: &Lease, mut observer: Observer<Value>, capacity: NonZeroUsize) {
    let mut writer = Writer {
        lease,
        capacity,
        frames: Vec::new(),
    };
    loop {
        let mut item = observer.recv().await;
        if matches!(item, Ok(None)) {
            return;
        }
        for i in 0..LIVE_BATCH_LIMIT {
            match item {
                Ok(Some(event)) => {
                    if !writer.event(event).await {
                        return;
                    }
                }
                Err(Lagged(_)) => {
                    if !writer.push(LiveFrame::Gap).await {
                        return;
                    }
                }
                Ok(None) => break,
            }
            if i + 1 == LIVE_BATCH_LIMIT || writer.frames.len() >= writer.limit() {
                break;
            }
            item = observer.try_recv();
        }
        if !writer.flush().await {
            return;
        }
    }
}
struct Writer<'a> {
    lease: &'a Lease,
    capacity: NonZeroUsize,
    frames: Vec<LiveFrame>,
}
impl Writer<'_> {
    fn limit(&self) -> usize {
        self.capacity.get().min(LIVE_BATCH_LIMIT)
    }
    async fn event(&mut self, event: Event<Value>) -> bool {
        let EventKind::Custom { node, payload } = event.kind else {
            return true;
        };
        if node != "model" || payload.get("kind").and_then(Value::as_str) != Some("text_delta") {
            return true;
        }
        let (Some(attempt), Some(output_index), Some(content_index), Some(mut delta)) = (
            payload["attempt"].as_u64(),
            payload["output_index"].as_u64(),
            payload["content_index"].as_u64(),
            payload["delta"].as_str(),
        ) else {
            return true;
        };
        while !delta.is_empty() {
            let mut end = delta.len().min(LIVE_TEXT_BYTES);
            while !delta.is_char_boundary(end) {
                end -= 1;
            }
            let (piece, rest) = delta.split_at(end);
            if !self
                .push(LiveFrame::Text {
                    attempt,
                    output_index,
                    content_index,
                    delta: piece.to_owned(),
                })
                .await
            {
                return false;
            }
            delta = rest;
        }
        true
    }
    async fn push(&mut self, frame: LiveFrame) -> bool {
        if self.frames.len() == self.limit() && !self.flush().await {
            return false;
        }
        self.frames.push(frame);
        true
    }
    async fn flush(&mut self) -> bool {
        if self.frames.is_empty() {
            return true;
        }
        let result = self.lease.publish_live(self.capacity, &self.frames).await;
        self.frames.clear();
        match result {
            Ok(()) => true,
            Err(RecoveryError::Conflict) => false,
            Err(_) => loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                match self
                    .lease
                    .publish_live(self.capacity, &[LiveFrame::Gap])
                    .await
                {
                    Ok(()) => return true,
                    Err(RecoveryError::Conflict) => return false,
                    Err(_) => {}
                }
            },
        }
    }
}

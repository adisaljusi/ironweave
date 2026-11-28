use super::{driver::Result, review::requests};
use ironweave::{ContentBlock, Message, Role};
use ironweave_runtime::{AgentBookkeeping, Checkpoint, Effect, Review};
use reservation_agent::receiver::Ledger;
use std::path::Path;

pub(crate) fn completed(
    dir: &Path,
    end: &Checkpoint,
    review: &Review,
    ledger: &Ledger,
) -> Result<()> {
    let row = &ledger.reservations[0];
    let Effect::Receipt { result, intent } = &end.effects[&review.call.id] else {
        panic!("missing receipt")
    };
    assert_eq!(intent.operation_key, row.delivery.key);
    assert_eq!(result["output"], row.receipt);
    assert_eq!(
        result["updates"],
        serde_json::json!({"reserved_quantity":2})
    );
    assert_eq!(end.state["updates"], result["updates"]);
    assert!(end.next.is_empty());
    let turns = requests(dir)?;
    assert_eq!(turns.len(), 2);
    let follow_up: Vec<Message> = serde_json::from_value(turns[1]["messages"].clone())?;
    let correlated = Message {
        role: Role::Tool,
        content: vec![ContentBlock::ToolResult {
            call_id: reservation_agent::CALL.into(),
            output: row.receipt.clone(),
        }],
    };
    assert_eq!(
        follow_up
            .iter()
            .filter(|m| m.role == Role::Tool)
            .collect::<Vec<_>>(),
        [&correlated]
    );
    let messages: Vec<Message> = serde_json::from_value(end.state["messages"].clone())?;
    assert_eq!(messages[..messages.len() - 1], follow_up);
    assert_eq!(
        messages.last().ok_or("missing final answer")?.content,
        [ContentBlock::text(format!(
            "Reserved stock: {}",
            row.receipt
        ))]
    );
    let Some(AgentBookkeeping::V1(allowance)) = &end.bookkeeping else {
        return Err("missing persisted allowance".into());
    };
    assert_eq!((allowance.model_calls, allowance.tool_calls), (2, 1));
    println!(
        "completed run {} call {} at revision {}, original opaque receipt {}, exact follow-up {:?}, ledger {:?}, logical tool charges 1",
        end.run, review.call.id, end.revision, row.receipt, correlated, ledger
    );
    Ok(())
}

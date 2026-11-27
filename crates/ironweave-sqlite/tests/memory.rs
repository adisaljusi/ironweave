#[path = "memory/conversation.rs"]
mod conversation;
use conversation::conversation_turn;
use ironweave_core::{ContentBlock, InMemoryStore, Message, Role};
use ironweave_sqlite::{SqliteCheckpoints, SqliteMemoryStore};
use ironweave_testkit::storage_contract::{namespaced_values, stale_checkpoint};
use std::error::Error;
use std::sync::Arc;

#[tokio::test]
async fn in_memory_namespace_contract() {
    let memory = Arc::new(InMemoryStore::default());
    namespaced_values(memory.clone()).await;
    stale_checkpoint(&ironweave_runtime::MemoryCheckpoints::default(), memory).await;
}

#[tokio::test]
async fn separate_history() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("chat.sqlite");
    let first = conversation_turn(&path, "A", "Deliver to the desk").await?;
    let second = conversation_turn(&path, "B", "Where is my delivery?").await?;
    let third = conversation_turn(&path, "A", "Confirm my delivery").await?;
    let desk = Message {
        role: Role::Assistant,
        content: vec![ContentBlock::text("desk")],
    };
    assert_eq!(first, [Message::user("Deliver to the desk"), desk.clone()]);
    assert_eq!(
        second,
        [Message::user("Where is my delivery?"), desk.clone()]
    );
    assert_eq!(
        third,
        [
            Message::user("Deliver to the desk"),
            desk.clone(),
            Message::user("Confirm my delivery"),
            desk
        ]
    );
    println!(
        "reopened SQLite per turn: A1={} messages, B1={} with recalled delivery, A2={} with original history",
        first.len(),
        second.len(),
        third.len()
    );
    Ok(())
}

#[tokio::test]
async fn isolated_memory() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("chat.sqlite");
    let memory = Arc::new(SqliteMemoryStore::open(&path).await?);
    let checkpoints = SqliteCheckpoints::open(&path).await?;
    namespaced_values(memory.clone()).await;
    stale_checkpoint(&checkpoints, memory).await;
    println!(
        "subject and tenant misses, JSON null preserved, stale A rejected, A revisions and B intact, delivery retained"
    );
    Ok(())
}

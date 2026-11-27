use ironweave_runtime::{CheckpointStore, GraphVersion, RecoveryError, ThreadKey};
use ironweave_sqlite::SqliteCheckpoints;
use serde_json::json;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

#[tokio::test]
async fn migrate_supported_file_and_preserve_future_bytes() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.sqlite");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let mut conn = SqliteConnection::connect_with(&options).await?;
    sqlx::raw_sql(include_str!("fixtures/checkpoints-v1.sql"))
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    let store = SqliteCheckpoints::open(&path).await?;
    let cp = store
        .resume(
            &ThreadKey::new("shop", "support"),
            &GraphVersion::new("orders/1", "order-state/1"),
        )
        .await?;
    assert_eq!(cp.completed["read"], json!({"id":"A-104"}));
    assert_eq!(cp.next, ["review"]);
    assert!(!cp.cancelled);
    assert_eq!(cp.parent, None);
    let owner = ThreadKey::new("shop", "support");
    assert_eq!(cp.owner, owner);
    assert_eq!(cp.interrupt.as_ref().unwrap().owner, owner);
    assert!(
        cp.decide(
            cp.interrupt.as_ref().unwrap(),
            ironweave_runtime::Decision::Approve,
            |v| Ok(v.clone())
        )
        .is_ok()
    );
    let other = ThreadKey::new("different-shop", "support");
    assert!(matches!(
        store.compare_and_swap(&other, 0, &cp).await,
        Err(RecoveryError::Conflict)
    ));
    let mut wrong = cp.advance()?;
    wrong.interrupt.as_mut().unwrap().owner = other;
    assert!(matches!(
        store.compare_and_swap(&owner, cp.revision, &wrong).await,
        Err(RecoveryError::Conflict)
    ));
    drop(store);
    let mut conn = SqliteConnection::connect_with(&options).await?;
    let format: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut conn)
        .await?;
    assert_eq!(format, 3);
    sqlx::query("PRAGMA user_version=99")
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    let before = std::fs::read(&path)?;
    assert!(matches!(
        SqliteCheckpoints::open(&path).await,
        Err(RecoveryError::Format(99))
    ));
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

use ironweave_postgres::{PgStore, RunStatus};
use ironweave_runtime::*;
use serde_json::json;
use sqlx::{PgPool, postgres::PgConnectOptions};
use std::{env, error::Error, fs, path::PathBuf, time::Duration};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let schema = env::var("PROBE_SCHEMA")?;
    assert!(
        schema.starts_with("iw_f2_")
            && schema
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    );
    let mode = env::args().nth(1).expect("phase");
    let url = env::var("IRONWEAVE_TEST_POSTGRES_URL")?;
    let admin = PgPool::connect(&url).await?;
    if mode == "drop" {
        sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
            .execute(&admin)
            .await?;
        let gone: bool = sqlx::query_scalar("SELECT to_regnamespace($1) IS NULL")
            .bind(&schema)
            .fetch_one(&admin)
            .await?;
        assert!(gone);
        println!("Dropped isolated test schema {schema}");
        return Ok(());
    }
    if mode == "seed" {
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await?;
    }
    let options = url
        .parse::<PgConnectOptions>()?
        .options([("search_path", schema.as_str())]);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_with(options)
        .await?;
    let db = PgStore::from_pool(pool.clone()).await?;
    let migrations: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
            .fetch_all(&pool)
            .await?;
    println!("schema={schema} mode={mode} actual_migrations={migrations:?}");
    phase(&db, &pool, migrations).await
}

fn file(name: &str) -> PathBuf {
    PathBuf::from(env::var_os("PROBE_FILES").unwrap()).join(name)
}
async fn history(pool: &PgPool) -> Result<String> {
    Ok(sqlx::query_scalar("SELECT md5(string_agg(snapshot::text,'|' ORDER BY tenant,thread,revision)) FROM iw_checkpoints").fetch_one(pool).await?)
}

#[cfg(feature = "before")]
async fn phase(db: &PgStore, pool: &PgPool, migrations: Vec<i64>) -> Result<()> {
    assert_eq!(migrations, [1]);
    for id in ["pending", "unknown", "complete"] {
        let key = ThreadKey::new("legacy-shop", id);
        let cp = Checkpoint::new_input(
            key.clone(),
            id,
            GraphVersion::new("orders/1", "order-state/1"),
            vec![],
        );
        db.submit(&cp, None).await?;
        let lease = db
            .claim("old-worker", Duration::from_secs(15))
            .await?
            .unwrap();
        let call = ProposedCall {
            id: "order-call".into(),
            tool: "write_order".into(),
            arguments: json!({"order":"A-104"}),
            resource_version: 7,
        };
        let next = if id == "pending" {
            cp.request_review("review-A", call)?
        } else {
            let mut next = cp.advance()?;
            let intent = Intent {
                operation_key: "old-receiver-key".into(),
                keyed: id == "complete",
                call,
            };
            let effect = if id == "unknown" {
                Effect::Reconcile(intent)
            } else {
                let original = json!({"receipt":"ORIGINAL/738","change":2});
                next.completed.insert("order-call".into(), original.clone());
                Effect::Receipt {
                    intent,
                    result: original,
                }
            };
            next.effects.insert("order-call".into(), effect);
            next
        };
        lease.compare_and_swap(&key, 1, &next).await?;
        lease
            .finish(
                2,
                if id == "complete" {
                    RunStatus::Completed
                } else {
                    RunStatus::Paused
                },
            )
            .await?;
        let row = db.run("legacy-shop", id).await?;
        fs::write(file(&format!("{id}.json")), serde_json::to_vec(&row)?)?;
        let snap = serde_json::to_value(db.load(&key).await?)?;
        assert!(snap.get("bookkeeping").is_none() && snap.get("decisions").is_none());
        println!(
            "old record={} checkpoint_revision={} status={:?}",
            id, row.revision, row.status
        );
    }
    let digest = history(pool).await?;
    fs::write(file("digest"), &digest)?;
    println!("historical snapshot payload digest in PostgreSQL={digest}");
    Ok(())
}

#[cfg(not(feature = "before"))]
async fn phase(db: &PgStore, pool: &PgPool, migrations: Vec<i64>) -> Result<()> {
    assert_eq!(migrations, [1, 2, 3]);
    let digest = history(pool).await?;
    assert_eq!(digest, fs::read_to_string(file("digest"))?);
    let persistence: String = sqlx::query_scalar(
        "SELECT relpersistence::text FROM pg_class WHERE oid='iw_live_frames'::regclass",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(persistence, "u");
    println!(
        "all six old checkpoint payloads unchanged; digest={digest}; live table persistence={persistence}"
    );
    for (id, want) in [
        ("pending", Some("awaiting_approval")),
        ("unknown", Some("reconciliation")),
        ("complete", None),
    ] {
        let old_reply: ironweave_client::RunRecord =
            serde_json::from_slice(&fs::read(file(&format!("{id}.json")))?)?;
        assert_eq!(old_reply.revision, 2);
        assert!(old_reply.error.is_none() && old_reply.pause_reason.is_none());
        let row = db.run("legacy-shop", id).await?;
        assert_eq!(row.pause_reason.as_deref(), want);
        let cp = db
            .load_revision(&ThreadKey::new("legacy-shop", id), 2)
            .await?;
        assert!(cp.bookkeeping.is_none() && cp.decisions.is_empty() && cp.charged_tools.is_empty());
        match id {
            "pending" => {
                let review = cp.interrupt.as_ref().unwrap();
                assert_eq!(review.call.resource_version, Some(7));
                assert_eq!(review.call.provider_call_id, None);
                db.decide(&row, review, Decision::Approve, |args| Ok(args.clone()))
                    .await?;
                assert_eq!(db.run("legacy-shop", id).await?.status, RunStatus::Queued);
                assert!(matches!(
                    db.load(&cp.owner).await?.effects["order-call"],
                    Effect::Ready(_)
                ));
            }
            "unknown" => assert!(
                matches!(&cp.effects["order-call"],Effect::Reconcile(i) if i.operation_key=="old-receiver-key" && i.call.resource_version==Some(7))
            ),
            "complete" => assert!(
                matches!(&cp.effects["order-call"],Effect::Receipt{result,..} if result==&json!({"receipt":"ORIGINAL/738","change":2}))
            ),
            _ => unreachable!(),
        }
        println!(
            "old wire reply decoded for {id}; outcome={:?}; pause_reason={want:?}; revision=2",
            row.status
        );
    }
    println!(
        "approved original numeric-version review at displayed revision, retained uncertain operation key, recovered original receipt"
    );
    Ok(())
}

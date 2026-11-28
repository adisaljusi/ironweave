use super::*;
use ironweave_postgres::LiveFrame;
use std::num::NonZeroUsize;

fn text_frame(delta: &str) -> LiveFrame {
    LiveFrame::Text {
        attempt: 1,
        output_index: 0,
        content_index: 0,
        delta: delta.into(),
    }
}

#[tokio::test]
async fn live_ring_overflow_reports_gap_and_revocation_fences_writer() {
    Fixture::scenario(async |f| {
        let db = &f.store;
        let cp = input("support-1");
        let row = db.submit(&cp, None).await.unwrap();
        let lease = db
            .claim("one", Duration::from_secs(10))
            .await
            .unwrap()
            .unwrap();
        let head = db.live_head(&row.tenant, &row.run).await.unwrap();
        let capacity = NonZeroUsize::new(2).unwrap();
        let (_, durable_cursor) = db.run_cursor(&row.tenant, &row.run).await.unwrap();
        lease
            .publish_live(capacity, &[text_frame("A"), text_frame("β")])
            .await
            .unwrap();
        lease
            .publish_live(capacity, &[text_frame("🍎")])
            .await
            .unwrap();
        let batch = db
            .live_after(&row.tenant, &row.run, head.epoch, head.sequence)
            .await
            .unwrap();
        assert!(batch.gap);
        assert_eq!(batch.frames, [text_frame("β"), text_frame("🍎")]);
        assert_eq!(batch.head.sequence, 3);
        assert_eq!(
            db.run_cursor(&row.tenant, &row.run).await.unwrap().1,
            durable_cursor
        );
        assert!(matches!(
            db.live_head("other", &row.run).await,
            Err(RecoveryError::Missing)
        ));
        assert!(matches!(
            lease
                .publish_live(capacity, &[text_frame(&"a".repeat(4097))])
                .await,
            Err(RecoveryError::Invalid(_))
        ));
        db.cancel(&db.run(&row.tenant, &row.run).await.unwrap())
            .await
            .unwrap();
        assert!(matches!(
            lease.publish_live(capacity, &[LiveFrame::Gap]).await,
            Err(RecoveryError::Conflict)
        ));
        let new = db
            .claim("two", Duration::from_secs(10))
            .await
            .unwrap()
            .unwrap();
        let batch = db
            .live_after(&row.tenant, &row.run, head.epoch, 0)
            .await
            .unwrap();
        assert!(batch.gap && batch.frames.is_empty());
        let saved = new.load(new.thread()).await.unwrap();
        new.finish(saved.revision, RunStatus::Cancelled)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM iw_live_frames")
            .fetch_one(&f.pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    })
    .await;
}
#[tokio::test]
async fn unavailable_live_ring_leaves_durable_claim_finish_and_cursor_intact() {
    Fixture::scenario(async |f| {
        let db = &f.store;
        let row = db.submit(&input("support-1"), None).await.unwrap();
        sqlx::query("DROP TABLE iw_live_frames")
            .execute(&f.pool)
            .await
            .unwrap();
        let lease = db
            .claim("one", Duration::from_secs(10))
            .await
            .unwrap()
            .unwrap();
        lease.complete(1).await.unwrap();
        let (done, cursor) = db.run_cursor(&row.tenant, &row.run).await.unwrap();
        assert_eq!(done.status, RunStatus::Completed);
        assert_eq!(cursor, 2);
        let journal = db.events(&row.tenant, &row.run, 1).await.unwrap();
        assert_eq!(journal.len(), 1);
        assert_eq!(journal[0].payload["kind"], "completed");
    })
    .await;
}

#[tokio::test]
async fn blocked_output_subscribers_release_durable_pool() {
    use futures_util::future::join_all;
    use std::time::Duration;

    super::Fixture::scenario(async |fixture| {
        let run = "contended-live-reads";
        fixture.store.submit(&super::input(run), None).await.unwrap();
        let locks = super::fixture::schema_pool(&fixture.schema).await;
        let mut blocker = locks.begin().await.unwrap();
        sqlx::query("LOCK TABLE iw_live_frames IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker).await.unwrap();

        // More subscribers than the fixture's four pooled connections contend for the ring.
        let readers = join_all((0..8).map(|i| async move {
            if i % 2 == 0 {
                fixture.store.live_head("reference", run).await.map(|_| ())
            } else {
                fixture.store.live_after("reference", run, 0, 0).await.map(|_| ())
            }
        }));
        let finished = tokio::time::timeout(Duration::from_secs(2), readers).await;
        let durable = tokio::time::timeout(Duration::from_secs(1), fixture.store.run_cursor("reference", run)).await;
        blocker.rollback().await.unwrap();
        locks.close().await;
        let results = finished.expect("subscribers occupied the shared pool until the ring lock was released");
        for result in results {
            let Err(ironweave_runtime::RecoveryError::Storage(error)) = result else {panic!("expected bounded PostgreSQL lock failure");};
            let database = error.downcast_ref::<sqlx::Error>().unwrap().as_database_error().unwrap();
            assert!(matches!(database.code().as_deref(),Some("55P03" | "57014")));
        }
        assert_eq!(durable.unwrap().unwrap().0.run, run);
        println!("eight contended head/poll reads timed out while the ring remained locked; durable cursor read succeeded through the four-connection pool");
    }).await;
}

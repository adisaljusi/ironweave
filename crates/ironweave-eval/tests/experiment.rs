mod support;
use ironweave_eval::{Archive, Assessment, Change, ExactMatch};
use ironweave_eval::{EvalError, Example, ReviewedSample, SampleStatus, sample_channel};
use serde_json::json;
use std::num::NonZeroUsize;
use support::{Policies, dataset};

#[tokio::test]
async fn regression_detected() {
    let pinned = dataset();
    let baseline = Policies::new(true);
    let candidate = Policies::new(false);
    let directory = tempfile::tempdir().unwrap();
    // Optionally retain the same archive for a server/Studio replay.
    let archive_path = std::env::var_os("IRONWEAVE_EVAL_REPLAY_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| directory.path().to_path_buf());
    let archive = Archive::new(&archive_path);
    for (name, target) in [("baseline", &baseline), ("candidate", &candidate)] {
        let experiment = pinned
            .run(
                name,
                &target.config,
                |input| target.output(input),
                &ExactMatch,
            )
            .await
            .unwrap();
        archive.save(&experiment).unwrap();
    }
    let reopened = Archive::new(&archive_path);
    let rows = reopened.compare("shop", "baseline", "candidate").unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| (&*row.example_id, row.change))
            .collect::<Vec<_>>(),
        [
            ("order-return", Change::Unchanged),
            ("order-delivery", Change::Regressed)
        ]
    );
    assert_eq!(rows[0].baseline, Assessment::scored(100).unwrap());
    assert_eq!(rows[1].candidate, Assessment::scored(0).unwrap());
    println!(
        "pinned revision=1 {}",
        serde_json::to_string(&rows).unwrap()
    );

    let (mut sampler, mut reader) = sample_channel(
        "shop",
        NonZeroUsize::new(2).unwrap(),
        NonZeroUsize::new(1).unwrap(),
    );
    let raw = json!({"topic":"delivery","query":"note changes before dispatch","email":"SENSITIVE_CUSTOMER","note":"SENSITIVE_NOTE"});
    let mut sampled = None;
    // Complete three actual runs while the evaluation consumer is idle.
    for (run, expected) in [
        ("production", SampleStatus::Queued),
        ("second", SampleStatus::Skipped),
        ("third", SampleStatus::Full),
    ] {
        let (answer, span) = candidate.lookup(raw["query"].clone(), run).await;
        assert_eq!(
            sampler.offer(
                &span,
                raw.clone(),
                json!({"answer":answer,"auth":"SENSITIVE_TOKEN"})
            ),
            expected
        );
        if expected == SampleStatus::Queued {
            sampled = Some(span);
        }
    }
    let span = sampled.unwrap();
    let sample = reader
        .recv()
        .await
        .unwrap()
        .score(&ExactMatch, |input, output| {
            // Map the approved topic to a synthetic query. Free-form messages, identity,
            // and auth headers may never become regression data.
            if input["topic"] != "delivery" {
                return None;
            }
            Some(ReviewedSample {
                input: json!("note changes before dispatch"),
                output: output.get("answer")?.clone(),
                reference: pinned.examples()[1].reference.clone(),
            })
        })
        .await
        .unwrap();
    assert_eq!(sample.assessment(), &Assessment::scored(0).unwrap());
    let expanded = sample
        .promote(&pinned, "production-delivery", 100.try_into().unwrap())
        .unwrap();
    assert_eq!(expanded.revision(), 2);
    let replay = expanded
        .run(
            "expanded",
            &candidate.config,
            |v| candidate.output(v),
            &ExactMatch,
        )
        .await
        .unwrap();
    reopened.save(&replay).unwrap();
    let restored = Archive::new(&archive_path)
        .experiment("shop", "expanded")
        .unwrap();
    assert_eq!(
        restored.results["production-delivery"].assessment,
        Assessment::scored(0).unwrap()
    );
    assert_eq!(
        restored.dataset.examples()[2]
            .source
            .as_ref()
            .unwrap()
            .trace_id,
        span.trace_id
    );
    assert!(
        !serde_json::to_string(&restored)
            .unwrap()
            .contains("SENSITIVE_")
    );
    println!(
        "sampled trace={} revision={} examples={} promoted={} score={:?}",
        span.trace_id,
        restored.dataset.revision(),
        restored.results.len(),
        restored.dataset.examples()[2].id,
        restored.results["production-delivery"].assessment
    );
}

#[tokio::test]
async fn evaluation_failure() {
    use ironweave_core::{ModelCapabilities, ModelId};
    use ironweave_eval::{Dataset, ModelJudge};
    use support::judge::LocalJudge;
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::new(dir.path());
    let target = Policies::new(true);
    let first = dataset();
    let historic = first
        .run(
            "original",
            &target.config,
            |v| target.output(v),
            &ExactMatch,
        )
        .await
        .unwrap();
    archive.save(&historic).unwrap();
    let next = first
        .append(Example {
            id: "unreviewed".into(),
            input: json!("refund"),
            reference: None,
            source: None,
        })
        .unwrap();
    let adapter = LocalJudge(ModelCapabilities::text_only());
    let judge = ModelJudge::new(&adapter, ModelId::from_config(Some("fixture")).unwrap());
    let run = next
        .run("judged", &target.config, |v| target.output(v), &judge)
        .await
        .unwrap();
    archive.save(&run).unwrap();
    assert_eq!(
        run.results["order-return"].assessment,
        Assessment::scored(100).unwrap()
    );
    assert!(matches!(
        run.results["order-delivery"].assessment,
        Assessment::EvaluatorError { .. }
    ));
    assert!(matches!(
        run.results["unreviewed"].assessment,
        Assessment::Incomplete { .. }
    ));
    let scored = next
        .run("local", &target.config, |v| target.output(v), &ExactMatch)
        .await
        .unwrap();
    assert!(matches!(
        scored.results["unreviewed"].assessment,
        Assessment::Incomplete { .. }
    ));
    assert!(matches!(scored.compare(&run), Err(EvalError::Incompatible)));
    assert!(matches!(
        historic.compare(&scored),
        Err(EvalError::Incompatible)
    ));
    let changed = Policies::new(false);
    let attempt = first
        .run(
            "original",
            &changed.config,
            |v| changed.output(v),
            &ExactMatch,
        )
        .await
        .unwrap();
    assert!(matches!(archive.save(&attempt), Err(EvalError::Conflict)));
    assert!(matches!(
        run.compare(&run).unwrap()[1].change,
        Change::Unscored
    ));
    let conflicting = Dataset::new("shop", "order-support", next.examples().to_vec()).unwrap();
    assert!(matches!(
        archive.save_dataset(&conflicting),
        Err(EvalError::Conflict)
    ));
    let reopened = Archive::new(dir.path());
    assert_eq!(reopened.experiment("shop", "original").unwrap(), historic);
    assert_eq!(reopened.dataset("shop", "order-support", 1).unwrap(), first);
    assert!(
        matches!(reopened.experiment("another","original"),Err(EvalError::Io(e)) if e.kind()==std::io::ErrorKind::NotFound)
    );
    println!(
        "historic revision={} examples={} delivery score={:?}; new revision={} evaluator={:?} results={}",
        first.revision(),
        historic.results.len(),
        historic.results["order-delivery"].assessment,
        next.revision(),
        run.evaluator,
        serde_json::to_string(&run.results).unwrap()
    );
}

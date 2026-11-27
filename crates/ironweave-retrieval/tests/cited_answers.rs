mod support;
use ironweave::{ContentBlock, ToolRegistry, agent::Agent};
use ironweave_retrieval::{
    Chunk, ChunkId, Citation, CitedAnswer, ExternalSearchFixture, RagWorkflow, SourceId,
    register_retrieval_tool,
};
use ironweave_retrieval::{Document, MemoryIndex, Retriever};
use std::sync::{Arc, atomic::Ordering};
use std::{collections::BTreeMap, fs::File, path::Path};
use support::*;

fn policy(id: &str) -> Document {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/orders/policies")
        .join(format!("{id}.txt"));
    Document::load(
        id,
        File::open(path).unwrap(),
        BTreeMap::from([("edition".into(), "1".into())]),
    )
    .unwrap()
}

#[tokio::test]
async fn cited_answers() {
    let index = MemoryIndex::new([policy("returns"), policy("delivery")]).unwrap();
    let matches = index.retrieve("delivery note changes", 1).await.unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].citation.source_id.as_str(), "delivery");
    assert_eq!(matches[0].citation.chunk_id.as_str(), "bytes-40-95");
    assert_eq!(
        matches[0].text,
        "Delivery note changes require approval before dispatch."
    );
    assert_eq!(matches[0].metadata["edition"], "1");

    let counted = Arc::new(Counting(Box::new(index), Default::default()));
    let model = Arc::new(PolicyModel::default());
    let graph = RagWorkflow::fixed(counted.clone(), model.clone(), model_id());
    let expected = CitedAnswer::Supported {
        citation: matches[0].citation.clone(),
        quote: matches[0].text.clone(),
        metadata: matches[0].metadata.clone(),
    };
    assert_eq!(
        graph
            .invoke(QUERY, identity(), Default::default())
            .await
            .unwrap(),
        expected
    );
    assert_eq!(model.calls.load(Ordering::SeqCst), 1);
    assert_eq!(counted.1.load(Ordering::SeqCst), 1);

    let mut tools = ToolRegistry::default();
    register_retrieval_tool(&mut tools, counted.clone(), 1).unwrap();
    let agent = Agent::new(model.clone(), tools);
    let skip = agent.invoke(request("hello"), config()).await.unwrap();
    assert_eq!(
        skip.messages.last().unwrap().content,
        [ContentBlock::text("Hello!")]
    );
    assert_eq!(counted.1.load(Ordering::SeqCst), 1);
    let run = agent.invoke(request(QUERY), config()).await.unwrap();
    assert_eq!(
        run.messages.last().unwrap().content,
        [ContentBlock::text(
            "Delivery note changes require approval before dispatch. [delivery / bytes-40-95]"
        )]
    );
    assert_eq!(counted.1.load(Ordering::SeqCst), 2);
    println!(
        "fixed searches=1, agent skip searches=0, agent policy searches=1; final {:?}",
        run.messages.last().unwrap().content
    );

    let external = ExternalSearchFixture(BTreeMap::from([(
        "delivery note changes".into(),
        vec![Chunk {
            citation: Citation {
                source_id: SourceId::new("delivery"),
                chunk_id: ChunkId::new("bytes-40-95"),
            },
            text: "Delivery note changes require approval before dispatch.".into(),
            metadata: BTreeMap::from([("edition".into(), "1".into())]),
        }],
    )]));
    let replacement = RagWorkflow::fixed(Arc::new(external), model, model_id());
    let answer = replacement
        .invoke(QUERY, identity(), Default::default())
        .await
        .unwrap();
    assert_eq!(answer, expected);
    println!("replacement search returned {answer:?}");
}

#[tokio::test]
async fn empty_evidence() {
    let index = Arc::new(MemoryIndex::new([policy("returns"), policy("delivery")]).unwrap());
    let model = Arc::new(PolicyModel::default());
    let fixed = RagWorkflow::fixed(index.clone(), model.clone(), model_id());
    let empty = fixed
        .invoke("astronomy", identity(), Default::default())
        .await
        .unwrap();
    assert_eq!(empty, CitedAnswer::EmptyEvidence);
    assert_eq!(model.calls.load(Ordering::SeqCst), 0);
    let hybrid = fixed.clone().hybrid(
        |_| "refund".to_owned(),
        |original, chunk| original == QUERY && chunk.citation.source_id.as_str() == "delivery",
    );
    let rejected = hybrid
        .invoke(QUERY, identity(), Default::default())
        .await
        .unwrap();
    assert_eq!(rejected, CitedAnswer::InvalidEvidence);
    assert_eq!(model.calls.load(Ordering::SeqCst), 0);
    println!("unknown={empty:?}, rewritten to unrelated policy={rejected:?}, model calls=0");
    let original = "Can I edit the drop-off instructions?";
    let relevant = fixed.hybrid(
        |_| QUERY.to_owned(),
        move |question, chunk| {
            question == original && chunk.citation.source_id.as_str() == "delivery"
        },
    );
    let validated = relevant
        .invoke(original, identity(), Default::default())
        .await
        .unwrap();
    assert!(
        matches!(&validated, CitedAnswer::Supported { citation, quote, .. } if citation.source_id.as_str() == "delivery" && quote == "Delivery note changes require approval before dispatch.")
    );
    println!("validated rewrite={validated:?}");
    for selection in [
        serde_json::json!({"citation":{"source_id":"fabricated","chunk_id":"bytes-40-95"},"quote":"approval"}),
        serde_json::json!({"citation":{"source_id":"delivery","chunk_id":"bytes-40-95"},"quote":"No approval is required"}),
    ] {
        let invalid_model = Arc::new(PolicyModel::return_selection(selection));
        let invalid = RagWorkflow::fixed(index.clone(), invalid_model.clone(), model_id())
            .invoke(QUERY, identity(), Default::default())
            .await
            .unwrap();
        assert_eq!(invalid, CitedAnswer::InvalidEvidence);
        assert_eq!(invalid_model.calls.load(Ordering::SeqCst), 1);
        println!("unsupported generation={invalid:?}");
    }

    let revised = Document::load(
        "delivery",
        "Révisé\r\n  Dépôt requires approval.  \n".as_bytes(),
        BTreeMap::from([("edition".into(), "2".into())]),
    )
    .unwrap();
    let competing = Document::load("warehouse", "Dépôt".as_bytes(), BTreeMap::new()).unwrap();
    let reranked = MemoryIndex::new([competing, revised])
        .unwrap()
        .with_reranker(|_, chunk| {
            i64::from(chunk.metadata.get("edition").is_some_and(|e| e == "2"))
        });
    let best = reranked.retrieve("dépôt", 1).await.unwrap();
    assert_eq!(best.len(), 1);
    assert_eq!(best[0].citation.source_id.as_str(), "delivery");
    assert_eq!(best[0].citation.chunk_id.as_str(), "bytes-12-38");
    assert_eq!(best[0].text, "Dépôt requires approval.");
    assert_eq!(best[0].metadata["edition"], "2");
    println!("revised and reranked passage={:?}", best[0]);
}

use crate::driver::Result;
use ironweave_runtime::Checkpoint;
use reservation_agent::receiver::Ledger;
use std::{fs, path::Path};

pub fn capture(
    dir: &Path,
    scenario: &str,
    stage: &str,
    checkpoint: &Checkpoint,
    ledger: &Ledger,
) -> Result<()> {
    let Some(root) = std::env::var_os("RESERVATION_EVIDENCE_DIR") else {
        return Ok(());
    };
    let output = Path::new(&root).join(scenario);
    fs::create_dir_all(&output)?;
    fs::write(
        output.join(format!("{stage}-checkpoint.json")),
        serde_json::to_vec_pretty(checkpoint)?,
    )?;
    fs::write(
        output.join(format!("{stage}-receiver.txt")),
        format!("{ledger:#?}"),
    )?;
    fs::copy(
        dir.join("model.jsonl"),
        output.join(format!("{stage}-model.jsonl")),
    )?;
    Ok(())
}

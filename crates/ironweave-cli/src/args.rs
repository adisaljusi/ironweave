use ironweave_client::Decision;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const HELP: &str = "ironweave run COMMAND [--json]
  submit --key KEY [--thread EXISTING] [--revision N] [--input JSON]
  status RUN
  watch RUN [--after CURSOR | --cursor-file PATH]
  cancel RUN --revision N
  approve RUN --interrupt ID --revision N
  edit RUN --interrupt ID --revision N --args JSON
  reject RUN --interrupt ID --revision N --reason TEXT

Set IRONWEAVE_URL and IRONWEAVE_TOKEN or IRONWEAVE_TOKEN_FILE.
Output is JSON. Watch emits one JSON update per line.";

pub enum Command {
    Submit {
        key: String,
        thread: Option<String>,
        revision: u64,
        input: Value,
    },
    Status(String),
    Watch {
        run: String,
        after: Option<u64>,
        file: Option<PathBuf>,
    },
    Cancel {
        run: String,
        revision: u64,
    },
    Review {
        run: String,
        interrupt: String,
        revision: u64,
        decision: Decision,
    },
}

#[derive(Debug)]
pub struct Usage;

pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Command, Usage> {
    if args.next().as_deref() != Some("run") {
        return Err(Usage);
    }
    let action = args.next().ok_or(Usage)?;
    let run = if action == "submit" {
        String::new()
    } else {
        args.next().ok_or(Usage)?
    };
    let mut flags = BTreeMap::new();
    while let Some(flag) = args.next() {
        if flag == "--json" {
            continue;
        }
        if !flag.starts_with("--") {
            return Err(Usage);
        }
        if flags.insert(flag, args.next().ok_or(Usage)?).is_some() {
            return Err(Usage);
        }
    }
    let revision = flags.remove("--revision");
    let number = |s: String| s.parse::<u64>().map_err(|_| Usage);
    let command = match action.as_str() {
        "submit" => Command::Submit {
            key: flags
                .remove("--key")
                .filter(|k| {
                    !k.is_empty() && k.len() <= 256 && k.bytes().all(|b| b.is_ascii_graphic())
                })
                .ok_or(Usage)?,
            thread: flags.remove("--thread"),
            revision: revision.map(number).transpose()?.unwrap_or(0),
            input: match flags.remove("--input") {
                Some(s) => Value::Object(serde_json::from_str(&s).map_err(|_| Usage)?),
                None => json!({}),
            },
        },
        "status" if revision.is_none() => Command::Status(run),
        "watch" if revision.is_none() => {
            let after = flags.remove("--after").map(number).transpose()?;
            let file = flags.remove("--cursor-file").map(PathBuf::from);
            if after.is_some() && file.is_some() {
                return Err(Usage);
            }
            Command::Watch { run, after, file }
        }
        "cancel" => Command::Cancel {
            run,
            revision: number(revision.ok_or(Usage)?)?,
        },
        "approve" | "edit" | "reject" => {
            let decision = match action.as_str() {
                "edit" => Decision::Edit(
                    serde_json::from_str(&flags.remove("--args").ok_or(Usage)?)
                        .map_err(|_| Usage)?,
                ),
                "reject" => Decision::Reject(flags.remove("--reason").ok_or(Usage)?),
                _ => Decision::Approve,
            };
            Command::Review {
                run,
                interrupt: flags.remove("--interrupt").ok_or(Usage)?,
                revision: number(revision.ok_or(Usage)?)?,
                decision,
            }
        }
        _ => return Err(Usage),
    };
    if flags.is_empty() {
        Ok(command)
    } else {
        Err(Usage)
    }
}

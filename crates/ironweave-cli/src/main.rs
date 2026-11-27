mod args;
mod cursor;

use args::Command;
use futures_util::{StreamExt, pin_mut};
use ironweave_client::{Error, RemoteClient, RunStatus};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Write},
    process::ExitCode,
};

struct Failure(u8, &'static str);
impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        match e {
            Error::Configuration => Self(2, "configuration"),
            Error::InvalidRequest => Self(3, "invalid_request"),
            Error::Unauthorized => Self(4, "unauthorized"),
            Error::NotFound => Self(5, "not_found"),
            Error::Conflict => Self(6, "conflict"),
            Error::Http(_) => Self(1, "http_error"),
            Error::Transport(_) => Self(1, "transport_error"),
            Error::Protocol => Self(1, "invalid_response"),
        }
    }
}

fn output(value: impl Serialize) -> Result<(), Failure> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    serde_json::to_writer(&mut out, &value).map_err(|_| Failure(1, "output_error"))?;
    out.write_all(b"\n")
        .and_then(|_| out.flush())
        .map_err(|_| Failure(1, "output_error"))
}

async fn execute(command: Command) -> Result<(), Failure> {
    let client = RemoteClient::from_env()?;
    match command {
        Command::Submit {
            key,
            thread,
            revision,
            input,
        } => {
            let thread = match thread {
                Some(thread) => thread,
                None => {
                    // A retry after a lost submit reply must address the same thread.
                    let thread = format!("cli-{:x}", Sha256::digest(key.as_bytes()));
                    match client.create_thread(Some(&thread)).await {
                        Ok(_) | Err(Error::Conflict) => thread,
                        Err(e) => return Err(e.into()),
                    }
                }
            };
            output(client.submit(&thread, &key, revision, input).await?)
        }
        Command::Status(run) => {
            let row = client.status(&run).await?;
            let review = if row.status == RunStatus::Paused {
                client.checkpoint(&run, row.revision).await?["interrupt"].take()
            } else {
                serde_json::Value::Null
            };
            let mut record = json!(row);
            record["interrupt"] = review;
            output(record)
        }
        Command::Watch { run, after, file } => {
            let after = match &file {
                Some(path) => cursor::load(path, &run).map_err(|_| Failure(2, "cursor_file"))?,
                None => after.unwrap_or_default(),
            };
            let events = client.watch(&run, after);
            pin_mut!(events);
            while let Some(item) = events.next().await {
                let update = item?;
                output(&update)?;
                if let Some(path) = &file {
                    cursor::save(path, &run, update.cursor())
                        .map_err(|_| Failure(1, "cursor_file"))?;
                }
            }
            Ok(())
        }
        Command::Cancel { run, revision } => output(client.cancel(&run, revision).await?),
        Command::Review {
            run,
            interrupt,
            revision,
            decision,
        } => output(client.decide(&run, &interrupt, revision, decision).await?),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() <= 3 && args.last().is_some_and(|s| s == "--help" || s == "-h") {
        println!("{}", args::HELP);
        return ExitCode::SUCCESS;
    }
    let command = args
        .into_iter()
        .map(|s| s.into_string().map_err(|_| args::Usage))
        .collect::<Result<Vec<_>, _>>()
        .and_then(|v| args::parse(v.into_iter()));
    let result = match command {
        Ok(command) => execute(command).await,
        Err(_) => Err(Failure(2, "usage")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(code, message)) => {
            eprintln!("{}", json!({"error":message}));
            ExitCode::from(code)
        }
    }
}

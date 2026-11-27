//! Submit an order review, then wait while another client decides it.
use ironweave_client::RemoteClient;
use serde_json::json;
use std::{
    error::Error,
    io::{self, Write},
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let key = std::env::args().nth(1).ok_or("usage: submit_watch KEY")?;
    let client = RemoteClient::from_env()?;
    let thread = client.create_thread(None).await?.thread;
    let run = client.submit(&thread, &key, 0, json!({})).await?;
    println!("{}", serde_json::to_string(&run)?);
    io::stdout().flush()?;
    let result = client.await_terminal(&run.run).await?;
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}

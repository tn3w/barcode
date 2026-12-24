use std::env;
use std::path::Path;

use anyhow::{Context, Result, bail};
use site::{Store, router};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [database, address] = arguments.as_slice() else {
        bail!("usage: site <database-path> <address>:<port>");
    };

    let store = Store::open(Path::new(database)).context("database is not readable")?;
    tokio::spawn(store.clone().follow_file());

    let mut stop = signal(SignalKind::terminate())?;
    let listener = TcpListener::bind(address).await?;
    println!("http://{address}");
    axum::serve(listener, router(store))
        .with_graceful_shutdown(async move {
            stop.recv().await;
        })
        .await?;
    Ok(())
}

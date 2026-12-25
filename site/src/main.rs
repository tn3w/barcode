use std::env;
use std::path::Path;

use anyhow::{Result, bail};
use site::{Store, router};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [database, companies, search, address] = arguments.as_slice() else {
        bail!("usage: site <database> <companies> <search-index> <address>:<port>");
    };

    let store = Store::open([database, companies, search].map(Path::new))?;
    tokio::spawn(store.clone().follow_files());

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

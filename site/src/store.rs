use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use companies::Companies;
use database::Database;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

const CHECK_INTERVAL: Duration = Duration::from_secs(20);
const LOOKUPS_AT_ONCE: usize = 4;

pub struct Store {
    paths: [PathBuf; 2],
    current: RwLock<Current>,
    lookups: Semaphore,
}

pub struct Data {
    pub database: Database,
    pub companies: Companies,
}

#[derive(Clone)]
struct Current {
    data: Arc<Data>,
    versions: [Version; 2],
}

#[derive(Clone, PartialEq)]
struct Version {
    inode: u64,
    modified: i64,
    size: u64,
}

impl Store {
    pub fn open(database: &Path, companies: &Path) -> Result<Arc<Self>> {
        let paths = [database, companies].map(Path::to_owned);
        Ok(Arc::new(Self {
            current: RwLock::new(Current::open(&paths)?),
            paths,
            lookups: Semaphore::new(LOOKUPS_AT_ONCE),
        }))
    }

    pub async fn read<Answer: Send + 'static>(
        &self,
        question: impl FnOnce(&Data) -> Result<Answer> + Send + 'static,
    ) -> Result<Answer> {
        let _permit = self.lookups.acquire().await?;
        let data = self.current().data;
        spawn_blocking(move || question(&data)).await?
    }

    pub async fn follow_files(self: Arc<Self>) {
        loop {
            sleep(CHECK_INTERVAL).await;
            let store = self.clone();
            let refreshed = spawn_blocking(move || store.refresh()).await;

            if let Err(error) = refreshed.map_err(|e| anyhow!(e)).flatten() {
                eprintln!("keeping the old files: {error:#}");
            }
        }
    }

    pub fn refresh(&self) -> Result<()> {
        if versions(&self.paths)? == self.current().versions {
            return Ok(());
        }

        let newest = Current::open(&self.paths)?;
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = newest;
        Ok(())
    }

    fn current(&self) -> Current {
        let current = self.current.read();
        current.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Current {
    fn open(paths: &[PathBuf; 2]) -> Result<Self> {
        let versions = versions(paths)?;
        let [database, companies] = paths;
        let data = Data {
            database: Database::open(database).context("database is not readable")?,
            companies: Companies::open(companies)
                .context("companies are not readable")?,
        };
        Ok(Self {
            data: Arc::new(data),
            versions,
        })
    }
}

fn versions([database, companies]: &[PathBuf; 2]) -> Result<[Version; 2]> {
    Ok([Version::of(database)?, Version::of(companies)?])
}

impl Version {
    fn of(path: &Path) -> Result<Self> {
        let metadata = path.metadata()?;
        Ok(Self {
            inode: metadata.ino(),
            modified: metadata.mtime(),
            size: metadata.len(),
        })
    }
}

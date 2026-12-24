use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use anyhow::{Result, anyhow};
use database::Database;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

const CHECK_INTERVAL: Duration = Duration::from_secs(20);
const LOOKUPS_AT_ONCE: usize = 4;

pub struct Store {
    path: PathBuf,
    current: RwLock<Current>,
    lookups: Semaphore,
}

#[derive(Clone)]
struct Current {
    database: Arc<Database>,
    version: Version,
}

#[derive(Clone, PartialEq)]
struct Version {
    inode: u64,
    modified: i64,
    size: u64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            path: path.to_owned(),
            current: RwLock::new(Current::open(path)?),
            lookups: Semaphore::new(LOOKUPS_AT_ONCE),
        }))
    }

    pub async fn read<Answer: Send + 'static>(
        &self,
        question: impl FnOnce(&Database) -> Result<Answer> + Send + 'static,
    ) -> Result<Answer> {
        let _permit = self.lookups.acquire().await?;
        let database = self.current().database;
        spawn_blocking(move || question(&database)).await?
    }

    pub async fn follow_file(self: Arc<Self>) {
        loop {
            sleep(CHECK_INTERVAL).await;
            let store = self.clone();
            let refreshed = spawn_blocking(move || store.refresh()).await;

            if let Err(error) = refreshed.map_err(|e| anyhow!(e)).flatten() {
                eprintln!("keeping the old database: {error:#}");
            }
        }
    }

    pub fn refresh(&self) -> Result<()> {
        if Version::of(&self.path)? == self.current().version {
            return Ok(());
        }

        let newest = Current::open(&self.path)?;
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = newest;
        Ok(())
    }

    fn current(&self) -> Current {
        let current = self.current.read();
        current.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Current {
    fn open(path: &Path) -> Result<Self> {
        let version = Version::of(path)?;
        let database = Arc::new(Database::open(path)?);
        Ok(Self { database, version })
    }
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

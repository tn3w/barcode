use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use companies::Companies;
use database::Database;
use search::Index;
use serde_json::{Map, Value};
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

use crate::answer;
use crate::failure::Failure;

const CHECK_INTERVAL: Duration = Duration::from_secs(20);
const LOOKUPS_AT_ONCE: usize = 4;
const SEARCHES_AT_ONCE: usize = 2;
const LONGEST_WAIT: Duration = Duration::from_secs(5);

pub struct Store {
    paths: [PathBuf; 3],
    current: RwLock<Current>,
    lookups: Semaphore,
    searches: Semaphore,
}

pub struct Data {
    pub database: Database,
    pub companies: Companies,
    pub search: Index,
}

#[derive(Clone)]
struct Current {
    data: Arc<Data>,
    versions: [Version; 3],
}

#[derive(Clone, PartialEq)]
struct Version {
    inode: u64,
    modified: i64,
    size: u64,
}

impl Store {
    pub fn open(paths: [&Path; 3]) -> Result<Arc<Self>> {
        let paths = paths.map(Path::to_owned);
        Ok(Arc::new(Self {
            current: RwLock::new(Current::open(&paths)?),
            paths,
            lookups: Semaphore::new(LOOKUPS_AT_ONCE),
            searches: Semaphore::new(SEARCHES_AT_ONCE),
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

    pub async fn search(
        &self,
        words: String,
        limit: usize,
    ) -> Result<Vec<Map<String, Value>>, Failure> {
        let permit = timeout(LONGEST_WAIT, self.searches.acquire()).await;
        let _permit = permit
            .map_err(|_| Failure::busy())?
            .map_err(anyhow::Error::from)?;
        let data = self.current().data;
        let search = move || {
            let products = data.search.find(&data.database, &words, limit)?;
            let answers = products
                .iter()
                .map(|product| answer::product(product, &data.companies));
            anyhow::Ok(answers.collect())
        };
        let answers = spawn_blocking(search).await.map_err(anyhow::Error::from)?;
        Ok(answers?)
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
    fn open(paths: &[PathBuf; 3]) -> Result<Self> {
        let versions = versions(paths)?;
        let [database, companies, search] = paths;
        let database = Database::open(database).context("database is not readable")?;
        let data = Data {
            search: Index::open(search, &database).context("index is not readable")?,
            companies: Companies::open(companies)
                .context("companies are not readable")?,
            database,
        };
        Ok(Self {
            data: Arc::new(data),
            versions,
        })
    }
}

fn versions([database, companies, search]: &[PathBuf; 3]) -> Result<[Version; 3]> {
    Ok([
        Version::of(database)?,
        Version::of(companies)?,
        Version::of(search)?,
    ])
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

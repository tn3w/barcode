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
    directory: PathBuf,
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
    directory: PathBuf,
}

impl Store {
    pub fn open(directory: &Path) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            current: RwLock::new(Current::open(directory)?),
            directory: directory.into(),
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
        if self.directory.canonicalize()? == self.current().directory {
            return Ok(());
        }

        let newest = Current::open(&self.directory)?;
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = newest;
        Ok(())
    }

    fn current(&self) -> Current {
        let current = self.current.read();
        current.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Current {
    fn open(directory: &Path) -> Result<Self> {
        let directory = directory.canonicalize()?;
        let database = Database::open(&directory.join("products.db"))
            .context("products.db is not readable")?;
        let data = Data {
            search: Index::open(&directory.join("search.db"), &database)
                .context("search.db is not readable")?,
            companies: Companies::open(&directory.join("companies.db"))
                .context("companies.db is not readable")?,
            database,
        };
        Ok(Self {
            data: Arc::new(data),
            directory,
        })
    }
}

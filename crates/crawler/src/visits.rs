use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

use anyhow::Result;

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x100_0000_01b3;
const DAY_BITS: u32 = 12;
const DAY_MASK: u64 = (1 << DAY_BITS) - 1;
const REVISIT_AFTER_DAYS: u64 = 90;
const MOST_PAGES: usize = 100_000_000;

pub struct Visits {
    earlier: Vec<u64>,
    current: HashMap<u64, u64>,
    file: File,
    today: u64,
}

impl Visits {
    pub fn open(path: &Path, today: u64) -> Result<Self> {
        let bytes = match fs::read(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            bytes => bytes?,
        };
        let entries = bytes.as_chunks().0.iter().copied().map(u64::from_le_bytes);
        let earlier = keep_newest(entries.collect(), MOST_PAGES);

        let compacted = path.with_extension("new");
        let mut file = File::create(&compacted)?;
        for entries in earlier.chunks(1 << 16) {
            let bytes: Vec<u8> = entries.iter().flat_map(|e| e.to_le_bytes()).collect();
            file.write_all(&bytes)?;
        }
        file.sync_all()?;
        fs::rename(&compacted, path)?;

        Ok(Self {
            earlier,
            current: HashMap::new(),
            file,
            today,
        })
    }

    pub fn is_due(&self, url: &str, modified: Option<u64>) -> bool {
        let Some(visited) = self.last_visit(page(url)) else {
            return true;
        };
        let is_old = self.today >= visited + REVISIT_AFTER_DAYS;
        is_old && modified.is_none_or(|day| day >= visited)
    }

    pub fn add(&mut self, url: &str) -> Result<()> {
        let page = page(url);
        self.current.insert(page, self.today);
        self.file.write_all(&(page | self.today).to_le_bytes())?;
        Ok(())
    }

    fn last_visit(&self, page: u64) -> Option<u64> {
        let earlier = || {
            let next = self.earlier.partition_point(|entry| *entry < page);
            let entry = self.earlier.get(next)?;
            (entry & !DAY_MASK == page).then_some(entry & DAY_MASK)
        };
        self.current.get(&page).copied().or_else(earlier)
    }
}

fn page(url: &str) -> u64 {
    let hash = url.bytes().fold(FNV_START, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    });
    hash & !DAY_MASK
}

fn keep_newest(mut entries: Vec<u64>, most: usize) -> Vec<u64> {
    entries.sort_unstable();
    entries.dedup_by(|later, kept| {
        let is_same_page = *later & !DAY_MASK == *kept & !DAY_MASK;
        if is_same_page {
            *kept = *later;
        }
        is_same_page
    });

    if entries.len() > most {
        entries.sort_unstable_by_key(|entry| u64::MAX - (entry & DAY_MASK));
        entries.truncate(most);
        entries.sort_unstable();
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumes_with_eight_bytes_per_page() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("visits");

        let mut visits = Visits::open(&path, 100).unwrap();
        visits.add("https://shop.de/1").unwrap();
        visits.add("https://shop.de/2").unwrap();
        assert!(!visits.is_due("https://shop.de/1", None));
        assert_eq!(fs::metadata(&path).unwrap().len(), 16);

        let mut visits = Visits::open(&path, 190).unwrap();
        assert!(visits.is_due("https://shop.de/1", None));
        assert!(!visits.is_due("https://shop.de/1", Some(99)));
        assert!(visits.is_due("https://shop.de/3", Some(1)));
        visits.add("https://shop.de/1").unwrap();

        let visits = Visits::open(&path, 191).unwrap();
        assert!(!visits.is_due("https://shop.de/1", None));
        assert!(visits.is_due("https://shop.de/2", None));
        assert_eq!(fs::metadata(&path).unwrap().len(), 16);
    }

    #[test]
    fn forgets_the_oldest_pages() {
        let entries = [1, 2, 3].map(|number| (number << DAY_BITS) | (10 - number));
        assert_eq!(keep_newest(entries.into(), 2), entries[..2]);
    }
}

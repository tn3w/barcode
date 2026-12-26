use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use products::{Fact, Field, ShardWriter};

use crate::clean::Skipped;

pub struct Facts {
    writer: ShardWriter,
    written: u64,
    filled: BTreeMap<Field, u64>,
    skipped: BTreeMap<Skipped, u64>,
}

impl Facts {
    pub fn create(directory: &Path, name: &str) -> Result<Self> {
        Ok(Self {
            writer: ShardWriter::create(directory, name)?,
            written: 0,
            filled: BTreeMap::new(),
            skipped: BTreeMap::new(),
        })
    }

    pub fn save(&mut self, fact: Result<Fact, Skipped>) -> Result<()> {
        let fact = match fact {
            Ok(fact) => fact,
            Err(reason) => {
                self.skip(reason);
                return Ok(());
            }
        };

        for field in fact.fields.keys() {
            *self.filled.entry(*field).or_default() += 1;
        }
        self.written += 1;
        self.writer.write(&fact)
    }

    pub fn skip(&mut self, reason: Skipped) {
        *self.skipped.entry(reason).or_default() += 1;
    }

    pub fn finish(self) -> Result<()> {
        println!("written: {}", self.written);

        for (reason, count) in &self.skipped {
            println!("skipped, {reason:?}: {count}");
        }
        for (field, count) in &self.filled {
            let percent = *count as f64 * 100.0 / self.written as f64;
            println!("{field:?}: {percent:.2} %");
        }
        self.writer.finish()
    }
}

#[cfg(test)]
pub fn collected(
    collect: impl FnOnce(&mut Facts) -> Result<u64>,
) -> Result<BTreeMap<String, Fact>> {
    let directory = tempfile::tempdir()?;
    let mut facts = Facts::create(directory.path(), "test")?;
    collect(&mut facts)?;
    facts.finish()?;

    let shards = (0..products::SHARDS).map(|shard| {
        let path = directory.path().join(format!("{shard}/test.ndjson.zst"));
        products::read_shard(&path)?.collect::<Result<Vec<_>>>()
    });
    let facts = shards.collect::<Result<Vec<_>>>()?.into_iter().flatten();
    Ok(facts.map(|fact| (fact.gtin.to_string(), fact)).collect())
}

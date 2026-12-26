use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use anyhow::Result;
use zstd::Encoder;

use crate::Fact;

pub const SHARDS: u64 = 64;
const COMPRESSION: i32 = 3;

pub struct ShardWriter {
    files: Vec<Encoder<'static, File>>,
}

impl ShardWriter {
    pub fn create(directory: &Path, name: &str) -> Result<Self> {
        let files = (0..SHARDS)
            .map(|shard| {
                let folder = directory.join(shard.to_string());
                fs::create_dir_all(&folder)?;
                let file = File::create(folder.join(format!("{name}.ndjson.zst")))?;
                Ok(Encoder::new(file, COMPRESSION)?)
            })
            .collect::<Result<_>>()?;
        Ok(Self { files })
    }

    pub fn write(&mut self, fact: &Fact) -> Result<()> {
        let file = &mut self.files[(fact.gtin.number() / 10 % SHARDS) as usize];
        serde_json::to_writer(&mut *file, fact)?;
        file.write_all(b"\n")?;
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        for file in self.files {
            file.finish()?.sync_all()?;
        }
        Ok(())
    }
}

pub fn read_shard(path: &Path) -> Result<impl Iterator<Item = Result<Fact>> + use<>> {
    let lines = BufReader::new(zstd::Decoder::new(File::open(path)?)?).lines();
    Ok(lines.map(|line| Ok(serde_json::from_str(&line?)?)))
}

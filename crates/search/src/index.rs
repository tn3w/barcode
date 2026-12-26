use std::cmp::Reverse;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use database::Database;

use crate::gaps::decode;

pub const MAGIC: &[u8; 8] = b"SEARCH\x00\x02";
pub const BUCKETS: u32 = 1 << 24;
pub const BUCKETS_PER_GROUP: u32 = 64;
const LARGEST_GROUP: u64 = 16 << 20;
const GROUPS: usize = (BUCKETS / BUCKETS_PER_GROUP) as usize;

pub struct Index {
    file: File,
    groups: Vec<u64>,
    qualities: Vec<u8>,
}

impl Index {
    pub fn open(path: &Path, database: &Database) -> Result<Self> {
        let file = File::open(path)?;
        let blocks = database.blocks();
        let mut start = [0; 24];
        file.read_exact_at(&mut start, 0)?;
        ensure!(start == header(database), "index of another database");

        let mut qualities = vec![0; blocks];
        file.read_exact_at(&mut qualities, start.len() as u64)?;
        let mut groups = vec![0; (GROUPS + 1) * 8];
        file.read_exact_at(&mut groups, (start.len() + blocks) as u64)?;
        let groups = groups.as_chunks().0.iter().copied();
        Ok(Self {
            file,
            groups: groups.map(u64::from_le_bytes).collect(),
            qualities,
        })
    }

    pub(crate) fn blocks_with(&self, words: &[String]) -> Result<Vec<usize>> {
        let lists = words.iter().map(|word| self.blocks_of(bucket(word)));
        let mut lists: Vec<Vec<u32>> = lists.collect::<Result<_>>()?;
        lists.sort_by_key(Vec::len);

        let mut lists = lists.into_iter();
        let mut blocks = lists.next().unwrap_or_default();
        for list in lists {
            blocks.retain(|block| list.binary_search(block).is_ok());
        }
        blocks.sort_by_key(|block| (Reverse(self.qualities[*block as usize]), *block));
        Ok(blocks.into_iter().map(|block| block as usize).collect())
    }

    fn blocks_of(&self, bucket: u32) -> Result<Vec<u32>> {
        let group = (bucket / BUCKETS_PER_GROUP) as usize;
        let (start, end) = (self.groups[group], self.groups[group + 1]);
        let length = end.checked_sub(start).context("wrong group")?;
        ensure!(length <= LARGEST_GROUP, "group is too large");
        let mut bytes = vec![0; length as usize];
        self.file.read_exact_at(&mut bytes, start)?;

        let mut rest = bytes.as_slice();
        let end = self.qualities.len() as u32;
        for _ in 0..bucket % BUCKETS_PER_GROUP {
            decode(&mut rest, end)?;
        }
        decode(&mut rest, end)
    }
}

pub fn header(database: &Database) -> [u8; 24] {
    let mut header = [0; 24];
    header[..8].copy_from_slice(MAGIC);
    header[8..16].copy_from_slice(&database.size().to_le_bytes());
    header[16..].copy_from_slice(&database.metadata().products.to_le_bytes());
    header
}

pub fn bucket(word: &str) -> u32 {
    let mix =
        |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    let hash = word.bytes().fold(0xcbf2_9ce4_8422_2325, mix);
    ((hash ^ hash >> 32) % u64::from(BUCKETS)) as u32
}

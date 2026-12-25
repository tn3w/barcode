use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::Result;
use database::Database;
use products::Field;
use rayon::prelude::*;

use crate::gaps::encode;
use crate::index::{BUCKETS, BUCKETS_PER_GROUP, bucket, header};
use crate::words::{spell_measures, words};

const QUALITIES_PER_SOURCE: usize = 32;

pub fn build(database: &Database, output: &Path) -> Result<()> {
    let blocks: Vec<(u8, Vec<u32>)> = (0..database.blocks())
        .into_par_iter()
        .map(|block| read_block(database, block))
        .collect::<Result<_>>()?;
    let qualities: Vec<u8> = blocks.iter().map(|(quality, _)| *quality).collect();
    let mut entries: Vec<u64> = blocks
        .into_iter()
        .enumerate()
        .flat_map(|(block, (_, buckets))| {
            let entry = move |bucket| u64::from(bucket) << 32 | block as u64;
            buckets.into_iter().map(entry)
        })
        .collect();
    entries.par_sort_unstable();

    let header = header(database);
    let groups = (BUCKETS / BUCKETS_PER_GROUP) as usize;
    let lists_start = header.len() + qualities.len() + (groups + 1) * 8;
    let mut lists = Vec::new();
    let mut starts = Vec::new();
    let mut rest = entries.as_slice();

    for bucket in 0..BUCKETS {
        if bucket % BUCKETS_PER_GROUP == 0 {
            starts.push((lists_start + lists.len()) as u64);
        }
        let length = rest.partition_point(|entry| (entry >> 32) as u32 <= bucket);
        let blocks = rest.split_off(..length).unwrap_or_default();
        let blocks: Vec<u32> = blocks.iter().map(|entry| *entry as u32).collect();
        encode(&mut lists, &blocks, qualities.len() as u32);
    }
    starts.push((lists_start + lists.len()) as u64);

    let mut file = BufWriter::new(File::create(output)?);
    file.write_all(&header)?;
    file.write_all(&qualities)?;
    for start in starts {
        file.write_all(&start.to_le_bytes())?;
    }
    file.write_all(&lists)?;
    file.flush()?;
    println!(
        "{} entries, {} bytes",
        entries.len(),
        lists_start + lists.len()
    );
    Ok(())
}

fn read_block(database: &Database, block: usize) -> Result<(u8, Vec<u32>)> {
    let mut buckets = Vec::new();
    let mut products = 0;
    let mut sources = 0;

    database.read_texts(block, |texts| {
        products += 1;
        sources += texts.sources;
        for field in [Field::Name, Field::Brand] {
            let words = words(texts.get(field));
            buckets.extend(words.iter().map(|word| bucket(word)));
        }
        let measures = spell_measures(texts.get(Field::Quantity));
        buckets.extend(measures.split_whitespace().map(bucket));
    })?;
    buckets.sort_unstable();
    buckets.dedup();
    let quality = sources * QUALITIES_PER_SOURCE / products.max(1);
    Ok((quality.min(255) as u8, buckets))
}

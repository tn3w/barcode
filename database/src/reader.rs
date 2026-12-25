use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::FileExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use products::Gtin;
use zstd::bulk::Decompressor;
use zstd::dict::DecoderDictionary;

use crate::block::{
    Block, FOOTER_LENGTH, LARGEST_BLOCK, LARGEST_SECTION, MAGIC, Texts, payload,
    read_varint,
};
use crate::{Metadata, Product};

pub struct Database {
    file: File,
    size: u64,
    dictionary: DecoderDictionary<'static>,
    index: Vec<BlockPosition>,
    metadata: Metadata,
}

struct BlockPosition {
    first: u64,
    offset: u64,
    length: usize,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let footer_start = size
            .checked_sub(FOOTER_LENGTH as u64)
            .context("file is too short")?;
        ensure!(read(&file, 0, MAGIC.len())? == MAGIC, "wrong file type");

        let footer = read(&file, footer_start, FOOTER_LENGTH)?;
        let (lengths, magic) = footer.as_chunks::<8>();
        ensure!(
            magic.is_empty() && lengths[3] == *MAGIC,
            "file is truncated"
        );
        let [dictionary, index, metadata] =
            [lengths[0], lengths[1], lengths[2]].map(u64::from_le_bytes);

        let metadata_start = before(footer_start, metadata)?;
        let index_start = before(metadata_start, index)?;
        let dictionary_start = before(index_start, dictionary)?;

        let metadata = read_section(&file, metadata_start, metadata)?;
        let index = read_section(&file, index_start, index)?;
        let dictionary = read_section(&file, dictionary_start, dictionary)?;

        let metadata: Metadata = serde_json::from_slice(&metadata)?;
        ensure!(metadata.sources.len() < 63, "too many sources");

        Ok(Self {
            file,
            size,
            dictionary: DecoderDictionary::copy(&dictionary),
            index: read_index(&index, dictionary_start)?,
            metadata,
        })
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    pub fn lookup(&self, gtin: Gtin) -> Result<Option<Product>> {
        let products = self.range(gtin.number(), gtin.number(), 1)?;
        Ok(products.into_iter().next())
    }

    pub fn range(&self, first: u64, last: u64, limit: usize) -> Result<Vec<Product>> {
        let next = self
            .index
            .partition_point(|block| block.first <= first / 10);
        let mut products = Vec::new();

        for position in &self.index[next.saturating_sub(1)..] {
            if products.len() >= limit || position.first > last / 10 {
                break;
            }
            let bytes = self.read_block(position)?;
            let block = Block::decode(&bytes, position.first, &self.metadata)?;

            let start = block.gtins.partition_point(|gtin| gtin.number() < first);
            let end = block.gtins.partition_point(|gtin| gtin.number() <= last);
            for position in (start..end).take(limit - products.len()) {
                products.push(block.product(position)?);
            }
        }
        Ok(products)
    }

    pub fn blocks(&self) -> usize {
        self.index.len()
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn read_texts(
        &self,
        block: usize,
        mut is_wanted: impl FnMut(&Texts) -> bool,
    ) -> Result<Vec<Product>> {
        let position = self.index.get(block).context("wrong block")?;
        let bytes = self.read_block(position)?;
        let block = Block::decode(&bytes, position.first, &self.metadata)?;
        let wanted =
            (0..block.gtins.len()).filter(|position| is_wanted(&block.texts(*position)));
        wanted.map(|position| block.product(position)).collect()
    }

    pub fn products(&self) -> impl Iterator<Item = Result<Product>> {
        self.index.iter().flat_map(|position| {
            self.read_products(position)
                .unwrap_or_else(|error| vec![Err(error)])
        })
    }

    fn read_products(&self, position: &BlockPosition) -> Result<Vec<Result<Product>>> {
        let bytes = self.read_block(position)?;
        let block = Block::decode(&bytes, position.first, &self.metadata)?;
        Ok((0..block.gtins.len())
            .map(|position| block.product(position))
            .collect())
    }

    pub fn check(&self) -> Result<()> {
        let mut count = 0;
        let mut previous = None;

        for position in &self.index {
            let bytes = self.read_block(position)?;
            let block = Block::decode(&bytes, position.first, &self.metadata)?;
            ensure!(payload(block.gtins[0]) == position.first, "wrong index");

            for (position, gtin) in block.gtins.iter().enumerate() {
                ensure!(previous < Some(*gtin), "products are not sorted");
                previous = Some(*gtin);
                block.product(position)?;
            }
            count += block.gtins.len() as u64;
        }
        ensure!(count == self.metadata.products, "wrong number of products");
        Ok(())
    }

    fn read_block(&self, position: &BlockPosition) -> Result<Vec<u8>> {
        let compressed = read(&self.file, position.offset, position.length)?;
        let mut decompressor = Decompressor::with_prepared_dictionary(&self.dictionary)?;
        let block = decompressor.decompress(&compressed, LARGEST_BLOCK);
        block.context("block is damaged")
    }
}

fn read_index(mut bytes: &[u8], blocks_end: u64) -> Result<Vec<BlockPosition>> {
    let mut index: Vec<BlockPosition> = Vec::new();
    let mut first = 0u64;
    let mut offset = MAGIC.len() as u64;

    while !bytes.is_empty() {
        let distance = read_varint(&mut bytes)?;
        let length = read_varint(&mut bytes)?;
        ensure!(distance > 0 || index.is_empty(), "index is not sorted");
        ensure!(length <= LARGEST_BLOCK as u64, "block is too large");

        first = first.checked_add(distance).context("wrong barcode")?;
        index.push(BlockPosition {
            first,
            offset,
            length: length as usize,
        });
        offset += length;
    }
    ensure!(offset == blocks_end, "index does not fit the file");
    Ok(index)
}

fn before(end: u64, length: u64) -> Result<u64> {
    ensure!(length <= LARGEST_SECTION as u64, "section is too large");
    end.checked_sub(length).context("file is too short")
}

fn read_section(file: &File, offset: u64, length: u64) -> Result<Vec<u8>> {
    let compressed = read(file, offset, length as usize)?;
    let section = zstd::bulk::decompress(&compressed, LARGEST_SECTION);
    let mut section = section.context("section is damaged")?;
    section.shrink_to_fit();
    Ok(section)
}

fn read(file: &File, offset: u64, length: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; length];
    file.read_exact_at(&mut bytes, offset)?;
    Ok(bytes)
}

pub fn merged_products(path: &Path) -> Result<impl Iterator<Item = Result<Product>>> {
    let file = zstd::Decoder::new(File::open(path)?)?;
    let lines = BufReader::new(file).lines();
    Ok(lines.map(|line| Ok(serde_json::from_str(&line?)?)))
}

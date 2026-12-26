use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};
use itertools::Itertools;
use jiff::Timestamp;
use products::{Field, Gtin, Source};
use rayon::prelude::*;
use zstd::bulk::Compressor;
use zstd::dict::EncoderDictionary;

use crate::block::{MAGIC, PRODUCTS_PER_BLOCK, encode, payload, write_varint};
use crate::merge::brand_key;
use crate::reader::merged_products;
use crate::{Metadata, Product};

const COMPRESSION: i32 = 19;
const DICTIONARY_SIZE: usize = 16 << 20;
const BLOCKS_AT_ONCE: usize = 256;

pub fn build(merged_directory: &Path, output: &Path) -> Result<Metadata> {
    let shards: Vec<PathBuf> = fs::read_dir(merged_directory)?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<_>>()?;
    let survey = Survey::of(&shards)?;
    ensure!(survey.products > 0, "no products");

    let metadata = Metadata {
        built: Timestamp::now().strftime("%F").to_string(),
        products: survey.products,
        sources: survey.products_per_source.keys().copied().collect(),
        products_per_source: survey.products_per_source,
        fields: survey.fields.into_iter().collect(),
    };
    let brands = most_common_spellings(survey.brands);
    let dictionary = survey.sample.bytes();
    let products = sorted_products(&shards)?.map(|product| {
        let mut product = product?;
        if let Some(brand) = product.fields.get_mut(&Field::Brand)
            && let Some(spelling) = brands.get(&brand_key(brand))
        {
            brand.clone_from(spelling);
        }
        Ok(product)
    });

    write_file(output, products, &dictionary, &metadata)?;
    Ok(metadata)
}

fn write_file(
    output: &Path,
    mut products: impl Iterator<Item = Result<Product>>,
    dictionary: &[u8],
    metadata: &Metadata,
) -> Result<()> {
    let prepared = EncoderDictionary::copy(dictionary, COMPRESSION);
    let mut file = BufWriter::new(File::create(output)?);
    let mut index = Vec::new();
    let mut previous = 0;
    file.write_all(MAGIC)?;

    loop {
        let batch: Vec<Product> = products
            .by_ref()
            .take(BLOCKS_AT_ONCE * PRODUCTS_PER_BLOCK)
            .collect::<Result<_>>()?;
        if batch.is_empty() {
            break;
        }

        let blocks: Vec<Vec<u8>> = batch
            .par_chunks(PRODUCTS_PER_BLOCK)
            .map_init(
                || compressor(&prepared),
                |compressor, products| {
                    let compressor = compressor.as_mut();
                    let compressor = compressor.map_err(|error| anyhow!("{error}"))?;
                    Ok(compressor.compress(&encode(products, metadata)?)?)
                },
            )
            .collect::<Result<_>>()?;

        for (products, block) in batch.chunks(PRODUCTS_PER_BLOCK).zip(blocks) {
            let first = payload(products[0].gtin);
            write_varint(&mut index, first - previous);
            write_varint(&mut index, block.len() as u64);
            previous = first;
            file.write_all(&block)?;
        }
    }

    let mut compressor = Compressor::new(COMPRESSION)?;
    compressor.include_checksum(true)?;
    let mut footer = Vec::new();

    for section in [dictionary, &index, &serde_json::to_vec(metadata)?] {
        let section = compressor.compress(section)?;
        file.write_all(&section)?;
        footer.extend((section.len() as u64).to_le_bytes());
    }
    file.write_all(&footer)?;
    file.write_all(MAGIC)?;
    file.flush()?;
    Ok(())
}

fn compressor<'a>(dictionary: &'a EncoderDictionary) -> Result<Compressor<'a>> {
    let mut compressor = Compressor::with_prepared_dictionary(dictionary)?;
    compressor.include_checksum(true)?;
    Ok(compressor)
}

fn sorted_products(shards: &[PathBuf]) -> Result<impl Iterator<Item = Result<Product>>> {
    let shards: Vec<_> = shards
        .iter()
        .map(|path| merged_products(path))
        .collect::<Result<_>>()?;
    let mut previous: Option<Gtin> = None;

    let products = shards
        .into_iter()
        .kmerge_by(|left, right| match (left, right) {
            (Ok(left), Ok(right)) => left.gtin < right.gtin,
            (left, _) => left.is_err(),
        });
    Ok(products.map(move |product| {
        let product = product?;
        ensure!(previous < Some(product.gtin), "shards are not sorted");
        previous = Some(product.gtin);
        Ok(product)
    }))
}

type Spellings = HashMap<String, HashMap<String, u32>>;

#[derive(Default)]
struct Survey {
    products: u64,
    products_per_source: BTreeMap<Source, u64>,
    fields: BTreeSet<Field>,
    brands: Spellings,
    sample: Sample,
}

impl Survey {
    fn of(shards: &[PathBuf]) -> Result<Self> {
        let mut survey = Self::default();

        for path in shards {
            for product in merged_products(path)? {
                survey.add(&product.with_context(|| format!("{path:?}"))?);
            }
        }
        Ok(survey)
    }

    fn add(&mut self, product: &Product) {
        self.products += 1;
        self.fields.extend(product.fields.keys());
        self.sample.add(product);

        for source in &product.sources {
            *self.products_per_source.entry(*source).or_default() += 1;
        }
        if let Some(brand) = product.fields.get(&Field::Brand) {
            let spellings = self.brands.entry(brand_key(brand)).or_default();
            *spellings.entry(brand.clone()).or_default() += 1;
        }
    }
}

fn most_common_spellings(brands: Spellings) -> HashMap<String, String> {
    brands
        .into_iter()
        .filter(|(_, spellings)| spellings.len() > 1)
        .filter_map(|(brand, spellings)| {
            let most_common = spellings
                .into_iter()
                .max_by(|left, right| (left.1, &left.0).cmp(&(right.1, &right.0)))?;
            Some((brand, most_common.0))
        })
        .collect()
}

#[derive(Default)]
struct Sample {
    texts: Vec<String>,
    size: usize,
    skipped: usize,
    distance: usize,
}

impl Sample {
    fn add(&mut self, product: &Product) {
        self.skipped += 1;
        if self.skipped < self.distance {
            return;
        }

        let text = product.fields.values().join("\n") + "\n";
        self.skipped = 0;
        self.size += text.len();
        self.texts.push(text);

        if self.size > 2 * DICTIONARY_SIZE {
            self.distance = 2 * self.distance.max(1);
            self.texts = self.texts.drain(..).step_by(2).collect();
            self.size = self.texts.iter().map(String::len).sum();
        }
    }

    fn bytes(self) -> Vec<u8> {
        let mut bytes = self.texts.concat().into_bytes();
        bytes.truncate(DICTIONARY_SIZE);
        bytes
    }
}

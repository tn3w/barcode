mod build;
mod company;
mod names;
mod prefixes;
mod registers;
mod survey;
mod wikidata;

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::Result;
use database::Product;
use products::Field;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

pub use build::build;

use crate::names::{is_brand, normalize};
use crate::prefixes::payload;

#[derive(Serialize, Deserialize)]
pub struct Companies {
    built: String,
    companies: Vec<Box<RawValue>>,
    manufacturers: HashMap<Box<str>, u32>,
    brands: HashMap<Box<str>, u32>,
    prefixes: Vec<(u64, u64, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchedBy {
    Manufacturer,
    Brand,
    Prefix,
}

impl Companies {
    pub fn open(path: &Path) -> Result<Self> {
        let file = zstd::Decoder::new(File::open(path)?)?;
        Ok(serde_json::from_reader(BufReader::new(file))?)
    }

    pub fn find(&self, product: &Product) -> Option<(MatchedBy, &RawValue)> {
        let (matched_by, position) = self
            .find_by_name(product)
            .or_else(|| Some((MatchedBy::Prefix, self.find_prefix(product)?)))?;
        Some((matched_by, self.companies.get(position as usize)?))
    }

    fn find_by_name(&self, product: &Product) -> Option<(MatchedBy, u32)> {
        let position = |names: &HashMap<Box<str>, u32>, field| {
            let name = normalize(product.fields.get(&field)?);
            names.get(name.as_str()).copied()
        };
        let manufacturer = position(&self.manufacturers, Field::Manufacturer)
            .map(|position| (MatchedBy::Manufacturer, position));
        manufacturer.or_else(|| {
            let position = position(&self.brands, Field::Brand)?;
            Some((MatchedBy::Brand, position))
        })
    }

    fn find_prefix(&self, product: &Product) -> Option<u32> {
        let has_owner = [Field::Brand, Field::Manufacturer]
            .iter()
            .filter_map(|field| product.fields.get(field))
            .any(|name| is_brand(&normalize(name)));
        if has_owner {
            return None;
        }

        let payload = payload(product.gtin)?;
        let next = self
            .prefixes
            .partition_point(|(first, ..)| *first <= payload);
        let (_, last, company) = self.prefixes.get(next.checked_sub(1)?)?;
        (payload <= *last).then_some(*company)
    }
}

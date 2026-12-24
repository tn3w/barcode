use std::collections::{BTreeMap, HashSet};
use std::io::{BufReader, Read};

use anyhow::{Context, Result, ensure};
use flate2::read::MultiGzDecoder;
use products::{Fact, Field, Gtin, Source};
use serde::Deserialize;
use serde_json::Deserializer;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent, read_text};
use crate::facts::Facts;

const NEWEST_RELEASE: &str =
    "https://pricelists.org/datasets/releases/pricelists-global-products/latest.json";
const LICENSE: &str = "CC-BY-4.0";
const FORMAT: &str = "jsonl.gz";

#[derive(Deserialize)]
struct Release {
    manifest: String,
}

#[derive(Deserialize)]
struct Manifest {
    release: String,
    license: String,
    currencies: BTreeMap<String, Currency>,
}

#[derive(Deserialize)]
struct Currency {
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    format: String,
    url: String,
    records: u64,
}

#[derive(Deserialize)]
struct Product {
    gtin: Option<String>,
    name: Option<String>,
    brand: Option<String>,
    mpn: Option<String>,
    category: Option<String>,
    updated_at: Option<String>,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let release: Release = serde_json::from_str(&read_text(&agent, NEWEST_RELEASE)?)?;
    let manifest = read_text(&agent, &release.manifest)?;
    let manifest: Manifest = serde_json::from_str(&manifest)?;
    let license = &manifest.license;
    println!("release: {}, license: {license}", manifest.release);
    ensure!(license == LICENSE, "the license is now {license}");

    let files = manifest
        .currencies
        .into_values()
        .flat_map(|part| part.files);
    let mut known = HashSet::new();

    for file in files.filter(|file| file.format == FORMAT) {
        let download = Download::open(&agent, &file.url)?;
        let rows = read_products(MultiGzDecoder::new(download), &mut known, facts)
            .with_context(|| file.url.clone())?;
        println!("rows of {}: {rows}", file.url);
        ensure!(rows == file.records, "{} rows expected", file.records);
    }
    ensure!(!known.is_empty(), "no products");
    Ok(())
}

fn read_products(
    list: impl Read,
    known: &mut HashSet<Gtin>,
    facts: &mut Facts,
) -> Result<u64> {
    let list = BufReader::with_capacity(1 << 20, list);
    let mut rows = 0;

    for product in Deserializer::from_reader(list).into_iter::<Product>() {
        match product?.fact() {
            Ok(fact) if !known.insert(fact.gtin) => facts.skip(Skipped::Duplicate),
            fact => facts.save(fact)?,
        }
        rows += 1;
    }
    Ok(rows)
}

impl Product {
    fn fact(self) -> Result<Fact, Skipped> {
        let gtin = restore_zeros(self.gtin.unwrap_or_default());
        let gtin = clean::product(&gtin)?;
        let updated = self.updated_at.unwrap_or_default();
        let month = updated.get(..7).unwrap_or_default();
        let values = [
            (Field::Name, self.name),
            (Field::Brand, self.brand),
            (Field::Model, self.mpn),
            (
                Field::Category,
                self.category.map(|slug| slug.replace('-', " ")),
            ),
        ];
        let filled = values
            .into_iter()
            .filter_map(|(field, text)| Some((field, text?)));
        clean::fact(gtin, Source::Pricelists, month, filled)
    }
}

fn restore_zeros(gtin: String) -> String {
    match gtin.len() {
        10 | 11 => format!("{gtin:0>12}"),
        _ => gtin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const PRODUCTS: &str = r#"
{"product_id":"prod_1","gtin":"5908249811638","brand":null,
"category":"kultura-i-rozrywka","currency":"CZK","name":"Velk\u00fd Klav\u00edr",
"updated_at":"2026-08-16T17:52:24+00:00","mpn":null,"price_snapshot":1581}
{"product_id":"prod_1","gtin":"5908249811638","brand":null,"category":null,
"name":"Klav\u00edr","updated_at":"2026-08-16T17:52:24+00:00","mpn":null}
{"product_id":"prod_2","gtin":"42965008349","brand":null,"category":null,
"name":"Yakima Bait Rooster Tail","updated_at":"2026-09-01T00:00:00+00:00","mpn":null}
{"product_id":"prod_3","gtin":null,"brand":"Patagonia","category":null,
"name":"Down Sweater","updated_at":"2026-08-16T17:52:24+00:00","mpn":"84701"}
"#;

    #[test]
    fn reads_products_once() {
        let facts = collected(|facts| {
            let rows = read_products(PRODUCTS.as_bytes(), &mut HashSet::new(), facts)?;
            assert_eq!(rows, 4);
            Ok(rows)
        });
        let facts = facts.unwrap();
        let piano = &facts["5908249811638"];

        assert_eq!(facts.len(), 2);
        assert_eq!(piano.month, "2026-08");
        assert_eq!(piano.fields[&Field::Name], "Velký Klavír");
        assert_eq!(piano.fields[&Field::Category], "kultura i rozrywka");
        assert!(facts.contains_key("0042965008349"));
    }

    #[test]
    fn refuses_incomplete_lists() {
        let list = &PRODUCTS.as_bytes()[..PRODUCTS.len() - 40];
        let read = |facts: &mut Facts| read_products(list, &mut HashSet::new(), facts);
        assert!(collected(read).is_err());
    }
}

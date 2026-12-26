use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use database::{Database, Product, build, merge, merge_product};
use products::{Fact, Field, Gtin, SHARDS, ShardWriter, Source};
use tempfile::TempDir;

const COUNT: u64 = 3000;

fn facts() -> Vec<Fact> {
    (0..COUNT)
        .map(|number| {
            let payload = 400_638_100_000 + number * 7;
            let gtin = (0..10)
                .find_map(|digit| Gtin::from_number(payload * 10 + digit))
                .unwrap();
            let brand = if number % 5 == 0 { "ACME" } else { "Acme" };
            Fact {
                gtin,
                source: Source::CommonCrawl,
                month: "2024-12".into(),
                website: Some(format!("shop{}.com", number % 9)),
                fields: BTreeMap::from([
                    (Field::Name, format!("Grüner Stift {number}")),
                    (Field::Brand, brand.into()),
                ]),
            }
        })
        .collect()
}

fn expected(fact: &Fact) -> Product {
    let mut product = merge_product(std::slice::from_ref(fact));
    product.fields.insert(Field::Brand, "Acme".into());
    product
}

fn build_file(directory: &Path) -> PathBuf {
    let facts_directory = directory.join("facts");
    let mut writer = ShardWriter::create(&facts_directory, "test").unwrap();
    for fact in facts().iter().rev() {
        writer.write(fact).unwrap();
    }
    writer.finish().unwrap();

    let merged = directory.join("merged");
    fs::create_dir(&merged).unwrap();
    for shard in 0..SHARDS {
        let output = merged.join(format!("{shard}.ndjson.zst"));
        merge(&facts_directory, shard, &output).unwrap();
    }
    let output = directory.join("products.db");
    build(&merged, &output).unwrap();
    output
}

#[test]
fn file_returns_every_product() {
    let directory = TempDir::new().unwrap();
    let database = Database::open(&build_file(directory.path())).unwrap();
    let facts = facts();
    database.check().unwrap();

    for fact in &facts {
        assert_eq!(database.lookup(fact.gtin).unwrap(), Some(expected(fact)));
    }
    let unknown = Gtin::parse("96385074").unwrap();
    assert_eq!(database.lookup(unknown).unwrap(), None);

    let (first, last) = (facts[1000].gtin.number(), facts[2500].gtin.number());
    let range = database.range(first, last, 9999).unwrap();
    let products: Vec<Product> = facts[1000..=2500].iter().map(expected).collect();
    assert_eq!(range, products);
    assert_eq!(database.range(first, last, 5).unwrap(), products[..5]);

    let metadata = database.metadata();
    assert_eq!(metadata.products, COUNT);
    assert_eq!(metadata.products_per_source[&Source::CommonCrawl], COUNT);
}

#[test]
fn file_may_be_in_parts() {
    let directory = TempDir::new().unwrap();
    let bytes = fs::read(build_file(directory.path())).unwrap();
    let path = directory.path().join("parts.db");
    for (part, bytes) in bytes.chunks(bytes.len() / 9).enumerate() {
        fs::write(path.with_added_extension(format!("{part:03}")), bytes).unwrap();
    }

    let database = Database::open(&path).unwrap();
    database.check().unwrap();
    assert_eq!(database.size(), bytes.len() as u64);

    fs::remove_file(directory.path().join("parts.db.004")).unwrap();
    assert!(Database::open(&path).is_err());
}

#[test]
fn damaged_files_are_errors() {
    let directory = TempDir::new().unwrap();
    let bytes = fs::read(build_file(directory.path())).unwrap();
    let damaged = directory.path().join("damaged.db");
    let is_readable = |bytes: &[u8]| {
        fs::write(&damaged, bytes).unwrap();
        Database::open(&damaged).is_ok_and(|database| database.check().is_ok())
    };
    assert!(is_readable(&bytes));

    for length in (0..bytes.len()).step_by(bytes.len() / 50) {
        assert!(!is_readable(&bytes[..length]), "{length}");
    }
    let last_bytes = bytes.len() - 200..bytes.len();
    for position in (0..bytes.len())
        .step_by(bytes.len() / 200)
        .chain(last_bytes)
    {
        let mut changed = bytes.clone();
        changed[position] ^= 0x55;
        assert!(!is_readable(&changed), "{position}");
    }
}

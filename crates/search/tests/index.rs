use std::fs;
use std::path::Path;

use database::Database;
use products::{Fact, Field, Gtin, ShardWriter, Source};
use search::Index;
use tempfile::TempDir;

const PRODUCTS: [(&str, &str, &str); 3] = [
    ("4006381333931", "Grüner Stift", "STABILO"),
    ("4006381333948", "Roter Stift", "STABILO"),
    (
        "4006381333955",
        "Grüner Stift mit Radierer im Etui",
        "Pelikan",
    ),
];

fn build(directory: &Path, products: &[(&str, &str, &str)]) -> Database {
    let (facts, merged) = (directory.join("facts"), directory.join("merged"));
    let mut writer = ShardWriter::create(&facts, "test").unwrap();
    for (barcode, name, brand) in products {
        writer.write(&fact(barcode, name, brand)).unwrap();
    }
    writer.finish().unwrap();

    fs::create_dir_all(&merged).unwrap();
    for shard in 0..products::SHARDS {
        let output = merged.join(format!("{shard}.ndjson.zst"));
        database::merge(&facts, shard, &output).unwrap();
    }
    let path = directory.join("products.db");
    database::build(&merged, &path).unwrap();
    let database = Database::open(&path).unwrap();
    search::build(&database, &directory.join("search.db")).unwrap();
    database
}

fn fact(barcode: &str, name: &str, brand: &str) -> Fact {
    Fact {
        gtin: Gtin::parse(barcode).unwrap(),
        source: Source::OpenFacts,
        month: "2026-12".into(),
        website: None,
        fields: [(Field::Name, name.into()), (Field::Brand, brand.into())].into(),
    }
}

#[test]
fn every_word_must_occur_and_short_names_come_first() {
    let directory = TempDir::new().unwrap();
    let database = build(directory.path(), &PRODUCTS);
    let index = Index::open(&directory.path().join("search.db"), &database).unwrap();
    let find = |question, limit| -> Vec<String> {
        let products = index.find(&database, question, limit).unwrap();
        products
            .iter()
            .map(|product| product.gtin.to_string())
            .collect()
    };

    assert_eq!(find("GRUNER stift", 9), ["4006381333931", "4006381333955"]);
    assert_eq!(find("stift gruner", 1), ["4006381333931"]);
    assert_eq!(find("stabilo rot", 9), Vec::<String>::new());
    assert_eq!(find("stabilo roter", 9), ["4006381333948"]);
    assert_eq!(find("", 9), Vec::<String>::new());
}

#[test]
fn refuses_the_index_of_another_database() {
    let (first, second) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let database = build(first.path(), &PRODUCTS);
    build(second.path(), &PRODUCTS[..2]);
    assert!(Index::open(&second.path().join("search.db"), &database).is_err());
}

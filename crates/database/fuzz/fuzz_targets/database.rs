#![no_main]

use std::path::Path;
use std::{env, fs, process};

use database::{Database, write_varint};
use libfuzzer_sys::fuzz_target;

const MAGIC: &[u8] = b"BARCODE\x01";
const FIRST_BARCODE: u64 = 400_638_133_393;
const METADATA: &[u8] = br#"{"built": "2026-12-26", "products": 1,
    "products_per_source": {"crawler": 1}, "sources": ["crawler", "nudger"],
    "fields": ["name", "brand"]}"#;

// Random bytes would hardly ever pass the checksums, so the unpacked parts are changed.
fuzz_target!(|parts: (Option<&[u8]>, Option<&[u8]>, &[u8])| {
    let (index, metadata, block) = parts;
    let block = pack(block);
    let index = index.map_or_else(|| index_of(&block), <[u8]>::to_vec);
    let sections = [&[], index.as_slice(), metadata.unwrap_or(METADATA)].map(pack);

    let lengths = sections.each_ref().map(|section| section.len() as u64);
    let footer = lengths.map(u64::to_le_bytes).concat();
    let file = [MAGIC, &block, &sections.concat(), &footer, MAGIC].concat();

    let path = env::temp_dir().join(format!("fuzz-{}.db", process::id()));
    fs::write(&path, file).unwrap();
    read(&path);
});

fn read(path: &Path) {
    let Ok(database) = Database::open(path) else {
        return;
    };
    let _ = database.check();
    let _ = database.range(0, u64::MAX, 10);
    database.products().for_each(drop);
}

fn index_of(block: &[u8]) -> Vec<u8> {
    let mut index = Vec::new();
    write_varint(&mut index, FIRST_BARCODE);
    write_varint(&mut index, block.len() as u64);
    index
}

fn pack(bytes: &[u8]) -> Vec<u8> {
    zstd::bulk::compress(bytes, 1).unwrap()
}

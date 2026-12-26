use std::collections::BTreeMap;
use std::fs;

use products::{Fact, Field, Gtin, ShardWriter, Source, read_shard};

#[test]
fn facts_survive_a_round_trip() {
    let directory = tempfile::tempdir().unwrap();
    let fact = Fact {
        gtin: Gtin::parse("4006381333931").unwrap(),
        source: Source::Nudger,
        month: "2026-12".into(),
        website: None,
        fields: BTreeMap::from([(Field::Name, "Stabilo \"Boss\"".into())]),
    };

    let mut writer = ShardWriter::create(directory.path(), "test").unwrap();
    writer.write(&fact).unwrap();
    writer.finish().unwrap();

    let facts: Vec<Fact> = fs::read_dir(directory.path())
        .unwrap()
        .flat_map(|shard| {
            read_shard(&shard.unwrap().path().join("test.ndjson.zst")).unwrap()
        })
        .map(Result::unwrap)
        .collect();
    assert_eq!(facts, [fact]);
}

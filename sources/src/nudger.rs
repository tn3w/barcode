use std::io::{BufReader, Read};

use anyhow::{Context, Result, ensure};
use csv::{ByteRecord, StringRecord};
use flate2::bufread::DeflateDecoder;
use products::{Field, Source};
use serde_json::Value;

use crate::clean;
use crate::download::{Download, agent};
use crate::facts::Facts;

const MANIFEST: &str = "https://data.nudger.fr/manifest.json";
const DATASET: &str = "https://data.nudger.fr/gtin-open-data.zip";
const ZIP_HEADER: usize = 30;
const DEFLATE: u16 = 8;

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let manifest: Value = serde_json::from_reader(Download::open(&agent, MANIFEST)?)?;
    let expected = expected_rows(&manifest).context("manifest without rows")?;

    let download = BufReader::with_capacity(1 << 20, Download::open(&agent, DATASET)?);
    let rows = read_rows(unzip(download)?, facts)?;

    println!("rows: {rows} of {expected}");
    ensure!(rows >= expected / 100 * 99, "the download is incomplete");
    Ok(())
}

fn expected_rows(manifest: &Value) -> Option<u64> {
    manifest["datasets"]
        .as_array()?
        .iter()
        .find(|dataset| dataset["id"] == "gtin")?["rows"]
        .as_u64()
}

pub fn unzip(
    mut archive: BufReader<impl Read>,
) -> Result<DeflateDecoder<BufReader<impl Read>>> {
    let mut header = [0; ZIP_HEADER];
    archive.read_exact(&mut header)?;

    let number = |position| u16::from_le_bytes([header[position], header[position + 1]]);
    ensure!(header.starts_with(b"PK\x03\x04"), "not a zip file");
    ensure!(number(8) == DEFLATE, "unknown compression");

    let mut names = vec![0; usize::from(number(26)) + usize::from(number(28))];
    archive.read_exact(&mut names)?;
    Ok(DeflateDecoder::new(archive))
}

fn read_rows(table: impl Read, facts: &mut Facts) -> Result<u64> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .buffer_capacity(1 << 20)
        .from_reader(table);
    let headers = reader.headers()?.clone();
    let column = |name: &str| {
        let position = headers.iter().position(|header| header == name);
        position.with_context(|| format!("no column {name}"))
    };

    let gtin = column("gtin")?;
    let updated = column("last_updated")?;
    let columns = [
        (Field::Name, column("name")?),
        (Field::Brand, column("brand")?),
        (Field::Model, column("model")?),
        (Field::Category, column("vertical")?),
    ];
    let mut row = ByteRecord::new();
    let mut rows = 0;

    while reader.read_byte_record(&mut row)? {
        rows += 1;
        let text = StringRecord::from_byte_record_lossy(row);
        let value = |position| text.get(position).unwrap_or_default();
        let month = value(updated).get(..7).unwrap_or_default();
        let values = columns.map(|(field, position)| (field, value(position)));

        facts.save(
            clean::product(value(gtin))
                .and_then(|gtin| clean::fact(gtin, Source::Nudger, month, values)),
        )?;
        row = text.into_byte_record();
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    use super::*;

    const TABLE: &str = "gtin,brand,model,name,last_updated,vertical
8718692545014,BANYO,1100LM,\"Eclairage, 1 x 7,5W\",2025-02-06,
9780306406157,,,Un livre,2025-02-06,
";

    fn zip(table: &str) -> Vec<u8> {
        let mut header = [0; ZIP_HEADER];
        header[..4].copy_from_slice(b"PK\x03\x04");
        header[8] = 8;
        header[26] = 5;

        let mut archive = [&header[..], b"a.csv"].concat();
        let mut encoder = DeflateEncoder::new(&mut archive, Compression::fast());
        encoder.write_all(table.as_bytes()).unwrap();
        encoder.finish().unwrap();
        archive
    }

    fn read(archive: &[u8]) -> Result<u64> {
        let directory = tempfile::tempdir()?;
        let mut facts = Facts::create(directory.path(), "nudger")?;
        read_rows(unzip(BufReader::new(archive))?, &mut facts)
    }

    #[test]
    fn reads_all_rows() {
        assert_eq!(read(&zip(TABLE)).unwrap(), 2);
    }

    #[test]
    fn refuses_incomplete_archives() {
        let archive = zip(TABLE);
        assert!(read(&archive[..archive.len() - 20]).is_err());
        assert!(read(b"<html>").is_err());
    }
}

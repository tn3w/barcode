use std::io::{BufReader, Read};

use anyhow::{Context, Result, ensure};
use csv::{ByteRecord, StringRecord};
use flate2::bufread::DeflateDecoder;
use products::{BarcodeType, Fact, Field, Gtin, Source, issuing_country};
use serde_json::Value;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent};
use crate::facts::Facts;

const MANIFEST: &str = "https://data.nudger.fr/manifest.json";
const DATASET: &str = "https://data.nudger.fr/gtin-open-data.zip";
const COLUMNS: usize = 4;
const ZIP_HEADER: usize = 30;
const DEFLATE: u16 = 8;
const PREFIX_INVENTED_BY_SHOPS: u64 = 300;
const SECOND_HAND: &str = "[produit d'occasion]";
const SECOND_HAND_SHOP: &str = "BACK2CAR";
const NOT_BRANDS: [&str; 2] = ["UNIVERSAL", "UNIVERSEL"];
const FRENCH_WORDS: [&str; 25] = [
    "avec", "blanc", "blanche", "bleu", "bébé", "coque", "des", "du", "enfant", "et",
    "femme", "gris", "homme", "housse", "les", "noir", "noire", "pièces", "pour",
    "rouge", "sans", "une", "vert", "à", "étui",
];
const LOST_LETTERS: [(&str, &str); 21] = [
    ("n?ud", "nœud"),
    ("bo?te", "boîte"),
    ("no?l", "noël"),
    ("c?ur", "cœur"),
    ("s?ur", "sœur"),
    ("b?uf", "bœuf"),
    ("v?ux", "vœux"),
    ("gar?on", "garçon"),
    ("fran?ais", "français"),
    ("cale?on", "caleçon"),
    ("per?age", "perçage"),
    ("balan?oire", "balançoire"),
    ("entra?ne", "entraîne"),
    ("cha?ne", "chaîne"),
    ("rafra?ch", "rafraîch"),
    ("dr?le", "drôle"),
    ("contr?le", "contrôle"),
    ("dipl?me", "diplôme"),
    ("pi?ce", "pièce"),
    ("v?tement", "vêtement"),
    ("imperm?able", "imperméable"),
];
const LENGTH_OF_CUT_NAMES: usize = 185;
const LONGEST_SHORTENED_NAME: usize = 120;
const SHORTEST_SHORTENED_NAME: usize = 40;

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

        facts.save(read_product(value(gtin), month, values))?;
        row = text.into_byte_record();
    }
    Ok(rows)
}

fn read_product(
    code: &str,
    month: &str,
    values: [(Field, &str); COLUMNS],
) -> Result<Fact, Skipped> {
    let gtin = clean::product(code)?;
    if is_invented(gtin) {
        return Err(Skipped::InventedBarcode);
    }
    let is_second_hand = values.iter().any(|(field, text)| match field {
        Field::Name => text.to_lowercase().contains(SECOND_HAND),
        Field::Brand => *text == SECOND_HAND_SHOP,
        _ => false,
    });
    if is_second_hand {
        return Err(Skipped::SecondHand);
    }

    let values = values.map(|(field, text)| match field {
        Field::Name => (field, restore_letters(shorten(text))),
        Field::Brand if NOT_BRANDS.contains(&text) => (field, String::new()),
        _ => (field, text.to_owned()),
    });
    let mut fact = clean::fact(gtin, Source::Nudger, month, values)?;
    if fact
        .fields
        .get(&Field::Name)
        .is_some_and(|name| is_french(name))
    {
        fact.fields.insert(Field::Language, "fr".into());
    }
    Ok(fact)
}

fn is_french(name: &str) -> bool {
    let name = name.to_lowercase();
    let mut words = name.split(|letter: char| !letter.is_alphanumeric());
    words.any(|word| FRENCH_WORDS.contains(&word))
}

fn restore_letters(name: &str) -> String {
    if !name.contains('?') {
        return name.to_owned();
    }
    LOST_LETTERS
        .iter()
        .fold(name.to_owned(), |name, (damaged, restored)| {
            name.replace(damaged, restored)
                .replace(&capitalize(damaged), &capitalize(restored))
        })
}

fn capitalize(word: &str) -> String {
    format!("{}{}", word[..1].to_uppercase(), &word[1..])
}

fn is_invented(gtin: Gtin) -> bool {
    match gtin.barcode_type() {
        BarcodeType::Periodical => false,
        BarcodeType::Coupon => true,
        _ => {
            gtin.number() / 10_000_000_000 == PREFIX_INVENTED_BY_SHOPS
                || issuing_country(gtin).is_none()
        }
    }
}

fn shorten(name: &str) -> &str {
    let position = |count| name.char_indices().nth(count).map(|(position, _)| position);
    let (Some(_), Some(longest), Some(shortest)) = (
        position(LENGTH_OF_CUT_NAMES),
        position(LONGEST_SHORTENED_NAME),
        position(SHORTEST_SHORTENED_NAME),
    ) else {
        return name;
    };
    let name = &name[..longest];
    let part = [" - ", ", "].iter().filter_map(|end| name.rfind(end)).max();
    let end = part.filter(|end| *end >= shortest).or(name.rfind(' '));
    &name[..end.unwrap_or(longest)]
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
    fn leaves_out_invented_codes_and_second_hand_offers() {
        let read = |code, name| {
            let values = [
                (Field::Name, name),
                (Field::Brand, "OEM"),
                (Field::Model, ""),
                (Field::Category, ""),
            ];
            read_product(code, "2026-01", values)
        };
        for code in ["3009417675112", "6770000000006", "9900000000004"] {
            let invented = Some(Skipped::InventedBarcode);
            assert_eq!(read(code, "Casque").err(), invented, "{code}");
        }
        let used = read("3600530970292", "Phare [Produit d'occasion]");
        assert_eq!(used.err(), Some(Skipped::SecondHand));
        assert_eq!(read("3600530970292", "Phare").unwrap().fields.len(), 1);
        assert!(read("9771234567898", "Magazine").is_ok());
    }

    #[test]
    fn restores_letters_and_recognizes_french() {
        assert_eq!(restore_letters("Bo?te à n?uds ?"), "Boîte à nœuds ?");
        assert!(is_french("Coque Pour iPhone"));
        assert!(!is_french("DJ Shadow - Endtroducing"));
    }

    #[test]
    fn shortens_only_cut_names() {
        let part = "Coque de téléphone, ";
        assert_eq!(shorten(&part.repeat(9)), part.repeat(9));
        let shortened = shorten(&part.repeat(10)).to_owned();
        assert_eq!(shortened, part.repeat(6).trim_end_matches(", "));
    }

    #[test]
    fn refuses_incomplete_archives() {
        let archive = zip(TABLE);
        assert!(read(&archive[..archive.len() - 20]).is_err());
        assert!(read(b"<html>").is_err());
    }
}

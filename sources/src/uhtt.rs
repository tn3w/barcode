use std::collections::HashSet;
use std::io::{Cursor, Read};

use anyhow::{Result, ensure};
use csv::{ReaderBuilder, StringRecord, Terminator, Trim};
use products::{Fact, Field, Gtin, Source};
use sevenz_rust2::{ArchiveReader, Password};

use crate::clean::{self, Skipped};
use crate::download::{agent, fetch};
use crate::facts::Facts;

const ARCHIVE: &str = "https://github.com/papyrussolution/UhttBarcodeReference/releases/\
                       download/20230913/uhtt_barcode_ref_all.7z";
const MONTH: &str = "2023-09";
const ROWS: u64 = 5_707_962;
const COLUMNS: [&str; 7] = [
    "ID",
    "UPCEAN",
    "Name",
    "CategoryID",
    "CategoryName",
    "BrandID",
    "BrandName",
];
const SMALLEST_ISSUED: u64 = 10_000_000;
const UNSORTED: &str = "Неклассифицированные";

pub fn collect(facts: &mut Facts) -> Result<()> {
    let archive = Cursor::new(fetch(&agent(), ARCHIVE)?);
    let mut archive = ArchiveReader::new(archive, Password::empty())?;
    let mut rows = Ok(0);

    archive.for_each_entries(|_, table| {
        rows = read_products(table, facts);
        Ok(false)
    })?;
    let rows = rows?;
    ensure!(rows == ROWS, "{rows} rows instead of {ROWS}");
    Ok(())
}

fn read_products(table: impl Read, facts: &mut Facts) -> Result<u64> {
    let mut reader = ReaderBuilder::new()
        .delimiter(b'\t')
        .terminator(Terminator::Any(b'\n'))
        .trim(Trim::All)
        .quoting(false)
        .flexible(true)
        .buffer_capacity(1 << 20)
        .from_reader(table);
    ensure!(*reader.headers()? == COLUMNS[..], "unknown columns");
    let mut known = HashSet::new();
    let mut rows = 0;

    for row in reader.records() {
        match read_product(&row?) {
            Ok(fact) if !known.insert(fact.gtin) => facts.skip(Skipped::Duplicate),
            fact => facts.save(fact)?,
        }
        rows += 1;
    }
    Ok(rows)
}

fn read_product(row: &StringRecord) -> Result<Fact, Skipped> {
    let value = |position| row.get(position).unwrap_or_default();
    let code: &str = value(1);
    let name = value(2).replace(code, "");
    let language = if is_russian(&name) { "ru" } else { "" };
    let values = [
        (Field::Language, language.to_owned()),
        (Field::Category, category(value(4))),
        (Field::Brand, value(6).to_owned()),
        (Field::Name, name),
    ];
    let gtin: Gtin = clean::product(code)?;
    if gtin.number() < SMALLEST_ISSUED {
        return Err(Skipped::StoreInternal);
    }
    clean::fact(gtin, Source::Uhtt, MONTH, values)
}

fn is_russian(name: &str) -> bool {
    let name = name.to_lowercase();
    let is_known = |letter: char| {
        !letter.is_alphabetic() || letter.is_ascii() || is_russian_letter(letter)
    };
    name.contains(is_russian_letter) && name.chars().all(is_known)
}

fn is_russian_letter(letter: char) -> bool {
    matches!(letter, 'а'..='я' | 'ё')
}

fn category(path: &str) -> String {
    if path.starts_with(UNSORTED) {
        return String::new();
    }
    let path = path.replace(" (folder)", "");
    let mut names: Vec<&str> = path.split('/').map(str::trim).collect();
    names.dedup();
    names.join(" > ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const TABLE: &str = "\
ID\tUPCEAN\tName\tCategoryID\tCategoryName\tBrandID\tBrandName
3948318\t097421441000\t!b sf mch alm fudge 1.69oz\t1\tНеклассифицированные/default\t0\t
1352182\t4016002028641\tЖаровня culinario с керамич.покрытием 35x 19cm 
\t1\tНеклассифицированные/default\t36947\tCulinario\r
859910\t4607004497070\tХомут р 6.6 стандартный, 4.8x430, белый\r дкс 4607004497070\t\
1710098\tИнструменты (folder)/Хомут\t0\t
";

    #[test]
    fn reads_products() {
        let facts = collected(|facts| {
            let rows = read_products(TABLE.as_bytes(), facts)?;
            assert_eq!(rows, 4);
            Ok(rows)
        });
        let facts = facts.unwrap();
        let clamp = &facts["4607004497070"].fields;

        assert_eq!(facts.len(), 3);
        assert_eq!(
            clamp[&Field::Name],
            "Хомут р 6.6 стандартный, 4.8x430, белый дкс"
        );
        assert_eq!(clamp[&Field::Category], "Инструменты > Хомут");
        assert_eq!(category("Косметика (folder)/Косметика"), "Косметика");
        assert_eq!(clamp[&Field::Language], "ru");
        assert_eq!(facts["0097421441000"].fields.len(), 1);
    }

    #[test]
    fn recognizes_russian() {
        assert!(is_russian("Конфеты Белый Мишка 1kg"));
        assert!(is_russian("Сок 1л"));
        assert!(!is_russian("Білы сыр"));
        assert!(!is_russian("Jacket"));
    }
}

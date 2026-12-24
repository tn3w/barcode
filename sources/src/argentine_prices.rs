use std::collections::HashMap;
use std::io::{BufReader, Read};

use anyhow::{Context, Result, ensure};
use csv::StringRecord;
use products::{Fact, Field, Gtin, Source};
use tar::Archive;
use zstd::Decoder;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent, read_text};
use crate::facts::Facts;
use crate::table::separated_by;

const ARCHIVE_LIST: &str =
    "https://raw.githubusercontent.com/catdevnull/sepa-precios-metadata/HEAD/index.md";
const TABLE: &str = "productos.csv";
const FEWEST_TABLES: usize = 10;

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let list = read_text(&agent, ARCHIVE_LIST)?;
    let address = newest_archive(&list).context("no archive in the list")?;
    println!("archive: {address}");

    let download = Decoder::new(Download::open(&agent, address)?)?;
    let tables = read_archive(BufReader::new(download), facts)?;
    ensure!(tables >= FEWEST_TABLES, "only {tables} shops have products");
    Ok(())
}

fn newest_archive(list: &str) -> Option<&str> {
    let links = list.split("](").skip(1);
    links
        .filter_map(|link| Some(link.split_once(')')?.0))
        .last()
}

fn read_archive(archive: impl Read, facts: &mut Facts) -> Result<usize> {
    let mut products = HashMap::new();
    let mut tables = 0;

    for file in Archive::new(archive).entries()? {
        let file = file?;
        let path = file.path()?.to_string_lossy().into_owned();

        if !path.ends_with(TABLE) {
            continue;
        }
        let month = path.trim_start_matches("./").get(..7);
        let month = month.context("folder without a date")?;
        read_products(file, month, &mut products, facts).context(path.clone())?;
        tables += 1;
    }
    for fact in products.into_values() {
        facts.save(Ok(fact))?;
    }
    Ok(tables)
}

fn read_products(
    table: impl Read,
    month: &str,
    products: &mut HashMap<Gtin, Fact>,
    facts: &mut Facts,
) -> Result<()> {
    let mut reader = separated_by(b'|', table);
    let headers = reader.headers()?.clone();
    let column = |name: &str| {
        let position = headers.iter().position(|header| header.trim() == name);
        position.with_context(|| format!("no column {name}"))
    };
    let columns = [
        column("id_producto")?,
        column("productos_ean")?,
        column("productos_descripcion")?,
        column("productos_marca")?,
    ];

    for row in reader.byte_records() {
        let row = StringRecord::from_byte_record_lossy(row?);
        let values = columns.map(|position| row.get(position).unwrap_or_default().trim());

        match read_product(values, month) {
            Ok(fact) => keep_longest_name(products, fact),
            Err(reason) => facts.skip(reason),
        }
    }
    Ok(())
}

fn read_product(
    [code, has_barcode, name, brand]: [&str; 4],
    month: &str,
) -> Result<Fact, Skipped> {
    if has_barcode != "1" {
        return Err(Skipped::InvalidBarcode);
    }
    let values = [(Field::Name, name), (Field::Brand, brand)];
    clean::fact(
        clean::product(code)?,
        Source::ArgentinePrices,
        month,
        values,
    )
}

fn keep_longest_name(products: &mut HashMap<Gtin, Fact>, fact: Fact) {
    let length = |fact: &Fact| fact.fields.get(&Field::Name).map(String::len);
    let known = products.entry(fact.gtin).or_insert_with(|| fact.clone());

    if length(&fact) > length(known) {
        *known = fact;
    }
}

#[cfg(test)]
mod tests {
    use tar::{Builder, Header};

    use super::*;
    use crate::facts::collected;

    const PRODUCTS: &str = "\u{feff}id_comercio|id_producto|productos_ean|\
productos_descripcion|productos_marca|productos_precio_lista
10|7792281153157|1|SET CUCHARAS \"POSTRE\" X3U|CAROL|999.00
10|7792281153157|1|SET CUCHARAS|CAROL|999.00
10|7794793228903|1|PACK X 2 VEDETINA EVERLAST|S/D|999.00
9|0000000385275|0|FIDEOS LA NOVA PASTA 400G.|NOVA|999.00

Ultima actualizacion: 2026-12-23";

    #[test]
    fn keeps_the_longest_name() {
        let mut archive = Builder::new(Vec::new());
        let mut header = Header::new_gnu();
        header.set_size(PRODUCTS.len() as u64);
        let path = "./2026-12-23/sepa_2_comercio-sepa-10/productos.csv";
        archive
            .append_data(&mut header, path, PRODUCTS.as_bytes())
            .unwrap();
        let archive = archive.into_inner().unwrap();

        let facts = collected(|facts| Ok(read_archive(&archive[..], facts)? as u64));
        let facts = facts.unwrap();
        let spoons = &facts["7792281153157"];

        assert_eq!(facts.len(), 2);
        assert_eq!(spoons.month, "2026-12");
        assert_eq!(spoons.fields[&Field::Name], "SET CUCHARAS \"POSTRE\" X3U");
        assert_eq!(spoons.fields[&Field::Brand], "CAROL");
        assert!(!facts["7794793228903"].fields.contains_key(&Field::Brand));
    }

    #[test]
    fn finds_the_newest_archive() {
        let list = "* a [✅ descargar](https://b.com/1.tar.zst) (primera vez)
* b ❌ (primera vez)
* c [✅ descargar](https://b.com/2.tar.zst) (primera vez)";
        assert_eq!(newest_archive(list), Some("https://b.com/2.tar.zst"));
    }
}

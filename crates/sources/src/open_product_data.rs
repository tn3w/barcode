use std::io::{BufReader, Read};

use anyhow::{Context, Result, ensure};
use products::{Field, Source};

use crate::clean;
use crate::download::{Download, agent};
use crate::facts::Facts;
use crate::nudger::unzip;

const DATASET: &str = "https://raw.githubusercontent.com/ferrisoxide/brocade_sources/\
                       9a5e2e190e2eff7a6072a66fd37eba8f9aa927ce/\
                       product_open_data/pod_gtin.csv.zip";
const ROWS: u64 = 921_804;
const MONTH: &str = "2014-01";
const COLUMNS: [(Field, &str, &str); 7] = [
    (Field::Name, "GTIN Name", ""),
    (Field::Brand, "Brand", ""),
    (Field::Manufacturer, "Logistical Owner (GLN)", ""),
    (Field::Manufacturer, "Brand Owner", ""),
    (Field::Category, "Segmentation (GPC)", ""),
    (Field::Quantity, "Weight (g)", " g"),
    (Field::Quantity, "Volume (ml)", " ml"),
];

pub fn collect(facts: &mut Facts) -> Result<()> {
    let download = BufReader::new(Download::open(&agent(), DATASET)?);
    let rows = read_rows(unzip(download)?, facts)?;
    ensure!(rows == ROWS, "{rows} rows instead of {ROWS}");
    Ok(())
}

fn read_rows(table: impl Read, facts: &mut Facts) -> Result<u64> {
    let mut reader = csv::ReaderBuilder::new().delimiter(b';').from_reader(table);
    let headers = reader.headers()?.clone();
    let column = |name: &str| {
        let position = headers.iter().position(|header| header == name);
        position.with_context(|| format!("no column {name}"))
    };

    let gtin = column("GTIN Code")?;
    let columns = COLUMNS
        .into_iter()
        .map(|(field, name, unit)| Ok((field, column(name)?, unit)))
        .collect::<Result<Vec<_>>>()?;
    let mut rows = 0;

    for row in reader.records() {
        let row = row?;
        let filled = columns
            .iter()
            .filter(|(_, position, _)| !row[*position].is_empty());
        let values = filled.map(|(field, position, unit)| {
            let text = row[*position].trim_end_matches(".0");
            (*field, format!("{text}{unit}"))
        });

        facts.save(clean::product(&row[gtin]).and_then(|gtin| {
            clean::fact(gtin, Source::OpenProductData, MONTH, values)
        }))?;
        rows += 1;
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use products::read_shard;

    use super::*;

    const TABLE: &str = "\
GTIN Code;GTIN Name;Segmentation (GPC);Brand;Brand Owner;Logistical Owner (GLN);\
Weight (g);Volume (ml)
0024300041181;Swiss Cake Rolls;Food;Little Debbie;;McKee Foods;411.0;
0037000404781;Anti-perspirant;;Secret;P&G;Procter & Gamble Company;73.0;
";

    #[test]
    fn reads_products() {
        let directory = tempfile::tempdir().unwrap();
        let mut facts = Facts::create(directory.path(), "test").unwrap();
        assert_eq!(read_rows(TABLE.as_bytes(), &mut facts).unwrap(), 2);
        facts.finish().unwrap();

        let shards = std::fs::read_dir(directory.path()).unwrap();
        let mut facts: Vec<_> = shards
            .flat_map(|shard| {
                read_shard(&shard.unwrap().path().join("test.ndjson.zst")).unwrap()
            })
            .map(Result::unwrap)
            .collect();
        facts.sort_by_key(|fact| fact.gtin);

        assert_eq!(facts[0].fields[&Field::Quantity], "411 g");
        assert_eq!(facts[0].fields[&Field::Manufacturer], "McKee Foods");
        assert_eq!(facts[1].fields[&Field::Manufacturer], "P&G");
    }
}

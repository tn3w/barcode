use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result, ensure};
use csv::StringRecord;
use products::{Fact, Field, Gtin, Source};
use serde::Deserialize;
use ureq::Agent;

use crate::clean::{self, Skipped};
use crate::download::{agent, fetch};
use crate::facts::Facts;
use crate::table::{separated_by, this_month};

const PORTAL: &str = "https://data.gov.rs/api/1/datasets/?page_size=100&q=";
const SEARCHES: [&str; 5] = ["cenovnik", "cenovnici", "cene", "ценовник", "ценовници"];
const NAMES: [&str; 3] = ["naziv proizvoda", "назив производа", "artikal"];
const BRANDS: [&str; 2] = ["robna marka", "робна марка"];
const BARCODES: [&str; 3] = ["barkod proizvoda", "barkod", "баркод производа"];
const FEWEST_SHOPS: usize = 30;

#[derive(Deserialize)]
struct Page {
    data: Vec<Dataset>,
}

#[derive(Deserialize)]
struct Dataset {
    id: String,
    license: Option<String>,
    resources: Vec<Resource>,
}

#[derive(Deserialize)]
struct Resource {
    url: String,
    format: Option<String>,
    last_modified: String,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let mut known = HashSet::new();
    let mut shops = 0;

    for address in find_lists(&agent)? {
        let rows =
            fetch(&agent, &address).and_then(|list| read_list(&list, &mut known, facts));

        match rows {
            Ok(rows) => {
                shops += 1;
                println!("rows of {address}: {rows}");
            }
            Err(error) => eprintln!("{address} is left out: {error}"),
        }
    }
    ensure!(
        shops >= FEWEST_SHOPS,
        "only {shops} shops have a price list"
    );
    Ok(())
}

fn find_lists(agent: &Agent) -> Result<Vec<String>> {
    let mut lists = BTreeMap::new();

    for search in SEARCHES {
        let page: Page =
            serde_json::from_slice(&fetch(agent, &format!("{PORTAL}{search}"))?)?;
        let open = page
            .data
            .into_iter()
            .filter(|dataset| dataset.license.as_deref() == Some("sodl"));

        for dataset in open {
            lists.insert(dataset.id, newest_lists(dataset.resources));
        }
    }
    Ok(lists.into_values().flatten().collect())
}

fn newest_lists(resources: Vec<Resource>) -> Vec<String> {
    let day = |resource: &Resource| resource.last_modified.get(..10).map(str::to_owned);
    let lists: Vec<Resource> = resources
        .into_iter()
        .filter(|resource| resource.format.as_deref() == Some("csv"))
        .collect();
    let newest = lists.iter().filter_map(day).max();

    lists
        .into_iter()
        .filter(|resource| day(resource) == newest)
        .map(|resource| resource.url)
        .collect()
}

fn read_list(list: &[u8], known: &mut HashSet<Gtin>, facts: &mut Facts) -> Result<u64> {
    let first_line = list.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let delimiter = if first_line.contains(&b';') {
        b';'
    } else {
        b','
    };
    let mut reader = separated_by(delimiter, list);
    let headers = reader.headers()?.clone();
    let barcode = find_column(&headers, &BARCODES)?;
    let columns = [
        (Field::Name, Some(find_column(&headers, &NAMES)?)),
        (Field::Brand, find_column(&headers, &BRANDS).ok()),
    ];
    let month = this_month();
    let mut rows = 0;

    for row in reader.byte_records() {
        let row = StringRecord::from_byte_record_lossy(row?);
        facts.save(read_product(&row, barcode, columns, &month, known))?;
        rows += 1;
    }
    Ok(rows)
}

fn find_column(headers: &StringRecord, names: &[&str]) -> Result<usize> {
    let position = headers.iter().position(|header| {
        let header = header.trim().to_lowercase().replace('_', " ");
        names.contains(&header.as_str())
    });
    position.with_context(|| format!("no column {}", names[0]))
}

fn read_product(
    row: &StringRecord,
    barcode: usize,
    columns: [(Field, Option<usize>); 2],
    month: &str,
    known: &mut HashSet<Gtin>,
) -> Result<Fact, Skipped> {
    let value = |position: Option<usize>| {
        position
            .and_then(|position| row.get(position))
            .unwrap_or_default()
    };
    let gtin = clean::product(value(Some(barcode)).trim())?;

    if known.contains(&gtin) {
        return Err(Skipped::Duplicate);
    }
    let values = columns.map(|(field, position)| (field, value(position)));
    let fact = clean::fact(gtin, Source::PriceLists, month, values)?;
    known.insert(gtin);
    Ok(fact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const LATIN: &str = "\u{feff}KATEGORIJA;NAZIV_PROIZVODA;ROBNA_MARKA;BARKOD
18;Pizza sos Mutti 400g;Mutti;8005110551215
18;Pizza sos;Mutti;8005110551215";
    const CYRILLIC: &str = "Назив производа;Робна марка;Баркод производа
NEVENA MARAMICE A72;NEVENA;8600060111641";

    #[test]
    fn reads_both_alphabets_once() {
        let mut known = HashSet::new();
        let facts = collected(|facts| {
            read_list(LATIN.as_bytes(), &mut known, facts)?;
            read_list(CYRILLIC.as_bytes(), &mut known, facts)
        });
        let facts = facts.unwrap();

        assert_eq!(facts.len(), 2);
        assert_eq!(
            facts["8005110551215"].fields[&Field::Name],
            "Pizza sos Mutti 400g"
        );
        assert_eq!(facts["8600060111641"].fields[&Field::Brand], "NEVENA");
    }

    #[test]
    fn refuses_other_pages() {
        let page = b"<html>Just a moment</html>";
        let mut known = HashSet::new();
        assert!(collected(|facts| read_list(page, &mut known, facts)).is_err());
    }
}

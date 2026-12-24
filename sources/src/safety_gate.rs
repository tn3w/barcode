use std::collections::HashSet;

use anyhow::{Result, ensure};
use products::{Fact, Field, Gtin, Source};
use quick_xml::de::from_str;
use serde::Deserialize;

use crate::clean::{self, Skipped};
use crate::download::{agent, read_text};
use crate::facts::Facts;

const REPORTS: &str = "https://ec.europa.eu/safety-gate-alerts/api/download/\
                       weeklyReport/list/xml/en";
const FIRST_YEAR_WITH_BARCODES: u16 = 2020;
const FEWEST_REPORTS: usize = 350;
const LONGEST_BARCODE: usize = 14;

#[derive(Deserialize)]
struct List {
    #[serde(rename = "weeklyReport")]
    reports: Vec<Link>,
}

#[derive(Deserialize)]
struct Link {
    year: u16,
    #[serde(rename = "URL")]
    address: String,
}

#[derive(Deserialize)]
struct Report {
    #[serde(default, rename = "notifications")]
    alerts: Vec<Alert>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Alert {
    publication_date: String,
    category: String,
    product: String,
    brand: String,
    name: String,
    #[serde(rename = "type_numberOfModel")]
    model: String,
    barcode: String,
    country_of_origin: String,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let list: List = from_str(&read_text(&agent, REPORTS)?)?;
    let mut reports = list.reports;
    reports.retain(|report| report.year >= FIRST_YEAR_WITH_BARCODES);
    println!("reports: {}", reports.len());
    ensure!(reports.len() >= FEWEST_REPORTS, "reports are missing");

    let mut known = HashSet::new();

    for report in reports {
        read_report(&read_text(&agent, &report.address)?, &mut known, facts)?;
    }
    Ok(())
}

fn read_report(report: &str, known: &mut HashSet<Gtin>, facts: &mut Facts) -> Result<()> {
    let report: Report = from_str(report)?;

    for alert in report.alerts {
        for barcode in split_barcodes(&alert.barcode) {
            match alert.fact(&barcode) {
                Ok(fact) if !known.insert(fact.gtin) => facts.skip(Skipped::Duplicate),
                fact => facts.save(fact)?,
            }
        }
    }
    Ok(())
}

impl Alert {
    fn fact(&self, barcode: &str) -> Result<Fact, Skipped> {
        let month: Vec<&str> = self.publication_date.rsplit('-').take(2).collect();
        let name = match self.name.trim() {
            "" => &self.product,
            name => name,
        };
        let values = [
            (Field::Name, name),
            (Field::Brand, &self.brand),
            (Field::Model, &self.model),
            (
                Field::Category,
                &format!("{} > {}", self.category, self.product),
            ),
            (Field::Origin, &self.country_of_origin),
        ];
        let gtin = clean::product(barcode)?;
        clean::fact(gtin, Source::SafetyGate, &month.join("-"), values)
    }
}

fn split_barcodes(text: &str) -> Vec<String> {
    let parts = text.split(|letter: char| !letter.is_ascii_digit() && letter != ' ');
    let barcodes = parts.flat_map(|part| {
        let joined = part.replace(' ', "");

        if joined.len() <= LONGEST_BARCODE {
            return vec![joined];
        }
        part.split_whitespace().map(str::to_owned).collect()
    });
    barcodes.filter(|barcode| !barcode.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const REPORT: &str = "<Safety-Gate><report_week>48</report_week><notifications>\
<publicationDate>01-12-2026</publicationDate>\
<category><![CDATA[Gas appliances and components]]></category>\
<product><![CDATA[Gas stove]]></product><brand><![CDATA[MULTIFIRE 3]]></brand>\
<name><![CDATA[]]></name>\
<type_numberOfModel><![CDATA[PIN51CO4354]]></type_numberOfModel>\
<barcode><![CDATA[3856005176199]]></barcode>\
<countryOfOrigin>People's Republic of China</countryOfOrigin>\
</notifications><notifications><product><![CDATA[Hand soap]]></product>\
<barcode><![CDATA[]]></barcode></notifications></Safety-Gate>";

    #[test]
    fn reads_alerts_with_barcode() {
        let facts = collected(|facts| {
            let mut known = HashSet::new();
            read_report(REPORT, &mut known, facts)?;
            read_report(REPORT, &mut known, facts).map(|()| 1)
        });
        let facts = facts.unwrap();
        let expected = [
            (Field::Name, "Gas stove"),
            (Field::Brand, "MULTIFIRE 3"),
            (Field::Model, "PIN51CO4354"),
            (Field::Category, "Gas appliances and components > Gas stove"),
            (Field::Origin, "People's Republic of China"),
        ];

        assert_eq!(facts.len(), 1);
        assert_eq!(facts["3856005176199"].month, "2026-12");
        assert_eq!(
            facts["3856005176199"].fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn splits_barcodes() {
        assert_eq!(split_barcodes("0 639072 227208"), ["0639072227208"]);
        assert_eq!(
            split_barcodes(" 3700408675219  3700408675257, 4891459927835"),
            ["3700408675219", "3700408675257", "4891459927835"]
        );
    }
}

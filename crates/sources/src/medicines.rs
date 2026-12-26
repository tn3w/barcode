use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Read};

use anyhow::{Context, Result, bail, ensure};
use encoding_rs::{EUC_KR, WINDOWS_1252};
use products::{Field, Source};
use serde::Deserialize;
use ureq::Agent;
use zip::read::read_zipfile_from_stream;

use crate::clean;
use crate::download::{Download, agent, fetch, find_link};
use crate::facts::Facts;
use crate::table::{Table, separated_by, this_month};

const KOREA_PAGE: &str = "https://www.data.go.kr/tcs/dss/selectFileDataDownload.do\
                          ?publicDataPk=15067462&fileDetailSn=1";
const KOREA_FILE: &str = "https://www.data.go.kr/cmm/cmm/fileDownload.do\
                          ?fileDetailSn=1&atchFileId=";
const KOREA: Table = Table {
    source: Source::Medicines,
    codes: &["표준코드"],
    month: None,
    fields: &[
        (Field::Name, "한글상품명"),
        (Field::Manufacturer, "업체명"),
        (Field::Quantity, "약품규격"),
    ],
};

const BRAZIL_FILE: &str = "https://dados.anvisa.gov.br/dados/TA_PRECO_MEDICAMENTO.csv";
const BRAZIL: Table = Table {
    source: Source::Medicines,
    codes: &["EAN 1", "EAN 2", "EAN 3"],
    month: None,
    fields: &[
        (Field::Name, "PRODUTO"),
        (Field::Manufacturer, "LABORATÓRIO"),
        (Field::Quantity, "APRESENTAÇÃO"),
    ],
};

const SPAIN_FILE: &str = "https://listadomedicamentos.aemps.gob.es/prescripcion.zip";
const FRANCE_FILES: &str =
    "https://base-donnees-publique.medicaments.gouv.fr/download/file";
const UNITED_STATES_FILE: &str =
    "https://download.open.fda.gov/drug/ndc/drug-ndc-0001-of-0001.json.zip";

#[derive(Deserialize)]
struct SpanishList {
    prescription: Vec<SpanishMedicine>,
}

#[derive(Deserialize)]
struct SpanishMedicine {
    des_prese: String,
    nro_conte: Option<String>,
    #[serde(default)]
    gtin: Vec<SpanishCodes>,
    #[serde(default)]
    ntin: Vec<SpanishCodes>,
}

#[derive(Deserialize)]
struct SpanishCodes {
    #[serde(default)]
    codigo: Vec<String>,
}

#[derive(Deserialize)]
struct AmericanList {
    results: Vec<AmericanMedicine>,
}

#[derive(Deserialize)]
struct AmericanMedicine {
    brand_name: Option<String>,
    generic_name: Option<String>,
    labeler_name: Option<String>,
    #[serde(default)]
    packaging: Vec<AmericanPackage>,
    #[serde(default)]
    openfda: AmericanCodes,
}

#[derive(Deserialize)]
struct AmericanPackage {
    package_ndc: String,
    description: String,
}

#[derive(Default, Deserialize)]
struct AmericanCodes {
    #[serde(default)]
    upc: Vec<String>,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    println!("rows of Korea: {}", collect_korea(&agent, facts)?);
    println!("rows of Brazil: {}", collect_brazil(&agent, facts)?);
    println!("rows of Spain: {}", collect_spain(&agent, facts)?);
    println!("rows of France: {}", collect_france(&agent, facts)?);
    println!(
        "rows of the United States: {}",
        collect_united_states(&agent, facts)?
    );
    Ok(())
}

fn collect_korea(agent: &Agent, facts: &mut Facts) -> Result<u64> {
    let file = find_link(agent, KOREA_PAGE, "FILE_", "")?;
    let mut table = Vec::new();
    Download::open(agent, &format!("{KOREA_FILE}{file}"))?.read_to_end(&mut table)?;

    let (table, ..) = EUC_KR.decode(&table);
    KOREA.read(separated_by(b',', table.as_bytes()), facts)
}

fn collect_brazil(agent: &Agent, facts: &mut Facts) -> Result<u64> {
    let table = Download::open(agent, BRAZIL_FILE)?;
    BRAZIL.read(separated_by(b';', table), facts)
}

fn collect_spain(agent: &Agent, facts: &mut Facts) -> Result<u64> {
    let mut archive = Cursor::new(fetch(agent, SPAIN_FILE)?);

    while let Some(file) = read_zipfile_from_stream(&mut archive)? {
        if file.name()? == "Prescripcion.xml" {
            return read_spain(BufReader::new(file), facts);
        }
    }
    bail!("no Prescripcion.xml")
}

fn read_spain(list: impl BufRead, facts: &mut Facts) -> Result<u64> {
    let list: SpanishList = quick_xml::de::from_reader(list)?;
    let month = this_month();

    for medicine in &list.prescription {
        let codes = medicine.gtin.iter().chain(&medicine.ntin);
        let values = [
            (Field::Name, medicine.des_prese.as_str()),
            (
                Field::Quantity,
                medicine.nro_conte.as_deref().unwrap_or_default(),
            ),
        ];
        for code in codes.flat_map(|codes| &codes.codigo) {
            save(code, &month, values, facts)?;
        }
    }
    Ok(list.prescription.len() as u64)
}

fn collect_france(agent: &Agent, facts: &mut Facts) -> Result<u64> {
    let medicines = fetch(agent, &format!("{FRANCE_FILES}/CIS_bdpm.txt"))?;
    let packages = fetch(agent, &format!("{FRANCE_FILES}/CIS_CIP_bdpm.txt"))?;
    let (medicines, ..) = WINDOWS_1252.decode(&medicines);
    read_france(&medicines, &String::from_utf8(packages)?, facts)
}

fn read_france(medicines: &str, packages: &str, facts: &mut Facts) -> Result<u64> {
    let month = this_month();
    let columns = |line| str::split(line, '\t').collect::<Vec<_>>();
    let medicines: HashMap<&str, (&str, &str)> = medicines
        .lines()
        .filter_map(|line| match columns(line)[..] {
            [id, name, _, _, _, _, _, _, _, _, holder, ..] => Some((id, (name, holder))),
            _ => None,
        })
        .collect();

    for line in packages.lines() {
        let [id, _, package, _, _, _, code, ..] = columns(line)[..] else {
            continue;
        };
        let (name, holder) = medicines.get(id).copied().unwrap_or_default();
        let values = [
            (Field::Name, name),
            (Field::Manufacturer, holder),
            (Field::Quantity, package),
        ];
        save(code, &month, values, facts)?;
    }
    ensure!(!medicines.is_empty(), "no French medicines");
    Ok(packages.lines().count() as u64)
}

fn collect_united_states(agent: &Agent, facts: &mut Facts) -> Result<u64> {
    let mut archive = Download::open(agent, UNITED_STATES_FILE)?;
    let list = read_zipfile_from_stream(&mut archive)?.context("empty archive")?;
    read_united_states(BufReader::new(list), facts)
}

fn read_united_states(list: impl Read, facts: &mut Facts) -> Result<u64> {
    let list: AmericanList = serde_json::from_reader(list)?;
    let month = this_month();

    for medicine in &list.results {
        let name = medicine
            .brand_name
            .as_ref()
            .or(medicine.generic_name.as_ref());

        for code in &medicine.openfda.upc {
            let package = find_package(code, &medicine.packaging);

            if package.is_none() && code.starts_with("03") {
                continue;
            }
            let values = [
                (Field::Name, name.map_or("", String::as_str)),
                (
                    Field::Manufacturer,
                    medicine.labeler_name.as_deref().unwrap_or(""),
                ),
                (Field::Quantity, package.unwrap_or("")),
            ];
            save(code, &month, values, facts)?;
        }
    }
    Ok(list.results.len() as u64)
}

fn find_package<'a>(code: &str, packages: &'a [AmericanPackage]) -> Option<&'a str> {
    let national_code = code.strip_prefix("03")?.get(..10)?;
    let package = packages
        .iter()
        .find(|package| package.package_ndc.replace('-', "") == national_code)?;
    package.description.split(" (").next()
}

fn save(
    code: &str,
    month: &str,
    values: impl IntoIterator<Item = (Field, impl AsRef<str>)>,
    facts: &mut Facts,
) -> Result<()> {
    let product = clean::product(code);
    facts.save(
        product.and_then(|gtin| clean::fact(gtin, Source::Medicines, month, values)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    #[test]
    fn reads_spain() {
        let list = "<aemps_prescripcion><header/>\
<prescription><des_prese>AMOXICILINA, 100 viales</des_prese>\
<nro_conte>100 viales</nro_conte>\
<ntin><codigo>08470006000458</codigo></ntin></prescription>\
<prescription><des_prese>Sin código</des_prese></prescription>\
</aemps_prescripcion>";
        let facts = collected(|facts| read_spain(list.as_bytes(), facts)).unwrap();
        assert_eq!(facts.len(), 1);
        assert_eq!(
            facts["8470006000458"].fields[&Field::Quantity],
            "100 viales"
        );
    }

    #[test]
    fn joins_french_packages() {
        let medicine = "60002283\tANASTROZOLE 1 mg\t\t\t\t\t\t\t\t\t ACCORD\tNon";
        let package = "60002283\t4949729\tplaquette de 30\t\t\t\t3400949497294\toui";
        let facts = collected(|facts| read_france(medicine, package, facts)).unwrap();
        let fields = &facts["3400949497294"].fields;

        assert_eq!(fields[&Field::Name], "ANASTROZOLE 1 mg");
        assert_eq!(fields[&Field::Manufacturer], "ACCORD");
        assert_eq!(fields[&Field::Quantity], "plaquette de 30");
    }

    #[test]
    fn leaves_out_barcodes_of_other_strengths() {
        let list = r#"{"results":[{"brand_name":"Lenalidomide","packaging":[{
            "package_ndc":"0480-1241-28",
            "description":"28 CAPSULE in 1 BOTTLE (0480-1241-28)"}],
            "openfda":{"upc":["0304801241281","0304801242288"]}}]}"#;
        let facts =
            collected(|facts| read_united_states(list.as_bytes(), facts)).unwrap();

        assert_eq!(facts.len(), 1);
        assert_eq!(
            facts["0304801241281"].fields[&Field::Quantity],
            "28 CAPSULE in 1 BOTTLE"
        );
    }
}

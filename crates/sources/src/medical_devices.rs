use std::io::Read;

use anyhow::{Context, Result};
use csv::ReaderBuilder;
use products::{Field, Source};
use zip::read::read_zipfile_from_stream;

use crate::download::{Download, agent, find_link};
use crate::facts::Facts;
use crate::table::Table;

const PAGE: &str = "https://accessgudid.nlm.nih.gov/download/delimited";
const FILES: &str = "https://accessgudid.nlm.nih.gov/release_files/download/\
                     AccessGUDID_Delimited_Full_Release_";
const DEVICES: Table = Table {
    source: Source::MedicalDevices,
    codes: &["PrimaryDI"],
    month: Some("publicVersionDate"),
    fields: &[
        (Field::Name, "brandName"),
        (Field::Name, "deviceDescription"),
        (Field::Brand, "brandName"),
        (Field::Manufacturer, "companyName"),
        (Field::Model, "versionModelNumber"),
    ],
};

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let link = find_link(&agent, PAGE, FILES, ".zip")?;
    let mut archive = Download::open(&agent, &link)?;
    let devices = read_zipfile_from_stream(&mut archive)?.context("empty archive")?;

    println!("rows: {}", read_devices(devices, facts)?);
    Ok(())
}

fn read_devices(table: impl Read, facts: &mut Facts) -> Result<u64> {
    let reader = ReaderBuilder::new()
        .delimiter(b'|')
        .quoting(false)
        .flexible(true)
        .buffer_capacity(1 << 20)
        .from_reader(table);
    DEVICES.read(reader, facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const TABLE: &str = "\
PrimaryDI|publicVersionDate|brandName|versionModelNumber|companyName|deviceDescription
00887868544699|2023-11-02|SMOOTH PEG|131227008|Biomet|
07332339212087|2023-11-02|STILLE|111-21477-8|Stille AB|OSTEOTOME 8\" 18 cm
EMKAR41RT9|2023-11-02|MEDENTiKA|R 41 RT|MEDENTiKA GmbH|Guide sleeve";

    #[test]
    fn reads_devices() {
        let facts = collected(|facts| read_devices(TABLE.as_bytes(), facts)).unwrap();
        let device = &facts["7332339212087"];

        assert_eq!(facts.len(), 2);
        assert_eq!(facts["0887868544699"].fields[&Field::Name], "SMOOTH PEG");
        assert_eq!(device.month, "2023-11");
        assert_eq!(device.fields[&Field::Name], "OSTEOTOME 8\" 18 cm");
        assert_eq!(device.fields[&Field::Model], "111-21477-8");
    }
}

use std::io::{BufReader, Read};

use anyhow::{Result, ensure};
use flate2::bufread::MultiGzDecoder;
use products::{Field, Source};
use serde::Deserialize;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent};
use crate::facts::Facts;
use crate::table::{separated_by, this_month};

const DEVICES: &str = "https://api.datalake.sante.service.ec.europa.eu/eudamed-udi-full/\
                       ?format=csv&api-version=v1.0";
const LENGTH_OF_GERMAN_PHARMACY_CODES: usize = 12;

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
struct Device {
    primary_di: String,
    trade_name: String,
    device_name: String,
    reference: String,
    mf_name: String,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let download = BufReader::new(Download::open(&agent(), DEVICES)?);
    let rows = read_devices(MultiGzDecoder::new(download), facts)?;
    ensure!(rows > 0, "no devices");
    println!("rows: {rows}");
    Ok(())
}

fn read_devices(table: impl Read, facts: &mut Facts) -> Result<u64> {
    let month = this_month();
    let mut rows = 0;

    for device in separated_by(b',', table).into_deserialize() {
        let device: Device = device?;
        rows += 1;

        if device.primary_di.len() == LENGTH_OF_GERMAN_PHARMACY_CODES {
            facts.skip(Skipped::InvalidBarcode);
            continue;
        }
        let values = [
            (Field::Name, device.device_name),
            (Field::Brand, device.trade_name),
            (Field::Manufacturer, device.mf_name),
            (Field::Model, device.reference),
        ];
        facts.save(clean::product(&device.primary_di).and_then(|gtin| {
            clean::fact(gtin, Source::EuMedicalDevices, &month, values)
        }))?;
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const TABLE: &str = "\
ID,TRADE_NAME,REFERENCE,PRIMARY_DI,DEVICE_NAME,MF_NAME
1,\"Memory\",\"01810410833010\",\"04018839669219\",\"Rundstrick\",\"Ofa Bamberg GmbH\"
2,,\"783\",\"00815137020506\",\"TomoSPOT\",\"Beekley Corporation\"
3,\"PMMA DISK\",\"P-V8\",\"XXPMD985M35PV8\",,\"YAMAHACHI DENTAL MFG., CO.\"";

    #[test]
    fn reads_devices_with_gtin() {
        let facts = collected(|facts| read_devices(TABLE.as_bytes(), facts)).unwrap();
        assert_eq!(facts.len(), 2);

        let stocking = &facts["4018839669219"].fields;
        assert_eq!(stocking[&Field::Name], "Rundstrick");
        assert_eq!(stocking[&Field::Brand], "Memory");
        assert_eq!(facts["0815137020506"].fields[&Field::Model], "783");
    }

    #[test]
    fn leaves_out_german_pharmacy_codes() {
        let table = "TRADE_NAME,REFERENCE,PRIMARY_DI,DEVICE_NAME,MF_NAME
Compress,1,036000291452,,Maker";
        let facts = collected(|facts| read_devices(table.as_bytes(), facts)).unwrap();
        assert!(facts.is_empty());
    }
}

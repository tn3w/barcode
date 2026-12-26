use anyhow::{Result, ensure};
use products::{Field, Source};
use zip::read::read_zipfile_from_stream;

use crate::download::{Download, agent, fetch, find_link};
use crate::facts::Facts;
use crate::table::{Table, separated_by};

const CLOTHING_PAGE: &str =
    "https://www.data.gouv.fr/api/1/datasets/6926d87a651def3a68c211ec/";
const CLOTHING_FILES: &str = "https://static.data.gouv.fr/resources/\
                              affichage-environnemental-des-vetements/";
const CLOTHING_LABELS: Table = Table {
    source: Source::ClothingLabels,
    codes: &["GTIN"],
    month: Some("Date de création"),
    fields: &[
        (Field::Name, "Catégorie"),
        (Field::Brand, "Marque"),
        (Field::Category, "Catégorie"),
        (Field::Model, "Référence interne"),
    ],
};

const SUPPLEMENTS: &str =
    "https://api.ods.od.nih.gov/dsld/s3/data/DSLD-full-database-CSV.zip";
const SUPPLEMENT_LABELS: Table = Table {
    source: Source::SupplementLabels,
    codes: &["Bar Code"],
    month: Some("Date Entered into DSLD"),
    fields: &[
        (Field::Name, "Product Name"),
        (Field::Brand, "Brand Name"),
        (Field::Quantity, "Net Contents"),
    ],
};

const ENERGY_STAR_PRODUCTS: &str =
    "https://data.energystar.gov/resource/8edu-y555.csv?$limit=1000000";
const ENERGY_STAR: Table = Table {
    source: Source::EnergyStar,
    codes: &["upc"],
    month: None,
    fields: &[
        (Field::Name, "model_name"),
        (Field::Brand, "brand_name"),
        (Field::Category, "product_type"),
        (Field::Model, "model_number"),
    ],
};

const ECOLABEL_PRODUCTS: &str = "https://publicstorage.data.env.service.ec.europa.eu/\
                                 ecolabel/exports/most-recent-export.csv";
const EU_ECOLABEL: Table = Table {
    source: Source::EuEcolabel,
    codes: &["code_value"],
    month: Some("extract_date"),
    fields: &[
        (Field::Name, "product_or_service_name"),
        (Field::Manufacturer, "company_name"),
        (Field::Category, "group_name"),
    ],
};

pub fn collect_clothing_labels(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let link = find_link(&agent, CLOTHING_PAGE, CLOTHING_FILES, ".csv")?;
    let reader = separated_by(b',', Download::open(&agent, &link)?);
    println!("rows: {}", CLOTHING_LABELS.read(reader, facts)?);
    Ok(())
}

pub fn collect_supplement_labels(facts: &mut Facts) -> Result<()> {
    let mut archive = Download::open(&agent(), SUPPLEMENTS)?;
    let mut rows = 0;

    while let Some(file) = read_zipfile_from_stream(&mut archive)? {
        if file.name()?.contains("ProductOverview") {
            rows += SUPPLEMENT_LABELS.read(separated_by(b',', file), facts)?;
        }
    }
    ensure!(rows > 0, "no product overview");
    println!("rows: {rows}");
    Ok(())
}

pub fn collect_energy_star(facts: &mut Facts) -> Result<()> {
    let table = fetch(&agent(), ENERGY_STAR_PRODUCTS)?;
    let rows = ENERGY_STAR.read(separated_by(b',', &table[..]), facts)?;
    println!("rows: {rows}");
    Ok(())
}

pub fn collect_eu_ecolabel(facts: &mut Facts) -> Result<()> {
    let table = Download::open(&agent(), ECOLABEL_PRODUCTS)?;
    let rows = EU_ECOLABEL.read(separated_by(b';', table), facts)?;
    println!("rows: {rows}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    #[test]
    fn reads_clothing_labels() {
        let table = "\
Marque,Catégorie,GTIN,Référence interne,Date de création
CYRILLUS,Pantalon / Short,3608524539609,70209-0932,2025-09-30";
        let reader = separated_by(b',', table.as_bytes());
        let facts = collected(|facts| CLOTHING_LABELS.read(reader, facts)).unwrap();
        let trousers = &facts["3608524539609"];

        assert_eq!(trousers.month, "2025-09");
        assert_eq!(trousers.fields[&Field::Brand], "CYRILLUS");
        assert_eq!(trousers.fields[&Field::Category], "Pantalon / Short");
    }

    #[test]
    fn reads_barcodes_with_spaces() {
        let table = "\
Product Name,Brand Name,Bar Code,Net Contents,Date Entered into DSLD
B-2 100 mg,Vitamin World,0 74312 70640 0,100 Tablet(s),2011-11-25";
        let reader = separated_by(b',', table.as_bytes());
        let facts = collected(|facts| SUPPLEMENT_LABELS.read(reader, facts)).unwrap();
        assert_eq!(facts["0074312706400"].fields[&Field::Name], "B-2 100 mg");
    }

    #[test]
    fn labels_products_of_label_registers() {
        let table = "\
upc,model_name,brand_name,product_type,model_number
883049361154,Dishwasher,Whirlpool,Dishwashers,WDT750SAHZ";
        let reader = separated_by(b',', table.as_bytes());
        let facts = collected(|facts| ENERGY_STAR.read(reader, facts)).unwrap();
        assert_eq!(
            facts["0883049361154"].fields[&Field::Labels],
            "en:energy-star"
        );
    }

    #[test]
    fn fails_when_a_column_is_missing() {
        let reader = separated_by(b',', "upc,brand_name".as_bytes());
        assert!(collected(|facts| ENERGY_STAR.read(reader, facts)).is_err());
    }
}

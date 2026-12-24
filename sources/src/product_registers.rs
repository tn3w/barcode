use anyhow::Result;
use products::{Field, Source};

use crate::download::{Download, agent, find_link};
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
        (Field::Brand, "Marque"),
        (Field::Category, "Catégorie"),
        (Field::Model, "Référence interne"),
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
}

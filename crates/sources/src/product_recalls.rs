use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use products::{Fact, Field, Source};
use serde::Deserialize;

use crate::clean::{self, Skipped};
use crate::download::{agent, fetch};
use crate::facts::Facts;
use crate::open_facts::producer_code;

const ADDRESS: &str = "https://data.economie.gouv.fr/api/explore/v2.1/catalog/datasets/\
    rappelconso-v2-gtin-espaces/exports/json?select=date_publication,libelle,\
    marque_produit,sous_categorie_produit,marque_salubrite,identification_produits";
const FEWEST_RECALLS: usize = 15_000;

#[derive(Deserialize)]
struct Recall {
    #[serde(rename = "date_publication")]
    date: Option<String>,
    #[serde(rename = "libelle")]
    name: Option<String>,
    #[serde(rename = "marque_produit")]
    brand: Option<String>,
    #[serde(rename = "sous_categorie_produit")]
    category: Option<String>,
    #[serde(rename = "marque_salubrite")]
    producer_code: Option<String>,
    #[serde(rename = "identification_produits")]
    batches: Option<Vec<String>>,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let recalls: Vec<Recall> = serde_json::from_slice(&fetch(&agent(), ADDRESS)?)?;
    ensure!(recalls.len() >= FEWEST_RECALLS, "only {}", recalls.len());

    for recall in &recalls {
        if let Some(barcode) = only_barcode(recall) {
            facts.save(read_recall(recall, barcode))?;
        }
    }
    println!("rows: {}", recalls.len());
    Ok(())
}

fn only_barcode(recall: &Recall) -> Option<&str> {
    let batches = recall.batches.iter().flatten();
    let barcodes: BTreeSet<&str> = batches
        .filter_map(|batch| batch.split('$').next())
        .filter(|barcode| !barcode.is_empty())
        .collect();
    (barcodes.len() == 1).then(|| barcodes.first().copied())?
}

fn read_recall(recall: &Recall, barcode: &str) -> Result<Fact, Skipped> {
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let code = text(&recall.producer_code).replace(['.', ' '], "-");
    let values = [
        (Field::Name, text(&recall.name)),
        (Field::Brand, text(&recall.brand)),
        (Field::Category, text(&recall.category)),
        (
            Field::ProducerCodes,
            producer_code(&code).unwrap_or_default(),
        ),
        (Field::Countries, "FR".to_owned()),
    ];
    let month = text(&recall.date).chars().take(7).collect::<String>();
    clean::fact(
        clean::product(barcode)?,
        Source::ProductRecalls,
        &month,
        values,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECALLS: &str = r#"[
        {"date_publication":"2021-04-09T17:24:32+00:00","marque_produit":"celnat",
        "sous_categorie_produit":"céréales et produits de boulangerie",
        "libelle":"sésame blond complet toasté","marque_salubrite":"fr 74 003 060 ce",
        "identification_produits":[
            "3273120029849$01421$date de durabilité minimale$2022-01-14$",
            "3273120029849$04021$date de durabilité minimale$2022-02-09$"]},
        {"date_publication":null,"marque_produit":null,"sous_categorie_produit":null,
        "libelle":"quiches","marque_salubrite":null,
        "identification_produits":["3348700071720$$$$","3348700071751$$$$"]}]"#;

    #[test]
    fn reads_recalls_of_one_product() {
        let recalls: Vec<Recall> = serde_json::from_str(RECALLS).unwrap();
        let barcode = only_barcode(&recalls[0]).unwrap();
        let fact = read_recall(&recalls[0], barcode).unwrap();

        assert_eq!(fact.gtin.to_string(), "3273120029849");
        assert_eq!(fact.month, "2021-04");
        assert_eq!(fact.fields[&Field::Name], "sésame blond complet toasté");
        assert_eq!(fact.fields[&Field::ProducerCodes], "FR-74-003-060-EC");
        assert_eq!(only_barcode(&recalls[1]), None);
    }
}

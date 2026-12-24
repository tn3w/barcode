use std::io::{BufRead, BufReader, Read};

use anyhow::{Context, Result, ensure};
use products::{Fact, Field, Source};
use serde::Deserialize;
use zip::read::read_zipfile_from_stream;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent, find_link};
use crate::facts::Facts;

const HOST: &str = "https://fdc.nal.usda.gov";
const FILES: &str = "/fdc-datasets/FoodData_Central_branded_food_json_";
const SALT_IN_SODIUM: f64 = 2.5;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Food {
    gtin_upc: String,
    modified_date: String,
    description: String,
    brand_name: Option<String>,
    brand_owner: Option<String>,
    branded_food_category: Option<String>,
    package_weight: Option<String>,
    ingredients: Option<String>,
    food_nutrients: Vec<FoodNutrient>,
}

#[derive(Deserialize)]
struct FoodNutrient {
    nutrient: Nutrient,
    amount: Option<f64>,
}

#[derive(Deserialize)]
struct Nutrient {
    number: String,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let page = format!("{HOST}/download-datasets/");
    let link = find_link(&agent, &page, FILES, ".zip")?;
    let mut archive = Download::open(&agent, &format!("{HOST}{link}"))?;
    let foods = read_zipfile_from_stream(&mut archive)?.context("empty archive")?;

    let rows = read_foods(foods, facts)?;
    println!("rows: {rows}");
    Ok(())
}

fn read_foods(file: impl Read, facts: &mut Facts) -> Result<u64> {
    let mut rows = 0;

    for line in BufReader::with_capacity(1 << 20, file).lines() {
        let line = line?;

        if !line.starts_with("{\"foodClass\"") {
            continue;
        }
        let mut foods = serde_json::Deserializer::from_str(&line).into_iter();
        let food = foods.next().context("empty line")??;
        facts.save(read_food(&food))?;
        rows += 1;
    }
    ensure!(rows > 0, "no foods");
    Ok(rows)
}

fn read_food(food: &Food) -> Result<Fact, Skipped> {
    let gtin = clean::product(&food.gtin_upc)?;
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let nutrient = |number: &str, factor: f64| {
        let mut nutrients = food.food_nutrients.iter();
        let found = nutrients.find(|entry| entry.nutrient.number == number);
        let amount = found.and_then(|entry| entry.amount);
        amount.map_or(String::new(), |amount| (amount * factor).to_string())
    };

    let values = [
        (Field::Name, remove_repetitions(&food.description)),
        (Field::Brand, text(&food.brand_name)),
        (Field::Manufacturer, text(&food.brand_owner)),
        (Field::Category, text(&food.branded_food_category)),
        (Field::Quantity, text(&food.package_weight)),
        (Field::Ingredients, text(&food.ingredients)),
        (Field::EnergyKcal, nutrient("208", 1.0)),
        (Field::Fat, nutrient("204", 1.0)),
        (Field::SaturatedFat, nutrient("606", 1.0)),
        (Field::Carbohydrates, nutrient("205", 1.0)),
        (Field::Sugars, nutrient("269", 1.0)),
        (Field::Fiber, nutrient("291", 1.0)),
        (Field::Proteins, nutrient("203", 1.0)),
        (Field::Salt, nutrient("307", SALT_IN_SODIUM / 1000.0)),
    ];
    clean::fact(
        gtin,
        Source::FoodDataCentral,
        &month(&food.modified_date),
        values,
    )
}

fn remove_repetitions(name: &str) -> String {
    let mut parts = Vec::new();

    for part in name.split(", ") {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts.join(", ")
}

fn month(date: &str) -> String {
    match date.split('/').collect::<Vec<_>>()[..] {
        [month, _, year] => format!("{year}-{month:0>2}"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::collected;

    const FOOD: &str = r#"{"foodClass":"Branded",
        "description":"COOKIES, CHOCOLATE CHIP, CHOCOLATE CHIP",
        "foodNutrients":[
            {"nutrient":{"number":"307","unitName":"mg"},"amount":161.0},
            {"nutrient":{"number":"204","unitName":"g"},"amount":25.0}],
        "modifiedDate":"4/26/2020","brandOwner":"MARIETTA","brandName":null,
        "gtinUpc":"036000291452","brandedFoodCategory":"Cookies"}"#;

    #[test]
    fn reads_foods() {
        let fact = read_food(&serde_json::from_str(FOOD).unwrap()).unwrap();
        assert_eq!(fact.month, "2020-04");

        let expected = [
            (Field::Name, "COOKIES, CHOCOLATE CHIP"),
            (Field::Manufacturer, "MARIETTA"),
            (Field::Category, "Cookies"),
            (Field::Fat, "25"),
            (Field::Salt, "0.4"),
        ];
        assert_eq!(
            fact.fields,
            expected
                .map(|(field, text)| (field, text.to_owned()))
                .into()
        );
    }

    #[test]
    fn reads_the_last_food() {
        let food = r#"{"foodClass":"Branded","gtinUpc":"036000291452",
            "description":"TOFFEE"}"#
            .replace('\n', "");
        let file = format!("{{\"BrandedFoods\": [\n{food},\n{food}]}}\n");
        let foods = collected(|facts| read_foods(file.as_bytes(), facts)).unwrap();
        assert_eq!(foods["0036000291452"].fields[&Field::Name], "TOFFEE");
    }

    #[test]
    fn reads_foods_without_a_date() {
        let food = r#"{"gtinUpc":"036000291452","description":"CASTOR OIL"}"#;
        let fact = read_food(&serde_json::from_str(food).unwrap()).unwrap();
        assert_eq!(fact.month, "");
        assert_eq!(fact.fields[&Field::Name], "CASTOR OIL");
    }
}

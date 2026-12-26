use std::io::{BufRead, BufReader, Read};

use anyhow::{Context, Result, ensure};
use products::{Fact, Field, Source};
use serde::Deserialize;
use zip::read::read_zipfile_from_stream;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent, find_link};
use crate::facts::Facts;
use crate::nutrients;

const HOST: &str = "https://fdc.nal.usda.gov";
const FILES: &str = "/fdc-datasets/FoodData_Central_branded_food_json_";
const SALT_IN_SODIUM: f64 = 2.5;
const RETINOL_IN_UNIT: f64 = 0.3;
const VITAMIN_D_IN_UNIT: f64 = 0.025;
const NUTRIENTS: [(&str, &str, f64); 29] = [
    ("trans_fat_grams", "605", 1.0),
    ("monounsaturated_fat_grams", "645", 1.0),
    ("polyunsaturated_fat_grams", "646", 1.0),
    ("added_sugars_grams", "539", 1.0),
    ("starch_grams", "209", 1.0),
    ("polyols_grams", "299", 1.0),
    ("cholesterol_milligrams", "601", 1.0),
    ("caffeine_milligrams", "262", 1.0),
    ("vitamin_a_micrograms", "318", RETINOL_IN_UNIT),
    ("vitamin_b1_milligrams", "404", 1.0),
    ("vitamin_b2_milligrams", "405", 1.0),
    ("vitamin_b3_milligrams", "406", 1.0),
    ("vitamin_b5_milligrams", "410", 1.0),
    ("vitamin_b6_milligrams", "415", 1.0),
    ("vitamin_b7_micrograms", "416", 1.0),
    ("vitamin_b9_micrograms", "417", 1.0),
    ("vitamin_b12_micrograms", "418", 1.0),
    ("vitamin_c_milligrams", "401", 1.0),
    ("vitamin_d_micrograms", "324", VITAMIN_D_IN_UNIT),
    ("vitamin_k_micrograms", "430", 1.0),
    ("calcium_milligrams", "301", 1.0),
    ("copper_milligrams", "312", 1.0),
    ("iodine_micrograms", "314", 1.0),
    ("iron_milligrams", "303", 1.0),
    ("magnesium_milligrams", "304", 1.0),
    ("phosphorus_milligrams", "305", 1.0),
    ("potassium_milligrams", "306", 1.0),
    ("selenium_micrograms", "317", 1.0),
    ("zinc_milligrams", "309", 1.0),
];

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
    serving_size: Option<f64>,
    serving_size_unit: Option<String>,
    household_serving_full_text: Option<String>,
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
    let amount = |number: &str, factor: f64| {
        let mut nutrients = food.food_nutrients.iter();
        let found = nutrients.find(|entry| entry.nutrient.number == number)?;
        Some(found.amount? * factor)
    };
    let nutrient = |number: &str, factor: f64| {
        amount(number, factor).map_or(String::new(), |amount| amount.to_string())
    };
    let nutrients = NUTRIENTS
        .iter()
        .filter_map(|(name, number, factor)| Some((*name, amount(number, *factor)?)));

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
        (Field::Nutrients, nutrients::list(nutrients)),
        (Field::ServingSize, serving_size(food).unwrap_or_default()),
        (Field::Countries, "US".to_owned()),
    ];
    clean::fact(
        gtin,
        Source::FoodDataCentral,
        &month(&food.modified_date),
        values,
    )
}

fn serving_size(food: &Food) -> Option<String> {
    let unit = food.serving_size_unit.as_deref()?;
    let metric = nutrients::serving_size(&format!("{} {unit}", food.serving_size?));

    match food.household_serving_full_text.as_deref() {
        None | Some("" | "None") => Some(metric),
        Some(household) => {
            Some(format!("{} ({metric})", nutrients::serving_size(household)))
        }
    }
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
            {"nutrient":{"number":"318","unitName":"IU"},"amount":100.0},
            {"nutrient":{"number":"301","unitName":"mg"},"amount":71.0},
            {"nutrient":{"number":"204","unitName":"g"},"amount":25.0}],
        "servingSize":28.0,"servingSizeUnit":"g","householdServingFullText":"1 ONZ",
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
            (Field::Countries, "US"),
            (Field::ServingSize, "1 oz (28 g)"),
            (
                Field::Nutrients,
                "vitamin_a_micrograms=30 calcium_milligrams=71",
            ),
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

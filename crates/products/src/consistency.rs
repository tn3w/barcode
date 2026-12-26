use std::collections::BTreeMap;

use crate::{Field, round};

type Fields = BTreeMap<Field, String>;

const KILOJOULES_PER_KILOCALORIE: f64 = 4.184;
const LARGEST_TOTAL: f64 = 105.0;
const LARGEST_ROUNDING: f64 = 1.0;
const LEAST_COMPARED_ENERGY: f64 = 50.0;
const MOST_ENERGY_OF_NOTHING: f64 = 20.0;
const NOTHING: f64 = 0.5;
const MOST_SALT_IN_DRINKS: f64 = 5.0;
const DRINKS: [&str; 15] = [
    "beer",
    "beers",
    "beverages",
    "cola",
    "colas",
    "drink",
    "drinks",
    "juice",
    "juices",
    "lemonades",
    "soda",
    "sodas",
    "water",
    "waters",
    "wines",
];
const NAMES_OF_DRINKS: [&str; 6] =
    ["coca", "coke", "fanta", "lemonade", "pepsi", "sprite"];
const NOT_YET_DRINKS: [&str; 13] = [
    "baking",
    "bicarbonate",
    "brine",
    "concentrates",
    "dehydrated",
    "instant",
    "mixes",
    "powder",
    "powdered",
    "powders",
    "salt",
    "seasoning",
    "seasonings",
];
const ALCOHOL: [&str; 26] = [
    "alcohol",
    "alcoholic",
    "beer",
    "beers",
    "bourbon",
    "brandy",
    "champagne",
    "cider",
    "cognac",
    "gin",
    "liqueur",
    "liqueurs",
    "liquor",
    "rum",
    "sake",
    "schnaps",
    "spirits",
    "tequila",
    "vodka",
    "whiskey",
    "whisky",
    "wine",
    "wines",
    "алкогольные",
    "виски",
    "водка",
];
const FROM_DEAD_ANIMALS: [&str; 4] =
    ["en:crustaceans", "en:fish", "en:gelatin", "en:molluscs"];
const FROM_ANIMALS: [&str; 6] = [
    "en:crustaceans",
    "en:eggs",
    "en:fish",
    "en:gelatin",
    "en:milk",
    "en:molluscs",
];

pub fn make_consistent(fields: &mut Fields) {
    drop_impossible_nutrients(fields);
    drop_impossible_salt(fields);
    correct_energy(fields);
    drop_energy_of_nothing(fields);
    separate_allergens_from_traces(fields);
}

pub fn contradicts_allergens(label: &str, allergens: &str) -> bool {
    let mut allergens = allergens.split_whitespace();
    if label.contains("no-gluten") || label.contains("gluten-free") {
        return allergens.any(|allergen| allergen == "en:gluten");
    }
    label.contains("vegan") && allergens.any(|item| FROM_ANIMALS.contains(&item))
}

fn amount(fields: &Fields, field: Field) -> Option<f64> {
    fields.get(&field)?.parse().ok()
}

fn total(fields: &Fields) -> f64 {
    let parts = [Field::Fat, Field::Carbohydrates, Field::Proteins];
    parts.iter().filter_map(|part| amount(fields, *part)).sum()
}

fn drop_impossible_nutrients(fields: &mut Fields) {
    if total(fields) > LARGEST_TOTAL {
        for field in [Field::Fat, Field::Carbohydrates, Field::Proteins] {
            fields.remove(&field);
        }
        return;
    }
    for (part, whole) in [
        (Field::SaturatedFat, Field::Fat),
        (Field::Sugars, Field::Carbohydrates),
    ] {
        let amounts = amount(fields, part).zip(amount(fields, whole));
        if amounts.is_some_and(|(part, whole)| part > whole + LARGEST_ROUNDING) {
            fields.remove(&part);
        }
    }
}

fn drop_impossible_salt(fields: &mut Fields) {
    let salt = amount(fields, Field::Salt).unwrap_or_default();
    let is_too_much = total(fields) + salt > LARGEST_TOTAL;
    if is_too_much || (salt > MOST_SALT_IN_DRINKS && is_drink(fields)) {
        fields.remove(&Field::Salt);
    }
}

fn is_drink(fields: &Fields) -> bool {
    let categories = [Field::Category, Field::CategoryId];
    let is_named_like_one = is_without_nutrients(fields)
        && (mentions(fields, &[Field::Name], &DRINKS)
            || mentions(fields, &[Field::Name, Field::Brand], &NAMES_OF_DRINKS));
    let all = [Field::Category, Field::CategoryId, Field::Name];
    (mentions(fields, &categories, &DRINKS) || is_named_like_one)
        && !mentions(fields, &all, &NOT_YET_DRINKS)
}

fn mentions(fields: &Fields, places: &[Field], names: &[&str]) -> bool {
    let texts = places.iter().filter_map(|field| fields.get(field));
    texts.map(|text| text.to_lowercase()).any(|text| {
        let text = text
            .replace("non-alcoholic", "")
            .replace("non alcoholic", "");
        let mut words = text.split(|letter: char| !letter.is_alphanumeric());
        words.any(|word| names.contains(&word))
    })
}

fn is_without_nutrients(fields: &Fields) -> bool {
    let all = [Field::Fat, Field::Carbohydrates, Field::Proteins];
    all.iter().all(|field| fields.contains_key(field)) && total(fields) < NOTHING
}

fn has_other_energy(fields: &Fields) -> bool {
    let others = fields.get(&Field::Nutrients);
    others.is_some_and(|others| others.contains("alcohol") || others.contains("polyols"))
}

fn drop_energy_of_nothing(fields: &mut Fields) {
    let energy = amount(fields, Field::EnergyKcal).unwrap_or_default();
    let fiber = amount(fields, Field::Fiber).unwrap_or_default();
    let places = [Field::Name, Field::Category, Field::CategoryId];
    if !is_without_nutrients(fields)
        || energy <= MOST_ENERGY_OF_NOTHING + 2.0 * fiber
        || has_other_energy(fields)
        || mentions(fields, &places, &ALCOHOL)
    {
        return;
    }
    fields.remove(&Field::EnergyKcal);
    if !is_drink(fields) {
        for field in [
            Field::Fat,
            Field::SaturatedFat,
            Field::Carbohydrates,
            Field::Sugars,
            Field::Proteins,
        ] {
            fields.remove(&field);
        }
    }
}

fn correct_energy(fields: &mut Fields) {
    let (Some(energy), Some(fat), Some(carbohydrates), Some(proteins)) = (
        amount(fields, Field::EnergyKcal),
        amount(fields, Field::Fat),
        amount(fields, Field::Carbohydrates),
        amount(fields, Field::Proteins),
    ) else {
        return;
    };
    let fiber = amount(fields, Field::Fiber).unwrap_or_default();
    let expected = 9.0 * fat + 4.0 * carbohydrates + 4.0 * proteins;
    let least = 0.7 * (expected - 4.0 * fiber.min(carbohydrates));
    let plausible = least..=1.3 * (expected + 2.0 * fiber);
    if expected < LEAST_COMPARED_ENERGY
        || has_other_energy(fields)
        || plausible.contains(&energy)
    {
        return;
    }
    fields.remove(&Field::EnergyKcal);
    let converted = energy / KILOJOULES_PER_KILOCALORIE;
    if plausible.contains(&converted) {
        fields.insert(Field::EnergyKcal, round(&converted.to_string()));
    }
}

fn separate_allergens_from_traces(fields: &mut Fields) {
    let is_vegan = fields
        .get(&Field::IngredientAnalysis)
        .is_some_and(|analysis| analysis.split(' ').any(|item| item == "vegan=yes"));
    let labels = fields.get(&Field::Labels).cloned().unwrap_or_default();

    if is_vegan && labels.contains("vegan") {
        let allergens = fields.get(&Field::Allergens).cloned().unwrap_or_default();
        let traces = fields.entry(Field::Traces).or_default();
        for item in allergens
            .split(' ')
            .filter(|item| FROM_ANIMALS.contains(item))
        {
            if !traces.split(' ').any(|trace| trace == item) {
                *traces = format!("{traces} {item}").trim().to_owned();
            }
        }
        keep(fields, Field::Allergens, |item| {
            !FROM_ANIMALS.contains(&item)
        });
    }
    let allergens = fields.get(&Field::Allergens).cloned().unwrap_or_default();
    keep(fields, Field::Traces, |trace| {
        !allergens.split(' ').any(|allergen| allergen == trace)
    });
    keep(fields, Field::Labels, |label| {
        !contradicts_allergens(label, &allergens)
    });
    let has = |animals: &[&str]| allergens.split(' ').any(|item| animals.contains(&item));
    keep(fields, Field::IngredientAnalysis, |item| match item {
        "vegan=yes" => !has(&FROM_ANIMALS),
        "vegetarian=yes" => !has(&FROM_DEAD_ANIMALS),
        _ => true,
    });
}

fn keep(fields: &mut Fields, field: Field, is_kept: impl Fn(&str) -> bool) {
    let Some(text) = fields.remove(&field) else {
        return;
    };
    let items = text.split_whitespace().filter(|item| is_kept(item));
    let items = items.collect::<Vec<_>>().join(" ");
    if !items.is_empty() {
        fields.insert(field, items);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn consistent<const COUNT: usize>(values: [(Field, &str); COUNT]) -> Fields {
        let values = values.map(|(field, text)| (field, text.to_owned()));
        let mut fields = BTreeMap::from(values);
        make_consistent(&mut fields);
        fields
    }

    #[test]
    fn corrects_energy() {
        let energy = |energy, nutrients| {
            let fields = consistent([
                (Field::EnergyKcal, energy),
                (Field::Fat, "20"),
                (Field::Carbohydrates, "60"),
                (Field::Proteins, "5"),
                (Field::Nutrients, nutrients),
            ]);
            fields.get(&Field::EnergyKcal).cloned()
        };
        assert_eq!(energy("450", "").unwrap(), "450");
        assert_eq!(energy("900", ""), None);
        assert_eq!(energy("100", ""), None);
        assert_eq!(energy("100", "polyols_grams=60").unwrap(), "100");
    }

    #[test]
    fn drops_impossible_nutrients() {
        let left = |fat, saturated_fat, sugars| {
            consistent([
                (Field::Fat, fat),
                (Field::SaturatedFat, saturated_fat),
                (Field::Carbohydrates, "60"),
                (Field::Sugars, sugars),
            ])
        };
        assert_eq!(left("20", "10", "30").len(), 4);
        assert!(!left("20", "25", "30").contains_key(&Field::SaturatedFat));
        assert!(!left("20", "10", "70").contains_key(&Field::Sugars));
        assert!(!left("50", "10", "30").contains_key(&Field::Fat));
    }

    #[test]
    fn drops_impossible_salt() {
        let has_salt = |salt, fat, category| {
            let values = [
                (Field::Salt, salt),
                (Field::Fat, fat),
                (Field::Category, category),
            ];
            consistent(values).contains_key(&Field::Salt)
        };
        assert!(!has_salt("98", "72", "Mayonnaises"));
        assert!(has_salt("97", "0", "Sea salts"));
        assert!(!has_salt("44.8", "0", "Soda"));
        assert!(has_salt("0.1", "0", "Colas"));
        assert!(has_salt("20", "0", "Powdered Drinks"));
    }

    #[test]
    fn nothing_has_no_energy() {
        let left = |name, energy| {
            let fields = consistent([
                (Field::Name, name),
                (Field::EnergyKcal, energy),
                (Field::Salt, "11.25"),
                (Field::Fat, "0"),
                (Field::Carbohydrates, "0"),
                (Field::Proteins, "0"),
            ]);
            fields.into_keys().skip(1).collect::<Vec<_>>()
        };
        let nutrients = [Field::Fat, Field::Carbohydrates, Field::Proteins];
        assert_eq!(left("Diet Coke", "100"), nutrients);
        assert_eq!(left("Non Alcoholic Beverages", "100"), nutrients);
        assert_eq!(left("Lentils", "327"), [Field::Salt]);
        assert_eq!(left("Baking Soda", "0").len(), 5);
        assert_eq!(left("Tennessee Whiskey", "250").len(), 5);
    }

    #[test]
    fn allergens_do_not_contradict_traces_and_labels() {
        let vegan = consistent([
            (Field::Allergens, "en:eggs en:soybeans"),
            (Field::Labels, "en:vegan"),
            (Field::IngredientAnalysis, "vegan=yes"),
        ]);
        assert_eq!(vegan[&Field::Allergens], "en:soybeans");
        assert_eq!(vegan[&Field::Traces], "en:eggs");
        assert_eq!(vegan[&Field::Labels], "en:vegan");

        let bread = consistent([
            (Field::Allergens, "en:gluten en:milk"),
            (Field::Traces, "en:milk en:nuts"),
            (Field::Labels, "en:no-gluten en:vegan en:organic"),
        ]);
        assert_eq!(bread[&Field::Traces], "en:nuts");
        assert_eq!(bread[&Field::Labels], "en:organic");

        let analysis = "palm_oil=no vegan=yes vegetarian=yes";
        let analyzed = |allergens| {
            let values = [
                (Field::Allergens, allergens),
                (Field::IngredientAnalysis, analysis),
            ];
            consistent(values)[&Field::IngredientAnalysis].clone()
        };
        assert_eq!(analyzed("en:nuts"), analysis);
        assert_eq!(analyzed("en:milk"), "palm_oil=no vegetarian=yes");
        assert_eq!(analyzed("en:fish"), "palm_oil=no");
    }
}

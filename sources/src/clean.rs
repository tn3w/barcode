use std::collections::BTreeMap;

use products::{Fact, Field, Gtin, Source, clean, round};

const KILOJOULES_PER_KILOCALORIE: f64 = 4.184;
const LARGEST_TOTAL: f64 = 105.0;
const LARGEST_ROUNDING: f64 = 1.0;
const LEAST_COMPARED_ENERGY: f64 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skipped {
    InvalidBarcode,
    Book,
    StoreInternal,
    InventedBarcode,
    SecondHand,
    NoNameOrBrand,
    Duplicate,
}

pub fn product(code: &str) -> Result<Gtin, Skipped> {
    let gtin = Gtin::parse(code).ok_or(Skipped::InvalidBarcode)?;

    if gtin.is_book() {
        return Err(Skipped::Book);
    }
    if gtin.is_store_internal() {
        return Err(Skipped::StoreInternal);
    }
    Ok(gtin)
}

pub fn fact<Text: AsRef<str>>(
    gtin: Gtin,
    source: Source,
    month: &str,
    values: impl IntoIterator<Item = (Field, Text)>,
) -> Result<Fact, Skipped> {
    let mut fields: BTreeMap<Field, String> = values
        .into_iter()
        .filter_map(|(field, text)| Some((field, clean(field, text.as_ref())?)))
        .collect();

    if !fields.contains_key(&Field::Name) && !fields.contains_key(&Field::Brand) {
        return Err(Skipped::NoNameOrBrand);
    }
    drop_impossible_nutrients(&mut fields);
    correct_energy(&mut fields);
    Ok(Fact {
        gtin,
        source,
        month: month.to_owned(),
        website: None,
        fields,
    })
}

fn drop_impossible_nutrients(fields: &mut BTreeMap<Field, String>) {
    let amount = |field| -> Option<f64> { fields.get(&field)?.parse().ok() };
    let parts = [Field::Fat, Field::Carbohydrates, Field::Proteins];
    let total: f64 = parts.into_iter().filter_map(amount).sum();

    if total > LARGEST_TOTAL {
        for field in parts {
            fields.remove(&field);
        }
        return;
    }
    for (part, whole) in [
        (Field::SaturatedFat, Field::Fat),
        (Field::Sugars, Field::Carbohydrates),
    ] {
        let amount = |field| -> Option<f64> { fields.get(&field)?.parse().ok() };
        let amounts = amount(part).zip(amount(whole));
        if amounts.is_some_and(|(part, whole)| part > whole + LARGEST_ROUNDING) {
            fields.remove(&part);
        }
    }
}

fn correct_energy(fields: &mut BTreeMap<Field, String>) {
    let amount = |field| fields.get(&field)?.parse::<f64>().ok();
    let (Some(energy), Some(fat), Some(carbohydrates), Some(proteins)) = (
        amount(Field::EnergyKcal),
        amount(Field::Fat),
        amount(Field::Carbohydrates),
        amount(Field::Proteins),
    ) else {
        return;
    };
    let fiber = amount(Field::Fiber).unwrap_or_default();
    let expected = 9.0 * fat + 4.0 * carbohydrates + 4.0 * proteins;
    let least = 0.7 * (expected - 4.0 * fiber.min(carbohydrates));
    let plausible = least..=1.3 * (expected + 2.0 * fiber);
    let has_other_energy = fields
        .get(&Field::Nutrients)
        .is_some_and(|others| others.contains("alcohol") || others.contains("polyols"));

    if expected < LEAST_COMPARED_ENERGY || has_other_energy || plausible.contains(&energy)
    {
        return;
    }
    fields.remove(&Field::EnergyKcal);
    let converted = energy / KILOJOULES_PER_KILOCALORIE;
    if plausible.contains(&converted) {
        fields.insert(Field::EnergyKcal, round(&converted.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrects_energy() {
        let energy = |energy, nutrients| {
            let gtin = product("4006381333931").unwrap();
            let values = [
                (Field::Name, "Kekse"),
                (Field::EnergyKcal, energy),
                (Field::Fat, "20"),
                (Field::Carbohydrates, "60"),
                (Field::Proteins, "5"),
                (Field::Nutrients, nutrients),
            ];
            let fact = fact(gtin, Source::OpenFacts, "2026-01", values).unwrap();
            fact.fields.get(&Field::EnergyKcal).cloned()
        };
        assert_eq!(energy("450", "").unwrap(), "450");
        assert_eq!(energy("900", ""), None);
        assert_eq!(energy("100", ""), None);
        assert_eq!(energy("100", "polyols_grams=60").unwrap(), "100");
    }

    #[test]
    fn drops_impossible_nutrients() {
        let gtin = product("4006381333931").unwrap();
        let left = |fat, saturated_fat, sugars| {
            let values = [
                (Field::Name, "Kekse"),
                (Field::Fat, fat),
                (Field::SaturatedFat, saturated_fat),
                (Field::Carbohydrates, "60"),
                (Field::Sugars, sugars),
            ];
            let fact = fact(gtin, Source::OpenFacts, "2026-01", values).unwrap();
            fact.fields.into_keys().collect::<Vec<_>>()
        };
        assert_eq!(left("20", "10", "30").len(), 5);
        assert!(!left("20", "25", "30").contains(&Field::SaturatedFat));
        assert!(!left("20", "10", "70").contains(&Field::Sugars));
        assert!(!left("50", "10", "30").contains(&Field::Fat));
    }

    #[test]
    fn needs_a_product_with_name_or_brand() {
        assert_eq!(product("9780306406157"), Err(Skipped::Book));
        assert_eq!(product("2000000000008"), Err(Skipped::StoreInternal));

        let gtin = product("4006381333931").unwrap();
        let fact = |field| fact(gtin, Source::Nudger, "2025-02", [(field, "Stabilo")]);
        assert_eq!(fact(Field::Model), Err(Skipped::NoNameOrBrand));
        assert_eq!(fact(Field::Brand).unwrap().fields[&Field::Brand], "Stabilo");
    }
}

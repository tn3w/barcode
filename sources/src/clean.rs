use std::collections::BTreeMap;

use products::{Fact, Field, Gtin, Source, is_no_brand, is_placeholder};

const LONGEST_IMAGE: usize = 500;
const SHORTEST_INGREDIENTS: usize = 3;
const KILOJOULES_PER_KILOCALORIE: f64 = 4.184;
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
    correct_energy(&mut fields);
    Ok(Fact {
        gtin,
        source,
        month: month.to_owned(),
        website: None,
        fields,
    })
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

pub fn clean(field: Field, text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if field == Field::Image {
        return clean_image(text);
    }

    let text = normalize(text);
    let is_useful = !is_placeholder(&text) && is_plausible(field, &text);
    is_useful.then(|| match field {
        Field::EnergyKcal
        | Field::Fat
        | Field::SaturatedFat
        | Field::Carbohydrates
        | Field::Sugars
        | Field::Fiber
        | Field::Proteins
        | Field::Salt => round(&text),
        Field::NutriScore => text.to_lowercase(),
        Field::Ingredients => truncate(text, 3000),
        Field::Name | Field::GenericName | Field::Category | Field::CategoryId => {
            truncate(text, 200)
        }
        _ if field.is_list() => truncate(text, 1000),
        _ => truncate(text, 100),
    })
}

fn clean_image(text: &str) -> Option<String> {
    let address = text.trim().replace("&amp;", "&");
    let address = remove_shopify_options(&address);
    let is_clean = !address.contains(|letter: char| {
        letter.is_whitespace() || letter.is_control() || letter == '"'
    });
    (is_clean && address.len() <= LONGEST_IMAGE).then(|| address.to_owned())
}

fn remove_shopify_options(address: &str) -> &str {
    let is_shopify =
        address.contains("/cdn/shop/") || address.contains("//cdn.shopify.com/");

    match address.split_once('?') {
        Some((image, _)) if is_shopify => image,
        _ => address,
    }
}

fn normalize(text: &str) -> String {
    let once = htmlize::unescape(text);
    let twice = htmlize::unescape(once.as_ref());
    let visible = remove_tags(&twice).replace(
        ['\u{ad}', '\u{200b}', '\u{200e}', '\u{200f}', '\u{feff}'],
        "",
    );

    visible
        .split(|letter: char| letter.is_whitespace() || letter.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn remove_tags(text: &str) -> String {
    let mut parts = text.split('<');
    let mut result = parts.next().unwrap_or_default().to_owned();

    for part in parts {
        let is_tag = part.starts_with(|letter: char| {
            letter == '/' || letter == '!' || letter.is_ascii_alphabetic()
        });

        match part.split_once('>') {
            Some((_, rest)) if is_tag => result.extend([" ", rest]),
            _ => result.extend(["<", part]),
        }
    }
    result
}

fn is_plausible(field: Field, text: &str) -> bool {
    match field {
        Field::Name => text.contains(char::is_alphabetic) && text.chars().count() > 1,
        Field::Ingredients => {
            let letters = text.chars().filter(|letter| letter.is_alphabetic());
            letters.count() >= SHORTEST_INGREDIENTS
        }
        Field::Color => text.contains(char::is_alphabetic),
        Field::Brand | Field::Manufacturer => {
            !is_no_brand(text) && Gtin::parse(text).is_none()
        }
        Field::Model => Gtin::parse(text).is_none(),
        Field::Quantity | Field::Weight | Field::Width | Field::Height | Field::Depth => {
            text.contains(|letter| matches!(letter, '1'..='9'))
                && (field == Field::Quantity || text.parse::<f64>().is_err())
        }
        Field::NutriScore => matches!(text, "a" | "b" | "c" | "d" | "e"),
        Field::GreenScore => {
            matches!(text, "a-plus" | "a" | "b" | "c" | "d" | "e" | "f")
        }
        Field::NutriScorePoints => text
            .parse()
            .is_ok_and(|points| (-17..=55).contains(&points)),
        Field::NovaGroup => matches!(text, "1" | "2" | "3" | "4"),
        Field::EnergyKcal => is_between(text, 1000.0),
        Field::Fat
        | Field::SaturatedFat
        | Field::Carbohydrates
        | Field::Sugars
        | Field::Fiber
        | Field::Proteins
        | Field::Salt => is_between(text, 100.0),
        _ => true,
    }
}

fn is_between(text: &str, largest: f64) -> bool {
    text.parse()
        .is_ok_and(|number: f64| (0.0..=largest).contains(&number))
}

fn round(text: &str) -> String {
    let number: f64 = text.parse().unwrap_or_default();
    ((number * 100.0).round() / 100.0).to_string()
}

fn truncate(text: String, longest: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(longest) else {
        return text;
    };
    let shortened = &text[..end];
    let last_word = shortened.rfind([' ', ',']).unwrap_or(end);
    shortened[..last_word]
        .trim_end_matches([' ', ','])
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_collapses() {
        let name = "Boucles d&#39 oreilles\u{a0} Femmes &amp;amp; Kinder\n\tRW2333\u{0}";
        assert_eq!(
            clean(Field::Name, name).unwrap(),
            "Boucles d' oreilles Femmes & Kinder RW2333"
        );
    }

    #[test]
    fn removes_tags_only() {
        assert_eq!(
            clean(Field::Name, "<P>Ours <b>Bol</b>").unwrap(),
            "Ours Bol"
        );
        assert_eq!(clean(Field::Name, "Akku < 5 Ah").unwrap(), "Akku < 5 Ah");
    }

    #[test]
    fn drops_placeholders() {
        for text in [
            "",
            " ",
            "-",
            "N/A",
            "null",
            "Unknown",
            "4006381333931",
            "12-34",
            "Https://www.example.com/a",
        ] {
            assert_eq!(clean(Field::Name, text), None, "{text}");
        }
        for brand in [
            "Generic",
            "NO BRAND",
            "OEM",
            "MANOMANO FR",
            "Unbranded",
            "Générique",
            "GÉNÉRIQUE",
        ] {
            assert_eq!(clean(Field::Brand, brand), None, "{brand}");
        }
        assert_eq!(clean(Field::Brand, "4711").unwrap(), "4711");
        assert_eq!(clean(Field::Weight, "0.0 kg"), None);
        assert_eq!(clean(Field::Weight, "9.0E-2"), None);
    }

    #[test]
    fn shortens_shopify_images() {
        let image = |address| clean(Field::Image, address).unwrap();
        assert_eq!(
            image("https://a.de/cdn/shop/files/1.jpg?v=1"),
            "https://a.de/cdn/shop/files/1.jpg"
        );
        assert_eq!(
            image("https://a.de/image?id=1&amp;b=2"),
            "https://a.de/image?id=1&b=2"
        );
    }

    #[test]
    fn truncates_at_words() {
        let name = clean(Field::Name, &"Größe ".repeat(50)).unwrap();
        assert!(name.ends_with("Größe") && name.chars().count() <= 200);
    }

    #[test]
    fn checks_and_rounds_nutrition() {
        let sugars = |text| clean(Field::Sugars, text);
        assert_eq!(sugars("15.385964912280702").unwrap(), "15.39");
        assert_eq!(sugars("0").unwrap(), "0");
        assert_eq!(sugars("250"), None);
        assert_eq!(clean(Field::NutriScore, "not-applicable"), None);
    }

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
    fn needs_a_product_with_name_or_brand() {
        assert_eq!(product("9780306406157"), Err(Skipped::Book));
        assert_eq!(product("2000000000008"), Err(Skipped::StoreInternal));

        let gtin = product("4006381333931").unwrap();
        let fact = |field| fact(gtin, Source::Nudger, "2025-02", [(field, "Stabilo")]);
        assert_eq!(fact(Field::Model), Err(Skipped::NoNameOrBrand));
        assert_eq!(fact(Field::Brand).unwrap().fields[&Field::Brand], "Stabilo");
    }
}

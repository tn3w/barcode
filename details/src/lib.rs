mod classifier;
mod content;
mod rules;
mod wordings;

use std::sync::LazyLock;

pub use classifier::{
    BUCKETS, Category, DIMENSIONS, Model, THRESHOLD, categories, features, is_in,
    softmax, words,
};
pub use rules::{Details, Measure};

const LARGEST_QUANTITY: f64 = 60_000.0;
const FOOD: &str = "fb";
const UNRELIABLE: [&str; 2] = ["bi", "rc"];

static MODEL: LazyLock<Model> =
    LazyLock::new(|| Model::read(include_bytes!("../model/model.bin")));

#[derive(Clone, Copy, Debug, Default)]
pub struct Texts<'a> {
    pub name: &'a str,
    pub generic_name: &'a str,
    pub brand: Option<&'a str>,
    pub quantity: &'a str,
    pub ingredients: &'a str,
    pub is_food: bool,
}

pub fn derive(texts: Texts) -> Details {
    let category = MODEL
        .classify(texts.name, texts.brand, THRESHOLD)
        .filter(|category| !UNRELIABLE.iter().any(|id| category.is_in(id)));
    let is_food = texts.is_food || category.is_some_and(|category| category.is_in(FOOD));
    let mut details = rules::read(texts.name, texts.brand, category);

    if let Some(content) = content::read(texts.quantity) {
        details.pieces = content
            .pieces
            .filter(|pieces| *pieces > 1)
            .or(details.pieces);
        details.quantity = Some(content.total);
    }
    details.quantity = details
        .quantity
        .filter(|quantity| quantity.number <= LARGEST_QUANTITY);
    details.labels = wordings::labels(&[texts.name, texts.generic_name], is_food);
    if is_food {
        details.allergens = wordings::allergens(texts.ingredients);
    }
    details
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_names_of_nudger() {
        for (name, brand, id) in [
            ("Casque N60-6 CLASSICO", Some("NOLAN"), "vp-1-6-1"),
            ("Etui Xperia L3 - Noir", None, "el-4-8-4-2"),
            ("Sonnenbrille Damen schwarz", None, "aa-2-27"),
        ] {
            let texts = Texts {
                name,
                brand,
                ..Texts::default()
            };
            let category = derive(texts).category.unwrap();
            assert_eq!(category.id, id, "{name}");
        }
    }

    #[test]
    fn says_nothing_when_unsure() {
        for name in ["", "20063048", "Singularity Spectre", "漢字"] {
            let texts = Texts {
                name,
                ..Texts::default()
            };
            assert_eq!(derive(texts).category, None, "{name}");
        }
    }

    #[test]
    fn ignores_impossible_quantities() {
        for (name, quantity) in [("Vin rouge 750l", ""), ("Vin rouge", "750 L")] {
            let texts = Texts {
                name,
                quantity,
                is_food: true,
                ..Texts::default()
            };
            assert_eq!(derive(texts).quantity, None);
        }
    }

    #[test]
    fn reads_food() {
        let details = derive(Texts {
            name: "Bio Haferkekse",
            quantity: "2 x 150 g",
            ingredients: "Oats, wheat flour",
            is_food: true,
            ..Texts::default()
        });
        assert_eq!(details.labels, ["en:organic"]);
        assert_eq!(details.allergens, ["en:gluten"]);
        assert_eq!(details.quantity.unwrap().number, 300.0);
        assert_eq!(details.pieces, Some(2));
    }
}

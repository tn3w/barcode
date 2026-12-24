mod classifier;
mod rules;

use std::sync::LazyLock;

pub use classifier::{
    BUCKETS, Category, DIMENSIONS, Model, THRESHOLD, categories, features, is_in,
    softmax, words,
};
pub use rules::{Details, Measure};

static MODEL: LazyLock<Model> =
    LazyLock::new(|| Model::read(include_bytes!("../model/model.bin")));

pub fn derive(name: &str, brand: Option<&str>) -> Details {
    rules::read(name, brand, MODEL.classify(name, brand, THRESHOLD))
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
            let category = derive(name, brand).category.unwrap();
            assert_eq!(category.id, id, "{name}");
        }
    }

    #[test]
    fn says_nothing_when_unsure() {
        for name in ["", "20063048", "Singularity Spectre", "漢字"] {
            assert_eq!(derive(name, None).category, None, "{name}");
        }
    }
}

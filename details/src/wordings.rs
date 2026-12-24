use std::sync::LazyLock;

use regex::Regex;

const NEGATIONS: [&str; 22] = [
    "nicht", "kein", "keine", "not", "non", "no", "pas", "ne", "niet", "geen", "ikke",
    "inte", "ej", "nie", "nem", "neni", "není", "senza", "sin", "sans", "ohne",
    "without",
];
const ON_ANY_PRODUCT: [&str; 2] = ["en:fsc", "en:pefc"];

struct Rule {
    identifier: &'static str,
    wording: Regex,
    exception: Option<Regex>,
}

static LABELS: LazyLock<Vec<Rule>> =
    LazyLock::new(|| read_rules(include_str!("labels.tsv")));
static ALLERGENS: LazyLock<Vec<Rule>> =
    LazyLock::new(|| read_rules(include_str!("allergens.tsv")));
static NOT_INGREDIENTS: LazyLock<Regex> = LazyLock::new(|| {
    let starts = "may (also )?contain|traces? of|free (from|of)|contains no|made (in|on)\
        |(produced|processed|packed|manufactured) (in|on)";
    Regex::new(&format!(r"(?i)\b({starts})\b[^.)]*")).expect("a valid pattern")
});

fn read_rules(table: &'static str) -> Vec<Rule> {
    table.lines().skip(1).filter_map(read_rule).collect()
}

fn read_rule(line: &'static str) -> Option<Rule> {
    let mut columns = line.split('\t');
    let identifier = columns.next()?;
    let mut words = || {
        let pattern = columns.next()?;
        let pattern = format!(r"(?i)\b{{start-half}}(?:{pattern})\b{{end-half}}");
        Some(Regex::new(&pattern).expect("a valid pattern"))
    };
    Some(Rule {
        identifier,
        wording: words()?,
        exception: words(),
    })
}

pub fn labels(texts: &[&str], is_food: bool) -> Vec<&'static str> {
    let mut labels = find(&LABELS, texts);
    labels.retain(|label| is_food || ON_ANY_PRODUCT.contains(label));
    labels
}

pub fn allergens(ingredients: &str) -> Vec<&'static str> {
    find(
        &ALLERGENS,
        &[&NOT_INGREDIENTS.replace_all(ingredients, "·")],
    )
}

fn find(rules: &[Rule], texts: &[&str]) -> Vec<&'static str> {
    let is_stated = |rule: &&Rule| texts.iter().any(|text| states(rule, text));
    let stated = rules.iter().filter(is_stated);
    let mut identifiers: Vec<_> = stated.map(|rule| rule.identifier).collect();
    identifiers.dedup();
    identifiers
}

fn states(rule: &Rule, text: &str) -> bool {
    let exception = rule.exception.as_ref();
    let text = exception.map_or(text.into(), |words| words.replace_all(text, "·"));

    rule.wording
        .find_iter(&text)
        .any(|found| !is_negated(&text[..found.start()]))
}

fn is_negated(before: &str) -> bool {
    let before = before.trim_end_matches([' ', '-']);
    let previous = before.rsplit(|letter: char| !letter.is_alphabetic()).next();
    let previous = previous.unwrap_or_default().to_lowercase();
    NEGATIONS.contains(&previous.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_labels_in_many_languages() {
        for (name, label) in [
            ("Carrefour BIO Haferdrink", "en:organic"),
            ("Kiwis issus de l'agriculture biologique", "en:organic"),
            ("Vegane Bratwurst", "en:vegan"),
            ("Pan sin gluten", "en:no-gluten"),
            ("Bacon Haltungsform 3", "de:haltungsform-3-frischluftklima"),
            ("Schnitzel Stall+Platz", "de:haltungsform-2-stall-platz"),
            ("Frische Weidemilch 3,8 %", "fr:lait-de-paturage"),
            ("Château Reynon - Bordeaux AOP - Blanc Sec", "en:pdo"),
            ("Pan Seared Lieu MSC", "en:sustainable-seafood-msc"),
            ("Compote sans sucres ajoutés", "en:no-added-sugar"),
        ] {
            assert_eq!(labels(&[name], true), [label], "{name}");
        }
    }

    #[test]
    fn ignores_similar_wordings() {
        for name in [
            "Biologin Antibio Biotin",
            "Dies ist nicht vegan",
            "Bio-Oil Hautpflege",
            "Thon à l'huile d'olive bio",
            "Raviolis Pécorino AOP",
            "Mayonnaise aux œufs plein air",
            "Vegetarian-fed hens",
            "Mais msc asc",
        ] {
            assert!(labels(&[name], true).is_empty(), "{name}");
        }
    }

    #[test]
    fn reads_only_paper_and_wood_labels_outside_of_food() {
        let name = "Bio-Baumwollbeutel mit Etikett FSC";
        assert_eq!(labels(&[name], false), ["en:fsc"]);
    }

    #[test]
    fn reads_allergens_in_english_ingredients() {
        let ingredients = "WHEAT FLOUR, COCONUT MILK, SOYBEAN OIL, EGG WHITES. \
            MAY CONTAIN PEANUTS AND MILK. SESAME SEEDS";
        assert_eq!(
            allergens(ingredients),
            ["en:gluten", "en:eggs", "en:sesame-seeds"]
        );
    }
}

use std::sync::LazyLock;

use regex::Regex;

use crate::rules::{Measure, read_number};

const UNITS: [(&str, f64, &str); 9] = [
    ("mg", 0.001, "g"),
    ("kg", 1000.0, "g"),
    ("kilo", 1000.0, "g"),
    ("g", 1.0, "g"),
    ("ml", 1.0, "ml"),
    ("cl", 10.0, "ml"),
    ("dl", 100.0, "ml"),
    ("cc", 1.0, "ml"),
    ("l", 1000.0, "ml"),
];
const IMPERIAL_UNITS: [(&str, f64, &str); 6] = [
    ("fl", 29.5735, "ml"),
    ("oz", 28.3495, "g"),
    ("ounce", 28.3495, "g"),
    ("lb", 453.592, "g"),
    ("pound", 453.592, "g"),
    ("gal", 3785.41, "ml"),
];
const LARGEST_DIFFERENCE: f64 = 0.02;

static METRIC: LazyLock<Regex> = LazyLock::new(|| {
    amounts(
        "kg|kilos?|g|gr|grs|gms?|grams?|grammes?|gramm|mg|l|lt|ltr|lit(er|re|res|ros?)|dl|cl|\
         ml|cc",
    )
});
static IMPERIAL: LazyLock<Regex> =
    LazyLock::new(|| amounts(r"fl\.? ?oz|oz|ounces?|lbs?|pounds?|gal(lons?)?"));

fn amounts(units: &str) -> Regex {
    let pattern = format!(
        r"(?i)(?:\b(?<pieces>\d{{1,3}})\s?(?:x|×|\*)\s?)?(?<number>\d+(?:[.,]\d+)?)\s?(?<unit>{units})\b"
    );
    Regex::new(&pattern).expect("a valid pattern")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub total: Measure,
    pub pieces: Option<u32>,
}

pub fn read(quantity: &str) -> Option<Content> {
    match METRIC.is_match(quantity) {
        true => only_content(&METRIC, &UNITS, quantity),
        false => only_content(&IMPERIAL, &IMPERIAL_UNITS, quantity),
    }
}

fn only_content(
    amounts: &Regex,
    units: &[(&str, f64, &'static str)],
    quantity: &str,
) -> Option<Content> {
    let contents = amounts.captures_iter(quantity).map(|found| {
        let unit = found["unit"].to_lowercase();
        let (_, factor, unit) = units.iter().find(|(name, ..)| unit.starts_with(name))?;
        let pieces = found.name("pieces").map(|pieces| pieces.as_str().parse());
        let pieces = pieces.transpose().ok()?.filter(|pieces| *pieces > 0);
        let number = read_number(&found["number"])? * factor;
        let number = number * f64::from(pieces.unwrap_or(1));
        let total = Measure {
            number: (number * 100.0).round() / 100.0,
            unit,
        };
        (total.number > 0.0).then_some(Content { total, pieces })
    });
    let contents: Vec<Content> = contents.collect::<Option<_>>()?;
    let first = contents.first()?;
    let is_same = |other: &Content| {
        let difference = (other.total.number - first.total.number).abs();
        other.total.unit == first.total.unit
            && difference <= first.total.number * LARGEST_DIFFERENCE
    };
    let pieces = contents.iter().find_map(|content| content.pieces);
    contents.iter().all(is_same).then(|| Content {
        total: first.total.clone(),
        pieces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_total_contents() {
        for (quantity, number, unit, pieces) in [
            ("350 g", 350.0, "g", None),
            ("1,5L", 1500.0, "ml", None),
            ("6 x 33 cl", 1980.0, "ml", Some(6)),
            ("500 g (2 x 250 g)", 500.0, "g", Some(2)),
            ("12 oz (340 g)", 340.0, "g", None),
            ("16 fl oz", 473.18, "ml", None),
            ("2 LB", 907.18, "g", None),
        ] {
            let total = Measure { number, unit };
            assert_eq!(
                read(quantity),
                Some(Content { total, pieces }),
                "{quantity}"
            );
        }
    }

    #[test]
    fn ignores_unclear_quantities() {
        for quantity in ["", "12", "1.234 g", "8 sachets", "100 g + 50 g", "33 clous"] {
            assert_eq!(read(quantity), None, "{quantity}");
        }
    }
}

pub const GRAMS: f64 = 1.0;
pub const MILLIGRAMS: f64 = 1e3;
pub const MICROGRAMS: f64 = 1e6;

const LARGEST_SHARE: f64 = 100.0;
const SIGNIFICANT_DIGITS: i32 = 3;
const ZERO_BY_DEFAULT: [&str; 2] = ["alcohol_percent_by_volume", "caffeine_milligrams"];
const UNITS: [(&str, &str); 6] = [
    (" ONZ", " oz"),
    (" OZA", " fl oz"),
    ("GRM", "g"),
    ("MLT", "ml"),
    ("|", ""),
    ("  ", " "),
];

pub fn list<'a>(nutrients: impl IntoIterator<Item = (&'a str, f64)>) -> String {
    let mut list: Vec<(&str, f64)> = Vec::new();

    for (name, amount) in nutrients {
        let is_new = list.iter().all(|(other, _)| *other != name);
        if is_new && is_plausible(name, amount) {
            list.push((name, amount));
        }
    }
    let texts = list
        .iter()
        .map(|(name, amount)| format!("{name}={}", round(*amount)));
    texts.collect::<Vec<_>>().join(" ")
}

fn is_plausible(name: &str, amount: f64) -> bool {
    if amount == 0.0 && ZERO_BY_DEFAULT.contains(&name) {
        return false;
    }
    let unit = match name.rsplit('_').next() {
        Some("milligrams") => MILLIGRAMS,
        Some("micrograms") => MICROGRAMS / 100.0,
        _ => GRAMS,
    };
    (0.0..=LARGEST_SHARE * unit).contains(&amount)
}

fn round(amount: f64) -> f64 {
    if amount == 0.0 {
        return 0.0;
    }
    let digits = SIGNIFICANT_DIGITS - 1 - amount.log10().floor() as i32;
    let text = format!("{amount:.*}", digits.max(0) as usize);
    text.parse().unwrap_or(amount)
}

pub fn serving_size(text: &str) -> String {
    let is_number = |letter: char| letter.is_ascii_digit() || letter == '.';
    let end = text.find(|letter| !is_number(letter)).unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let number = number
        .parse()
        .map_or(number.to_owned(), |number| round(number).to_string());

    UNITS
        .iter()
        .fold(number + unit, |text, (code, unit)| text.replace(code, unit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_plausible_amounts() {
        let nutrients = [
            ("calcium_milligrams", 114.92857),
            ("calcium_milligrams", 3.0),
            ("vitamin_b9_micrograms", 38_461_500.0),
            ("trans_fat_grams", 0.0),
            ("alcohol_percent_by_volume", 0.0),
            ("iron_milligrams", 0.012345),
            ("potassium_milligrams", 1234.6),
        ];
        assert_eq!(
            list(nutrients),
            "calcium_milligrams=115 trans_fat_grams=0 iron_milligrams=0.0123 \
             potassium_milligrams=1235"
        );
    }

    #[test]
    fn shortens_serving_sizes() {
        assert_eq!(serving_size("28.000000000000004g"), "28g");
        assert_eq!(serving_size("1.61 ONZ (45 g)"), "1.61 oz (45 g)");
        assert_eq!(serving_size("une tranche (30 g)"), "une tranche (30 g)");
    }
}

use std::cmp::Reverse;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::classifier::{Category, words};

const UNITS: [(&str, f64, &str); 41] = [
    ("g", 1.0, "g"),
    ("gr", 1.0, "g"),
    ("kg", 1000.0, "g"),
    ("ml", 1.0, "ml"),
    ("cl", 10.0, "ml"),
    ("dl", 100.0, "ml"),
    ("l", 1000.0, "ml"),
    ("liter", 1000.0, "ml"),
    ("litre", 1000.0, "ml"),
    ("litres", 1000.0, "ml"),
    ("litros", 1000.0, "ml"),
    ("mm", 1.0, "mm"),
    ("cm", 10.0, "mm"),
    ("m", 1000.0, "mm"),
    ("mètre", 1000.0, "mm"),
    ("mètres", 1000.0, "mm"),
    ("w", 1.0, "W"),
    ("watt", 1.0, "W"),
    ("watts", 1.0, "W"),
    ("kw", 1000.0, "W"),
    ("v", 1.0, "V"),
    ("volt", 1.0, "V"),
    ("volts", 1.0, "V"),
    ("mah", 1.0, "mAh"),
    ("ah", 1000.0, "mAh"),
    ("gb", 1.0, "GB"),
    ("go", 1.0, "GB"),
    ("tb", 1000.0, "GB"),
    ("to", 1000.0, "GB"),
    ("k", 1.0, "K"),
    ("kelvin", 1.0, "K"),
    ("\"", 1.0, "in"),
    ("''", 1.0, "in"),
    ("”", 1.0, "in"),
    ("inch", 1.0, "in"),
    ("pouce", 1.0, "in"),
    ("pouces", 1.0, "in"),
    ("zoll", 1.0, "in"),
    ("pulgadas", 1.0, "in"),
    ("pollici", 1.0, "in"),
    ("cali", 1.0, "in"),
];
const CONSUMABLES: [&str; 8] = [
    "ap-2", "fb", "ha-1", "hb-1-9", "hb-3", "hg-3-40", "hg-10-6", "vp-1-5",
];
const HOLLOW: [&str; 9] = [
    "hg-10-16", "hg-10-18", "hg-11", "hg-12", "hg-9", "lb", "sg-4-2", "vp-1-7", "fr-4",
];
const WITH_SCREEN: [&str; 5] = ["el-17-1", "el-17-4", "el-6", "el-4-8-5", "vp-1-3"];
const WITH_CLOTHING_SIZE: [&str; 6] =
    ["aa-1", "aa-2-13", "aa-2-17", "aa-3", "sg-4-4-4", "vp-1-6-1"];
const WITHOUT_LENGTH: [&str; 5] = ["aa-1", "co", "me", "so", "fb"];
const WITHOUT_COLOR: [&str; 7] = ["fb", "hb", "hg-17", "me", "so", "tg-2", "tg-4"];
const WITH_LONG_SIDES: [&str; 7] = [
    "ae-2-1", "ap-2-31", "el-7-7", "ha", "hg-12", "hg-13", "hg-3",
];
const LONGEST: f64 = 5000.0;
const MOST_COLORS: usize = 2;
const COLORS: [(&str, &str); 15] = [
    (
        "black",
        "noir noire noirs noires schwarz schwarze schwarzer nero nera negro negra \
      zwart zwarte czarny czarna cerna cerny svart sort black",
    ),
    (
        "white",
        "blanc blanche blancs blanches weiss weisse bianco bianca blanco blanca \
      branco branca wit witte bialy biala bila bily vit hvid white",
    ),
    (
        "grey",
        "gris grise grises grau graue grigio grigia cinza grijs grijze szary szara \
      seda sedy gra grey gray anthracite anthrazit antracite",
    ),
    (
        "silver",
        "argente argentee silber plateado zilver srebrny stribrna silver",
    ),
    (
        "gold",
        "dore doree dores dorees golden gouden dorado dorata dorato zloty zlata gold",
    ),
    (
        "red",
        "rouge rouges rot rote roter rosso rossa rojo roja vermelho rood rode \
      czerwony czerwona cervena cerveny rod red",
    ),
    (
        "blue",
        "bleu bleue bleus bleues blau blaue blauer azul blauw blauwe niebieski \
      niebieska modra modry bla blue marine navy",
    ),
    (
        "green",
        "vert verte verts vertes grun grune gruen verde groen groene zielony \
      zielona zelena zeleny gron green",
    ),
    (
        "yellow",
        "jaune jaunes gelb gelbe giallo gialla amarillo amarilla amarelo geel gele \
      zolty zolta zluta zluty gul yellow",
    ),
    (
        "orange",
        "orange oranges arancione naranja laranja oranje pomaranczowy oranzova",
    ),
    (
        "pink",
        "rose roses rosa roze rozowy rozowa ruzova ruzovy pink",
    ),
    (
        "purple",
        "violet violette violets violettes lila viola morado paars paarse fioletowy \
      fialova purple mauve",
    ),
    (
        "brown",
        "marron brun brune braun braune marrone castano bruin bruine brazowy brazowa \
      hneda hnedy brown",
    ),
    ("beige", "beige beiges bezowy bezowa bezova creme"),
    (
        "turquoise",
        "turquoise turkis turchese turquesa turkusowy tyrkysova",
    ),
];
const SHADES_OF_LIGHT: [&str; 8] = [
    "chaud", "chaude", "froid", "froide", "neutre", "pur", "warm", "cool",
];
const BRAND_LIKE_A_LENGTH: &str = "3m";

static MEASURE: LazyLock<Regex> = LazyLock::new(|| {
    let mut units = UNITS.map(|(name, ..)| name);
    units.sort_by_key(|name| Reverse(name.len()));
    let units = units.join("|");
    regex(&format!(r"(\d+(?:[.,]\d+)?)[\s-]?({units})"))
});
static DIMENSIONS: LazyLock<Regex> = LazyLock::new(|| {
    let side =
        r"(?:\b[lhpbtø]\s?)?(\d+(?:[.,]\d+)?)(?:\s?(mm|cm|m)\b)?(?:\s?\([lhpbt]\))?";
    regex(&format!(r"{side}\s?[x×*]\s?{side}(?:\s?[x×*]\s?{side})?"))
});
static PIECES: LazyLock<Regex> = LazyLock::new(|| {
    let after = "(?:lot|set|pack|paquet|jeu|boîte|kit|ensemble|juego) (?:de|of)";
    let before = "pcs?|pièces?|pieces?|stück|stuks|szt|unités|unidades|er[ -]?pack";
    regex(&format!(r"\b(?:{after} (\d+)|(\d+)\s?(?:{before}))\b"))
});
static NAMED_SIZE: LazyLock<Regex> = LazyLock::new(|| {
    let names = "taille|size|größe|talla|taglia|maat|pointure|eu";
    regex(&format!(
        r"(?i)\b(?:{names})[\s:]+(\dxl|x{{0,3}}[sl]|m|\d\d(?:[.,]5)?)(?:$|[\s,)-])"
    ))
});
static LAST_SIZE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"[\s,(/-](\dXL|X{0,3}[SL]|M)\)?$"));
static LAST_SHOE_SIZE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\s-\s(\d\d(?:[.,]5)?)$"));

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Measure {
    pub number: f64,
    pub unit: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Details {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pieces: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<Measure>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voltage: Option<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge: Option<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<Measure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_temperature: Option<Measure>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allergens: Vec<&'static str>,
}

pub fn read(name: &str, brand: Option<&str>, category: Option<Category>) -> Details {
    let text = name.to_lowercase();
    let measures = read_measures(&text);
    let only = |unit| only(measures.iter().filter(|measure| measure.unit == unit));
    let is_any = |ids: &[&str]| is_any(category, ids);
    let is_vehicle_part = is_any(&["vp"]);

    Details {
        category,
        pieces: read_pieces(&text).filter(|_| !is_any(&["aa-1-19"])),
        quantity: only("g").xor(only("ml")).filter(|_| is_any(&CONSUMABLES)),
        capacity: only("ml").filter(|_| is_any(&HOLLOW)),
        dimensions: read_dimensions(&text)
            .or_else(|| Some(vec![only("mm")?]))
            .filter(|sides| sides[0].number < LONGEST || is_any(&WITH_LONG_SIDES))
            .filter(|_| !is_any(&WITHOUT_LENGTH))
            .unwrap_or_default(),
        power: only("W").filter(|_| !is_vehicle_part),
        voltage: only("V").filter(|volts| match is_vehicle_part {
            true => volts.number == 12.0,
            false => volts.number >= 1.0,
        }),
        charge: only("mAh"),
        storage: only("GB").filter(|_| is_any(&["el", "co"])),
        screen: only("in").filter(|_| is_any(&WITH_SCREEN)),
        color_temperature: only("K").filter(|kelvin| {
            (1800.0..=10_000.0).contains(&kelvin.number) && kelvin.number % 100.0 == 0.0
        }),
        colors: read_colors(name, brand, category),
        size: read_size(name, category),
        ..Details::default()
    }
}

fn is_any(category: Option<Category>, ids: &[&str]) -> bool {
    category.is_some_and(|category| ids.iter().any(|id| category.is_in(id)))
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

fn only<'a>(mut values: impl Iterator<Item = &'a Measure>) -> Option<Measure> {
    let first = values.next()?;
    values.all(|value| value == first).then(|| first.clone())
}

fn read_measures(text: &str) -> Vec<Measure> {
    let read = |found: regex::Captures| {
        let whole = found.get(0)?;
        let is_whole = is_separate(text, whole.start(), whole.end());
        let measure = measure(&found[1], &found[2]).filter(|_| is_whole)?;
        let is_rest = found[1].len() == 3
            && measure.unit != "GB"
            && text[..whole.start()].ends_with([' ', '\u{a0}'])
            && text[..whole.start()].trim_end().ends_with(char::is_numeric);
        let is_brand = whole.as_str() == BRAND_LIKE_A_LENGTH;
        (!is_rest && !is_brand).then_some(measure)
    };
    MEASURE.captures_iter(text).filter_map(read).collect()
}

fn is_separate(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back().unwrap_or(' ');
    let mut after = text[end..].chars();
    let next = after.next().unwrap_or(' ');
    let is_list = text[..start]
        .trim_end()
        .strip_suffix(['-', '/', '+'])
        .is_some_and(|rest| rest.trim_end().ends_with(char::is_numeric));
    let is_range =
        matches!(next, '/' | '-') && after.next().is_some_and(char::is_numeric);

    !before.is_alphanumeric()
        && !matches!(before, '.' | ',' | '/' | '-' | '+')
        && !next.is_alphanumeric()
        && !is_range
        && !is_list
        && !text[end..].starts_with("/m")
}

fn measure(number: &str, unit: &str) -> Option<Measure> {
    let (_, factor, unit) = UNITS.iter().find(|(name, ..)| *name == unit)?;
    let number = read_number(number)? * factor;
    Some(Measure {
        number: (number * 1000.0).round() / 1000.0,
        unit,
    })
}

pub fn read_number(text: &str) -> Option<f64> {
    let is_ambiguous = text
        .split_once(['.', ','])
        .is_some_and(|(whole, rest)| rest.len() == 3 && whole != "0");
    let is_rest = text.starts_with('0') && !text.contains(['.', ',']);

    if is_ambiguous || is_rest {
        return None;
    }
    text.replace(',', ".").parse().ok()
}

fn read_dimensions(text: &str) -> Option<Vec<Measure>> {
    let mut all = DIMENSIONS.captures_iter(text).filter_map(|found| {
        let whole = found.get(0)?;
        let last_unit = [6, 4, 2].iter().find_map(|unit| found.get(*unit))?;

        if !is_separate(text, whole.start(), whole.end()) {
            return None;
        }
        let sides = [(1, 2), (3, 4), (5, 6)]
            .into_iter()
            .filter_map(|(number, unit)| {
                let unit = found.get(unit).unwrap_or(last_unit).as_str();
                Some(measure(found.get(number)?.as_str(), unit))
            });
        sides.collect::<Option<Vec<_>>>()
    });
    let first = all.next()?;
    all.all(|other| other == first).then_some(first)
}

fn read_pieces(text: &str) -> Option<u32> {
    let mut all = PIECES.captures_iter(text).filter_map(|found| {
        let number = found.get(1).or(found.get(2))?.as_str();
        number.parse().ok().filter(|pieces| *pieces > 1)
    });
    let first = all.next()?;
    all.all(|other| other == first).then_some(first)
}

fn read_colors(
    name: &str,
    brand: Option<&str>,
    category: Option<Category>,
) -> Vec<&'static str> {
    if is_any(category, &WITHOUT_COLOR) {
        return Vec::new();
    }
    let brand = words(brand.unwrap_or_default());
    let words = words(name);
    let mut colors = Vec::new();

    for (position, word) in words.iter().enumerate() {
        let is_last = position + 1 == words.len();
        let next = words.get(position + 1).map_or("", String::as_str);
        let is_light = SHADES_OF_LIGHT.contains(&next);

        if brand.contains(word) || is_light || (category.is_none() && !is_last) {
            continue;
        }
        colors.extend(color(word).filter(|color| !colors.contains(color)));
    }
    if colors.len() > MOST_COLORS {
        colors.clear();
    }
    colors
}

fn color(word: &str) -> Option<&'static str> {
    let is_named = |names: &str| names.split_whitespace().any(|name| name == word);
    let (color, _) = COLORS.iter().find(|(_, names)| is_named(names))?;
    Some(color)
}

fn read_size(name: &str, category: Option<Category>) -> Option<String> {
    let is_shoe = is_any(category, &["aa-8"]);

    if !is_shoe && !is_any(category, &WITH_CLOTHING_SIZE) {
        return None;
    }
    let last = if is_shoe { &LAST_SHOE_SIZE } else { &LAST_SIZE };
    let found = NAMED_SIZE.captures(name).or_else(|| last.captures(name))?;
    Some(found[1].to_uppercase().replace(',', "."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::categories;

    fn details(id: &str, name: &str) -> Details {
        let category = categories().iter().find(|category| category.id == id);
        read(name, None, category.copied())
    }

    fn measure(number: f64, unit: &'static str) -> Option<Measure> {
        Some(Measure { number, unit })
    }

    #[test]
    fn reads_technical_values() {
        let light = details("hg-13", "Eclairage led 1 x 7,5W, 4000K, 600mm");
        assert_eq!(light.power, measure(7.5, "W"));
        assert_eq!(light.color_temperature, measure(4000.0, "K"));
        assert_eq!(light.dimensions, [measure(600.0, "mm").unwrap()]);

        let battery = details("el-7-15-1", "Batterie Li-Ion 10.8V 8,8 Ah Acer");
        assert_eq!(battery.voltage, measure(10.8, "V"));
        assert_eq!(battery.charge, measure(8800.0, "mAh"));

        let television = details("el-17-4", "TV LED 55\" 4K");
        assert_eq!(television.screen, measure(55.0, "in"));
        assert_eq!(
            details("el-7-9-14", "SSD 2 To").storage,
            measure(2000.0, "GB")
        );
    }

    #[test]
    fn reads_quantities() {
        let beer = details("fb-1-1", "Bière blonde 6 x 33 cl");
        assert_eq!(beer.quantity, measure(330.0, "ml"));
        assert_eq!(
            details("fb-1-3", "Café 1,5 kg").quantity,
            measure(1500.0, "g")
        );
        assert_eq!(
            details("fb-1-3", "Idebenone 45 mg, 50 count").quantity,
            None
        );
        assert_eq!(details("hg-15-1", "Couette 400 g/m²").quantity, None);
        assert_eq!(details("hg-3-64", "Lot de 4 coussins").pieces, Some(4));
    }

    #[test]
    fn reads_dimensions() {
        let sides_in = |id, name| {
            let sides = details(id, name).dimensions;
            sides.iter().map(|side| side.number).collect::<Vec<_>>()
        };
        let sides = |name| sides_in("fr-24", name);
        assert_eq!(sides("Table 80x120,5 cm noir"), [800.0, 1205.0]);
        assert_eq!(sides("Table L120 x P50 x H80 cm"), [1200.0, 500.0, 800.0]);
        assert_eq!(
            sides_in("hg-3", "Papier peint 10x0,53 m"),
            [10_000.0, 530.0]
        );
        assert!(sides("Etagère 10x0,53 m").is_empty());
        assert!(sides("Etagère 60 - 77 - 17 cm").is_empty());
        assert!(sides("Store 1120 x 600").is_empty());
        assert!(sides("Table 60 cm ou 80 cm").is_empty());
    }

    #[test]
    fn reads_colors() {
        assert_eq!(
            details("el-4-8-4-2", "Etui Xperia L3 - Noir").colors,
            ["black"]
        );
        assert_eq!(details("aa-8", "Schuhe weiß/rot").colors, ["white", "red"]);
        assert!(details("fb-1-1", "Vin rouge").colors.is_empty());
        assert!(details("hg-13", "Ampoule blanc chaud").colors.is_empty());
        assert!(details("aa-1", "Rouge, bleu, vert").colors.is_empty());
    }

    #[test]
    fn reads_sizes_of_clothes_only() {
        assert_eq!(details("aa-8", "Basket Victoria - 39").size.unwrap(), "39");
        assert_eq!(details("aa-1-13", "Polo bleu, XL").size.unwrap(), "XL");
        assert_eq!(details("aa-1-12", "Jean taille 42").size.unwrap(), "42");
        assert_eq!(details("me-3", "Best of Victoria - 39").size, None);
    }

    #[test]
    fn ignores_ambiguous_numbers() {
        assert_eq!(details("vp-1-4", "Golf 2.0 16V").voltage, None);
        assert_eq!(details("vp-1-5-5", "Huile 10W-40").power, None);
        assert!(details("os-4", "Stickers noirs 3M").dimensions.is_empty());
        assert_eq!(details("ha-15", "Meuleuse 1 200W").power, None);
        assert_eq!(details("el-7-15-5", "Chargeur 100-240V").voltage, None);
        assert_eq!(details("el-4-8-5", "Smartphone 8Go 256Go").storage, None);
    }
}

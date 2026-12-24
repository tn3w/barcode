use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use products::{Field, Gtin};

const PLACEHOLDERS: [&str; 25] = [
    "aucun",
    "aucune",
    "default",
    "default title",
    "does not apply",
    "empty",
    "false",
    "k.a.",
    "keine angabe",
    "n.a.",
    "n/a",
    "n/d",
    "nan",
    "nicht zutreffend",
    "no-content",
    "none",
    "not applicable",
    "not available",
    "not specified",
    "null",
    "tbd",
    "test",
    "true",
    "undefined",
    "unknown",
];
const BRAND_PLACEHOLDERS: [&str; 20] = [
    "autre",
    "brand",
    "divers",
    "generic",
    "generico",
    "generique",
    "generisch",
    "genérico",
    "générique",
    "marque générique",
    "no brand",
    "no name",
    "no-brand",
    "noname",
    "ohne marke",
    "other",
    "sans marque",
    "sin marca",
    "unbranded",
    "unbranded/generic",
];
const LONGEST_IMAGE: usize = 500;

const UNITS: [(&str, &str); 11] = [
    ("KGM", "kg"),
    ("GRM", "g"),
    ("LBR", "lb"),
    ("ONZ", "oz"),
    ("MMT", "mm"),
    ("CMT", "cm"),
    ("MTR", "m"),
    ("INH", "in"),
    ("FOT", "ft"),
    ("LTR", "l"),
    ("MLT", "ml"),
];

pub fn decode(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }

    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_lowercase();
    let label = head.split("charset=").nth(1).unwrap_or_default();
    let label = label
        .trim_start_matches(['"', '\''])
        .split(['"', '\'', ';', '>', ' ', '/'])
        .next()
        .unwrap_or_default();
    let encoding = Encoding::for_label(label.as_bytes()).unwrap_or(WINDOWS_1252);
    let is_cut_utf8 = encoding == UTF_8;
    if is_cut_utf8 {
        return String::from_utf8_lossy(bytes).into();
    }
    encoding.decode(bytes).0.into()
}

pub fn website(host: &str) -> String {
    host.strip_prefix("www.").unwrap_or(host).into()
}

pub fn language_code(tag: &str) -> Option<String> {
    let code = tag.trim().split(['-', '_']).next()?.to_lowercase();
    let is_code =
        matches!(code.len(), 2 | 3) && code.bytes().all(|byte| byte.is_ascii_lowercase());
    is_code.then_some(code)
}

pub fn format_measure(value: &str, unit: &str) -> String {
    let value = value.trim();
    let value = value
        .parse::<f64>()
        .map_or(value.to_owned(), |number| number.to_string());
    let known = UNITS
        .iter()
        .find(|(code, _)| code.eq_ignore_ascii_case(unit));
    format!("{value} {}", known.map_or(unit, |(_, name)| name))
}

pub fn repair_json(json: &str) -> String {
    let mut repaired = String::with_capacity(json.len());

    for letter in json.replace("\\'", "'").chars() {
        if matches!(letter, '}' | ']') {
            let kept = repaired.trim_end().trim_end_matches(',').len();
            repaired.truncate(kept);
        }
        repaired.push(if letter.is_control() { ' ' } else { letter });
    }
    repaired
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
        Field::Name | Field::Category => truncate(text, 200),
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

fn is_placeholder(text: &str) -> bool {
    let has_letters = text.contains(char::is_alphanumeric);
    !has_letters
        || text.starts_with("http://")
        || text.starts_with("https://")
        || PLACEHOLDERS.contains(&text.to_lowercase().as_str())
}

fn is_plausible(field: Field, text: &str) -> bool {
    match field {
        Field::Name => text.contains(char::is_alphabetic) && text.chars().count() > 1,
        Field::Color => text.contains(char::is_alphabetic),
        Field::Brand | Field::Manufacturer => {
            !BRAND_PLACEHOLDERS.contains(&text.to_lowercase().as_str())
                && Gtin::parse(text).is_none()
        }
        Field::Model => Gtin::parse(text).is_none(),
        Field::Quantity | Field::Weight | Field::Width | Field::Height | Field::Depth => {
            text.contains(|letter| matches!(letter, '1'..='9'))
                && (field == Field::Quantity || text.parse::<f64>().is_err())
        }
        _ => true,
    }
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

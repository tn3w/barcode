use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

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

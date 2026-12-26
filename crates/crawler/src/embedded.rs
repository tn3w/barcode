use std::collections::BTreeSet;

use memchr::memmem;
use products::Gtin;
use scraper::{ElementRef, Html};
use serde_json::{Deserializer, Value};

use crate::extract::{GTIN_KEYS, parse_gtin};

const LABELS: [&str; 6] = ["ean", "ean13", "gtin", "gtin13", "barcode", "upc"];
const CODE_WORDS: [&str; 5] = ["gtin", "ean", "upc", "barcode", "sku"];
const LONGEST_DISTANCE: usize = 100;
const WORDS_AFTER_LABEL: usize = 4;
const SHORTEST_CODE: usize = 12;
const LONGEST_CODE: usize = 14;

pub fn has_gtin(page: &[u8]) -> bool {
    let mut end = 0;

    page.split(|byte| !byte.is_ascii_digit()).any(|digits| {
        let start = end;
        end += digits.len() + 1;
        let is_gtin = || parse_gtin(str::from_utf8(digits).ok()?);
        digits.len() >= 8 && is_gtin().is_some() && {
            let before = &page[start.saturating_sub(LONGEST_DISTANCE)..start];
            let before = before.to_ascii_lowercase();
            CODE_WORDS
                .iter()
                .any(|word| memmem::find(&before, word.as_bytes()).is_some())
        }
    })
}

pub fn json_products(document: &Html) -> Vec<Value> {
    document
        .root_element()
        .descendent_elements()
        .flat_map(json_texts)
        .filter(|text| GTIN_KEYS.iter().any(|key| text.contains(key)))
        .flat_map(|text| {
            let unescaped = text.replace(r"\\", r"\").replace(r#"\""#, "\"");
            let mut values = json_values(&text);
            if unescaped != text {
                values.extend(json_values(&unescaped));
            }
            values
        })
        .collect()
}

pub fn labelled_codes(document: &Html) -> BTreeSet<Gtin> {
    let text = visible_text(document).to_lowercase();
    let words: Vec<&str> = text
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();

    words
        .iter()
        .enumerate()
        .filter(|(_, word)| LABELS.contains(word))
        .filter_map(|(position, _)| {
            let mut next_words = words[position + 1..].iter().take(WORDS_AFTER_LABEL);
            parse_gtin(next_words.find(|word| is_long_number(word))?)
        })
        .collect()
}

fn is_long_number(word: &str) -> bool {
    (SHORTEST_CODE..=LONGEST_CODE).contains(&word.len())
        && word.bytes().all(|byte| byte.is_ascii_digit())
}

fn json_texts(element: ElementRef) -> Vec<String> {
    if element.value().name() == "script" {
        let kind = element.attr("type").unwrap_or_default();
        let is_linked_data = kind.to_lowercase().contains("ld+json");
        if is_linked_data {
            return Vec::new();
        }
        return vec![element.text().collect()];
    }
    element
        .value()
        .attrs()
        .filter(|(_, value)| value.starts_with(['{', '[']))
        .map(|(_, value)| value.to_owned())
        .collect()
}

fn json_values(text: &str) -> Vec<Value> {
    let mut values = Vec::new();
    let mut rest = text;

    while let Some(start) = rest.find('{') {
        rest = &rest[start..];
        let mut parser = Deserializer::from_str(rest).into_iter();
        let length = match parser.next() {
            Some(Ok(value)) => {
                values.push(value);
                parser.byte_offset()
            }
            _ => 1,
        };
        rest = &rest[length..];
    }
    values
}

fn visible_text(document: &Html) -> String {
    let mut text = String::new();

    for node in document.root_element().descendants() {
        let parent = node.parent().and_then(ElementRef::wrap);
        let is_visible = parent.is_some_and(|element| {
            !matches!(element.value().name(), "script" | "style" | "noscript")
        });
        if let Some(part) = node.value().as_text()
            && is_visible
        {
            text.extend([part, " "]);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_pages_with_codes() {
        assert!(has_gtin(b"<td>EAN:</td> <td>4006381333931</td>"));
        assert!(!has_gtin(b"EAN 4006381333932 9780306406157"));
    }

    #[test]
    fn finds_json_between_other_code() {
        let script = r#"if (a) { b({c: 1}); } var d = {"e": {"f": 2}}; g({"h": 3"#;
        assert_eq!(json_values(script), [serde_json::json!({"e": {"f": 2}})]);
    }
}

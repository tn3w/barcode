use std::borrow::Cow;
use std::ops::Range;

use deunicode::deunicode_char;

const LONGEST: usize = 24;
const JOINERS: [char; 4] = ['-', '\'', '’', '&'];
const UNITS: [(&str, f64, &str); 27] = [
    ("cl", 10.0, "ml"),
    ("cm", 1.0, "cm"),
    ("dl", 100.0, "ml"),
    ("g", 1.0, "g"),
    ("gb", 1.0, "gb"),
    ("gr", 1.0, "g"),
    ("gram", 1.0, "g"),
    ("gramm", 1.0, "g"),
    ("grams", 1.0, "g"),
    ("kg", 1000.0, "g"),
    ("l", 1000.0, "ml"),
    ("liter", 1000.0, "ml"),
    ("litre", 1000.0, "ml"),
    ("lt", 1000.0, "ml"),
    ("mg", 1.0, "mg"),
    ("ml", 1.0, "ml"),
    ("mm", 1.0, "mm"),
    ("oz", 1.0, "oz"),
    ("tb", 1.0, "tb"),
    ("г", 1.0, "g"),
    ("гр", 1.0, "g"),
    ("кг", 1000.0, "g"),
    ("л", 1000.0, "ml"),
    ("мг", 1.0, "mg"),
    ("мл", 1.0, "ml"),
    ("мм", 1.0, "mm"),
    ("см", 1.0, "cm"),
];

pub fn words(text: &str) -> Vec<String> {
    let spelled = spell(text);
    let words = spelled.split([' ', '|']).filter(|word| !word.is_empty());
    let mut words: Vec<String> = words.map(str::to_owned).collect();
    words.sort_unstable();
    words.dedup();
    words
}

pub fn questions(text: &str) -> Vec<Vec<String>> {
    let (unified, _) = unify_measures(text);
    let mut questions = [title(text), plain(&unified)].map(|words| {
        let mut words: Vec<String> =
            words.split_whitespace().map(str::to_owned).collect();
        words.sort_unstable();
        words.dedup();
        words
    });
    let [joined, split] = questions.each_mut().map(std::mem::take);
    if joined == split {
        return vec![joined];
    }
    vec![joined, split]
}

pub fn title(text: &str) -> String {
    let (unified, _) = unify_measures(text);
    join_compounds(&unified)
}

pub fn spell(text: &str) -> String {
    let (unified, numbers) = unify_measures(text);
    let title = join_compounds(&unified);
    let mut others = plain(&numbers);
    if unified.contains(JOINERS) {
        let chunks = unified.split_whitespace();
        let compounds = chunks.filter(|chunk| compound(chunk).is_some());
        others.extend(compounds.map(plain));
    }
    format!("{title}|{others}")
}

pub fn spell_measures(text: &str) -> String {
    let measures = measures(text).into_iter();
    measures.map(|(_, measure)| measure + " ").collect()
}

pub fn is_measure(word: &str) -> bool {
    let unit =
        word.trim_start_matches(|letter: char| letter.is_ascii_digit() || letter == '.');
    unit.len() < word.len() && UNITS.iter().any(|(.., name)| *name == unit)
}

pub fn compact(text: &str, output: &mut String) {
    output.reserve(text.len());
    for letter in text.chars() {
        if letter.is_ascii_alphanumeric() {
            output.push(letter.to_ascii_lowercase());
        } else if !letter.is_ascii() && letter.is_alphanumeric() {
            output.extend(
                fold(letter.encode_utf8(&mut [0; 4]))
                    .filter(|letter| letter.is_alphanumeric()),
            );
        }
    }
}

fn unify_measures(text: &str) -> (Cow<'_, str>, String) {
    let mut unified = Cow::from(text);
    let mut numbers = String::new();
    if !text.contains(|letter: char| letter.is_ascii_digit()) {
        return (unified, numbers);
    }
    for (range, measure) in measures(text).into_iter().rev() {
        let number = text[range.clone()].trim_end_matches(char::is_alphabetic);
        numbers = format!("{number} {numbers}");
        unified
            .to_mut()
            .replace_range(range, &format!(" {measure} "));
    }
    (unified, numbers)
}

fn join_compounds(text: &str) -> String {
    if !text.contains(JOINERS) {
        return plain(text);
    }
    let words = text.split_whitespace().map(|chunk| {
        let compound = compound(chunk).map(|word| format!(" {word} "));
        compound.unwrap_or_else(|| plain(chunk))
    });
    let mut title = String::from(" ");
    title.extend(words.map(|words| words.trim_start().to_owned()));
    title
}

fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len() + 2);
    plain.push(' ');
    for word in text.split(|letter: char| !letter.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        if !word.contains(is_written_without_spaces) {
            plain.extend(fold(word).take(LONGEST));
            plain.push(' ');
            continue;
        }
        for (letter, next) in word.chars().zip(word.chars().skip(1)) {
            plain.extend([letter, next, ' ']);
        }
    }
    plain
}

fn compound(chunk: &str) -> Option<String> {
    let chunk = chunk.trim_matches(|letter: char| !letter.is_alphanumeric());
    let parts: Vec<&str> = chunk.split(JOINERS).collect();
    let is_number = chunk.chars().all(|letter| !letter.is_alphabetic());
    let is_word =
        |part: &&str| !part.is_empty() && part.chars().all(char::is_alphanumeric);
    let has_letter = parts.iter().any(|part| part.chars().count() == 1);
    if parts.len() < 2 || is_number || !has_letter || !parts.iter().all(is_word) {
        return None;
    }
    let word = chunk.replace(['-', '\'', '’'], "");
    Some(fold(&word).take(LONGEST).collect())
}

fn measures(text: &str) -> Vec<(Range<usize>, String)> {
    let mut measures = Vec::new();
    let mut position = 0;
    while let Some(start) = text[position..].find(|letter: char| letter.is_ascii_digit())
    {
        let start = position + start;
        let rest = &text[start..];
        let is_digit = |letter: char| letter.is_ascii_digit();
        let end = rest.find(|letter: char| !is_digit(letter) && !".,".contains(letter));
        let (number, rest) = rest.split_at(end.unwrap_or(rest.len()));
        position = start + number.len();

        let unit = rest.trim_start_matches(' ');
        let length = unit.find(|letter: char| !letter.is_alphanumeric());
        let unit = &unit[..length.unwrap_or(unit.len())];
        let before = text[..start].chars().next_back();
        let is_part = before.is_some_and(|letter| {
            letter.is_alphanumeric() && !matches!(letter, 'x' | 'X')
        });
        let Some(measure) = measure(number, unit).filter(|_| !is_part) else {
            continue;
        };
        position += rest.len() - rest.trim_start_matches(' ').len() + unit.len();
        measures.push((start..position, measure));
    }
    measures
}

fn measure(number: &str, unit: &str) -> Option<String> {
    let known = UNITS.iter();
    let (_, factor, unit) = known
        .into_iter()
        .find(|(name, ..)| unit.chars().flat_map(char::to_lowercase).eq(name.chars()))?;
    let number: f64 = number.replace(',', ".").parse().ok()?;
    let amount = (number * factor * 1000.0).round() / 1000.0;
    Some(format!("{amount}{unit}"))
}

fn fold(word: &str) -> impl Iterator<Item = char> {
    word.chars().flat_map(|letter| {
        let is_latin = matches!(letter, '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}');
        let plain = is_latin.then(|| deunicode_char(letter)).flatten();
        let other = plain.is_none().then_some(letter);
        let letters = plain.unwrap_or_default().chars().chain(other);
        letters.flat_map(char::to_lowercase)
    })
}

fn is_written_without_spaces(letter: char) -> bool {
    let (thai, kana) = ('\u{e00}'..='\u{e7f}', '\u{3040}'..='\u{30ff}');
    let ideographs = '\u{3400}'..='\u{9fff}';
    thai.contains(&letter) || kana.contains(&letter) || ideographs.contains(&letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_are_equal() {
        assert_eq!(words("CAFÉ, Crème café"), ["cafe", "creme"]);
        assert_eq!(
            words("Coca-Cola 1,5L"),
            ["1", "1500ml", "5", "coca", "cola"]
        );
        assert_eq!(words("Молоко"), ["молоко"]);
        assert_eq!(words("Straße"), ["strasse"]);
        assert_eq!(words("抹茶ラテ").len(), 3);
        assert!(words(" - ").is_empty());
    }

    #[test]
    fn units_are_equal() {
        for text in ["0,5 l", "0.5L", "500ml", "50 cl", "500 мл"] {
            assert_eq!(questions(text), [["500ml"]], "{text}");
            assert!(words(text).contains(&"500ml".into()), "{text}");
        }
        assert_eq!(spell_measures("6x330ml, 2 x 1.5 kg"), "330ml 1500g ");
        assert_eq!(spell_measures("3,5% 12. 4..5g 88 pens a5 g"), "");
    }

    #[test]
    fn compounds_are_also_one_word() {
        for text in ["L’Oréal", "l'oreal", "loreal"] {
            assert_eq!(questions(text)[0], ["loreal"], "{text}");
            assert!(words(text).contains(&"loreal".into()), "{text}");
        }
        assert_eq!(questions("7-up"), [vec!["7up"], vec!["7", "up"]]);
        assert_eq!(questions("Coca-Cola"), [["coca", "cola"]]);
        assert_eq!(title("7-UP 0.5 l"), " 7up 500ml ");
        assert_eq!(spell("7-UP 0.5 l"), " 7up 500ml | 0 5  7 up ");
        assert_eq!(compound("M&M's").unwrap(), "m&ms");
        assert_eq!(compound("2-7"), None);
    }
}

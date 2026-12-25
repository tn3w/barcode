use deunicode::deunicode_char;

const LONGEST: usize = 24;

pub fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();

    for word in text.split(|letter: char| !letter.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        if word.contains(is_written_without_spaces) {
            let letters: Vec<char> = word.chars().collect();
            let pairs = letters.windows(2).map(|pair| pair.iter().collect());
            words.extend(pairs);
            continue;
        }
        words.push(fold(word).take(LONGEST).collect());
    }
    words.sort_unstable();
    words.dedup();
    words
}

pub fn has_word(text: &str, word: &str) -> bool {
    if word.contains(is_written_without_spaces) {
        return text.contains(word);
    }
    let mut words = text.split(|letter: char| !letter.is_alphanumeric());
    words.any(|other| fold(other).take(LONGEST).eq(word.chars()))
}

fn fold(word: &str) -> impl Iterator<Item = char> {
    word.chars().flat_map(|letter| {
        let is_latin = matches!(letter, '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}');
        let plain = deunicode_char(letter).filter(|_| is_latin);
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
        assert_eq!(words("Coca-Cola 1,5L"), ["1", "5l", "coca", "cola"]);
        assert_eq!(words("Молоко"), ["молоко"]);
        assert_eq!(words("Straße"), ["strasse"]);
        assert_eq!(words("抹茶ラテ").len(), 3);
        assert!(words(" - ").is_empty());
    }

    #[test]
    fn every_word_of_a_text_is_in_it() {
        let text =
            "Crème BRÛLÉE Straße 抹茶ラテ Молоко 1,5L Donaudampfschifffahrtsgesellschaft";
        assert!(words(text).iter().all(|word| has_word(text, word)));
        assert!(!has_word(text, "cre") && !has_word(text, "ラ茶"));
    }
}

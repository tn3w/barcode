use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

const SHORT_FORMS: [(&str, &str); 7] = [
    ("aktiengesellschaft", "ag"),
    ("company", "co"),
    ("corporation", "corp"),
    ("incorporated", "inc"),
    ("limitada", "ltda"),
    ("limited", "ltd"),
    ("private", "pvt"),
];
const LEGAL_FORMS: &str = "ab ag aps as asa bhd bv co corp dd doo dooel eg eood gmbh inc \
    kft kg kgaa kk lda llc llp lp ltd ltda mbh nv nyrt oao ohg ood ooo oy oyj plc pte \
    pty sa sae sapi sarl sas sasu sau scs sdn se sl slu snc sp spa spzoo srl sro zao zrt";
const SHORTEST_WORD: usize = 3;
const PLACEHOLDERS: [&str; 21] = [
    "autre",
    "brand",
    "divers",
    "fnac fr",
    "generic",
    "generique",
    "inconnu",
    "manomano fr",
    "marque inconnue",
    "na",
    "no brand",
    "no name",
    "nobrand",
    "non communique",
    "noname",
    "oem",
    "recordcityjp",
    "sans marque",
    "sans nom",
    "unbranded",
    "unknown",
];

pub fn normalize(name: &str) -> String {
    let lowercase = name.to_lowercase();
    let letters: String = lowercase
        .nfkd()
        .filter(|letter| !is_combining_mark(*letter))
        .collect();
    let mut words: Vec<String> = Vec::new();
    let mut follows_letter = false;

    for word in letters.split(|letter: char| !letter.is_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        let is_letter = word.len() == 1 && !word.as_bytes()[0].is_ascii_digit();
        match words.last_mut() {
            Some(previous) if is_letter && follows_letter => previous.push_str(word),
            _ => words.push(word.to_owned()),
        }
        follows_letter = is_letter;
    }

    for word in &mut words {
        if let Some((_, short)) = SHORT_FORMS.iter().find(|(long, _)| long == word) {
            *word = (*short).to_owned();
        }
    }
    words.join(" ")
}

pub fn is_brand(name: &str) -> bool {
    !name.is_empty() && !PLACEHOLDERS.contains(&name)
}

pub fn has_legal_form(name: &str) -> bool {
    name.split(' ').skip(1).any(is_legal_form)
}

pub fn without_legal_form(name: &str) -> &str {
    let mut rest = name;
    while let Some((start, last)) = rest.rsplit_once(' ')
        && is_legal_form(last)
    {
        rest = start;
    }
    rest
}

pub fn shares_a_word(left: &str, right: &str) -> bool {
    let left = normalize(left);
    normalize(right).split(' ').any(|word| {
        word.chars().count() >= SHORTEST_WORD
            && left.split(' ').any(|other| other == word)
    })
}

fn is_legal_form(word: &str) -> bool {
    LEGAL_FORMS.split_whitespace().any(|form| form == word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_company_are_equal() {
        for (left, right) in [
            ("Smith & Nephew, Inc.", "SMITH & NEPHEW INCORPORATED"),
            ("Pâtes Grand'Mère S.A.S.", "pates grand mere SAS"),
            ("T.G.I. Friday's", "TGI Friday’s"),
            ("H-E-B", "HEB"),
        ] {
            assert_eq!(normalize(left), normalize(right));
        }
        assert_ne!(normalize("Lee's"), normalize("Lees"));
    }

    #[test]
    fn recognizes_legal_forms() {
        assert!(has_legal_form(&normalize("Hanácká s.r.o.")));
        assert!(!has_legal_form(&normalize("SAS")));
        assert!(!has_legal_form(&normalize("Erika Mustermann")));
        assert_eq!(without_legal_form("medicon gmbh co kg"), "medicon");
    }
}

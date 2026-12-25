use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use itertools::Itertools;
use products::{Fact, Field, Source, is_no_brand, make_consistent, read_shard};

use crate::{Confidence, Product};

const COMPRESSION: i32 = 6;
const MOST_COMPARED: usize = 50;
const SHORTEST_NAME_WORD: usize = 4;
const SHORTEST_COMPARED_BRAND: usize = 4;
const LANGUAGES: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br \
    bs ca ce co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy \
    ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja jv ka \
    kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml \
    mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa pi pl ps pt qu rm \
    rn ro ru rw sa sc sd se sg sh si sk sl sm sn so sq sr ss st su sv sw ta te tg th ti \
    tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu";

struct Candidate<'a> {
    fact: &'a Fact,
    text: &'a str,
    words: Vec<String>,
}

#[derive(PartialEq, Eq, Hash)]
enum Origin<'a> {
    Website(&'a str),
    Dataset(Source),
}

pub fn merge(facts_directory: &Path, shard: u64, output: &Path) -> Result<usize> {
    let mut facts = read_facts(&facts_directory.join(shard.to_string()))?;
    facts.sort_by_key(|fact| fact.gtin);

    let mut file = zstd::Encoder::new(File::create(output)?, COMPRESSION)?;
    let mut count = 0;

    for facts in facts.chunk_by(|left, right| left.gtin == right.gtin) {
        serde_json::to_writer(&mut file, &merge_product(facts))?;
        file.write_all(b"\n")?;
        count += 1;
    }
    file.finish()?;
    Ok(count)
}

fn read_facts(directory: &Path) -> Result<Vec<Fact>> {
    let mut facts = Vec::new();

    for entry in fs::read_dir(directory).with_context(|| format!("{directory:?}"))? {
        let path = entry?.path();
        for fact in read_shard(&path)? {
            facts.push(fact.with_context(|| format!("{path:?}"))?);
        }
    }
    Ok(facts)
}

pub fn merge_product(facts: &[Fact]) -> Product {
    let name = best_candidate(Field::Name, facts.iter());
    let is_other = |fact: &&Fact| {
        let name = name.as_ref();
        name.is_some_and(|name| is_other_product(fact, name.fact))
    };
    if facts.iter().any(|fact| is_other(&fact)) {
        let same: Vec<Fact> = facts
            .iter()
            .filter(|fact| !is_other(fact))
            .cloned()
            .collect();
        return Product {
            confidence: confidence(name, facts),
            ..merge_product(&same)
        };
    }

    let present: BTreeSet<Field> = facts
        .iter()
        .flat_map(|fact| fact.fields.keys().copied())
        .collect();

    let mut fields: BTreeMap<Field, String> = present
        .into_iter()
        .filter_map(|field| {
            if field.is_list() {
                return Some((field, joined_lists(field, facts)?));
            }
            let best = best_candidate(field, facts.iter())?;
            Some((field, single_line(best.text)))
        })
        .collect();

    fields.remove(&Field::Language);
    if let Some(language) = name.as_ref().and_then(|name| language_of(name, facts)) {
        fields.insert(Field::Language, language);
    }
    make_consistent(&mut fields);
    drop_repeated_model(&mut fields);
    move_size_out_of_model(&mut fields);
    fields.remove(&Field::FirstMonth);

    let fact = name.as_ref().map_or(&facts[0], |name| name.fact);
    let newest = facts.iter().map(|fact| &fact.month).max();
    let metadata = [
        (Field::FieldSources, field_sources(&fields, facts)),
        (
            Field::FirstMonth,
            first_month(facts).filter(|first| Some(first) != newest),
        ),
        (Field::Websites, website_count(facts)),
    ];
    fields.extend(
        metadata
            .map(|(field, text)| Some((field, text?)))
            .into_iter()
            .flatten(),
    );

    Product {
        gtin: fact.gtin,
        month: newest.filter(|month| !month.is_empty()).cloned(),
        website: fact.website.as_deref().map(single_line),
        confidence: confidence(name, facts),
        sources: facts.iter().map(|fact| fact.source).collect(),
        fields,
    }
}

fn is_other_product(left: &Fact, right: &Fact) -> bool {
    let differ = |field, is_similar: fn(&str, &str) -> bool| {
        let texts = left.fields.get(&field).zip(right.fields.get(&field));
        texts.is_some_and(|(left, right)| !is_similar(left, right))
    };
    let only_one_is_music = is_music(left.source) != is_music(right.source);
    differ(Field::Name, shares_a_word)
        && (only_one_is_music || differ(Field::Brand, is_similar_brand))
}

fn is_music(source: Source) -> bool {
    matches!(source, Source::Discogs | Source::Musicbrainz)
}

fn shares_a_word(left: &str, right: &str) -> bool {
    let left = words(Field::Name, left);
    words(Field::Name, right)
        .iter()
        .any(|word| left.contains(word))
}

fn is_similar_brand(left: &str, right: &str) -> bool {
    let (left, right) = (brand_key(left), brand_key(right));
    left.contains(&right) || right.contains(&left)
}

pub fn brand_key(brand: &str) -> String {
    let brand = brand.to_lowercase();
    let letters: String = brand
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .collect();
    let is_long = letters.chars().count() >= SHORTEST_COMPARED_BRAND;
    if is_long { letters } else { brand }
}

fn field_sources(fields: &BTreeMap<Field, String>, facts: &[Fact]) -> Option<String> {
    let mut names: BTreeMap<Source, Vec<String>> = BTreeMap::new();

    for (field, text) in fields {
        let candidates = candidates(*field, facts.iter());
        let sources = candidates.iter().filter(|candidate| {
            let items: Vec<&str> = candidate.text.split_whitespace().collect();
            match field.is_list() {
                true => text.split(' ').any(|item| items.contains(&item)),
                false => *text == items.join(" "),
            }
        });
        let sources = sources.map(|candidate| candidate.fact.source).unique();
        let most = if field.is_list() { usize::MAX } else { 1 };

        for source in sources.take(most) {
            names.entry(source).or_default().push(field.to_string());
        }
    }
    if names.len() < 2 {
        return None;
    }
    let texts = names
        .iter()
        .map(|(source, fields)| format!("{source}={}", fields.join(",")));
    Some(texts.collect::<Vec<_>>().join(" "))
}

fn first_month(facts: &[Fact]) -> Option<String> {
    let firsts = facts
        .iter()
        .filter_map(|fact| fact.fields.get(&Field::FirstMonth));
    let months = facts.iter().map(|fact| &fact.month).chain(firsts);
    months.filter(|month| !month.is_empty()).min().cloned()
}

fn website_count(facts: &[Fact]) -> Option<String> {
    let websites = facts.iter().filter_map(|fact| fact.website.as_ref());
    let count = websites.unique().count();
    (count > 1).then(|| count.to_string())
}

fn joined_lists(field: Field, facts: &[Fact]) -> Option<String> {
    let candidates = candidates(field, facts.iter());
    let items = candidates
        .iter()
        .flat_map(|candidate| candidate.text.split_whitespace());
    let list = items.unique_by(|item| item.split('=').next()).join(" ");
    (!list.is_empty()).then_some(list)
}

fn best_candidate<'a>(
    field: Field,
    facts: impl Iterator<Item = &'a Fact>,
) -> Option<Candidate<'a>> {
    let mut candidates = candidates(field, facts);
    let agreements: Vec<usize> = candidates
        .iter()
        .map(|candidate| agreement(field, candidate, &candidates))
        .collect();

    let best = (0..candidates.len()).max_by_key(|position| {
        let is_readable = !abbreviates_names(candidates[*position].fact.source);
        let is_preferred = field != Field::Name || is_readable;
        (is_preferred, agreements[*position], Reverse(*position))
    })?;
    Some(candidates.swap_remove(best))
}

fn abbreviates_names(source: Source) -> bool {
    matches!(source, Source::ArgentinePrices | Source::Uhtt)
}

fn candidates<'a>(
    field: Field,
    facts: impl Iterator<Item = &'a Fact>,
) -> Vec<Candidate<'a>> {
    let mut texts: Vec<(&Fact, &str)> = facts
        .filter_map(|fact| Some((fact, fact.fields.get(&field)?.trim())))
        .filter(|(_, text)| is_kept(field, text))
        .collect();
    texts.sort_by_key(|(fact, text)| {
        (quality(field, fact.source), Reverse(&fact.month), *text)
    });
    texts.truncate(MOST_COMPARED);

    texts
        .into_iter()
        .map(|(fact, text)| Candidate {
            fact,
            text,
            words: words(field, text),
        })
        .collect()
}

fn is_kept(field: Field, text: &str) -> bool {
    match field {
        Field::Image => is_short_image(text),
        Field::Language => language_code(text).is_some(),
        Field::Brand | Field::Manufacturer => !is_no_brand(text),
        _ => !text.is_empty(),
    }
}

fn is_short_image(text: &str) -> bool {
    text.split_once('/').is_some_and(|(project, name)| {
        let is_word = project.bytes().all(|letter| letter.is_ascii_lowercase());
        is_word && !project.is_empty() && !name.is_empty()
    })
}

fn language_code(text: &str) -> Option<String> {
    let code = text.split(['-', '_']).next()?.to_lowercase();
    LANGUAGES
        .split_whitespace()
        .any(|language| language == code)
        .then_some(code)
}

fn quality(field: Field, source: Source) -> u8 {
    match source {
        Source::ClothingLabels if field == Field::Name => 10,
        Source::OpenFacts if is_best_in_open_facts(field) => 0,
        Source::FoodDataCentral
        | Source::MedicalDevices
        | Source::ClothingLabels
        | Source::Medicines
        | Source::SupplementLabels
        | Source::EnergyStar
        | Source::EuEcolabel
        | Source::Discogs
        | Source::Musicbrainz
        | Source::Bnf
        | Source::EuMedicalDevices => 1,
        Source::Crawler => 2,
        Source::CommonCrawl => 3,
        Source::OpenFacts => 4,
        Source::PriceLists
        | Source::ArgentinePrices
        | Source::SafetyGate
        | Source::ProductRecalls => 5,
        Source::Nudger => 6,
        Source::Pricelists => 7,
        Source::OpenProductData => 8,
        Source::Uhtt => 9,
    }
}

fn is_best_in_open_facts(field: Field) -> bool {
    matches!(
        field,
        Field::Category
            | Field::CategoryId
            | Field::GenericName
            | Field::Quantity
            | Field::ServingSize
            | Field::Image
            | Field::Ingredients
            | Field::NutriScore
            | Field::NutriScorePoints
            | Field::GreenScore
            | Field::NovaGroup
            | Field::EnergyKcal
            | Field::Fat
            | Field::SaturatedFat
            | Field::Carbohydrates
            | Field::Sugars
            | Field::Fiber
            | Field::Proteins
            | Field::Salt
    ) || field.is_list()
}

fn words(field: Field, text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let words = text
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty());

    if field != Field::Name {
        return words.map(str::to_owned).collect();
    }
    let distinctive = words.filter(|word| is_distinctive(word));
    let unique: BTreeSet<&str> = distinctive.collect();
    unique.into_iter().map(str::to_owned).collect()
}

fn is_distinctive(word: &str) -> bool {
    word.chars().count() >= SHORTEST_NAME_WORD || word.contains(char::is_numeric)
}

fn agreement(field: Field, candidate: &Candidate, others: &[Candidate]) -> usize {
    others
        .iter()
        .filter(|other| agrees(field, candidate, other))
        .map(|other| origin(other.fact))
        .collect::<HashSet<_>>()
        .len()
}

fn agrees(field: Field, left: &Candidate, right: &Candidate) -> bool {
    if left.text == right.text {
        return true;
    }
    if field != Field::Name {
        return !left.words.is_empty() && left.words == right.words;
    }
    let is_shared = |word: &&String| right.words.contains(word);
    let shared = left.words.iter().filter(is_shared).count();
    let shortest = left.words.len().min(right.words.len());
    shared >= 2 || (shared == 1 && shortest == 1)
}

fn origin(fact: &Fact) -> Origin<'_> {
    match &fact.website {
        Some(website) => Origin::Website(website),
        None => Origin::Dataset(fact.source),
    }
}

fn language_of(name: &Candidate, facts: &[Fact]) -> Option<String> {
    let own = name.fact.fields.get(&Field::Language);
    let same_name = facts.iter().filter(|fact| {
        let other = fact.fields.get(&Field::Name);
        other.is_some_and(|other| other.trim() == name.text)
    });
    let stated = own.and_then(|own| language_code(own)).or_else(|| {
        let best = best_candidate(Field::Language, same_name)?;
        language_code(best.text)
    });
    stated.or_else(|| language_of_letters(name.text).map(str::to_owned))
}

fn language_of_letters(name: &str) -> Option<&'static str> {
    let mut languages = name.chars().filter_map(|letter| match letter {
        '\u{3040}'..='\u{30ff}' => Some("ja"),
        '\u{ac00}'..='\u{d7af}' => Some("ko"),
        '\u{5d0}'..='\u{5ea}' => Some("he"),
        '\u{e01}'..='\u{e5b}' => Some("th"),
        'ά'..='ώ' if letter != 'μ' => Some("el"),
        _ => None,
    });
    let first = languages.next()?;
    let is_word = languages.filter(|language| *language == first).count() >= 2;
    is_word.then_some(first)
}

fn drop_repeated_model(fields: &mut BTreeMap<Field, String>) {
    let lowercase = |field| fields.get(&field).map(|text| text.to_lowercase());
    if lowercase(Field::Name) == lowercase(Field::Model) {
        fields.remove(&Field::Model);
    }
}

fn move_size_out_of_model(fields: &mut BTreeMap<Field, String>) {
    if let Entry::Occupied(model) = fields.entry(Field::Model)
        && is_size(model.get())
    {
        let size = model.remove();
        fields.entry(Field::Size).or_insert(size);
    }
}

fn is_size(text: &str) -> bool {
    let text = text.to_lowercase().replace(',', ".");
    let numbers = ["cm", "mm"].iter().find_map(|unit| text.strip_suffix(unit));
    let has_unit = numbers.is_some();
    let sides: Vec<&str> = numbers.unwrap_or(&text).split(['x', '*']).collect();

    (has_unit || sides.len() > 1)
        && sides.iter().all(|side| side.trim().parse::<f64>().is_ok())
}

fn confidence(name: Option<Candidate>, facts: &[Fact]) -> Confidence {
    let Some(name) = name else {
        let is_registered = facts.iter().any(|fact| is_register(fact.source));
        return if is_registered {
            Confidence::Medium
        } else {
            Confidence::Low
        };
    };
    let is_marketplace_only = facts.iter().all(|fact| fact.source == Source::Nudger);
    if name.fact.gtin.is_store_internal() || is_marketplace_only {
        return Confidence::Low;
    }

    let names = candidates(Field::Name, facts.iter());
    let supporters = agreement(Field::Name, &name, &names);
    let origins = names.iter().map(|other| origin(other.fact));
    let origins = origins.collect::<HashSet<_>>().len();

    if origins >= 3 && supporters * 3 <= origins && !is_brand_confirmed(&name, facts) {
        return Confidence::Low;
    }
    if supporters >= 2 {
        return Confidence::High;
    }
    Confidence::Medium
}

fn is_register(source: Source) -> bool {
    quality(Field::Brand, source) == 1
}

fn is_brand_confirmed(name: &Candidate, facts: &[Fact]) -> bool {
    let brand = |fact: &Fact| fact.fields.get(&Field::Brand).map(|text| brand_key(text));
    let own = brand(name.fact);
    let mut others = facts
        .iter()
        .filter(|fact| origin(fact) != origin(name.fact));
    own.is_some() && others.any(|fact| brand(fact) == own)
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

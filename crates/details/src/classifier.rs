use std::sync::LazyLock;

use deunicode::deunicode;
use serde::Serialize;

pub const BUCKETS: usize = 1 << 17;
pub const DIMENSIONS: usize = 32;
pub const THRESHOLD: f32 = 0.95;
const FRAGMENT: usize = 5;

static CATEGORIES: LazyLock<Vec<Category>> = LazyLock::new(|| {
    include_str!("../model/categories.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, path)| Category { id, path })
        .collect()
});

static PARENTS: LazyLock<Vec<Option<usize>>> = LazyLock::new(|| {
    let find = |(position, category): (usize, &Category)| {
        let earlier = &CATEGORIES[..position];
        earlier.iter().rposition(|other| category.is_in(other.id))
    };
    CATEGORIES.iter().enumerate().map(find).collect()
});

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Category {
    pub id: &'static str,
    pub path: &'static str,
}

impl Category {
    pub fn is_in(&self, ancestor: &str) -> bool {
        is_in(self.id, ancestor)
    }
}

pub fn is_in(id: &str, ancestor: &str) -> bool {
    id.strip_prefix(ancestor)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

pub fn categories() -> &'static [Category] {
    &CATEGORIES
}

pub struct Model<'a> {
    features: &'a [u8],
    scale: f32,
    categories: Vec<f32>,
}

impl<'a> Model<'a> {
    pub fn read(bytes: &'a [u8]) -> Self {
        let (features, numbers) = bytes.split_at(BUCKETS * DIMENSIONS);
        let (numbers, _) = numbers.as_chunks();
        let mut numbers = numbers.iter().map(|bytes| f32::from_le_bytes(*bytes));

        Self {
            features,
            scale: numbers.next().unwrap_or_default(),
            categories: numbers.collect(),
        }
    }

    pub fn classify(
        &self,
        name: &str,
        brand: Option<&str>,
        threshold: f32,
    ) -> Option<Category> {
        let features = features(name, brand);
        let mut certainties = softmax(&self.meaning(&features), &self.categories);

        for position in (0..certainties.len()).rev() {
            if let Some(parent) = PARENTS[position] {
                certainties[parent] += certainties[position];
            }
        }
        let deepest = certainties
            .iter()
            .rposition(|certainty| *certainty >= threshold)?;
        Some(CATEGORIES[deepest])
    }

    fn meaning(&self, features: &[usize]) -> [f32; DIMENSIONS] {
        let mut meaning = [0.0; DIMENSIONS];

        for feature in features {
            let numbers = &self.features[feature * DIMENSIONS..][..DIMENSIONS];
            for (sum, number) in meaning.iter_mut().zip(numbers) {
                *sum += f32::from(number.cast_signed());
            }
        }
        let scale = self.scale / (features.len().max(1) as f32).sqrt();
        meaning.map(|number| number * scale)
    }
}

pub fn softmax(meaning: &[f32], categories: &[f32]) -> Vec<f32> {
    let scores: Vec<f32> = categories
        .as_chunks::<DIMENSIONS>()
        .0
        .iter()
        .map(|category| dot(category, meaning))
        .collect();
    let largest = scores.iter().copied().fold(f32::MIN, f32::max);
    let powers: Vec<f32> = scores.iter().map(|score| (score - largest).exp()).collect();
    let sum: f32 = powers.iter().sum();
    powers.iter().map(|power| power / sum).collect()
}

fn dot(one: &[f32], other: &[f32]) -> f32 {
    one.iter().zip(other).map(|(one, other)| one * other).sum()
}

pub fn words(text: &str) -> Vec<String> {
    deunicode(text)
        .to_lowercase()
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| {
            word.len() > 1 && word.contains(|letter: char| letter.is_ascii_alphabetic())
        })
        .map(|word| word.replace(|letter: char| letter.is_ascii_digit(), "0"))
        .collect()
}

pub fn features(name: &str, brand: Option<&str>) -> Vec<usize> {
    let words = words(name);
    let brand = brand.map(|brand| bucket("brand", &self::words(brand).join(" ")));
    let first = words.first().map(|word| bucket("first", word));
    let pairs = words.windows(2).map(|pair| bucket("pair", &pair.join(" ")));

    let single = words.iter().flat_map(|word| {
        let marked = format!("<{word}>");
        let fragments: Vec<usize> = marked
            .as_bytes()
            .windows(FRAGMENT)
            .map(|fragment| hash(b"part", fragment))
            .collect();
        fragments.into_iter().chain([bucket("word", word)])
    });
    single.chain(pairs).chain(first).chain(brand).collect()
}

fn bucket(kind: &str, text: &str) -> usize {
    hash(kind.as_bytes(), text.as_bytes())
}

fn hash(kind: &[u8], text: &[u8]) -> usize {
    let hash = kind
        .iter()
        .chain(text)
        .fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    (hash ^ (hash >> 32)) as usize % BUCKETS
}

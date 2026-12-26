use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result};
use details::{
    BUCKETS, DIMENSIONS, Model, THRESHOLD, categories, features, is_in, softmax, words,
};
use products::{Fact, Field, Source, read_shard};

const TERMS: &str = include_str!("../model/terms.tsv");
const JUDGED: &str = include_str!("../model/judged.tsv");
const THRESHOLDS: [f32; 6] = [0.7, 0.8, 0.85, 0.9, 0.93, 0.95];
const PASSES: usize = 6;
const LEARNING_RATE: f32 = 0.2;
const KEPT_FEATURES: f32 = 0.5;
const LARGEST_GROUP: usize = 200;
const LARGEST_CATEGORY: usize = 8_000;
const LONGEST_TERM: usize = 5;
const MOTORCYCLE_BRANDS: [&str; 41] = [
    "acerbis",
    "agv",
    "airoh",
    "all one",
    "alpinestars",
    "answer",
    "arai",
    "bell",
    "bering",
    "blh",
    "dainese",
    "dmp",
    "dxr",
    "five",
    "fly",
    "forma",
    "fox",
    "furygan",
    "gaerne",
    "harisson",
    "helstons",
    "hevik",
    "hjc",
    "hjc rpha",
    "ixon",
    "kenny",
    "ls2",
    "nolan",
    "racer",
    "revit",
    "rst",
    "scorpion",
    "segura",
    "shark",
    "shoei",
    "shot",
    "sidi",
    "stormer",
    "tcx",
    "thor",
    "v quattro",
];
const MOTORCYCLE_CLOTHES: [&str; 14] = [
    "blouson",
    "botte",
    "casque",
    "combinaison",
    "dorsale",
    "ecran",
    "gant",
    "genouillere",
    "jean",
    "maillot",
    "masque",
    "pantalon",
    "veste",
    "basket",
];

struct Example {
    features: Vec<usize>,
    category: usize,
}

#[derive(Clone)]
struct Labelled {
    name: String,
    brand: Option<String>,
    expected: Vec<String>,
}

struct Labels {
    terms: BTreeMap<String, usize>,
    taxonomy: BTreeMap<String, String>,
}

fn main() -> Result<()> {
    let arguments: Vec<PathBuf> = env::args().skip(1).map(PathBuf::from).collect();
    let [facts, taxonomy, output] = &arguments[..] else {
        anyhow::bail!("train <facts> <taxonomy> <model>");
    };
    let labels = Labels::read(taxonomy)?;
    let (mut training, held_out) = read_facts(facts, &labels)?;

    for (name, id) in &labels.taxonomy {
        training.extend(nearest(id).map(|category| example(name, None, category)));
    }
    for (name, category) in &labels.terms {
        training.extend((0..10).map(|_| example(name, None, *category)));
    }
    println!("training: {}, held out: {}", training.len(), held_out.len());

    let bytes = train(training);
    fs::write(output, &bytes)?;
    let model = Model::read(&bytes);

    evaluate("held-out websites and brands", &model, &held_out);
    evaluate("names judged by hand", &model, &read_judged());

    Ok(())
}

impl Labels {
    fn read(taxonomy: &Path) -> Result<Self> {
        let mut terms = BTreeMap::new();

        for (id, texts) in TERMS.lines().filter_map(|line| line.split_once('\t')) {
            let category = nearest(id).context("unknown category")?;
            terms.extend(texts.split(", ").map(|text| (normalize(text), category)));
        }
        let mut names: BTreeMap<String, String> = BTreeMap::new();

        for file in fs::read_dir(taxonomy)? {
            for line in fs::read_to_string(file?.path())?.lines() {
                let Some((id, path)) = line.split_once(" : ") else {
                    continue;
                };
                let id = id.trim().rsplit('/').next().unwrap_or_default();
                let name = normalize(path.rsplit(" > ").next().unwrap_or_default());
                let common = names.get(&name).map_or(id, |known| common(known, id));
                let common = common.to_owned();
                names.insert(name, common);
            }
        }
        names.retain(|name, id| !name.is_empty() && !id.is_empty());
        Ok(Self {
            terms,
            taxonomy: names,
        })
    }

    fn find(&self, text: &str) -> Option<usize> {
        let text = normalize(text);
        self.terms
            .get(&text)
            .copied()
            .or_else(|| nearest(self.taxonomy.get(&text)?))
    }

    fn of_category(&self, fact: &Fact) -> Option<usize> {
        let path = fact.fields.get(&Field::Category)?;

        if fact.source == Source::OpenFacts {
            let words: Vec<&str> = path.split(' ').collect();
            return (0..words.len())
                .find_map(|start| self.find(&words[start..].join(" ")));
        }
        path.rsplit(['>', '/', '|', '»', ';'])
            .find_map(|part| self.find(part))
    }

    fn of_name(&self, name: &str, brand: Option<&str>) -> Option<usize> {
        let brand = normalize(brand.unwrap_or_default());
        let name = normalize(name);
        let name = name.strip_prefix(&brand).unwrap_or(&name).trim();
        let name = name.strip_prefix("lot de ").unwrap_or(name);
        let words: Vec<&str> = name.split(' ').collect();

        if MOTORCYCLE_BRANDS
            .iter()
            .any(|known| normalize(known) == brand)
            && MOTORCYCLE_CLOTHES.contains(&words[0])
        {
            return nearest("vp-1-6-1");
        }
        (1..=words.len().min(LONGEST_TERM))
            .rev()
            .find_map(|end| self.terms.get(&words[..end].join(" ")).copied())
    }
}

fn of_source(source: Source) -> Option<usize> {
    let id = match source {
        Source::Discogs | Source::Musicbrainz => "me-3",
        Source::Medicines => "hb-1",
        Source::SupplementLabels => "hb-1-9",
        _ => return None,
    };
    nearest(id)
}

fn normalize(text: &str) -> String {
    let words = words(text);
    let singular = words.iter().map(|word| match word.strip_suffix('s') {
        Some(singular) if word.len() > 3 => singular,
        _ => word,
    });
    singular.collect::<Vec<_>>().join(" ")
}

fn common<'a>(one: &'a str, other: &str) -> &'a str {
    let same = one
        .split('-')
        .zip(other.split('-'))
        .take_while(|(part, other)| part == other);
    let length: usize = same.map(|(part, _)| part.len() + 1).sum();
    &one[..length.saturating_sub(1)]
}

fn nearest(id: &str) -> Option<usize> {
    categories()
        .iter()
        .enumerate()
        .filter(|(_, category)| is_in(id, category.id))
        .map(|(position, _)| position)
        .next_back()
}

fn read_facts(
    directory: &Path,
    labels: &Labels,
) -> Result<(Vec<Example>, Vec<Labelled>)> {
    let mut training = Vec::new();
    let mut held_out = Vec::new();
    let mut known: HashSet<u64> = read_judged()
        .iter()
        .map(|product| number((product.name.as_str(), product.brand.as_deref())))
        .collect();
    let mut groups: HashMap<(String, usize), usize> = HashMap::new();
    let mut sizes: HashMap<(Source, usize), usize> = HashMap::new();

    for path in files(directory)? {
        for fact in read_shard(&path)?.map_while(Result::ok) {
            let Some(name) = fact.fields.get(&Field::Name) else {
                continue;
            };
            let brand = fact.fields.get(&Field::Brand).map(String::as_str);
            let by_source = of_source(fact.source).or_else(|| labels.of_category(&fact));
            let Some(category) = by_source.or_else(|| labels.of_name(name, brand)) else {
                continue;
            };
            let group = fact.website.as_deref().or(brand).unwrap_or(name);
            let count = groups.entry((group.to_owned(), category)).or_default();
            *count += 1;

            if *count > LARGEST_GROUP || !known.insert(number((name.as_str(), brand))) {
                continue;
            }
            let is_held_out = number(group) % 5 == 0;

            if is_held_out && by_source.is_some() {
                held_out.push(Labelled {
                    name: name.clone(),
                    brand: brand.map(str::to_owned),
                    expected: vec![categories()[category].id.to_owned()],
                });
            }
            let size = sizes.entry((fact.source, category)).or_default();
            *size += 1;

            if !is_held_out && *size <= LARGEST_CATEGORY {
                training.push(example(name, brand, category));
            }
        }
    }
    Ok((training, held_out))
}

fn files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();

    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        match path.is_dir() {
            true => found.extend(files(&path)?),
            false => found.push(path),
        }
    }
    found.sort();
    Ok(found)
}

fn number(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn example(name: &str, brand: Option<&str>, category: usize) -> Example {
    Example {
        features: features(name, brand),
        category,
    }
}

fn train(mut examples: Vec<Example>) -> Vec<u8> {
    let mut random = fastrand::Rng::with_seed(1);
    let mut inputs = vec![0.0; BUCKETS * DIMENSIONS];
    let mut outputs: Vec<f32> = (0..categories().len() * DIMENSIONS)
        .map(|_| random.f32() - 0.5)
        .collect();
    let steps = (PASSES * examples.len()) as f32;
    let mut step = 0.0;

    for _ in 0..PASSES {
        random.shuffle(&mut examples);

        for example in examples
            .iter()
            .filter(|example| !example.features.is_empty())
        {
            step += 1.0;
            let rate = LEARNING_RATE * (1.0 - step / steps);
            let kept: Vec<usize> = (example.features.iter().copied())
                .filter(|_| random.f32() < KEPT_FEATURES)
                .collect();
            learn(&kept, example.category, &mut inputs, &mut outputs, rate);
        }
    }
    quantize(&inputs, &outputs)
}

fn learn(
    features: &[usize],
    category: usize,
    inputs: &mut [f32],
    outputs: &mut [f32],
    rate: f32,
) {
    let scale = (features.len().max(1) as f32).sqrt().recip();
    let mut meaning = [0.0; DIMENSIONS];

    for feature in features {
        add(&mut meaning, &inputs[feature * DIMENSIONS..], scale);
    }
    let mut change = [0.0; DIMENSIONS];
    let certainties = softmax(&meaning, outputs);

    for (position, certainty) in certainties.iter().enumerate() {
        let expected = f32::from(u8::from(position == category));
        let error = rate * (expected - certainty);
        let output = &mut outputs[position * DIMENSIONS..][..DIMENSIONS];
        add(&mut change, output, error);
        add(output, &meaning, error);
    }
    for feature in features {
        add(
            &mut inputs[feature * DIMENSIONS..][..DIMENSIONS],
            &change,
            scale,
        );
    }
}

fn add(target: &mut [f32], source: &[f32], factor: f32) {
    for (target, source) in target.iter_mut().zip(source) {
        *target += source * factor;
    }
}

fn quantize(inputs: &[f32], outputs: &[f32]) -> Vec<u8> {
    let largest = inputs
        .iter()
        .fold(0.0, |largest: f32, number| largest.max(number.abs()));
    let scale = largest / f32::from(i8::MAX);
    let numbers = inputs
        .iter()
        .map(|number| ((number / scale).round() as i8).cast_unsigned());
    let rest = [scale].into_iter().chain(outputs.iter().copied());
    numbers.chain(rest.flat_map(f32::to_le_bytes)).collect()
}

fn read_judged() -> Vec<Labelled> {
    let read = |line: &str| {
        let mut columns = line.split('\t');
        Some(Labelled {
            expected: columns.next()?.split('|').map(str::to_owned).collect(),
            brand: columns
                .next()
                .filter(|brand| !brand.is_empty())
                .map(str::to_owned),
            name: columns.next()?.to_owned(),
        })
    };
    JUDGED.lines().filter_map(read).collect()
}

fn evaluate(title: &str, model: &Model, products: &[Labelled]) {
    println!("\n{title}: {} products", products.len());

    for threshold in THRESHOLDS {
        let (answered, right) = count(model, products, threshold);
        print_quality(&threshold.to_string(), products.len(), answered, right);
    }
    let mut groups: BTreeMap<&str, Vec<Labelled>> = BTreeMap::new();

    for product in products {
        let top = nearest(&product.expected[0]).map_or("none", |position| {
            let path = categories()[position].path;
            path.split(" > ").next().unwrap_or_default()
        });
        groups.entry(top).or_default().push(product.clone());
    }
    println!("by category with certainty {THRESHOLD}");

    for (top, products) in groups {
        let (answered, right) = count(model, &products, THRESHOLD);
        print_quality(top, products.len(), answered, right);
    }
}

fn count(model: &Model, products: &[Labelled], threshold: f32) -> (usize, usize) {
    let answers = products.iter().filter_map(|product| {
        let brand = product.brand.as_deref();
        let answer = model.classify(&product.name, brand, threshold)?;
        let mut expected = product.expected.iter();
        Some(expected.any(|expected| is_in(expected, answer.id)))
    });
    answers.fold((0, 0), |(answered, right), is_right| {
        (answered + 1, right + usize::from(is_right))
    })
}

fn print_quality(title: &str, all: usize, answered: usize, right: usize) {
    let precision = 100.0 * right as f64 / answered.max(1) as f64;
    let coverage = 100.0 * answered as f64 / all.max(1) as f64;
    println!("{title:30} {all:7} precision {precision:5.1} coverage {coverage:5.1}");
}

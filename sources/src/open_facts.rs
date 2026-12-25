use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};

use anyhow::{Result, ensure};
use chrono::DateTime;
use flate2::bufread::MultiGzDecoder;
use products::{Fact, Field, Gtin, Source};
use serde::Deserialize;
use serde_json::Value;
use ureq::Agent;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent};
use crate::facts::Facts;
use crate::nutrients::{self, GRAMS, MICROGRAMS, MILLIGRAMS};
use crate::taxonomy::{Taxonomy, hyphenate, plain_name};

const PROJECTS: [&str; 4] = ["food", "beauty", "products", "petfood"];
const ENGLISH: &str = "en";
const UNKNOWN: &str = "en:unknown";
const LARGEST_UNREADABLE_SHARE: f64 = 0.001;
const MAIN_NUTRIENTS: [(Field, &str); 8] = [
    (Field::EnergyKcal, "energy-kcal"),
    (Field::Fat, "fat"),
    (Field::SaturatedFat, "saturated-fat"),
    (Field::Carbohydrates, "carbohydrates"),
    (Field::Sugars, "sugars"),
    (Field::Fiber, "fiber"),
    (Field::Proteins, "proteins"),
    (Field::Salt, "salt"),
];
const NUTRIENTS: [(&str, &str, f64); 36] = [
    ("trans_fat_grams", "trans-fat", GRAMS),
    ("monounsaturated_fat_grams", "monounsaturated-fat", GRAMS),
    ("polyunsaturated_fat_grams", "polyunsaturated-fat", GRAMS),
    ("omega_3_fat_grams", "omega-3-fat", GRAMS),
    ("added_sugars_grams", "added-sugars", GRAMS),
    ("starch_grams", "starch", GRAMS),
    ("polyols_grams", "polyols", GRAMS),
    ("alcohol_percent_by_volume", "alcohol", GRAMS),
    ("cholesterol_milligrams", "cholesterol", MILLIGRAMS),
    ("choline_milligrams", "choline", MILLIGRAMS),
    ("caffeine_milligrams", "caffeine", MILLIGRAMS),
    ("vitamin_a_micrograms", "vitamin-a", MICROGRAMS),
    ("vitamin_b1_milligrams", "vitamin-b1", MILLIGRAMS),
    ("vitamin_b2_milligrams", "vitamin-b2", MILLIGRAMS),
    ("vitamin_b3_milligrams", "vitamin-pp", MILLIGRAMS),
    ("vitamin_b5_milligrams", "pantothenic-acid", MILLIGRAMS),
    ("vitamin_b6_milligrams", "vitamin-b6", MILLIGRAMS),
    ("vitamin_b7_micrograms", "biotin", MICROGRAMS),
    ("vitamin_b9_micrograms", "vitamin-b9", MICROGRAMS),
    ("vitamin_b9_micrograms", "folates", MICROGRAMS),
    ("vitamin_b12_micrograms", "vitamin-b12", MICROGRAMS),
    ("vitamin_c_milligrams", "vitamin-c", MILLIGRAMS),
    ("vitamin_d_micrograms", "vitamin-d", MICROGRAMS),
    ("vitamin_e_milligrams", "vitamin-e", MILLIGRAMS),
    ("vitamin_k_micrograms", "vitamin-k", MICROGRAMS),
    ("calcium_milligrams", "calcium", MILLIGRAMS),
    ("chloride_milligrams", "chloride", MILLIGRAMS),
    ("copper_milligrams", "copper", MILLIGRAMS),
    ("iodine_micrograms", "iodine", MICROGRAMS),
    ("iron_milligrams", "iron", MILLIGRAMS),
    ("magnesium_milligrams", "magnesium", MILLIGRAMS),
    ("manganese_milligrams", "manganese", MILLIGRAMS),
    ("phosphorus_milligrams", "phosphorus", MILLIGRAMS),
    ("potassium_milligrams", "potassium", MILLIGRAMS),
    ("selenium_micrograms", "selenium", MICROGRAMS),
    ("zinc_milligrams", "zinc", MILLIGRAMS),
];
const ANALYSES: [(&str, &str); 9] = [
    ("en:palm-oil-free", "palm_oil=no"),
    ("en:palm-oil", "palm_oil=yes"),
    ("en:may-contain-palm-oil", "palm_oil=maybe"),
    ("en:vegan", "vegan=yes"),
    ("en:non-vegan", "vegan=no"),
    ("en:maybe-vegan", "vegan=maybe"),
    ("en:vegetarian", "vegetarian=yes"),
    ("en:non-vegetarian", "vegetarian=no"),
    ("en:maybe-vegetarian", "vegetarian=maybe"),
];
const SHORTEST_PACKAGING_WORD: usize = 3;
const EUROPEAN_MARKS: [&str; 7] = ["-EC", "-CE", "-EG", "-UE", "-EK", "-EU", "-WE"];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Entry {
    code: String,
    last_modified_t: Option<i64>,
    created_t: Option<i64>,
    lang: Option<String>,
    product_name: Option<String>,
    generic_name: Option<String>,
    brands: Option<String>,
    brand_owner: Option<String>,
    quantity: Option<String>,
    serving_size: Option<String>,
    manufacturing_places: Option<String>,
    manufacturing_places_tags: Option<Vec<String>>,
    ingredients_text: Option<String>,
    nutriscore_grade: Option<String>,
    nutriscore_score: Option<i32>,
    nova_group: Option<u8>,
    environmental_score_grade: Option<String>,
    ecoscore_grade: Option<String>,
    categories_tags: Option<Vec<String>>,
    origins_tags: Option<Vec<String>>,
    labels_tags: Option<Vec<String>>,
    allergens_tags: Option<Vec<String>>,
    traces_tags: Option<Vec<String>>,
    countries_tags: Option<Vec<String>>,
    emb_codes_tags: Option<Vec<String>>,
    additives_tags: Option<Vec<String>>,
    ingredients_analysis_tags: Option<Vec<String>>,
    periods_after_opening_tags: Option<Vec<String>>,
    packaging_tags: Option<Vec<String>>,
    packagings: Option<Vec<Packaging>>,
    images: Value,
    nutrition: Option<Nutrition>,
    nutriments: BTreeMap<String, Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Packaging {
    shape: Option<String>,
    material: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Nutrition {
    aggregated_set: Option<NutrientSet>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct NutrientSet {
    preparation: Option<String>,
    nutrients: BTreeMap<String, Nutrient>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Nutrient {
    source: Option<String>,
    value: Option<f64>,
}

#[derive(Default)]
struct Taxonomies {
    labels: Taxonomy,
    categories: Taxonomy,
    allergens: Taxonomy,
    countries: Taxonomy,
    origins: Taxonomy,
    shapes: Taxonomy,
    materials: Taxonomy,
}

impl Taxonomies {
    fn download(agent: &Agent) -> Result<Self> {
        let taxonomy = |name| Taxonomy::download(agent, name);
        Ok(Self {
            labels: taxonomy("labels")?.with_known_labels(),
            categories: taxonomy("categories")?,
            allergens: taxonomy("allergens")?,
            countries: taxonomy("countries")?,
            origins: taxonomy("origins")?,
            shapes: taxonomy("packaging_shapes")?,
            materials: taxonomy("packaging_materials")?,
        })
    }
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let taxonomies = Taxonomies::download(&agent)?;

    for project in PROJECTS {
        let address = format!(
            "https://static.open{project}facts.org/data/\
             open{project}facts-products.jsonl.gz"
        );
        let download = BufReader::new(Download::open(&agent, &address)?);
        let lines = MultiGzDecoder::new(download);
        let rows = read_lines(lines, project, &taxonomies, facts)?;
        println!("rows of {project}: {rows}");
    }
    Ok(())
}

fn read_lines(
    lines: impl Read,
    project: &str,
    taxonomies: &Taxonomies,
    facts: &mut Facts,
) -> Result<u64> {
    let mut reader = BufReader::with_capacity(1 << 20, lines);
    let mut line = Vec::new();
    let mut rows = 0_u32;
    let mut unreadable = 0_u32;

    while reader.read_until(b'\n', &mut line)? > 0 {
        rows += 1;
        match serde_json::from_slice::<Entry>(&line) {
            Ok(mut entry) => {
                if entry.product_name.as_ref().is_none_or(String::is_empty)
                    && let Some((language, name)) = name_in_any_language(&line)
                {
                    entry.lang = Some(language);
                    entry.product_name = Some(name);
                }
                facts.save(read_entry(&entry, project, taxonomies))?;
            }
            Err(_) => unreadable += 1,
        }
        line.clear();
    }
    let share = f64::from(unreadable) / f64::from(rows);
    ensure!(
        share <= LARGEST_UNREADABLE_SHARE,
        "unreadable: {unreadable}"
    );
    println!("unreadable lines: {unreadable}");
    Ok(rows.into())
}

fn name_in_any_language(line: &[u8]) -> Option<(String, String)> {
    let entry: BTreeMap<String, Value> = serde_json::from_slice(line).ok()?;
    let mut names = entry.into_iter().filter_map(|(key, name)| {
        let language = key.strip_prefix("product_name_")?;
        let name = name.as_str().filter(|name| !name.is_empty())?;
        (language.len() == 2).then(|| (language.to_owned(), name.to_owned()))
    });
    let first = names.next()?;
    let english = names.find(|(language, _)| language == ENGLISH);
    Some(english.unwrap_or(first))
}

fn read_entry(
    entry: &Entry,
    project: &str,
    taxonomies: &Taxonomies,
) -> Result<Fact, Skipped> {
    let gtin = clean::product(&entry.code)
        .or_else(|skipped| Gtin::from_upc_e(&entry.code).ok_or(skipped))?;
    let known =
        |tags, taxonomy: &Taxonomy| join(tags, |tag| Some(taxonomy.find(tag)?.into()));
    let allergens = |tags| join(tags, |tag| allergen(tag, &taxonomies.allergens));
    let green_score = entry.environmental_score_grade.as_ref();
    let points = entry.nutriscore_score.map(|points| points.to_string());
    let group = entry.nova_group.map(|group| group.to_string());

    let mut values = vec![
        (
            Field::Name,
            first_text([&entry.product_name, &entry.generic_name]),
        ),
        (Field::Language, text(&entry.lang)),
        (Field::FirstMonth, month(entry.created_t)),
        (Field::GenericName, generic_name(entry)),
        (Field::Brand, first_brand(&text(&entry.brands))),
        (Field::Manufacturer, text(&entry.brand_owner)),
        (Field::Category, category(entry, &taxonomies.categories)),
        (
            Field::CategoryId,
            category_id(entry, &taxonomies.categories),
        ),
        (Field::Quantity, text(&entry.quantity)),
        (Field::Origin, origin(entry, taxonomies)),
        (Field::Image, image(entry, project).unwrap_or_default()),
        (Field::Ingredients, text(&entry.ingredients_text)),
        (Field::Allergens, allergens(&entry.allergens_tags)),
        (Field::Traces, allergens(&entry.traces_tags)),
        (Field::Labels, known(&entry.labels_tags, &taxonomies.labels)),
        (Field::Countries, countries(entry, &taxonomies.countries)),
        (
            Field::ProducerCodes,
            join(&entry.emb_codes_tags, producer_code),
        ),
        (
            Field::ServingSize,
            nutrients::serving_size(&text(&entry.serving_size)),
        ),
        (Field::NutriScore, text(&entry.nutriscore_grade)),
        (Field::NutriScorePoints, points.unwrap_or_default()),
        (Field::NovaGroup, group.unwrap_or_default()),
        (
            Field::GreenScore,
            text(
                green_score
                    .map_or(&entry.ecoscore_grade, |_| &entry.environmental_score_grade),
            ),
        ),
        (Field::Additives, additives(&entry.additives_tags)),
        (
            Field::IngredientAnalysis,
            analysis(&entry.ingredients_analysis_tags),
        ),
        (Field::MonthsAfterOpening, months_after_opening(entry)),
        (
            Field::PackagingShapes,
            packaging(entry, &taxonomies.shapes, |part| part.shape.as_deref()),
        ),
        (
            Field::PackagingMaterials,
            packaging(entry, &taxonomies.materials, |part| {
                part.material.as_deref()
            }),
        ),
    ];
    let amounts = stated_nutrients(entry);
    values.extend(MAIN_NUTRIENTS.map(|(field, name)| {
        let amount = amounts.get(name).map(f64::to_string);
        (field, amount.unwrap_or_default())
    }));
    let others = NUTRIENTS
        .iter()
        .filter_map(|(name, key, factor)| Some((*name, amounts.get(*key)? * factor)));
    values.push((Field::Nutrients, nutrients::list(others)));

    clean::fact(
        gtin,
        Source::OpenFacts,
        &month(entry.last_modified_t),
        values,
    )
}

fn text(text: &Option<String>) -> String {
    text.clone().unwrap_or_default()
}

fn first_text<const COUNT: usize>(texts: [&Option<String>; COUNT]) -> String {
    let mut texts = texts.into_iter().flatten();
    let first = texts.find(|text| !text.is_empty());
    first.cloned().unwrap_or_default()
}

fn month(seconds: Option<i64>) -> String {
    let time = seconds.and_then(|seconds| DateTime::from_timestamp(seconds, 0));
    time.map_or(String::new(), |time| {
        let date = time.date_naive().to_string();
        date.get(..7).unwrap_or_default().into()
    })
}

fn stated_nutrients(entry: &Entry) -> BTreeMap<&str, f64> {
    let set = entry.nutrition.as_ref();
    let Some(set) = set.and_then(|nutrition| nutrition.aggregated_set.as_ref()) else {
        return nutrients_of_old_versions(entry);
    };
    if set.preparation.as_deref() == Some("prepared") {
        return BTreeMap::new();
    }

    let nutrients = set.nutrients.iter().filter_map(|(name, nutrient)| {
        let is_estimate = nutrient.source.as_deref() == Some("estimate");
        Some((name.as_str(), nutrient.value.filter(|_| !is_estimate)?))
    });
    nutrients.collect()
}

fn nutrients_of_old_versions(entry: &Entry) -> BTreeMap<&str, f64> {
    let nutrients = entry.nutriments.iter().filter_map(|(key, value)| {
        let amount = value.as_f64().or_else(|| value.as_str()?.parse().ok())?;
        Some((key.strip_suffix("_100g")?, amount))
    });
    nutrients.collect()
}

fn generic_name(entry: &Entry) -> String {
    let is_new = entry.generic_name != entry.product_name;
    text(&entry.generic_name.clone().filter(|_| is_new))
}

fn categories(entry: &Entry) -> impl Iterator<Item = &String> + Clone {
    let tags = entry.categories_tags.iter().flatten().rev();
    tags.filter(|tag| !tag.contains("products-sold-in-the"))
}

fn category(entry: &Entry, taxonomy: &Taxonomy) -> String {
    let tags = categories(entry);
    let known = tags.clone().find_map(|tag| taxonomy.name(tag));
    let last = tags.clone().next().map(|tag| plain_name(tag));
    let name = known.map(str::to_owned).or(last);
    name.filter(|name| !is_project_name(name))
        .unwrap_or_default()
}

fn category_id(entry: &Entry, taxonomy: &Taxonomy) -> String {
    let mut known = categories(entry).filter_map(|tag| taxonomy.find(tag));
    known.next().unwrap_or_default().to_owned()
}

fn origin(entry: &Entry, taxonomies: &Taxonomies) -> String {
    let name = |tag: &String| {
        let origin = taxonomies.origins.name(tag);
        let name = origin.or_else(|| taxonomies.countries.name(tag));
        name.map_or_else(|| plain_name(tag), str::to_owned)
    };
    let names = |tags: &Option<Vec<String>>| {
        let names: Vec<String> = tags.iter().flatten().map(name).collect();
        names.join(", ")
    };
    let places = remove_languages(&text(&entry.manufacturing_places));

    [names(&entry.origins_tags), places]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| names(&entry.manufacturing_places_tags))
}

fn countries(entry: &Entry, taxonomy: &Taxonomy) -> String {
    join(&entry.countries_tags, |tag| {
        let code = taxonomy.find(tag)?.to_uppercase();
        let code = if code == "UK" { "GB".into() } else { code };
        (code.len() == 2).then_some(code)
    })
}

fn analysis(tags: &Option<Vec<String>>) -> String {
    join(tags, |tag| {
        let analysis = ANALYSES.iter().find(|(name, _)| *name == tag)?;
        Some(analysis.1.into())
    })
}

fn months_after_opening(entry: &Entry) -> String {
    let period = entry.periods_after_opening_tags.iter().flatten().next();
    let months = period.and_then(|period| {
        let period = period.strip_prefix("en:")?;
        period.strip_suffix("-months")
    });
    months.unwrap_or_default().to_owned()
}

fn image(entry: &Entry, project: &str) -> Option<String> {
    let selected = &entry.images["selected"]["front"];
    let language = entry.lang.as_deref()?;
    let (name, image) = match selected.as_object().filter(|images| !images.is_empty()) {
        Some(images) => {
            let own = images.get_key_value(language).or(images.iter().next());
            own.map(|(language, image)| (format!("front_{language}"), image))?
        }
        None => [format!("front_{language}"), "front".to_owned()]
            .into_iter()
            .find_map(|name| Some((name.clone(), entry.images.get(&name)?)))?,
    };
    let revision = &image["rev"];
    let revision = revision
        .as_str()
        .map_or(revision.to_string(), str::to_owned);
    Some(format!("{project}/{name}.{revision}"))
}

fn join(tags: &Option<Vec<String>>, simplify: impl Fn(&str) -> Option<String>) -> String {
    let mut items: Vec<String> = Vec::new();

    for item in tags.iter().flatten().filter_map(|tag| simplify(tag)) {
        if !items.contains(&item) {
            items.push(item);
        }
    }
    items.join(" ")
}

fn packaging(
    entry: &Entry,
    taxonomy: &Taxonomy,
    part: impl Fn(&Packaging) -> Option<&str>,
) -> String {
    let parts = entry.packagings.iter().flatten().filter_map(part);
    let tags = entry.packaging_tags.iter().flatten().map(String::as_str);
    let words = parts.chain(tags).flat_map(|tag| match taxonomy.find(tag) {
        Some(identifier) => vec![identifier.to_owned()],
        None => remove_language(tag)
            .split(['-', ' '])
            .map(str::to_owned)
            .collect(),
    });
    join(&Some(words.collect()), |word| {
        let is_word = word.chars().count() >= SHORTEST_PACKAGING_WORD;
        let identifier = taxonomy.find(word).filter(|_| is_word)?;
        (identifier != UNKNOWN).then(|| identifier.into())
    })
}

fn allergen(tag: &str, taxonomy: &Taxonomy) -> Option<String> {
    let tag = taxonomy.find(tag).map_or(hyphenate(tag), str::to_owned);
    let name = remove_language(&tag);
    let is_word = name.len() > 1
        && name != "none"
        && tag != UNKNOWN
        && name.starts_with(char::is_alphabetic)
        && name
            .chars()
            .all(|letter| letter.is_alphanumeric() || letter == '-');

    is_word.then(|| match name == tag {
        true => format!("en:{tag}"),
        false => tag.clone(),
    })
}

fn additives(tags: &Option<Vec<String>>) -> String {
    join(tags, |tag| {
        let number = tag.strip_prefix("en:e")?;
        let is_group = tags.iter().flatten().any(|other| {
            let variant = other.strip_prefix(tag).unwrap_or_default();
            variant.starts_with(|letter: char| letter.is_ascii_lowercase())
        });
        (!is_group).then(|| format!("E{number}"))
    })
}

pub fn producer_code(tag: &str) -> Option<String> {
    let code = tag.to_uppercase();
    let has_digits = code.contains(|letter: char| letter.is_ascii_digit());
    if !has_digits || code.contains(' ') {
        return None;
    }
    if code.starts_with("EMB-") {
        return Some(code);
    }

    let mut marks = EUROPEAN_MARKS.iter();
    let number = marks.find_map(|mark| code.strip_suffix(mark))?;
    Some(format!("{number}-EC"))
}

fn first_brand(text: &str) -> String {
    let brand = text.split(',').find(|brand| !brand.trim().is_empty());
    remove_language(brand.unwrap_or_default()).to_owned()
}

fn is_project_name(category: &str) -> bool {
    let category = category.to_lowercase().replace('-', " ");
    category.starts_with("open ") && category.ends_with(" facts")
}

fn remove_languages(list: &str) -> String {
    let items: Vec<&str> = list.split(',').map(remove_language).collect();
    items.join(", ")
}

fn remove_language(item: &str) -> &str {
    let item = item.trim();

    match item.split_once(':') {
        Some((language, text)) if language.len() == 2 => text,
        _ => item,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAXONOMY: &str = r#"{
        "en:organic":{"name":{"en":"Organic","de":"Bio"}},
        "en:milk":{"name":{"en":"Milk","fr":"Lait"}},
        "en:teas":{"name":{"en":"Teas"}},
        "en:glass":{"name":{"en":"Glass","fr":"Verre"}},
        "en:south-africa":{"name":{"en":"South Africa"},"country_code_2":{"en":"ZA"}},
        "en:united-kingdom":{"name":{},"country_code_2":{"en":"UK"}},
        "en:unknown":{"name":{"en":"Unknown"}}}"#;

    const SHAPES: &str = r#"{"en:jar":{"name":{"en":"Jar"}}}"#;

    fn read(line: &str) -> Fact {
        let taxonomy = || Taxonomy::parse(TAXONOMY.as_bytes()).unwrap();
        let taxonomies = Taxonomies {
            labels: taxonomy().with_known_labels(),
            categories: taxonomy(),
            allergens: taxonomy(),
            countries: taxonomy(),
            origins: taxonomy(),
            shapes: Taxonomy::parse(SHAPES.as_bytes()).unwrap(),
            materials: taxonomy(),
        };
        let entry: Entry = serde_json::from_str(line).unwrap();
        read_entry(&entry, "food", &taxonomies).unwrap()
    }

    fn fields<const COUNT: usize>(
        fields: [(Field, &str); COUNT],
    ) -> BTreeMap<Field, String> {
        fields.map(|(field, text)| (field, text.into())).into()
    }

    #[test]
    fn reads_products() {
        let fact = read(
            r#"{"code":"00001373","last_modified_t":1797502058,"created_t":1489061370,"lang":"en",
            "product_name":"Rooibos","generic_name":"Rooibos","brands":"Tetley, Other",
            "categories_tags":["en:beverages","en:teas","de:Tee von hier",
                "en:products-sold-in-the-1990s"],
            "origins_tags":["en:south-africa","fr:cap-nord"],"nova_group":1,
            "labels_tags":["en:no-gluten","de:Bio","fr:Point vert"],
            "countries_tags":["en:south-africa","en:united-kingdom"],"nutriscore_score":0,
            "packagings":[{"shape":"en:jar","material":"en:glass"},
                {"material":"unknown"}],
            "packaging_tags":["fr:pot-en-verre","en:fresh"],
            "images":{"selected":{"front":{"en":{"rev":"17"}}}}}"#,
        );
        assert_eq!(fact.month, "2026-12");
        assert_eq!(
            fact.fields,
            fields([
                (Field::Name, "Rooibos"),
                (Field::Language, "en"),
                (Field::FirstMonth, "2017-03"),
                (Field::Brand, "Tetley"),
                (Field::Category, "Teas"),
                (Field::CategoryId, "en:teas"),
                (Field::Origin, "South Africa, cap nord"),
                (Field::NovaGroup, "1"),
                (Field::Labels, "en:no-gluten en:organic"),
                (Field::Countries, "ZA GB"),
                (Field::NutriScorePoints, "0"),
                (Field::PackagingShapes, "en:jar"),
                (Field::PackagingMaterials, "en:glass"),
                (Field::Image, "food/front_en.17"),
            ])
        );
    }

    #[test]
    fn leaves_out_estimates_from_ingredients() {
        let fact = read(
            r#"{"code":"3564706580671","product_name":"Dessert",
            "nutrition":{"aggregated_set":{"preparation":"as_sold","nutrients":{
                "fat":{"source":"packaging","value":2.666},
                "calcium":{"source":"manufacturer","value":0.11492857},
                "fiber":{"source":"estimate","value":1},
                "water":{"source":"estimate","value":88.6}}}}}"#,
        );
        let expected = [
            (Field::Name, "Dessert"),
            (Field::Fat, "2.67"),
            (Field::Nutrients, "calcium_milligrams=115"),
        ];
        assert_eq!(fact.fields, fields(expected));
    }

    #[test]
    fn reads_nutrients_and_images_of_old_versions() {
        let fact = read(
            r#"{"code":"3564706580671","product_name":"Dessert","lang":"fr",
            "nutriments":{"fat":3,"fat_100g":"2.7","fat_serving":1},
            "images":{"front_fr":{"rev":6}},"ecoscore_grade":"b"}"#,
        );
        let expected = [
            (Field::Name, "Dessert"),
            (Field::Language, "fr"),
            (Field::Fat, "2.7"),
            (Field::Image, "food/front_fr.6"),
            (Field::GreenScore, "b"),
        ];
        assert_eq!(fact.fields, fields(expected));
    }

    #[test]
    fn finds_names_in_other_languages() {
        let line = r#"{"product_name":"","product_name_de":"","product_name_fr":"Pain"}"#;
        let (language, name) = name_in_any_language(line.as_bytes()).unwrap();
        assert_eq!((language.as_str(), name.as_str()), ("fr", "Pain"));
    }

    #[test]
    fn simplifies_lists() {
        let fact = read(
            r#"{"code":"4006381333931","product_name":"Brot",
            "additives_tags":["en:e322","en:e322i","en:e14xx","en:e330"],
            "emb_codes_tags":["fr-56-094-004-ce","fsc-c014047","emb-35068j","other"],
            "allergens_tags":["lait","none","en:unknown","fr:Avoine","fr:orge-|[{","--"],
            "ingredients_analysis_tags":["en:palm-oil-free","en:vegan-status-unknown"],
            "periods_after_opening_tags":["en:12-months"]}"#,
        );
        let expected = [
            (Field::Name, "Brot"),
            (Field::Additives, "E322i E14xx E330"),
            (Field::ProducerCodes, "FR-56-094-004-EC EMB-35068J"),
            (Field::Allergens, "en:milk fr:avoine"),
            (Field::IngredientAnalysis, "palm_oil=no"),
            (Field::MonthsAfterOpening, "12"),
        ];
        assert_eq!(fact.fields, fields(expected));
    }

    #[test]
    fn ignores_project_names() {
        assert!(is_project_name("open-pet-food-facts"));
        assert!(!is_project_name("Open sandwiches"));
    }
}

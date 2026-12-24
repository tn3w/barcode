use std::io::{BufRead, BufReader, Read};

use anyhow::{Context, Result};
use csv::{ByteRecord, StringRecord};
use flate2::bufread::MultiGzDecoder;
use products::{Fact, Field, Gtin, Source};
use serde::Deserialize;
use ureq::Agent;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent};
use crate::facts::Facts;
use crate::nutrients::{self, GRAMS, MICROGRAMS, MILLIGRAMS};
use crate::taxonomy::{Taxonomy, hyphenate};

const PROJECTS: [&str; 4] = ["food", "beauty", "products", "petfood"];
const MODIFIED: [&str; 2] = ["last_modified_datetime", "last_modified_t"];
const COLUMNS: [(Field, &[&str]); 32] = [
    (Field::Name, &["product_name", "generic_name"]),
    (Field::Brand, &["brands", "brands_en"]),
    (Field::Manufacturer, &["brand_owner"]),
    (Field::Category, &["main_category_en"]),
    (Field::Quantity, &["quantity"]),
    (
        Field::Origin,
        &[
            "origins_en",
            "manufacturing_places",
            "manufacturing_places_tags",
        ],
    ),
    (Field::Image, &["image_url"]),
    (Field::Ingredients, &["ingredients_text"]),
    (Field::Allergens, &["allergens_tags", "allergens_en"]),
    (Field::Labels, &["labels_tags"]),
    (Field::PackagingShapes, &["packaging_tags"]),
    (Field::PackagingMaterials, &["packaging_tags"]),
    (Field::NutriScore, &["nutriscore_grade"]),
    (Field::NovaGroup, &["nova_group"]),
    (Field::EnergyKcal, &["energy-kcal_100g"]),
    (Field::Fat, &["fat_100g"]),
    (Field::SaturatedFat, &["saturated-fat_100g"]),
    (Field::Carbohydrates, &["carbohydrates_100g"]),
    (Field::Sugars, &["sugars_100g"]),
    (Field::Fiber, &["fiber_100g"]),
    (Field::Proteins, &["proteins_100g"]),
    (Field::Salt, &["salt_100g"]),
    (Field::GenericName, &["generic_name"]),
    (Field::CategoryId, &["main_category"]),
    (Field::Countries, &["countries_tags"]),
    (Field::ProducerCodes, &["emb_codes_tags"]),
    (Field::ServingSize, &["serving_size"]),
    (Field::NutriScorePoints, &["nutriscore_score"]),
    (Field::GreenScore, &["environmental_score_grade"]),
    (Field::Additives, &["additives_tags"]),
    (Field::Traces, &["traces_tags"]),
    (Field::IngredientAnalysis, &["ingredients_analysis_tags"]),
];
const ONLY_IN_ESTIMATES: &str = "water_100g";
const MOST_DECIMALS_ON_LABELS: usize = 3;
const NUTRIENTS: [(&str, &str, f64); 34] = [
    ("trans_fat_grams", "trans-fat_100g", GRAMS),
    (
        "monounsaturated_fat_grams",
        "monounsaturated-fat_100g",
        GRAMS,
    ),
    (
        "polyunsaturated_fat_grams",
        "polyunsaturated-fat_100g",
        GRAMS,
    ),
    ("omega_3_fat_grams", "omega-3-fat_100g", GRAMS),
    ("starch_grams", "starch_100g", GRAMS),
    ("polyols_grams", "polyols_100g", GRAMS),
    ("alcohol_percent_by_volume", "alcohol_100g", GRAMS),
    ("cholesterol_milligrams", "cholesterol_100g", MILLIGRAMS),
    ("caffeine_milligrams", "caffeine_100g", MILLIGRAMS),
    ("vitamin_a_micrograms", "vitamin-a_100g", MICROGRAMS),
    ("vitamin_b1_milligrams", "vitamin-b1_100g", MILLIGRAMS),
    ("vitamin_b2_milligrams", "vitamin-b2_100g", MILLIGRAMS),
    ("vitamin_b3_milligrams", "vitamin-pp_100g", MILLIGRAMS),
    ("vitamin_b5_milligrams", "pantothenic-acid_100g", MILLIGRAMS),
    ("vitamin_b6_milligrams", "vitamin-b6_100g", MILLIGRAMS),
    ("vitamin_b7_micrograms", "biotin_100g", MICROGRAMS),
    ("vitamin_b9_micrograms", "vitamin-b9_100g", MICROGRAMS),
    ("vitamin_b9_micrograms", "folates_100g", MICROGRAMS),
    ("vitamin_b12_micrograms", "vitamin-b12_100g", MICROGRAMS),
    ("vitamin_c_milligrams", "vitamin-c_100g", MILLIGRAMS),
    ("vitamin_d_micrograms", "vitamin-d_100g", MICROGRAMS),
    ("vitamin_e_milligrams", "vitamin-e_100g", MILLIGRAMS),
    ("vitamin_k_micrograms", "vitamin-k_100g", MICROGRAMS),
    ("calcium_milligrams", "calcium_100g", MILLIGRAMS),
    ("chloride_milligrams", "chloride_100g", MILLIGRAMS),
    ("copper_milligrams", "copper_100g", MILLIGRAMS),
    ("iodine_micrograms", "iodine_100g", MICROGRAMS),
    ("iron_milligrams", "iron_100g", MILLIGRAMS),
    ("magnesium_milligrams", "magnesium_100g", MILLIGRAMS),
    ("manganese_milligrams", "manganese_100g", MILLIGRAMS),
    ("phosphorus_milligrams", "phosphorus_100g", MILLIGRAMS),
    ("potassium_milligrams", "potassium_100g", MILLIGRAMS),
    ("selenium_micrograms", "selenium_100g", MICROGRAMS),
    ("zinc_milligrams", "zinc_100g", MILLIGRAMS),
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
const BEAUTY_LINES: &str =
    "https://static.openbeautyfacts.org/data/openbeautyfacts-products.jsonl.gz";

struct Columns {
    code: usize,
    modified: Vec<usize>,
    fields: Vec<(Field, Vec<usize>)>,
    nutrients: Vec<(&'static str, usize, f64)>,
    estimate: Option<usize>,
}

#[derive(Default)]
struct Taxonomies {
    labels: Taxonomy,
    categories: Taxonomy,
    allergens: Taxonomy,
    countries: Taxonomy,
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
             en.open{project}facts.org.products.csv.gz"
        );
        let download = BufReader::new(Download::open(&agent, &address)?);
        let table = MultiGzDecoder::new(download);
        let rows = read_rows(table, project, &taxonomies, facts)?;
        println!("rows of {project}: {rows}");
    }

    let download = BufReader::new(Download::open(&agent, BEAUTY_LINES)?);
    read_months_after_opening(MultiGzDecoder::new(download), facts)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cosmetic {
    code: String,
    product_name: String,
    periods_after_opening_tags: Vec<String>,
}

fn read_months_after_opening(lines: impl Read, facts: &mut Facts) -> Result<()> {
    for line in BufReader::with_capacity(1 << 20, lines).lines() {
        let Ok(cosmetic) = serde_json::from_str::<Cosmetic>(&line?) else {
            continue;
        };
        if let Some(fact) = read_cosmetic(&cosmetic) {
            facts.save(fact)?;
        }
    }
    Ok(())
}

fn read_cosmetic(cosmetic: &Cosmetic) -> Option<Result<Fact, Skipped>> {
    let period = cosmetic.periods_after_opening_tags.first()?;
    let months = period.strip_prefix("en:")?.strip_suffix("-months")?;
    let values = [
        (Field::Name, cosmetic.product_name.as_str()),
        (Field::MonthsAfterOpening, months),
    ];
    let gtin = clean::product(&cosmetic.code);
    Some(gtin.and_then(|gtin| clean::fact(gtin, Source::OpenFacts, "", values)))
}

fn read_rows(
    table: impl Read,
    project: &str,
    taxonomies: &Taxonomies,
    facts: &mut Facts,
) -> Result<u64> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .flexible(true)
        .buffer_capacity(1 << 20)
        .from_reader(table);
    let columns = find_columns(reader.headers()?)?;
    let mut row = ByteRecord::new();
    let mut rows = 0;

    while reader.read_byte_record(&mut row)? {
        rows += 1;
        let text = StringRecord::from_byte_record_lossy(row);
        facts.save(read_product(&text, &columns, project, taxonomies))?;
        row = text.into_byte_record();
    }
    Ok(rows)
}

fn find_columns(headers: &StringRecord) -> Result<Columns> {
    let find = |name: &str| headers.iter().position(|header| header == name);
    let fields = COLUMNS
        .map(|(field, names)| {
            (field, names.iter().filter_map(|name| find(name)).collect())
        })
        .to_vec();
    let nutrients = NUTRIENTS
        .iter()
        .filter_map(|(nutrient, name, factor)| Some((*nutrient, find(name)?, *factor)));

    Ok(Columns {
        code: find("code").context("no column code")?,
        modified: MODIFIED.iter().filter_map(|name| find(name)).collect(),
        fields,
        nutrients: nutrients.collect(),
        estimate: find(ONLY_IN_ESTIMATES),
    })
}

fn read_product(
    row: &StringRecord,
    columns: &Columns,
    project: &str,
    taxonomies: &Taxonomies,
) -> Result<Fact, Skipped> {
    let value = |position: usize| row.get(position).unwrap_or_default();
    let gtin = clean::product(value(columns.code))?;
    let month = columns
        .modified
        .iter()
        .filter_map(|position| value(*position).get(..7))
        .find(|month| month.contains('-'))
        .unwrap_or_default();
    let has_estimates = columns
        .estimate
        .is_some_and(|column| !value(column).is_empty());

    let nutrients = columns
        .nutrients
        .iter()
        .filter(|_| !has_estimates)
        .filter_map(|(name, column, factor)| {
            Some((*name, value(*column).parse::<f64>().ok()? * factor))
        });
    let nutrients = (Field::Nutrients, nutrients::list(nutrients));

    let values = columns.fields.iter().filter_map(|(field, positions)| {
        let mut texts = positions.iter().map(|position| value(*position));
        let text = texts.find(|text| !text.is_empty())?;
        let is_estimate = has_estimates && may_be_estimated(*field, text);
        (!is_estimate)
            .then(|| (*field, simplify(*field, text, gtin, project, taxonomies)))
    });
    clean::fact(gtin, Source::OpenFacts, month, values.chain([nutrients]))
        .map(remove_repeated_name)
}

fn remove_repeated_name(mut fact: Fact) -> Fact {
    if fact.fields.get(&Field::GenericName) == fact.fields.get(&Field::Name) {
        fact.fields.remove(&Field::GenericName);
    }
    fact
}

fn may_be_estimated(field: Field, text: &str) -> bool {
    let decimals = text
        .split_once('.')
        .map_or(0, |(_, decimals)| decimals.len());

    match field {
        Field::Fiber => true,
        Field::EnergyKcal
        | Field::Fat
        | Field::SaturatedFat
        | Field::Carbohydrates
        | Field::Sugars
        | Field::Proteins
        | Field::Salt => decimals > MOST_DECIMALS_ON_LABELS,
        _ => false,
    }
}

fn simplify(
    field: Field,
    text: &str,
    gtin: Gtin,
    project: &str,
    taxonomies: &Taxonomies,
) -> String {
    let known = |taxonomy: &Taxonomy| join(text, |tag| Some(taxonomy.find(tag)?.into()));

    match field {
        Field::Image => shorten_image(text, gtin, project),
        Field::Brand => first_brand(text),
        Field::Category if is_project_name(text) => String::new(),
        Field::Category | Field::Origin => remove_languages(text),
        Field::CategoryId => known(&taxonomies.categories),
        Field::Labels => known(&taxonomies.labels),
        Field::PackagingShapes => packaging(text, &taxonomies.shapes),
        Field::PackagingMaterials => packaging(text, &taxonomies.materials),
        Field::Countries => join(text, |tag| {
            let code = taxonomies.countries.find(tag)?;
            (code.len() == 2).then(|| code.to_uppercase())
        }),
        Field::Allergens | Field::Traces => {
            join(text, |tag| allergen(tag, &taxonomies.allergens))
        }
        Field::ProducerCodes => join(text, producer_code),
        Field::Additives => additives(text),
        Field::IngredientAnalysis => join(text, |tag| {
            let analysis = ANALYSES.iter().find(|(name, _)| *name == tag)?;
            Some(analysis.1.into())
        }),
        Field::ServingSize => nutrients::serving_size(text),
        _ => text.to_owned(),
    }
}

fn join(list: &str, simplify: impl Fn(&str) -> Option<String>) -> String {
    let mut items: Vec<String> = Vec::new();

    for item in list.split(',').filter_map(simplify) {
        if !items.contains(&item) {
            items.push(item);
        }
    }
    items.join(" ")
}

fn packaging(list: &str, taxonomy: &Taxonomy) -> String {
    let words = list.split(',').map(|tag| match taxonomy.find(tag) {
        Some(identifier) => identifier.to_owned(),
        None => remove_language(tag).replace(['-', ' '], ","),
    });
    let words = words.collect::<Vec<_>>().join(",");
    join(&words, |word| {
        let is_word = word.chars().count() >= SHORTEST_PACKAGING_WORD;
        Some(taxonomy.find(word).filter(|_| is_word)?.into())
    })
}

fn allergen(tag: &str, taxonomy: &Taxonomy) -> Option<String> {
    let tag = taxonomy.find(tag).map_or(hyphenate(tag), str::to_owned);
    let name = remove_language(&tag);
    let is_word = name.len() > 1
        && name != "none"
        && name.starts_with(char::is_alphabetic)
        && name
            .chars()
            .all(|letter| letter.is_alphanumeric() || letter == '-');

    is_word.then(|| match name == tag {
        true => format!("en:{tag}"),
        false => tag.clone(),
    })
}

fn additives(text: &str) -> String {
    let tags: Vec<&str> = text.split(',').collect();
    join(text, |tag| {
        let number = tag.strip_prefix("en:e")?;
        let is_group = tags.iter().any(|other| {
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

fn shorten_image(address: &str, gtin: Gtin, project: &str) -> String {
    let digits = format!("{:013}", gtin.number());
    let folder = format!(
        "https://images.open{project}facts.org/images/products/{}/{}/{}/{}/",
        &digits[..3],
        &digits[3..6],
        &digits[6..9],
        &digits[9..]
    );
    let name = address
        .strip_prefix(&folder)
        .and_then(|name| name.strip_suffix(".400.jpg"));

    match name {
        Some(name) => format!("{project}/{name}"),
        None => address.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
code\tlast_modified_datetime\tlast_modified_t\t\
product_name\tbrands\tlabels_tags\timage_url\tsugars_100g\tcalcium_100g
00001373\t1797502058\t2026-12-17T10:07:38Z\t\
\"Vegetarian \"\"Bo Kho\"\"\"\tTetley, Other Inc.\t\
en:no-gluten,de:Bio,fr:Point vert,en:organic\t\
https://images.openfoodfacts.org/images/products/000/000/000/1373/front_en.17.400.jpg\t\
15.385964912280702\t0.11492857";

    const ESTIMATED: &str = "\
code\tproduct_name\tfat_100g\tsaturated-fat_100g\tfiber_100g\tcalcium_100g\twater_100g
3564706580671\tDessert\t2.7\t1.6123456\t0.0225\t0.1090335\t88.652975";

    const LABELS: &str = r#"{"en:organic":{"name":{"de":"Bio"}}}"#;

    fn read(table: &str) -> Fact {
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(b'\t')
            .from_reader(table.as_bytes());
        let columns = find_columns(reader.headers().unwrap()).unwrap();
        let row = reader.records().next().unwrap().unwrap();
        let labels = Taxonomy::parse(LABELS.as_bytes()).unwrap();
        let taxonomies = Taxonomies {
            labels: labels.with_known_labels(),
            ..Taxonomies::default()
        };
        read_product(&row, &columns, "food", &taxonomies).unwrap()
    }

    #[test]
    fn reads_products() {
        let fact = read(TABLE);
        let expected = [
            (Field::Name, "Vegetarian \"Bo Kho\""),
            (Field::Brand, "Tetley"),
            (Field::Labels, "en:no-gluten en:organic"),
            (Field::Image, "food/front_en.17"),
            (Field::Sugars, "15.39"),
            (Field::Nutrients, "calcium_milligrams=115"),
        ];
        assert_eq!(fact.month, "2026-12");
        assert_eq!(
            fact.fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn leaves_out_estimates_from_ingredients() {
        let expected = [(Field::Name, "Dessert"), (Field::Fat, "2.7")];
        assert_eq!(
            read(ESTIMATED).fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn simplifies_lists() {
        let gtin = Gtin::parse("4006381333931").unwrap();
        let list =
            |field, text| simplify(field, text, gtin, "food", &Taxonomies::default());
        assert_eq!(
            list(Field::Additives, "en:e322,en:e322i,en:e14xx,en:e330"),
            "E322i E14xx E330"
        );
        assert_eq!(
            list(
                Field::ProducerCodes,
                "fr-56-094-004-ce,fsc-c014047,emb-35068j,envasador"
            ),
            "FR-56-094-004-EC EMB-35068J"
        );
        assert_eq!(
            list(
                Field::Allergens,
                "milk,sesame seeds,none,fr:Avoine,fr:orge-|[{,--"
            ),
            "en:milk en:sesame-seeds fr:avoine"
        );
        assert_eq!(
            list(
                Field::IngredientAnalysis,
                "en:palm-oil-free,en:vegan-status-unknown,en:vegetarian"
            ),
            "palm_oil=no vegetarian=yes"
        );
    }

    #[test]
    fn splits_packaging_into_words() {
        let materials = r#"{"en:glass":{"name":{"en":"Glass","fr":"Verre"}}}"#;
        let materials = Taxonomy::parse(materials.as_bytes()).unwrap();
        let list = "fr:pot-en-verre,en:glass,en:fresh";
        assert_eq!(packaging(list, &materials), "en:glass");
    }

    #[test]
    fn reads_months_after_opening() {
        let line = r#"{"code":"3600550287448","product_name":"Shampooing",
            "periods_after_opening_tags":["en:12-months"]}"#;
        let fact = read_cosmetic(&serde_json::from_str(line).unwrap());
        let fact = fact.unwrap().unwrap();
        assert_eq!(fact.fields[&Field::MonthsAfterOpening], "12");
    }

    #[test]
    fn keeps_unknown_image_addresses() {
        let gtin = Gtin::parse("4006381333931").unwrap();
        let address =
            "https://images.openfoodfacts.org/images/products/1/front_en.3.400.jpg";
        assert_eq!(shorten_image(address, gtin, "food"), address);
    }

    #[test]
    fn ignores_project_names() {
        assert!(is_project_name("open-pet-food-facts"));
        assert!(!is_project_name("Open sandwiches"));
    }
}

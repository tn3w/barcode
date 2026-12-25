use companies::{Companies, MatchedBy};
use database::{Metadata, Product};
use details::Texts;
use products::{Field, Gtin, LABELS, Source, contradicts_allergens, issuing_country};
use serde_json::{Map, Value, json};

const GRAMS: [(&str, f64); 8] = [
    ("mg", 0.001),
    ("kg", 1000.0),
    ("kgs", 1000.0),
    ("lb", 453.59237),
    ("lbs", 453.59237),
    ("oz", 28.349523125),
    ("gm", 1.0),
    ("g", 1.0),
];
const MILLIMETERS: [(&str, f64); 7] = [
    ("mm", 1.0),
    ("cm", 10.0),
    ("ft", 304.8),
    ("in", 25.4),
    ("inches", 25.4),
    ("\"", 25.4),
    ("m", 1000.0),
];
const CALCULATED: [(&str, &str, f64); 2] = [
    (
        "energy_kilojoules_per_100_grams",
        "energy_kilocalories_per_100_grams",
        4.184,
    ),
    (
        "sodium_grams_per_100_grams",
        "salt_grams_per_100_grams",
        0.4,
    ),
];

const ORGANIC: &str = "organic";
const BASICS: [&[&str]; 5] = [
    &["name"],
    &["brand", "manufacturer"],
    &["category", "category_id"],
    &["image_url"],
    &["quantity", "weight_grams", "size", "height_millimeters"],
];
const BASICS_OF_FOOD: [&[&str]; 5] = [
    &["ingredients"],
    &["energy_kilocalories_per_100_grams"],
    &["fat_grams_per_100_grams"],
    &["proteins_grams_per_100_grams"],
    &["salt_grams_per_100_grams"],
];

pub fn product(product: &Product, companies: &Companies) -> Map<String, Value> {
    let mut answer = Map::new();
    answer.insert("gtin".into(), product.gtin.to_string().into());

    for (field, text) in &product.fields {
        if let Some(value) = field_value(product.gtin, *field, text) {
            answer.insert(field_name(*field).into(), value);
        }
    }

    if let Some(sources) = answer.remove("field_sources") {
        let sources = existing_fields(sources, &answer);
        if sources.as_object().is_some_and(|sources| sources.len() > 1) {
            answer.insert("field_sources".into(), sources);
        }
    }

    for (name, origin, factor) in CALCULATED {
        if let Some(amount) = answer.get(origin).and_then(Value::as_f64) {
            answer.insert(name.into(), round(amount * factor).into());
        }
    }

    let mut derived = derive(product);
    match companies.find(product) {
        Some((MatchedBy::Prefix, company)) => derived["company"] = json!(company),
        Some((_, company)) => {
            answer.insert("company".into(), json!(company));
        }
        None => {}
    }
    if derived != json!({}) {
        answer.insert("derived".into(), derived);
    }
    if let Some(country) = issuing_country(product.gtin) {
        answer.insert("issuing_country".into(), country.name.into());
    }
    let barcode_type = json!(product.gtin.barcode_type());
    answer.insert("barcode_type".into(), barcode_type);
    if let Some(unit) = product.gtin.unit_in_case() {
        answer.insert("unit_gtin".into(), unit.to_string().into());
    }
    let completeness = completeness(&answer, is_food(product));
    answer.insert("completeness".into(), completeness.into());
    answer.insert("sources".into(), json!(product.sources));
    if let Some(website) = &product.website {
        answer.insert("website".into(), website.as_str().into());
    }
    answer.insert("confidence".into(), json!(product.confidence));
    if let Some(month) = &product.month {
        answer.insert("month".into(), month.as_str().into());
    }
    answer
}

fn derive(product: &Product) -> Value {
    let text = |field| product.fields.get(&field).map(String::as_str);
    let has = |field, item: &str| {
        let stated = text(field).unwrap_or_default();
        stated.split_whitespace().any(|stated| {
            let is_organic = LABELS
                .get(stated)
                .is_some_and(|label| label.kind == ORGANIC);
            stated == item || (item == "en:organic" && is_organic)
        })
    };
    let is_english = product.sources.contains(&Source::FoodDataCentral);
    let ingredients = text(Field::Ingredients).filter(|_| is_english);
    let mut details = details::derive(Texts {
        name: text(Field::Name).unwrap_or_default(),
        generic_name: text(Field::GenericName).unwrap_or_default(),
        brand: text(Field::Brand),
        quantity: text(Field::Quantity).unwrap_or_default(),
        ingredients: ingredients.unwrap_or_default(),
        is_food: is_food(product),
    });
    details.labels.retain(|label| !has(Field::Labels, label));
    details
        .allergens
        .retain(|allergen| !has(Field::Allergens, allergen));

    let stated = text(Field::Allergens).unwrap_or_default();
    let allergens = format!("{stated} {}", details.allergens.join(" "));
    details
        .labels
        .retain(|label| !contradicts_allergens(label, &allergens));

    let labels: Vec<Value> = details.labels.iter().copied().map(label).collect();
    let mut answer = json!(details);
    if !labels.is_empty() {
        answer["labels"] = labels.into();
    }
    answer
}

fn is_food(product: &Product) -> bool {
    let has = |field| product.fields.contains_key(&field);
    let image = product.fields.get(&Field::Image);

    product.sources.contains(&Source::FoodDataCentral)
        || image.is_some_and(|image| image.starts_with("food/"))
        || [Field::EnergyKcal, Field::NutriScore, Field::NovaGroup]
            .into_iter()
            .any(has)
}

fn completeness(answer: &Map<String, Value>, is_food: bool) -> f64 {
    let is_known = |names: &[&str]| names.iter().any(|name| answer.contains_key(*name));
    let mut basics = BASICS.to_vec();
    if is_food {
        basics.extend(BASICS_OF_FOOD);
    }
    let known = basics.iter().filter(|names| is_known(names)).count();
    round(known as f64 / basics.len() as f64)
}

fn field_sources(text: &str) -> Value {
    let read = |fields: &str| {
        let fields = fields
            .split(',')
            .filter_map(|field| serde_json::from_value(field.into()).ok());
        Some(fields.map(field_name).collect())
    };
    pairs(text, read)
}

fn existing_fields(mut sources: Value, answer: &Map<String, Value>) -> Value {
    if let Some(sources) = sources.as_object_mut() {
        sources.retain(|_, fields| {
            let fields = fields.as_array_mut();
            fields.is_some_and(|fields| {
                fields.retain(|field| {
                    field.as_str().is_some_and(|name| answer.contains_key(name))
                });
                !fields.is_empty()
            })
        });
    }
    sources
}

fn field_name(field: Field) -> &'static str {
    match field {
        Field::Name => "name",
        Field::Language => "language",
        Field::Brand => "brand",
        Field::Manufacturer => "manufacturer",
        Field::Model => "model",
        Field::Category => "category",
        Field::Quantity => "quantity",
        Field::Weight => "weight_grams",
        Field::Width => "width_millimeters",
        Field::Height => "height_millimeters",
        Field::Depth => "depth_millimeters",
        Field::Color => "color",
        Field::Size => "size",
        Field::Material => "material",
        Field::Audience => "audience",
        Field::Origin => "origin",
        Field::Image => "image_url",
        Field::Ingredients => "ingredients",
        Field::Allergens => "allergens",
        Field::Labels => "labels",
        Field::PackagingShapes => "packaging_shapes",
        Field::NutriScore => "nutri_score",
        Field::NovaGroup => "nova_group",
        Field::EnergyKcal => "energy_kilocalories_per_100_grams",
        Field::Fat => "fat_grams_per_100_grams",
        Field::SaturatedFat => "saturated_fat_grams_per_100_grams",
        Field::Carbohydrates => "carbohydrates_grams_per_100_grams",
        Field::Sugars => "sugars_grams_per_100_grams",
        Field::Fiber => "fiber_grams_per_100_grams",
        Field::Proteins => "proteins_grams_per_100_grams",
        Field::Salt => "salt_grams_per_100_grams",
        Field::GenericName => "generic_name",
        Field::CategoryId => "category_id",
        Field::Countries => "countries",
        Field::ProducerCodes => "producer_codes",
        Field::ServingSize => "serving_size",
        Field::Nutrients => "nutrients_per_100_grams",
        Field::NutriScorePoints => "nutri_score_points",
        Field::GreenScore => "green_score",
        Field::Additives => "additives",
        Field::Traces => "traces",
        Field::IngredientAnalysis => "ingredient_analysis",
        Field::PackagingMaterials => "packaging_materials",
        Field::MonthsAfterOpening => "months_after_opening",
        Field::FirstMonth => "first_month",
        Field::Websites => "website_count",
        Field::FieldSources => "field_sources",
    }
}

fn field_value(gtin: Gtin, field: Field, text: &str) -> Option<Value> {
    let words = Some(Value::from(text));
    let number = || text.parse::<f64>().ok().map(Value::from);
    let integer = || text.parse::<i64>().ok().map(Value::from);
    let list = || Some(json!(text.split_whitespace().collect::<Vec<_>>()));

    match field {
        Field::Name
        | Field::Language
        | Field::Brand
        | Field::Manufacturer
        | Field::Model
        | Field::Category
        | Field::Quantity
        | Field::Color
        | Field::Size
        | Field::Material
        | Field::Audience
        | Field::Origin
        | Field::Ingredients
        | Field::NutriScore
        | Field::GenericName
        | Field::CategoryId
        | Field::ServingSize
        | Field::GreenScore
        | Field::FirstMonth => words,
        Field::Weight => measure(text, &GRAMS),
        Field::Width | Field::Height | Field::Depth => measure(text, &MILLIMETERS),
        Field::Image => image_url(gtin, text).map(Value::from),
        Field::Allergens
        | Field::PackagingShapes
        | Field::Countries
        | Field::ProducerCodes
        | Field::Additives
        | Field::Traces
        | Field::PackagingMaterials => list(),
        Field::Labels => Some(text.split_whitespace().map(label).collect()),
        Field::NovaGroup
        | Field::NutriScorePoints
        | Field::MonthsAfterOpening
        | Field::Websites => integer(),
        Field::EnergyKcal
        | Field::Fat
        | Field::SaturatedFat
        | Field::Carbohydrates
        | Field::Sugars
        | Field::Fiber
        | Field::Proteins
        | Field::Salt => number(),
        Field::Nutrients => Some(pairs(text, |amount| {
            amount.parse::<f64>().ok().map(Value::from)
        })),
        Field::IngredientAnalysis => Some(pairs(text, |answer| Some(answer.into()))),
        Field::FieldSources => Some(field_sources(text)),
    }
}

fn label(identifier: &str) -> Value {
    let mut answer = json!({"id": identifier});

    if let Some(label) = LABELS.get(identifier) {
        answer["name"] = label.name.into();
        answer["kind"] = label.kind.into();
    }
    if let Some(region) = LABELS.get(identifier).and_then(|label| label.region) {
        answer["region"] = region.into();
    }
    answer
}

fn pairs(text: &str, read: impl Fn(&str) -> Option<Value>) -> Value {
    let pairs = text.split_whitespace().filter_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        Some((name.to_owned(), read(value)?))
    });
    Value::Object(pairs.collect())
}

fn round(number: f64) -> f64 {
    (number * 100.0).round() / 100.0
}

fn measure(text: &str, units: &[(&str, f64)]) -> Option<Value> {
    let text = text.to_lowercase();
    let (number, factor) = units
        .iter()
        .find_map(|(unit, factor)| Some((text.strip_suffix(unit)?.trim(), factor)))?;
    let has_thousands = number
        .split_once(',')
        .is_some_and(|(_, decimals)| decimals.len() == 3);
    if has_thousands {
        return None;
    }

    let number: f64 = number.replace(',', ".").parse().ok()?;
    let is_plausible = number.is_finite() && number > 0.0;
    is_plausible.then(|| round(number * factor).into())
}

fn image_url(gtin: Gtin, text: &str) -> Option<String> {
    let (project, name) = text.split_once('/')?;
    let digits = format!("{:013}", gtin.number());
    let folders = [&digits[..3], &digits[3..6], &digits[6..9], &digits[9..]].join("/");
    Some(format!(
        "https://images.open{project}facts.org/images/products/{folders}/{name}.400.jpg"
    ))
}

pub fn statistics(metadata: &Metadata) -> Value {
    let sources: Vec<Value> = metadata
        .products_per_source
        .iter()
        .map(|(source, products)| {
            let (name, url) = attribution(*source);
            json!({"id": source, "name": name, "url": url, "products": products})
        })
        .collect();

    json!({
        "products": metadata.products,
        "built": metadata.built,
        "license": {
            "name": "Open Database License 1.0",
            "url": "https://opendatacommons.org/licenses/odbl/1-0/",
        },
        "attribution": "Contains data from the sources listed here.",
        "sources": sources,
    })
}

pub fn attribution(source: Source) -> (&'static str, &'static str) {
    match source {
        Source::OpenFacts => (
            "Open Food Facts and its sister projects",
            "https://world.openfoodfacts.org",
        ),
        Source::Crawler => ("Websites of shops", "https://github.com/tn3w/barcode"),
        Source::CommonCrawl => ("Common Crawl", "https://commoncrawl.org"),
        Source::Nudger => ("Nudger", "https://nudger.fr/opendata"),
        Source::FoodDataCentral => ("USDA FoodData Central", "https://fdc.nal.usda.gov"),
        Source::MedicalDevices => (
            "AccessGUDID, FDA and NLM",
            "https://accessgudid.nlm.nih.gov",
        ),
        Source::PriceLists => (
            "Price lists of Serbian shops, data.gov.rs",
            "https://data.gov.rs",
        ),
        Source::ClothingLabels => (
            "Affichage environnemental des vêtements, data.gouv.fr",
            "https://www.data.gouv.fr/datasets/6926d87a651def3a68c211ec",
        ),
        Source::Medicines => (
            "Medicine registers: HIRA (Korea), ANVISA (Brazil), AEMPS (Spain), \
             BDPM (France), openFDA",
            "https://github.com/tn3w/barcode#licenses",
        ),
        Source::SupplementLabels => (
            "NIH Dietary Supplement Label Database",
            "https://dsld.od.nih.gov",
        ),
        Source::Discogs => ("Discogs", "https://data.discogs.com"),
        Source::Musicbrainz => ("MusicBrainz", "https://musicbrainz.org"),
        Source::OpenProductData => (
            "Open Product Data of 2014",
            "https://github.com/ferrisoxide/brocade_sources",
        ),
        Source::Bnf => ("Bibliothèque nationale de France", "https://api.bnf.fr"),
        Source::ProductRecalls => (
            "RappelConso, DGCCRF, data.economie.gouv.fr",
            "https://www.data.gouv.fr/datasets/rappelconso-v2-rappels-de-produits",
        ),
        Source::EnergyStar => ("ENERGY STAR", "https://data.energystar.gov"),
        Source::EuEcolabel => (
            "EU Ecolabel",
            "https://data.europa.eu/data/datasets/eu-ecolabel-products",
        ),
        Source::EuMedicalDevices => (
            "EUDAMED, European Commission",
            "https://ec.europa.eu/tools/eudamed",
        ),
        Source::ArgentinePrices => (
            "Precios Claros - Base SEPA, Argentina",
            "https://datos.produccion.gob.ar/dataset/sepa-precios",
        ),
        Source::SafetyGate => (
            "Safety Gate, European Commission",
            "https://ec.europa.eu/safety-gate-alerts",
        ),
        Source::Uhtt => (
            "Universe-HTT barcode reference",
            "https://github.com/papyrussolution/UhttBarcodeReference",
        ),
        Source::Pricelists => (
            "Pricelists.org (2026). Pricelists.org Global Product Dataset",
            "https://pricelists.org/en/datasets/global-products",
        ),
    }
}

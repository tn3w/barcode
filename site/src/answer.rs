use companies::{Companies, MatchedBy};
use database::{Metadata, Product};
use details::Details;
use products::{Field, Gtin, LABELS, Source, issuing_country};
use serde_json::{Map, Value, json};

const GRAMS: [(&str, f64); 5] = [
    ("mg", 0.001),
    ("kg", 1000.0),
    ("lb", 453.59237),
    ("oz", 28.349523125),
    ("g", 1.0),
];
const MILLIMETERS: [(&str, f64); 5] = [
    ("mm", 1.0),
    ("cm", 10.0),
    ("ft", 304.8),
    ("in", 25.4),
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

pub fn product(product: &Product, companies: &Companies) -> Map<String, Value> {
    let mut answer = Map::new();
    answer.insert("gtin".into(), product.gtin.to_string().into());

    for (field, text) in &product.fields {
        if let Some((name, value)) = field_answer(product.gtin, *field, text) {
            answer.insert(name.into(), value);
        }
    }

    for (name, origin, factor) in CALCULATED {
        if let Some(amount) = answer.get(origin).and_then(Value::as_f64) {
            answer.insert(name.into(), round(amount * factor).into());
        }
    }

    let mut derived = json!(derive(product));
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

fn derive(product: &Product) -> Details {
    let text = |field| product.fields.get(&field).map(String::as_str);
    let name = text(Field::Name).unwrap_or_default();
    details::derive(name, text(Field::Brand))
}

fn field_answer(gtin: Gtin, field: Field, text: &str) -> Option<(&'static str, Value)> {
    let words = Some(Value::from(text));
    let number = || text.parse::<f64>().ok().map(Value::from);
    let integer = || text.parse::<i64>().ok().map(Value::from);
    let list = || Some(json!(text.split_whitespace().collect::<Vec<_>>()));

    let (name, value) = match field {
        Field::Name => ("name", words),
        Field::Language => ("language", words),
        Field::Brand => ("brand", words),
        Field::Manufacturer => ("manufacturer", words),
        Field::Model => ("model", words),
        Field::Category => ("category", words),
        Field::Quantity => ("quantity", words),
        Field::Weight => ("weight_grams", measure(text, &GRAMS)),
        Field::Width => ("width_millimeters", measure(text, &MILLIMETERS)),
        Field::Height => ("height_millimeters", measure(text, &MILLIMETERS)),
        Field::Depth => ("depth_millimeters", measure(text, &MILLIMETERS)),
        Field::Color => ("color", words),
        Field::Size => ("size", words),
        Field::Material => ("material", words),
        Field::Audience => ("audience", words),
        Field::Origin => ("origin", words),
        Field::Image => ("image_url", image_url(gtin, text).map(Value::from)),
        Field::Ingredients => ("ingredients", words),
        Field::Allergens => ("allergens", list()),
        Field::Labels => ("labels", Some(text.split_whitespace().map(label).collect())),
        Field::PackagingShapes => ("packaging_shapes", list()),
        Field::NutriScore => ("nutri_score", words),
        Field::NovaGroup => ("nova_group", integer()),
        Field::EnergyKcal => ("energy_kilocalories_per_100_grams", number()),
        Field::Fat => ("fat_grams_per_100_grams", number()),
        Field::SaturatedFat => ("saturated_fat_grams_per_100_grams", number()),
        Field::Carbohydrates => ("carbohydrates_grams_per_100_grams", number()),
        Field::Sugars => ("sugars_grams_per_100_grams", number()),
        Field::Fiber => ("fiber_grams_per_100_grams", number()),
        Field::Proteins => ("proteins_grams_per_100_grams", number()),
        Field::Salt => ("salt_grams_per_100_grams", number()),
        Field::GenericName => ("generic_name", words),
        Field::CategoryId => ("category_id", words),
        Field::Countries => ("countries", list()),
        Field::ProducerCodes => ("producer_codes", list()),
        Field::ServingSize => ("serving_size", words),
        Field::Nutrients => (
            "nutrients_per_100_grams",
            Some(pairs(text, |amount| {
                amount.parse::<f64>().ok().map(Value::from)
            })),
        ),
        Field::NutriScorePoints => ("nutri_score_points", integer()),
        Field::GreenScore => ("green_score", words),
        Field::Additives => ("additives", list()),
        Field::Traces => ("traces", list()),
        Field::IngredientAnalysis => (
            "ingredient_analysis",
            Some(pairs(text, |answer| Some(answer.into()))),
        ),
        Field::PackagingMaterials => ("packaging_materials", list()),
        Field::MonthsAfterOpening => ("months_after_opening", integer()),
    };
    Some((name, value?))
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

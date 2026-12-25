use std::cmp::Reverse;
use std::sync::Arc;

use anyhow::Context;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{Html, IntoResponse, Redirect, Response};
use database::Metadata;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::failure::Failure;
use crate::{
    Batch, Page, Search, Store, answer, barcode, filters, find_prefix, find_words,
    look_up,
};

const COLUMNS: &str = "name,brand,quantity";
const NEIGHBOUR_DIGITS: usize = 9;
const EXAMPLES: [&str; 8] = [
    "3017620422003",
    "5449000000996",
    "4005808925124",
    "5702016618426",
    "76145759",
    "5000394150300",
    "5900951017506",
    "7622210449283",
];
const UNITS: [(&str, &str); 5] = [
    ("_kilocalories", "kcal"),
    ("_kilojoules", "kJ"),
    ("_milligrams", "mg"),
    ("_micrograms", "µg"),
    ("_grams", "g"),
];
const SHOWN_ABOVE: [&str; 8] = [
    "name",
    "brand",
    "generic_name",
    "category",
    "quantity",
    "ingredients",
    "image_url",
    "company",
];
const DETAILS: [&str; 15] = [
    "gtin",
    "language",
    "category_id",
    "derived",
    "field_sources",
    "sources",
    "website",
    "website_count",
    "completeness",
    "confidence",
    "month",
    "first_month",
    "barcode_type",
    "nutri_score_points",
    "issuing_country",
];
const LONGEST_TITLE: usize = 60;
const LONGEST_DESCRIPTION: usize = 155;

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    title: &'static str,
    description: String,
    path: &'static str,
    products: u64,
    built: String,
    examples: Vec<Row>,
    sources: Vec<(&'static str, &'static str, u64)>,
}

#[derive(Template)]
#[template(path = "product.html")]
struct Product {
    title: String,
    description: String,
    path: String,
    gtin: String,
    name: String,
    brand: Option<String>,
    kind: Option<String>,
    quantity: Option<String>,
    ingredients: Option<String>,
    image: Option<String>,
    company: Option<Company>,
    neighbours: Option<String>,
    schema: String,
    nutrients: Vec<Nutrient>,
    facts: Vec<Fact>,
    details: Vec<Fact>,
}

struct Company {
    name: String,
    place: String,
    website: Option<String>,
    host: String,
}

struct Nutrient {
    name: String,
    amount: f64,
    unit: &'static str,
}

struct Fact {
    name: String,
    value: String,
}

#[derive(Template)]
#[template(path = "list.html")]
struct List {
    path: &'static str,
    input: &'static str,
    question: String,
    fields: String,
    rows: Vec<Row>,
    next_cursor: Option<String>,
}

struct Row {
    barcode: String,
    image: Option<String>,
    failure: Option<String>,
    cells: Vec<String>,
}

#[derive(Template)]
#[template(path = "failure.html")]
struct FailurePage {
    message: String,
}

#[derive(Deserialize)]
#[serde(default)]
pub struct Question {
    q: String,
    digits: String,
    barcodes: String,
    fields: String,
    cursor: Option<String>,
}

impl Default for Question {
    fn default() -> Self {
        Self {
            q: String::new(),
            digits: String::new(),
            barcodes: String::new(),
            fields: COLUMNS.into(),
            cursor: None,
        }
    }
}

impl From<Metadata> for Home {
    fn from(metadata: Metadata) -> Self {
        let counts = &metadata.products_per_source;
        let sources = metadata.sources.iter().map(|source| {
            let (name, url) = answer::attribution(*source);
            (name, url, counts.get(source).copied().unwrap_or_default())
        });
        let mut sources: Vec<_> = sources.collect();
        sources.sort_by_key(|(_, _, products)| Reverse(*products));

        let millions = metadata.products / 1_000_000;
        Self {
            title: "Barcode lookup: free product data, API and download",
            description: format!(
                "Look up {millions} million products by barcode or name: brand, company, \
                 ingredients and nutrition. Free, no key, open data."
            ),
            path: "/",
            products: metadata.products,
            built: metadata.built,
            examples: Vec::new(),
            sources,
        }
    }
}

impl Row {
    fn new(product: &Value, fields: &str) -> Self {
        let cell = |name| product.get(name).map(plain_text).unwrap_or_default();
        Self {
            barcode: cell("gtin"),
            image: image(product.get("image_url")),
            failure: None,
            cells: fields.split(',').map(|name| cell(name.trim())).collect(),
        }
    }

    fn of_result(result: &Value, fields: &str) -> Self {
        let failure = result.get("failure");
        Self {
            barcode: plain_text(&result["barcode"]),
            failure: failure.map(|failure| plain_text(&failure["detail"])),
            ..Self::new(&result["product"], fields)
        }
    }
}

pub async fn home(State(store): State<Arc<Store>>) -> Response {
    page(render_home(&store).await)
}

async fn render_home(store: &Store) -> Result<String, Failure> {
    let metadata = store.read(|data| Ok(data.database.metadata().clone()));
    let batch = Batch {
        barcodes: EXAMPLES.map(str::to_owned).into(),
        fields: Some(vec!["name,image_url".into()]),
    };
    let answer = look_up(store, batch).await?;
    let results = answer["results"].as_array().into_iter().flatten();
    let home = Home {
        examples: results
            .map(|result| Row::of_result(result, "name"))
            .filter(|row| row.failure.is_none())
            .collect(),
        ..metadata.await?.into()
    };
    Ok(home.render().context("page is not renderable")?)
}

pub async fn search(
    State(store): State<Arc<Store>>,
    Query(question): Query<Question>,
) -> Response {
    let q = question.q.trim();
    if let Ok(gtin) = barcode::parse(q) {
        return Redirect::to(&format!("/{gtin}")).into_response();
    }
    if (7..13).contains(&q.len()) && q.bytes().all(|byte| byte.is_ascii_digit()) {
        return Redirect::to(&format!("/prefix?digits={q}")).into_response();
    }
    page(render_search(&store, question).await)
}

async fn render_search(store: &Store, question: Question) -> Result<String, Failure> {
    let Question { q, fields, .. } = question;
    let search = Search {
        q,
        limit: None,
        fields: Some(with_image(&fields)),
    };
    let answer = find_words(store, search).await?;
    render_list("/search", "q", &answer["q"], fields, &answer)
}

pub async fn prefix(
    State(store): State<Arc<Store>>,
    Query(question): Query<Question>,
) -> Response {
    page(render_prefix(&store, question).await)
}

async fn render_prefix(store: &Store, question: Question) -> Result<String, Failure> {
    let fields = question.fields;
    let page = Page {
        cursor: question.cursor,
        limit: None,
        fields: Some(with_image(&fields)),
    };
    let answer = find_prefix(store, question.digits, page).await?;
    render_list("/prefix", "digits", &answer["prefix"], fields, &answer)
}

fn render_list(
    path: &'static str,
    input: &'static str,
    question: &Value,
    fields: String,
    answer: &Value,
) -> Result<String, Failure> {
    let products = answer["products"].as_array().into_iter().flatten();
    let list = List {
        path,
        input,
        question: plain_text(question),
        rows: products.map(|product| Row::new(product, &fields)).collect(),
        fields,
        next_cursor: answer.get("next_cursor").map(plain_text),
    };
    Ok(list.render().context("page is not renderable")?)
}

pub async fn table(
    State(store): State<Arc<Store>>,
    Query(question): Query<Question>,
) -> Response {
    page(render_table(&store, question).await)
}

async fn render_table(store: &Store, question: Question) -> Result<String, Failure> {
    let Question {
        barcodes, fields, ..
    } = question;
    let separators = |letter: char| letter.is_whitespace() || ",;".contains(letter);
    let texts = barcodes.split(separators).filter(|text| !text.is_empty());
    let batch = Batch {
        barcodes: texts.map(str::to_owned).collect(),
        fields: Some(vec![with_image(&fields)]),
    };
    let answer = look_up(store, batch).await?;
    let results = answer["results"].as_array().into_iter().flatten();
    let list = List {
        path: "/table",
        input: "barcodes",
        question: barcodes,
        rows: results
            .map(|result| Row::of_result(result, &fields))
            .collect(),
        fields,
        next_cursor: None,
    };
    Ok(list.render().context("page is not renderable")?)
}

pub async fn product(
    State(store): State<Arc<Store>>,
    Path(text): Path<String>,
) -> Response {
    if text.contains(char::is_alphabetic) {
        return failure_page(Failure::unknown_page());
    }
    page(render_product(&store, &text).await)
}

pub async fn digital_link(Path(parts): Path<String>) -> Response {
    match barcode::parse(parts.split('/').next().unwrap_or_default()) {
        Ok(gtin) => Redirect::permanent(&format!("/{gtin}")).into_response(),
        Err(failure) => failure_page(failure),
    }
}

async fn render_product(store: &Store, text: &str) -> Result<String, Failure> {
    let gtin = barcode::parse(text)?;
    let answer = store.read(move |data| crate::find(data, gtin)).await?;
    let answer = answer.ok_or_else(|| barcode::unknown(gtin))?;

    let text = |field| answer.get(field).map(plain_text);
    let name = text("name").unwrap_or_else(|| gtin.to_string());
    let gtin = gtin.to_string();
    let known = ["brand", "quantity", "category"]
        .into_iter()
        .filter_map(text);
    let known: Vec<String> = known.collect();
    let description = format!("{name}, barcode {gtin}. {}", known.join(", "));
    let page = Product {
        title: shorten(&name, LONGEST_TITLE),
        description: shorten(&description, LONGEST_DESCRIPTION),
        path: format!("/{gtin}"),
        neighbours: (gtin.len() == 13).then(|| gtin[..NEIGHBOUR_DIGITS].into()),
        schema: schema(&answer).to_string().replace('<', "\\u003c"),
        brand: text("brand"),
        kind: text("generic_name").or(text("category")),
        quantity: text("quantity"),
        ingredients: text("ingredients"),
        image: image(answer.get("image_url")),
        company: answer.get("company").map(Company::from),
        nutrients: nutrients(&answer),
        facts: facts(&answer, |name| {
            let is_nutrient = name.ends_with("_per_100_grams");
            !is_nutrient && !SHOWN_ABOVE.contains(&name) && !DETAILS.contains(&name)
        }),
        details: facts(&answer, |name| DETAILS.contains(&name)),
        gtin,
        name,
    };
    Ok(page.render().context("page is not renderable")?)
}

impl From<&Value> for Company {
    fn from(company: &Value) -> Self {
        let text = |field| company.get(field).map(plain_text);
        let website = text("website").filter(|address| address.starts_with("http"));
        let host = website
            .iter()
            .filter_map(|address| address.split('/').nth(2));
        let place = ["address", "country"].into_iter().filter_map(text);
        Self {
            name: text("name").unwrap_or_default(),
            place: place.collect::<Vec<_>>().join(", "),
            host: host.collect(),
            website,
        }
    }
}

impl Nutrient {
    fn grams(&self) -> Option<f64> {
        (self.unit == "g").then_some(self.amount)
    }
}

fn nutrients(answer: &Map<String, Value>) -> Vec<Nutrient> {
    let others = answer.get("nutrients_per_100_grams");
    let others = others.and_then(Value::as_object).into_iter().flatten();
    let stated = answer
        .iter()
        .filter_map(|(name, value)| Some((name.strip_suffix("_per_100_grams")?, value)));
    let all = stated.chain(others.map(|(name, value)| (name.as_str(), value)));
    let nutrients = all.filter_map(|(name, value)| {
        let mut units = UNITS.iter();
        let (name, unit) =
            units.find_map(|(ending, unit)| Some((name.strip_suffix(ending)?, *unit)))?;
        Some(Nutrient {
            name: readable(name),
            amount: value.as_f64()?,
            unit,
        })
    });
    nutrients.collect()
}

fn facts(answer: &Map<String, Value>, is_wanted: impl Fn(&str) -> bool) -> Vec<Fact> {
    let fields = answer.iter().filter(|(name, _)| is_wanted(name));
    let facts = fields.map(|(name, value)| Fact {
        name: readable(name),
        value: plain_text(value),
    });
    facts.collect()
}

fn image(address: Option<&Value>) -> Option<String> {
    let address = address.map(plain_text);
    address.filter(|address| address.starts_with("https://"))
}

fn with_image(fields: &str) -> String {
    format!("{fields},image_url")
}

fn readable(name: &str) -> String {
    name.replace('_', " ")
}

fn shorten(text: &str, longest: usize) -> String {
    if text.chars().count() <= longest {
        return text.into();
    }
    text.chars().take(longest - 1).chain(['…']).collect()
}

fn schema(answer: &Map<String, Value>) -> Value {
    let mut product = json!({"@context": "https://schema.org", "@type": "Product"});
    for (name, field) in [
        ("gtin", "gtin"),
        ("name", "name"),
        ("description", "generic_name"),
        ("category", "category"),
        ("image", "image_url"),
        ("model", "model"),
        ("color", "color"),
        ("material", "material"),
        ("size", "size"),
    ] {
        if let Some(value) = answer.get(field) {
            product[name] = value.clone();
        }
    }
    for (name, kind) in [("brand", "Brand"), ("manufacturer", "Organization")] {
        if let Some(value) = answer.get(name) {
            product[name] = json!({"@type": kind, "name": value});
        }
    }
    product
}

fn plain_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.strip_prefix("en:").unwrap_or(text).into(),
        Value::Array(values) => {
            let texts: Vec<String> = values.iter().map(plain_text).collect();
            texts.join(", ")
        }
        Value::Object(label) if label.contains_key("id") => {
            let name = label.get("name").or(label.get("path"));
            plain_text(name.unwrap_or(&label["id"]))
        }
        Value::Object(values) => {
            let texts = values.iter().map(|(name, value)| {
                format!("{}: {}", readable(name), plain_text(value))
            });
            texts.collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

fn page(html: Result<String, Failure>) -> Response {
    match html {
        Ok(html) => Html(html).into_response(),
        Err(failure) => failure_page(failure),
    }
}

fn failure_page(failure: Failure) -> Response {
    let page = FailurePage {
        message: failure.message,
    };
    match page.render() {
        Ok(html) => {
            let headers = [(CACHE_CONTROL, "no-store")];
            (failure.status, headers, Html(html)).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

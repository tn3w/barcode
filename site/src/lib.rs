mod answer;
mod barcode;
mod failure;
mod fields;
mod filters;
mod markdown;
mod mcp;
mod pages;
mod store;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use axum::body::to_bytes;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use products::Gtin;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::failure::Failure;
use crate::fields::Fields;
use crate::store::Data;
pub use crate::store::Store;

const CACHE: HeaderValue = HeaderValue::from_static("public, max-age=3600");
const DESCRIPTION: &str = include_str!("openapi.json");
const LARGEST_REQUEST: usize = 16 << 10;
const LARGEST_BATCH: usize = 100;
const LARGEST_PAGE: usize = 100;
const RESULTS: usize = 20;
const LONGEST_QUESTION: usize = 200;
const PREFIX_LENGTHS: std::ops::RangeInclusive<usize> = 7..=13;

type Answer = Result<Json<Value>, Failure>;

pub fn router(store: Arc<Store>) -> Router {
    Router::new()
        .route("/", get(pages::home))
        .route("/{barcode}", get(pages::product))
        .route("/01/{*barcode}", get(pages::digital_link))
        .route("/api/gtin/{barcode}", get(product))
        .route("/api/prefix/{digits}", get(prefix))
        .route("/api/search", get(search))
        .route("/api/stats", get(statistics))
        .route("/search", get(pages::search))
        .route("/prefix", get(pages::prefix))
        .route("/table", get(pages::table))
        .route("/openapi.json", get(description))
        .layer(from_fn(add_cache))
        .layer(from_fn(markdown::answer))
        .route("/api/batch", post(batch))
        .layer(DefaultBodyLimit::max(LARGEST_REQUEST))
        .fallback(async || Failure::unknown_page())
        .route_service("/mcp", mcp::service(store.clone()))
        .with_state(store)
}

async fn add_cache(request: Request, next: Next) -> Result<Response, Failure> {
    let known = request.headers().get(IF_NONE_MATCH).cloned();
    let response = next.run(request).await;
    if !response.status().is_success() {
        return Ok(response);
    }

    let (mut parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX)
        .await
        .map_err(anyhow::Error::from)?;
    let mut hasher = DefaultHasher::new();
    body.hash(&mut hasher);
    let tag = format!("\"{:016x}\"", hasher.finish());

    let known = known.as_ref().and_then(|tags| tags.to_str().ok());
    let is_known = known.is_some_and(|tags| tags.contains(&tag));
    parts.headers.insert(CACHE_CONTROL, CACHE);
    let tag = HeaderValue::try_from(tag).map_err(anyhow::Error::from)?;
    parts.headers.insert(ETAG, tag);
    if is_known {
        return Ok((StatusCode::NOT_MODIFIED, parts.headers).into_response());
    }
    Ok((parts, body).into_response())
}

async fn product(
    State(store): State<Arc<Store>>,
    Path(text): Path<String>,
    selection: Result<Query<Selection>, QueryRejection>,
) -> Answer {
    let Query(selection) = selection.map_err(wrong_query)?;
    let gtin = barcode::parse(&text)?;
    let fields = Fields::parse(selection.fields.as_deref())?;
    let answer = store.read(move |data| find(data, gtin)).await?;
    let answer = answer.ok_or_else(|| barcode::unknown(gtin))?;
    Ok(Json(fields.select(answer)))
}

fn wrong_query(error: QueryRejection) -> Failure {
    Failure::invalid("invalid_request", error.body_text())
}

fn find(data: &Data, gtin: Gtin) -> anyhow::Result<Option<Map<String, Value>>> {
    if let Some(product) = data.database.lookup(gtin)? {
        return Ok(Some(answer::product(&product, &data.companies)));
    }
    let Some(unit) = gtin.unit_in_case() else {
        return Ok(None);
    };
    let unit = data.database.lookup(unit)?;
    Ok(unit.map(|unit| {
        let mut answer = answer::product(&unit, &data.companies);
        answer.insert("case_gtin".into(), gtin.to_string().into());
        answer
    }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Batch {
    #[schemars(description = "1 to 100 barcodes: EAN, UPC or GTIN")]
    barcodes: Vec<String>,
    #[schemars(description = "Names of the wanted fields, all if missing")]
    fields: Option<Vec<String>>,
}

async fn batch(
    State(store): State<Arc<Store>>,
    request: Result<Json<Batch>, JsonRejection>,
) -> Result<Response, Failure> {
    let Json(batch) = request
        .map_err(|error| Failure::invalid("invalid_request", error.body_text()))?;
    let answer = Json(look_up(&store, batch).await?);
    Ok(([(CACHE_CONTROL, "no-store")], answer).into_response())
}

async fn look_up(store: &Store, batch: Batch) -> Result<Value, Failure> {
    let Batch { barcodes, fields } = batch;
    let fields = Fields::parse(fields.map(|names| names.join(",")).as_deref())?;
    if barcodes.is_empty() || barcodes.len() > LARGEST_BATCH {
        let message = format!("Send 1 to {LARGEST_BATCH} barcodes.");
        return Err(Failure::invalid("invalid_request", message));
    }

    let results = store.read(move |data| {
        let results = barcodes.into_iter().map(|text| {
            let product = match barcode::parse(&text) {
                Ok(gtin) => find(data, gtin)?.ok_or(barcode::unknown(gtin)),
                Err(failure) => Err(failure),
            };
            Ok(match product {
                Ok(product) => {
                    json!({"barcode": text, "product": fields.select(product)})
                }
                Err(failure) => json!({"barcode": text, "failure": failure.json()}),
            })
        });
        results.collect::<anyhow::Result<Vec<Value>>>()
    });
    Ok(json!({"results": results.await?}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    cursor: Option<String>,
    limit: Option<usize>,
    fields: Option<String>,
}

#[derive(Deserialize)]
struct Selection {
    fields: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Search {
    #[schemars(description = "Words of the name or brand, all must occur")]
    q: String,
    #[schemars(description = "1 to 100 products, 20 if missing")]
    limit: Option<usize>,
    #[schemars(description = "Names of the wanted fields, separated by commas")]
    fields: Option<String>,
}

async fn search(
    State(store): State<Arc<Store>>,
    search: Result<Query<Search>, QueryRejection>,
) -> Answer {
    let Query(search) = search.map_err(wrong_query)?;
    Ok(Json(find_words(&store, search).await?))
}

async fn find_words(store: &Store, search: Search) -> Result<Value, Failure> {
    let fields = Fields::parse(search.fields.as_deref())?;
    let limit = read_limit(search.limit.unwrap_or(RESULTS))?;
    let question = search.q;
    if question.len() > LONGEST_QUESTION || ::search::words(&question).is_empty() {
        let message = "Send at least one word and at most 200 letters as q.";
        return Err(Failure::invalid("invalid_request", message));
    }
    let answers = store.search(question.clone(), limit).await?;
    let products = answers.into_iter().map(|answer| fields.select(answer));
    Ok(json!({"q": question, "products": products.collect::<Vec<_>>()}))
}

fn read_limit(limit: usize) -> Result<usize, Failure> {
    if !(1..=LARGEST_PAGE).contains(&limit) {
        let message = format!("The limit is 1 to {LARGEST_PAGE}.");
        return Err(Failure::invalid("invalid_request", message));
    }
    Ok(limit)
}

async fn prefix(
    State(store): State<Arc<Store>>,
    Path(digits): Path<String>,
    page: Result<Query<Page>, QueryRejection>,
) -> Answer {
    let Query(page) = page.map_err(wrong_query)?;
    Ok(Json(find_prefix(&store, digits, page).await?))
}

async fn find_prefix(
    store: &Store,
    digits: String,
    page: Page,
) -> Result<Value, Failure> {
    let fields = Fields::parse(page.fields.as_deref())?;
    let limit = read_limit(page.limit.unwrap_or(LARGEST_PAGE))?;
    let (mut first, last) = prefix_range(&digits)?;

    if let Some(cursor) = page.cursor {
        let cursor = Gtin::parse(&cursor).map(Gtin::number);
        let cursor = cursor.filter(|cursor| (first..=last).contains(cursor));
        let wrong = || Failure::invalid("invalid_cursor", "This cursor is wrong.");
        first = cursor.ok_or_else(wrong)? + 1;
    }

    let (answers, next_cursor) = store
        .read(move |data| {
            let mut products = data.database.range(first, last, limit + 1)?;
            let has_more = products.len() > limit;
            products.truncate(limit);

            let last = products.last().filter(|_| has_more);
            let next_cursor = last.map(|product| product.gtin.to_string());
            let answers = products
                .iter()
                .map(|product| fields.select(answer::product(product, &data.companies)));
            Ok((answers.collect::<Vec<_>>(), next_cursor))
        })
        .await?;

    let mut answer = json!({"prefix": digits, "products": answers});
    if let Some(cursor) = next_cursor {
        answer["next_cursor"] = cursor.into();
    }
    Ok(answer)
}

fn prefix_range(digits: &str) -> Result<(u64, u64), Failure> {
    let is_number = digits.bytes().all(|byte| byte.is_ascii_digit());
    if !is_number || !PREFIX_LENGTHS.contains(&digits.len()) {
        return Err(Failure::invalid(
            "invalid_prefix",
            "A prefix is the first 7 to 13 digits of a barcode with 13 digits.",
        ));
    }
    if digits.starts_with("978") || digits.starts_with("979") {
        let message = "These are books: look them up at https://shlf.bid";
        return Err(Failure::missing("book", message));
    }

    let first: u64 = format!("{digits:0<13}").parse().unwrap_or_default();
    let last: u64 = format!("{digits:9<13}").parse().unwrap_or_default();
    Ok((first, last))
}

async fn statistics(State(store): State<Arc<Store>>) -> Answer {
    let metadata = store.read(|data| Ok(data.database.metadata().clone()));
    Ok(Json(answer::statistics(&metadata.await?)))
}

async fn description() -> Response {
    let json = [(CONTENT_TYPE, "application/json")];
    (json, DESCRIPTION).into_response()
}

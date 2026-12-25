mod answer;
mod barcode;
mod failure;
mod markdown;
mod pages;
mod store;

use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::HeaderValue;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::middleware::{from_fn, map_response};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use products::Gtin;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::failure::Failure;
use crate::store::Data;
pub use crate::store::Store;

const CACHE: HeaderValue = HeaderValue::from_static("public, max-age=3600");
const LARGEST_REQUEST: usize = 16 << 10;
const LARGEST_BATCH: usize = 100;
const LARGEST_PAGE: usize = 100;
const PREFIX_LENGTHS: std::ops::RangeInclusive<usize> = 7..=13;

type Answer = Result<Json<Value>, Failure>;

pub fn router(store: Arc<Store>) -> Router {
    Router::new()
        .route("/", get(pages::home))
        .route("/{barcode}", get(pages::product))
        .route("/api/gtin/{barcode}", get(product))
        .route("/api/prefix/{digits}", get(prefix))
        .route("/api/stats", get(statistics))
        .route("/openapi.json", get(description))
        .layer(map_response(add_cache))
        .layer(from_fn(markdown::answer))
        .route("/api/batch", post(batch))
        .layer(DefaultBodyLimit::max(LARGEST_REQUEST))
        .fallback(async || Failure::missing("unknown_page", "This page does not exist."))
        .with_state(store)
}

async fn add_cache(mut response: Response) -> Response {
    if response.status().is_success() {
        response.headers_mut().insert(CACHE_CONTROL, CACHE);
    }
    response
}

async fn product(State(store): State<Arc<Store>>, Path(text): Path<String>) -> Answer {
    let gtin = barcode::parse(&text)?;
    let answer = store.read(move |data| find(data, gtin)).await?;
    let answer = answer.ok_or_else(|| barcode::unknown(gtin))?;
    Ok(Json(answer.into()))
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    barcodes: Vec<String>,
}

async fn batch(
    State(store): State<Arc<Store>>,
    request: Result<Json<Batch>, JsonRejection>,
) -> Result<Response, Failure> {
    let Json(Batch { barcodes }) = request
        .map_err(|error| Failure::invalid("invalid_request", error.body_text()))?;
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
                    json!({"barcode": text, "product": product})
                }
                Err(failure) => json!({"barcode": text, "failure": failure.json()}),
            })
        });
        results.collect::<anyhow::Result<Vec<Value>>>()
    });
    let answer = Json(json!({"results": results.await?}));
    Ok(([(CACHE_CONTROL, "no-store")], answer).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    cursor: Option<String>,
    limit: Option<usize>,
}

async fn prefix(
    State(store): State<Arc<Store>>,
    Path(digits): Path<String>,
    page: Result<Query<Page>, QueryRejection>,
) -> Answer {
    let Query(page) =
        page.map_err(|error| Failure::invalid("invalid_request", error.body_text()))?;
    let limit = page.limit.unwrap_or(LARGEST_PAGE).clamp(1, LARGEST_PAGE);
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
                .map(|product| answer::product(product, &data.companies));
            Ok((answers.collect::<Vec<_>>(), next_cursor))
        })
        .await?;

    let mut answer = json!({"prefix": digits, "products": answers});
    if let Some(cursor) = next_cursor {
        answer["next_cursor"] = cursor.into();
    }
    Ok(Json(answer))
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
    (json, include_str!("openapi.json")).into_response()
}

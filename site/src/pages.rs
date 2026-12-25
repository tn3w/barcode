use std::sync::Arc;

use anyhow::Context;
use askama::Template;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{Html, IntoResponse, Redirect, Response};
use database::Metadata;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::failure::Failure;
use crate::{Search, Store, answer, barcode, find_words, wrong_query};

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    products: u64,
    built: String,
    sources: Vec<(&'static str, &'static str)>,
}

#[derive(Template)]
#[template(path = "product.html")]
struct Product {
    gtin: String,
    title: String,
    schema: String,
    rows: Vec<(String, String)>,
}

#[derive(Template)]
#[template(path = "search.html")]
struct SearchPage {
    products: Vec<[String; 3]>,
}

#[derive(Template)]
#[template(path = "failure.html")]
struct FailurePage {
    message: String,
}

impl From<Metadata> for Home {
    fn from(metadata: Metadata) -> Self {
        let sources = metadata.sources.into_iter().map(answer::attribution);
        Self {
            products: metadata.products,
            built: metadata.built,
            sources: sources.collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct Question {
    barcode: Option<String>,
}

pub async fn home(
    State(store): State<Arc<Store>>,
    Query(question): Query<Question>,
) -> Response {
    if let Some(text) = question.barcode {
        return match barcode::parse(&text) {
            Ok(gtin) => Redirect::to(&format!("/{gtin}")).into_response(),
            Err(failure) => failure_page(failure),
        };
    }

    let metadata = store
        .read(|data| Ok(data.database.metadata().clone()))
        .await;
    let html = metadata.and_then(|metadata| Ok(Home::from(metadata).render()?));
    page(html.map_err(Failure::from))
}

pub async fn search(
    State(store): State<Arc<Store>>,
    search: Result<Query<Search>, QueryRejection>,
) -> Response {
    let search = match search {
        Ok(Query(search)) => search,
        Err(rejection) => return page(Err(wrong_query(rejection))),
    };
    if let Ok(gtin) = barcode::parse(&search.q) {
        return Redirect::to(&format!("/{gtin}")).into_response();
    }
    page(render_search(&store, search.q).await)
}

async fn render_search(store: &Store, q: String) -> Result<String, Failure> {
    let search = Search {
        q,
        limit: None,
        fields: None,
    };
    let answer = find_words(store, search).await?;
    let products = answer["products"].as_array().into_iter().flatten();
    let page = SearchPage {
        products: products
            .map(|product| {
                ["gtin", "name", "brand"]
                    .map(|field| product.get(field).map(plain_text).unwrap_or_default())
            })
            .collect(),
    };
    Ok(page.render().context("page is not renderable")?)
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

    let title = answer.get("name").and_then(Value::as_str);
    let page = Product {
        gtin: gtin.to_string(),
        schema: schema(&answer).to_string().replace('<', "\\u003c"),
        title: title.map_or_else(|| gtin.to_string(), str::to_owned),
        rows: answer
            .into_iter()
            .map(|(name, value)| (name.replace('_', " "), plain_text(&value)))
            .collect(),
    };
    Ok(page.render().context("page is not renderable")?)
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
        Value::String(text) => text.clone(),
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
                format!("{}: {}", name.replace('_', " "), plain_text(value))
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

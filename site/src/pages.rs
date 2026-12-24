use std::sync::Arc;

use anyhow::Context;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{Html, IntoResponse, Redirect, Response};
use database::Metadata;
use serde::Deserialize;
use serde_json::Value;

use crate::failure::Failure;
use crate::{Store, answer, barcode};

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
    title: String,
    rows: Vec<(String, String)>,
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

    let metadata = store.read(|database| Ok(database.metadata().clone())).await;
    let html = metadata.and_then(|metadata| Ok(Home::from(metadata).render()?));
    page(html.map_err(Failure::from))
}

pub async fn product(
    State(store): State<Arc<Store>>,
    Path(text): Path<String>,
) -> Response {
    page(render_product(&store, &text).await)
}

async fn render_product(store: &Store, text: &str) -> Result<String, Failure> {
    let gtin = barcode::parse(text)?;
    let product = store.read(move |database| database.lookup(gtin)).await?;
    let answer = answer::product(&product.ok_or_else(|| barcode::unknown(gtin))?);

    let title = answer.get("name").and_then(Value::as_str);
    let page = Product {
        title: title.map_or_else(|| gtin.to_string(), str::to_owned),
        rows: answer
            .into_iter()
            .map(|(name, value)| (name.replace('_', " "), plain_text(&value)))
            .collect(),
    };
    Ok(page.render().context("page is not renderable")?)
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

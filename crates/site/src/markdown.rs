use axum::body::to_bytes;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::header::{ACCEPT, CONTENT_LENGTH, CONTENT_TYPE};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use htmd::HtmlToMarkdown;

use crate::failure::Failure;

const SITE: &str = "https://barcode.tn3w.dev";
const MARKDOWN: HeaderValue = HeaderValue::from_static("text/markdown; charset=utf-8");

pub async fn answer(request: Request, next: Next) -> Result<Response, Failure> {
    let accepted = request.headers().get(ACCEPT);
    let accepted = accepted.and_then(|kinds| kinds.to_str().ok());
    let is_wanted = accepted.is_some_and(|kinds| kinds.contains("text/markdown"));

    let response = next.run(request).await;
    let kind = response.headers().get(CONTENT_TYPE);
    let is_page = kind.is_some_and(|kind| kind.as_bytes().starts_with(b"text/html"));
    if !is_wanted || !is_page {
        return Ok(response);
    }

    let (mut parts, body) = response.into_parts();
    let page = to_bytes(body, usize::MAX)
        .await
        .map_err(anyhow::Error::from)?;
    let markdown = from_html(&String::from_utf8_lossy(&page))?;
    parts.headers.remove(CONTENT_LENGTH);
    parts.headers.insert(CONTENT_TYPE, MARKDOWN);
    Ok((parts, markdown).into_response())
}

fn from_html(page: &str) -> anyhow::Result<String> {
    let skipped = vec!["head", "header", "form", "script", "button"];
    let converter = HtmlToMarkdown::builder().skip_tags(skipped).build();
    let markdown = converter.convert(page)?;
    Ok(markdown.replace("](/", &format!("]({SITE}/")))
}

use axum::Json;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

#[derive(Debug)]
pub struct Failure {
    pub status: StatusCode,
    pub error: &'static str,
    pub message: String,
}

impl Failure {
    pub fn invalid(error: &'static str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            error,
            message: message.into(),
        }
    }

    pub fn missing(error: &'static str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            error,
            message: message.into(),
        }
    }

    pub fn json(&self) -> Value {
        json!({"error": self.error, "message": self.message})
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        eprintln!("{error:#}");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: "internal_error",
            message: "The database could not be read.".into(),
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let headers = [(CACHE_CONTROL, "no-store")];
        (self.status, headers, Json(self.json())).into_response()
    }
}

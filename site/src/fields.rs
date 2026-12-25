use std::sync::LazyLock;

use serde_json::{Map, Value};

use crate::DESCRIPTION;
use crate::failure::Failure;

static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let description: Value = serde_json::from_str(DESCRIPTION).unwrap_or_default();
    let fields = &description["components"]["schemas"]["Product"]["properties"];
    let fields = fields.as_object().into_iter().flatten();
    fields.map(|(name, _)| name.clone()).collect()
});

pub struct Fields(Option<Vec<String>>);

impl Fields {
    pub fn parse(names: Option<&str>) -> Result<Self, Failure> {
        let Some(names) = names else {
            return Ok(Self(None));
        };
        let names: Vec<String> =
            names.split(',').map(|name| name.trim().into()).collect();
        if let Some(unknown) = names.iter().find(|name| !NAMES.contains(name)) {
            let message = format!("There is no field {unknown:?}, see /openapi.json.");
            return Err(Failure::invalid("invalid_request", message));
        }
        Ok(Self(Some(names)))
    }

    pub fn select(&self, mut answer: Map<String, Value>) -> Value {
        if let Some(names) = &self.0 {
            answer.retain(|name, _| name == "gtin" || names.contains(name));
        }
        answer.into()
    }
}

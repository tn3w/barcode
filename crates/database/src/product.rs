use std::collections::{BTreeMap, BTreeSet};

use products::{Field, Gtin, Source};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub gtin: Gtin,
    pub month: Option<String>,
    pub website: Option<String>,
    pub confidence: Confidence,
    pub sources: BTreeSet<Source>,
    pub fields: BTreeMap<Field, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    pub built: String,
    pub products: u64,
    pub products_per_source: BTreeMap<Source, u64>,
    pub sources: Vec<Source>,
    pub fields: Vec<Field>,
}

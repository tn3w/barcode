use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Gtin;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub gtin: Gtin,
    pub source: Source,
    pub month: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    pub fields: BTreeMap<Field, String>,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    OpenFacts,
    Crawler,
    CommonCrawl,
    Nudger,
    FoodDataCentral,
    MedicalDevices,
    PriceLists,
    ClothingLabels,
    Medicines,
    SupplementLabels,
    EnergyStar,
    EuEcolabel,
    Discogs,
    OpenProductData,
    Bnf,
    Musicbrainz,
    EuMedicalDevices,
    ArgentinePrices,
    SafetyGate,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Name,
    Language,
    Brand,
    Manufacturer,
    Model,
    Category,
    Quantity,
    Weight,
    Width,
    Height,
    Depth,
    Color,
    Size,
    Material,
    Audience,
    Origin,
    Image,
    Ingredients,
    Allergens,
    Labels,
    Packaging,
    NutriScore,
    NovaGroup,
    EnergyKcal,
    Fat,
    SaturatedFat,
    Carbohydrates,
    Sugars,
    Fiber,
    Proteins,
    Salt,
}

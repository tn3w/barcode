use std::collections::BTreeMap;
use std::fmt;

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
    ProductRecalls,
    Uhtt,
    Pricelists,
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
    PackagingShapes,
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
    GenericName,
    CategoryId,
    Countries,
    ProducerCodes,
    ServingSize,
    Nutrients,
    NutriScorePoints,
    GreenScore,
    Additives,
    Traces,
    IngredientAnalysis,
    PackagingMaterials,
    MonthsAfterOpening,
    FirstMonth,
    Websites,
    FieldSources,
}

impl fmt::Display for Field {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.serialize(formatter)
    }
}

impl fmt::Display for Source {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.serialize(formatter)
    }
}

impl Field {
    pub fn is_list(self) -> bool {
        matches!(
            self,
            Self::Allergens
                | Self::Labels
                | Self::PackagingShapes
                | Self::PackagingMaterials
                | Self::Countries
                | Self::ProducerCodes
                | Self::Nutrients
                | Self::Additives
                | Self::Traces
                | Self::IngredientAnalysis
        )
    }
}

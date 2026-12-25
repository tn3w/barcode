use std::collections::HashMap;

use anyhow::Result;
use database::Database;
use products::{Field, Source, issuing_country};

use crate::names::{is_brand, normalize};

pub const HOME_SHARE: f64 = 0.3;
const OTHER_SHARE: f64 = 0.3;

#[derive(Default)]
pub struct Survey {
    pub brands: HashMap<String, Occurrence>,
    pub manufacturers: HashMap<String, Occurrence>,
}

#[derive(Default)]
pub struct Occurrence {
    products: u32,
    on_music: u32,
    by_other_manufacturers: u32,
    countries: HashMap<&'static str, u32>,
}

impl Survey {
    pub fn of(database: &Database) -> Result<Self> {
        let mut survey = Self::default();
        let mut normalized = HashMap::new();

        for product in database.products() {
            let product = product?;
            let country = issuing_country(product.gtin).map(|country| country.codes);
            let mut name = |field| {
                let text = product.fields.get(&field)?;
                if !normalized.contains_key(text) {
                    normalized.insert(text.clone(), normalize(text));
                }
                normalized.get(text).cloned()
            };
            let brand = name(Field::Brand);
            let manufacturer = name(Field::Manufacturer);

            if let Some(brand) = &brand {
                let is_other = manufacturer
                    .as_ref()
                    .is_some_and(|name| !name.contains(brand));
                let occurrence = survey.brands.entry(brand.clone()).or_default();
                occurrence.count(country);
                let is_music = [Source::Discogs, Source::Musicbrainz]
                    .iter()
                    .any(|source| product.sources.contains(source));
                occurrence.on_music += u32::from(is_music);
                occurrence.by_other_manufacturers += u32::from(is_other);
            }
            if let Some(manufacturer) = manufacturer {
                survey
                    .manufacturers
                    .entry(manufacturer)
                    .or_default()
                    .count(country);
            }
        }
        survey.brands.retain(|name, _| is_brand(name));
        survey.manufacturers.retain(|name, _| is_brand(name));
        Ok(survey)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.brands.contains_key(name) || self.manufacturers.contains_key(name)
    }
}

impl Occurrence {
    pub fn count(&mut self, country: Option<&'static str>) {
        self.products += 1;
        *self
            .countries
            .entry(country.unwrap_or_default())
            .or_default() += 1;
    }

    pub fn has_other_manufacturers(&self) -> bool {
        f64::from(self.by_other_manufacturers) >= f64::from(self.products) * OTHER_SHARE
    }

    pub fn is_music(&self) -> bool {
        self.on_music * 2 > self.products
    }

    pub fn products(&self) -> u32 {
        self.products
    }

    pub fn share_registered_in(&self, country: &str) -> f64 {
        let products: u32 = self
            .countries
            .iter()
            .filter(|(codes, _)| codes.split(' ').any(|code| code == country))
            .map(|(_, products)| products)
            .sum();
        f64::from(products) / f64::from(self.products.max(1))
    }
}

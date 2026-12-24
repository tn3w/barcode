use std::collections::BTreeMap;

use anyhow::Result;
use products::LABELS;
use serde::Deserialize;
use ureq::Agent;

use crate::download::fetch;

const ADDRESS: &str = "https://static.openfoodfacts.org/data/taxonomies";

type Translations = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    name: Translations,
    country_code_2: Option<Translations>,
}

#[derive(Default)]
pub struct Taxonomy(BTreeMap<String, String>);

impl Taxonomy {
    pub fn download(agent: &Agent, name: &str) -> Result<Self> {
        Self::parse(&fetch(agent, &format!("{ADDRESS}/{name}.json"))?)
    }

    pub fn parse(json: &[u8]) -> Result<Self> {
        let entries: BTreeMap<String, Entry> = serde_json::from_slice(json)?;
        let mut identifiers = BTreeMap::new();

        for (tag, entry) in entries {
            let country = entry.country_code_2.and_then(|mut code| code.remove("en"));
            let identifier = country.unwrap_or_else(|| tag.clone());

            for name in entry.name.values() {
                identifiers
                    .entry(hyphenate(name))
                    .or_insert_with(|| identifier.clone());
            }
            identifiers.insert(tag, identifier);
        }
        Ok(Self(identifiers))
    }

    pub fn with_known_labels(mut self) -> Self {
        for (identifier, label) in LABELS.iter() {
            for name in label.synonyms.iter().chain([identifier]) {
                self.0.insert((*name).into(), (*identifier).into());
            }
        }
        self
    }

    pub fn find(&self, tag: &str) -> Option<&str> {
        let tag = hyphenate(tag);
        let name = tag.split_once(':').map_or(tag.as_str(), |(_, name)| name);
        let identifier = self.0.get(&tag).or_else(|| self.0.get(name))?;
        Some(identifier)
    }
}

pub fn hyphenate(text: &str) -> String {
    text.trim().to_lowercase().replace([' ', '_'], "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_tags_names_and_synonyms() {
        let labels = r#"{
            "en:organic":{"name":{"en":"Organic","de":"Bio"}},
            "de:haltungsform-2-stall-platz":{"name":{"xx":"Haltungsform 2"}}}"#;
        let labels = Taxonomy::parse(labels.as_bytes()).unwrap();
        let labels = labels.with_known_labels();

        assert_eq!(labels.find("en:organic"), Some("en:organic"));
        assert_eq!(labels.find("de:Bio"), Some("en:organic"));
        assert_eq!(
            labels.find("de:Haltungsform-2-stallhaltungplus"),
            Some("de:haltungsform-2-stall-platz")
        );
        assert_eq!(labels.find("de:Frühstück"), None);
    }

    #[test]
    fn countries_become_codes() {
        let countries =
            r#"{"en:france":{"name":{"en":"France"},"country_code_2":{"en":"FR"}}}"#;
        let countries = Taxonomy::parse(countries.as_bytes()).unwrap();
        assert_eq!(countries.find("en:france"), Some("FR"));
    }
}

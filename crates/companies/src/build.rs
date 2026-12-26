use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;

use anyhow::Result;
use database::{Database, Product};
use jiff::Timestamp;
use products::Field;
use serde_json::value::to_raw_value;

use crate::Companies;
use crate::company::Company;
use crate::names::{is_brand, normalize, shares_a_word};
use crate::prefixes::{Prefix, find_prefixes, payload};
use crate::registers::Registers;
use crate::survey::{HOME_SHARE, Occurrence, Survey};
use crate::wikidata::Wikidata;

const COMPRESSION: i32 = 19;
const OWNED_BY_REGION: [&str; 15] = [
    "7 up",
    "7up",
    "budweiser",
    "cadbury",
    "canada dry",
    "corona",
    "dr pepper",
    "kit kat",
    "kitkat",
    "merck",
    "pepsodent",
    "persil",
    "philadelphia",
    "schweppes",
    "surf",
];
const FOREIGN_TO_MUSIC: [&str; 9] = [
    "automotive",
    "electricity",
    "estate",
    "food",
    "petroleum",
    "semiconductor",
    "software",
    "telephony",
    "textile",
];

#[derive(Default)]
struct Directory {
    companies: Vec<Company>,
    positions: HashMap<String, u32>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Owner {
    Company(u32),
    Brand(String),
}

pub fn build(database: &Database, output: &Path) -> Result<()> {
    let survey = Survey::of(database)?;
    let wikidata = Wikidata::collect(|name| survey.brands.contains_key(name))?;
    let leis: HashSet<String> = wikidata
        .companies()
        .filter_map(|company| company.lei.clone())
        .collect();
    let registers = Registers::collect(|name| survey.contains(name), &leis)?;
    let by_lei: HashMap<&str, &Company> = wikidata
        .companies()
        .filter_map(|company| Some((company.lei.as_deref()?, company)))
        .collect();

    let from_registers = |name: &str, occurrence: &Occurrence| {
        let company = registers.find(name, |country| {
            occurrence.share_registered_in(country) >= HOME_SHARE
        })?;
        let lei = company.lei.as_deref().unwrap_or_default();
        let known = by_lei.get(lei).map(|known| (*known).clone());
        Some(company.completed_by(known.unwrap_or_default()))
    };
    let namesakes = |name: &str| registers.namesakes.get(name).copied().unwrap_or(0);
    let mut directory = Directory::default();
    let mut manufacturers = HashMap::new();
    let mut brands = HashMap::new();

    for (name, occurrence) in &survey.manufacturers {
        if let Some(company) = from_registers(name, occurrence) {
            manufacturers.insert(name.as_str().into(), directory.add(company));
        }
    }
    for (name, occurrence) in &survey.brands {
        if OWNED_BY_REGION.contains(&name.as_str()) {
            continue;
        }
        let known = wikidata
            .find(name, occurrence, namesakes(name))
            .map(|company| with_register(company, occurrence, &registers));
        let company = known.or_else(|| from_registers(name, occurrence));
        let is_plausible =
            |company: &Company| !occurrence.is_music() || !is_foreign_to_music(company);
        if let Some(company) = company.filter(is_plausible) {
            brands.insert(name.as_str().into(), directory.add(company));
        }
    }

    let mut companies = Companies {
        built: Timestamp::now().strftime("%F").to_string(),
        companies: Vec::new(),
        manufacturers,
        brands,
        prefixes: Vec::new(),
    };
    let mut spellings = HashMap::new();
    let owned = database.products().filter_map(|product| match product {
        Ok(product) => owner(&companies, &product, &mut spellings).map(Ok),
        Err(error) => Some(Err(error)),
    });
    for Prefix { first, last, owner } in find_prefixes(owned)? {
        let position = match owner {
            Owner::Company(position) => position,
            Owner::Brand(name) => directory.add(Company {
                name: spellings[&name].clone(),
                ..Company::default()
            }),
        };
        companies.prefixes.push((first, last, position));
    }

    let values = directory.companies.iter().map(to_raw_value);
    companies.companies = values.collect::<Result<_, _>>()?;
    println!(
        "{} companies, {} manufacturers, {} brands, {} prefixes",
        companies.companies.len(),
        companies.manufacturers.len(),
        companies.brands.len(),
        companies.prefixes.len()
    );
    companies.write(output)
}

fn with_register(
    company: &Company,
    occurrence: &Occurrence,
    registers: &Registers,
) -> Company {
    let lei = company.lei.as_ref();
    let Some(entity) = lei.and_then(|lei| registers.by_lei.get(lei)) else {
        return company.clone();
    };
    let entity_country = entity.country.as_deref().unwrap_or_default();
    let is_same_country = match &company.country {
        Some(country) => country == entity_country,
        None => occurrence.share_registered_in(entity_country) >= HOME_SHARE,
    };
    if is_same_country && shares_a_word(&entity.name, &company.name) {
        return entity.clone().completed_by(company.clone());
    }
    Company {
        lei: None,
        ..company.clone()
    }
}

fn is_foreign_to_music(company: &Company) -> bool {
    let industry = company.industry.as_deref().unwrap_or_default();
    FOREIGN_TO_MUSIC
        .iter()
        .any(|foreign| industry.contains(foreign))
}

fn owner(
    companies: &Companies,
    product: &Product,
    spellings: &mut HashMap<String, String>,
) -> Option<(u64, Owner)> {
    let payload = payload(product.gtin)?;
    if let Some((_, position)) = companies.find_by_name(product) {
        return Some((payload, Owner::Company(position)));
    }

    let brand = product.fields.get(&Field::Brand);
    let text = brand.or(product.fields.get(&Field::Manufacturer))?;
    let name = normalize(text);
    if !is_brand(&name) {
        return None;
    }
    spellings
        .entry(name.clone())
        .or_insert_with(|| text.clone());
    Some((payload, Owner::Brand(name)))
}

fn identities(company: &Company) -> Vec<String> {
    let name = normalize(&company.name);
    let ids = [&company.lei, &company.wikidata].into_iter().flatten();
    let mut identities: Vec<String> = ids.cloned().collect();

    if let Some(host) = host(company) {
        identities.push(format!("{name} at {host}"));
    }
    if company.country.is_some() || identities.is_empty() {
        identities.push(format!("{name} {:?}", company.country));
    }
    identities
}

fn host(company: &Company) -> Option<&str> {
    let host = company.website.as_deref()?.split('/').nth(2)?;
    Some(host.trim_start_matches("www."))
}

fn differ(left: Option<&str>, right: Option<&str>) -> bool {
    left.zip(right).is_some_and(|(left, right)| left != right)
}

impl Directory {
    fn add(&mut self, mut company: Company) -> u32 {
        company.name = company.name.trim().to_owned();
        let identities = identities(&company);
        let known = identities
            .iter()
            .filter_map(|name| self.positions.get(name));
        let known = known.copied().find(|position| {
            let other = &self.companies[*position as usize];
            !differ(company.lei.as_deref(), other.lei.as_deref())
                && !differ(host(&company), host(other))
        });

        let position = known.unwrap_or(self.companies.len() as u32);
        match known {
            Some(position) => {
                let known = &mut self.companies[position as usize];
                *known = std::mem::take(known).completed_by(company);
            }
            None => self.companies.push(company),
        }
        for identity in identities {
            self.positions.entry(identity).or_insert(position);
        }
        position
    }
}

impl Companies {
    fn write(&self, path: &Path) -> Result<()> {
        let mut file = zstd::Encoder::new(File::create(path)?, COMPRESSION)?;
        serde_json::to_writer(&mut file, self)?;
        file.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn company(name: &str, lei: &str, website: &str) -> Company {
        let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        Company {
            name: name.into(),
            country: Some("DE".into()),
            website: text(website),
            lei: text(lei),
            ..Company::default()
        }
    }

    #[test]
    fn spellings_of_one_company_are_joined() {
        let mut directory = Directory::default();
        let website = "https://www.beiersdorf.com";
        let first = directory.add(company("Beiersdorf Aktiengesellschaft", "L4", ""));
        assert_eq!(directory.add(company("BEIERSDORF AG", "", website)), first);
        assert_eq!(directory.companies[0].website.as_deref(), Some(website));
        assert_ne!(directory.add(company("Beiersdorf AG", "L5", "")), first);
    }
}

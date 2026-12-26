use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Read};

use anyhow::{Context, Result};
use csv::StringRecord;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sources::download::{Download, agent, fetch};
use zip::read::read_zipfile_from_stream;

use crate::company::{Company, address, text, website};
use crate::names::{has_legal_form, normalize};

const GLEIF: &str = "https://goldencopy.gleif.org/api/v2/golden-copies/publishes/latest";
const EUDAMED: &str = "https://api.datalake.sante.service.ec.europa.eu/eudamed/actors\
                       ?format=json&api-version=v1.0";
const FDA: &str = "https://api.fda.gov/download.json";
const VAT_LENGTHS: std::ops::RangeInclusive<usize> = 10..=14;

type Named = HashMap<String, Vec<Company>>;

pub struct Registers {
    pub by_lei: HashMap<String, Company>,
    pub namesakes: HashMap<String, u32>,
    legal_entities: Named,
    medical: [Named; 2],
}

impl Registers {
    pub fn collect(
        is_wanted: impl Fn(&str) -> bool,
        leis: &HashSet<String>,
    ) -> Result<Self> {
        let files: GleifFiles = read_json(GLEIF)?;
        let parents = unzip(&files.data.rr.full_file.csv.url, read_parents)?;
        let mut namesakes = HashMap::new();
        let entities = unzip(&files.data.lei2.full_file.csv.url, |table| {
            read_entities(table, &parents, &is_wanted, leis, &mut namesakes)
        })?;

        let mut legal_entities = Named::new();
        for company in &entities {
            add(&mut legal_entities, &is_wanted, company.clone());
        }
        let by_lei = entities
            .into_iter()
            .filter_map(|company| Some((company.lei.clone()?, company)));

        Ok(Self {
            by_lei: by_lei.collect(),
            namesakes,
            legal_entities,
            medical: [collect_eudamed(&is_wanted)?, collect_fda(&is_wanted)?],
        })
    }

    pub fn find(&self, name: &str, is_home: impl Fn(&str) -> bool) -> Option<Company> {
        if !has_legal_form(name) {
            return None;
        }

        let entity = self
            .legal_entities
            .get(name)
            .and_then(|found| match &found[..] {
                [company] => Some(company),
                _ => None,
            });
        let medical = self.medical.iter().filter_map(|register| {
            let companies = register.get(name)?;
            has_one_country(companies).then_some(&companies[0])
        });
        let medical: Vec<&Company> = medical.collect();

        let is_certain = !medical.is_empty()
            || entity
                .is_some_and(|entity| entity.country.as_deref().is_some_and(is_home));
        let found: Vec<Company> = entity.into_iter().chain(medical).cloned().collect();
        if !is_certain || !has_one_country(&found) {
            return None;
        }
        found.into_iter().reduce(Company::completed_by)
    }
}

fn has_one_country(companies: &[Company]) -> bool {
    companies
        .iter()
        .all(|company| company.country == companies[0].country)
}

fn add(named: &mut Named, is_wanted: impl Fn(&str) -> bool, company: Company) {
    let name = normalize(&company.name);
    if has_legal_form(&name) && is_wanted(&name) {
        named.entry(name).or_default().push(company);
    }
}

fn read_json<Answer: DeserializeOwned>(address: &str) -> Result<Answer> {
    Ok(serde_json::from_slice(&fetch(&agent(), address)?)?)
}

fn unzip<Answer>(
    address: &str,
    read: impl FnOnce(&mut dyn Read) -> Result<Answer>,
) -> Result<Answer> {
    eprintln!("reading {address}");
    let mut archive = BufReader::new(Download::open(&agent(), address)?);
    let file = read_zipfile_from_stream(&mut archive)?.context("empty archive")?;
    read(&mut BufReader::new(file)).with_context(|| address.to_owned())
}

#[derive(Deserialize)]
struct GleifFiles {
    data: GleifData,
}

#[derive(Deserialize)]
struct GleifData {
    lei2: GleifFile,
    rr: GleifFile,
}

#[derive(Deserialize)]
struct GleifFile {
    full_file: GleifFormats,
}

#[derive(Deserialize)]
struct GleifFormats {
    csv: File,
}

#[derive(Deserialize)]
struct File {
    #[serde(alias = "file")]
    url: String,
}

#[derive(Deserialize)]
struct Relation {
    #[serde(rename = "Relationship.StartNode.NodeID")]
    child: String,
    #[serde(rename = "Relationship.EndNode.NodeID")]
    parent: String,
    #[serde(rename = "Relationship.RelationshipType")]
    kind: String,
    #[serde(rename = "Relationship.RelationshipStatus")]
    status: String,
}

fn read_parents(table: &mut dyn Read) -> Result<HashMap<String, String>> {
    let mut parents = HashMap::new();
    for relation in csv::Reader::from_reader(table).into_deserialize() {
        let relation: Relation = relation?;
        if relation.kind == "IS_DIRECTLY_CONSOLIDATED_BY" && relation.status == "ACTIVE" {
            parents.insert(relation.child, relation.parent);
        }
    }
    Ok(parents)
}

fn read_entities(
    table: &mut dyn Read,
    parents: &HashMap<String, String>,
    is_wanted: impl Fn(&str) -> bool,
    leis: &HashSet<String>,
    namesakes: &mut HashMap<String, u32>,
) -> Result<Vec<Company>> {
    let mut table = csv::Reader::from_reader(table);
    let headers = table.headers()?.clone();
    let column = |name: &str| {
        let position = headers.iter().position(|header| header == name);
        position.with_context(|| format!("no column {name}"))
    };
    let lei = column("LEI")?;
    let name = column("Entity.LegalName")?;
    let street = column("Entity.HeadquartersAddress.FirstAddressLine")?;
    let postal_code = column("Entity.HeadquartersAddress.PostalCode")?;
    let city = column("Entity.HeadquartersAddress.City")?;
    let country = column("Entity.HeadquartersAddress.Country")?;
    let number = column("Entity.RegistrationAuthority.RegistrationAuthorityEntityID")?;
    let category = column("Entity.EntityCategory")?;
    let status = column("Entity.EntityStatus")?;

    let parent_leis: HashSet<&String> = parents.values().collect();
    let mut parent_names = HashMap::new();
    let mut companies = Vec::new();
    let mut row = StringRecord::new();

    while table.read_record(&mut row)? {
        if parent_leis.contains(&row[lei].to_owned()) {
            parent_names.insert(row[lei].to_owned(), row[name].to_owned());
        }
        let is_company = &row[category] == "GENERAL" && &row[status] == "ACTIVE";
        let normalized = normalize(&row[name]);
        for start in starts(&normalized).filter(|start| is_wanted(start)) {
            *namesakes.entry(start.to_owned()).or_default() += 1;
        }
        let is_known = leis.contains(&row[lei]) || is_wanted(&normalized);
        if !is_company || !is_known {
            continue;
        }

        let place = format!("{} {}", &row[postal_code], &row[city]);
        companies.push(Company {
            name: row[name].to_owned(),
            country: text(&row[country]),
            address: address(&[&row[street], &place]),
            lei: text(&row[lei]),
            register_number: text(&row[number]),
            ..Company::default()
        });
    }

    for company in &mut companies {
        let parent = company.lei.as_ref().and_then(|lei| parents.get(lei));
        company.parent = parent.and_then(|lei| parent_names.get(lei)).cloned();
    }
    Ok(companies)
}

fn starts(name: &str) -> impl Iterator<Item = &str> {
    let spaces = name.match_indices(' ').map(|(position, _)| position);
    spaces.chain([name.len()]).map(|end| &name[..end])
}

#[derive(Deserialize)]
struct Actors {
    value: Vec<Actor>,
    #[serde(rename = "nextLink")]
    next: Option<String>,
}

#[derive(Deserialize)]
struct Actor {
    #[serde(rename = "NAME")]
    name: String,
    #[serde(rename = "EUROPEAN_VAT_NUMBER")]
    vat_number: Option<String>,
    #[serde(rename = "ACT_COUNTRY_ISO2_CODE")]
    country: Option<String>,
    #[serde(rename = "ACT_WEBSITE")]
    website: Option<String>,
    #[serde(rename = "ACT_ADDR_STREET_NAME")]
    street: Option<String>,
    #[serde(rename = "ACT_ADDR_BUILDING_NUMBER")]
    building: Option<String>,
    #[serde(rename = "ACT_ADDR_POSTAL_ZONE")]
    postal_code: Option<String>,
    #[serde(rename = "ACT_ADDR_CITY_NAME")]
    city: Option<String>,
}

fn collect_eudamed(is_wanted: impl Fn(&str) -> bool) -> Result<Named> {
    let mut named = Named::new();
    let mut next = Some(EUDAMED.to_owned());

    while let Some(page) = next {
        let actors: Actors = read_json(&page)?;
        for actor in actors.value {
            add(&mut named, &is_wanted, actor.into());
        }
        next = actors.next;
    }
    Ok(named)
}

impl From<Actor> for Company {
    fn from(actor: Actor) -> Self {
        let [street, building, postal_code, city] =
            [actor.street, actor.building, actor.postal_code, actor.city]
                .map(Option::unwrap_or_default);
        let vat_number = actor.vat_number.as_deref();

        Self {
            name: actor.name,
            address: address(&[
                &format!("{street} {building}"),
                &format!("{postal_code} {city}"),
            ]),
            website: actor.website.as_deref().and_then(website),
            vat_number: vat_number.and_then(|n| vat(n, actor.country.as_deref()?)),
            country: actor.country,
            ..Self::default()
        }
    }
}

fn vat(number: &str, country: &str) -> Option<String> {
    let number: String = number.chars().filter(char::is_ascii_alphanumeric).collect();
    let number = number.to_uppercase();
    let is_valid = number.starts_with(country)
        && VAT_LENGTHS.contains(&number.len())
        && number.bytes().skip(4).any(|byte| byte.is_ascii_digit());
    is_valid.then_some(number)
}

#[derive(Deserialize)]
struct FdaFiles {
    results: FdaResults,
}

#[derive(Deserialize)]
struct FdaResults {
    device: FdaDevice,
}

#[derive(Deserialize)]
struct FdaDevice {
    registrationlisting: FdaListing,
}

#[derive(Deserialize)]
struct FdaListing {
    partitions: Vec<File>,
}

#[derive(Deserialize)]
struct Establishments {
    results: Vec<Establishment>,
}

#[derive(Deserialize)]
struct Establishment {
    registration: Registration,
}

#[derive(Deserialize)]
struct Registration {
    name: Option<String>,
    address_line_1: Option<String>,
    city: Option<String>,
    state_code: Option<String>,
    zip_code: Option<String>,
    iso_country_code: Option<String>,
    owner_operator: Option<Owner>,
}

#[derive(Deserialize)]
struct Owner {
    firm_name: Option<String>,
    contact_address: Option<OwnerAddress>,
}

#[derive(Deserialize)]
struct OwnerAddress {
    address_1: Option<String>,
    city: Option<String>,
    state_code: Option<String>,
    postal_code: Option<String>,
    iso_country_code: Option<String>,
}

fn collect_fda(is_wanted: impl Fn(&str) -> bool) -> Result<Named> {
    let files: FdaFiles = read_json(FDA)?;
    let mut owners = Named::new();
    let mut establishments = Named::new();

    for file in files.results.device.registrationlisting.partitions {
        let list: Establishments =
            unzip(&file.url, |json| Ok(serde_json::from_reader(json)?))?;

        for Establishment { registration } in list.results {
            let (owner, establishment) = registration.companies();
            for (named, company) in
                [(&mut owners, owner), (&mut establishments, establishment)]
            {
                if let Some(company) = company {
                    add(named, &is_wanted, company);
                }
            }
        }
    }

    for (name, companies) in establishments {
        owners.entry(name).or_insert(companies);
    }
    Ok(owners)
}

impl Registration {
    fn companies(self) -> (Option<Company>, Option<Company>) {
        let establishment = american(
            self.name,
            self.iso_country_code,
            [
                self.address_line_1,
                self.city,
                self.state_code,
                self.zip_code,
            ],
        );
        let owner = self.owner_operator.and_then(|owner| {
            let place = owner.contact_address?;
            american(
                owner.firm_name,
                place.iso_country_code,
                [
                    place.address_1,
                    place.city,
                    place.state_code,
                    place.postal_code,
                ],
            )
        });
        (owner, establishment)
    }
}

fn american(
    name: Option<String>,
    country: Option<String>,
    place: [Option<String>; 4],
) -> Option<Company> {
    let [street, city, state, postal_code] = place.map(Option::unwrap_or_default);
    let place = match country.as_deref() {
        Some("US") => format!("{city}, {state} {postal_code}"),
        _ => format!("{postal_code} {city}"),
    };
    Some(Company {
        name: name?,
        country,
        address: address(&[&street, &place]),
        ..Company::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELATIONS: &str = "\
Relationship.StartNode.NodeID,Relationship.EndNode.NodeID,\
Relationship.RelationshipType,Relationship.RelationshipStatus
529900A,529900B,IS_DIRECTLY_CONSOLIDATED_BY,ACTIVE
529900A,529900C,IS_ULTIMATELY_CONSOLIDATED_BY,ACTIVE";
    const ENTITIES: &str = "\
LEI,Entity.LegalName,Entity.HeadquartersAddress.FirstAddressLine,\
Entity.HeadquartersAddress.City,Entity.HeadquartersAddress.Country,\
Entity.HeadquartersAddress.PostalCode,\
Entity.RegistrationAuthority.RegistrationAuthorityEntityID,\
Entity.EntityCategory,Entity.EntityStatus
529900A,Ofa Bamberg GmbH,Laubanger 20,Bamberg,DE,96052,HRB 301,GENERAL,ACTIVE
529900B,Ofa Holding AG,C/O Erika Mustermann,Bamberg,DE,96052,HRB 7,GENERAL,ACTIVE
529900D,Erika Mustermann,Weg 1,Bamberg,DE,96052,,SOLE_PROPRIETOR,ACTIVE";
    const ACTORS: &str = r#"{"value": [{
        "NAME": "OFA Bamberg GmbH", "EUROPEAN_VAT_NUMBER": "DE 132 266 989",
        "ACT_COUNTRY_ISO2_CODE": "DE", "ACT_WEBSITE": "www.ofa.de",
        "ACT_ADDR_STREET_NAME": "Laubanger", "ACT_ADDR_BUILDING_NUMBER": "20",
        "ACT_ADDR_POSTAL_ZONE": "96052", "ACT_ADDR_CITY_NAME": "Bamberg",
        "ACT_EMAIL": "erika@ofa.de", "PRRC_FAMILY_NAME": "Mustermann"}]}"#;

    fn named(companies: impl IntoIterator<Item = Company>) -> Named {
        let mut named = Named::new();
        for company in companies {
            add(&mut named, |_| true, company);
        }
        named
    }

    fn registers() -> Registers {
        let parents = read_parents(&mut RELATIONS.as_bytes()).unwrap();
        let mut namesakes = HashMap::new();
        let entities = read_entities(
            &mut ENTITIES.as_bytes(),
            &parents,
            |_| true,
            &HashSet::new(),
            &mut namesakes,
        );
        let actors: Actors = serde_json::from_str(ACTORS).unwrap();
        Registers {
            by_lei: HashMap::new(),
            namesakes,
            legal_entities: named(entities.unwrap()),
            medical: [
                named(actors.value.into_iter().map(Company::from)),
                named([]),
            ],
        }
    }

    #[test]
    fn joins_registers() {
        let company = registers().find("ofa bamberg gmbh", |_| false).unwrap();
        let expected = Company {
            name: "Ofa Bamberg GmbH".into(),
            country: Some("DE".into()),
            address: Some("Laubanger 20, 96052 Bamberg".into()),
            website: Some("https://www.ofa.de".into()),
            parent: Some("Ofa Holding AG".into()),
            lei: Some("529900A".into()),
            register_number: Some("HRB 301".into()),
            vat_number: Some("DE132266989".into()),
            ..Company::default()
        };
        assert_eq!(company, expected);
    }

    #[test]
    fn leaves_out_people_and_uncertain_companies() {
        let registers = registers();
        assert_eq!(registers.find("erika mustermann", |_| true), None);
        assert_eq!(registers.find("ofa holding ag", |_| false), None);

        let holding = registers.find("ofa holding ag", |_| true).unwrap();
        assert_eq!(holding.address, None);
        assert_eq!(registers.namesakes["ofa"], 2);
    }

    #[test]
    fn keeps_only_vat_numbers() {
        assert_eq!(vat("NL-0043.90.660.B01", "NL").unwrap(), "NL004390660B01");
        assert_eq!(vat("313/5814/0540", "DE"), None);
    }
}

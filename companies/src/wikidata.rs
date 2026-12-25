use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use sources::download::{agent, fetch};

use crate::company::{Company, website};
use crate::names::{normalize, without_legal_form};
use crate::survey::{HOME_SHARE, Occurrence};

const SERVICE: &str = "https://qlever.dev/api/wikidata?action=tsv_export&query=";
const NAMESPACES: &str = "\
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX skos: <http://www.w3.org/2004/02/skos/core#>
PREFIX wikibase: <http://wikiba.se/ontology#>";
const BRAND: &str = "wdt:P31/wdt:P279* wd:Q431289";
const MANUFACTURER: &str = "wdt:P31/wdt:P279* wd:Q13235160";
const OWNER: &str = "wdt:P127|wdt:P176|wdt:P749";
const COMPANY_TYPES: &str = "wd:Q4830453 wd:Q6881511 wd:Q891723 wd:Q783794 wd:Q1589009 \
    wd:Q658255 wd:Q219577 wd:Q507619 wd:Q18043413 wd:Q1618899 wd:Q18127 wd:Q2085381 \
    wd:Q1320047 wd:Q210167 wd:Q1137109 wd:Q131734 wd:Q156362 wd:Q5487333 wd:Q778575 \
    wd:Q161726 wd:Q1194970 wd:Q18388277 wd:Q4382945 wd:Q29643579";
const OTHER_TYPES: &str = "wd:Q5 wd:Q476028 wd:Q847017 wd:Q103229495";
const LANGUAGES: [&str; 8] = ["en", "mul", "de", "fr", "es", "it", "nl", "pl"];
const FAMOUS: u32 = 15;
const KNOWN: u32 = 5;
const DOMINANCE: u32 = 5;
const FEWEST_PRODUCTS: u32 = 3;
const MANY_PRODUCTS: u32 = 200;
const MOST_NAMESAKES: u32 = 10;
const RIVAL_SHARE: f64 = 0.1;

type Id = String;

#[derive(Default)]
pub struct Wikidata {
    items: HashMap<Id, Item>,
    names: HashMap<String, HashSet<Id>>,
}

#[derive(Default)]
struct Item {
    company: Company,
    label_rank: Option<usize>,
    labels: HashSet<String>,
    countries: Vec<String>,
    headquarters: Vec<String>,
    headquarter_countries: Vec<String>,
    owners: Vec<Id>,
    is_company: bool,
    sitelinks: u32,
}

impl Wikidata {
    pub fn collect(is_wanted: impl Fn(&str) -> bool) -> Result<Self> {
        let all = format!(
            "{{ SELECT DISTINCT ?item WHERE {{
                {{ ?item {BRAND} }} UNION {{ ?item {MANUFACTURER} }} UNION
                {{ VALUES ?type {{ {COMPANY_TYPES} }} ?item wdt:P31 ?type }} UNION
                {{ ?brand {BRAND} . ?brand {OWNER} ?item }}
                MINUS {{ VALUES ?other {{ {OTHER_TYPES} }} ?item wdt:P31 ?other }}
                MINUS {{ ?item wdt:P576 ?end }} }} }}"
        );
        let ask = |pattern: &str| rows(&format!("{all} ?item {pattern}"));
        let mut wikidata = Self::default();

        for (id, count) in ask("wikibase:sitelinks ?value")? {
            wikidata.items.entry(id).or_default().sitelinks = count.parse()?;
        }
        for (id, label) in ask("rdfs:label ?value")? {
            wikidata.add_label(&id, &label, &is_wanted);
        }
        for (id, name) in ask("skos:altLabel ?value")? {
            wikidata.add_name(&id, &normalize(literal(&name).0), &is_wanted);
        }

        wikidata.fill(ask("wdt:P31 ?value")?, |item, class| {
            item.is_company |= COMPANY_TYPES.split(' ').any(|t| t[3..] == class);
        });
        wikidata.fill(ask(&format!("{OWNER} ?value"))?, |item, owner| {
            if !item.owners.contains(&owner) {
                item.owners.push(owner);
            }
        });
        wikidata.fill(ask("wdt:P17/wdt:P297 ?value")?, |item, country| {
            if !item.countries.contains(&country) {
                item.countries.push(country);
            }
        });
        wikidata.fill(ask("wdt:P159/wdt:P17/wdt:P297 ?value")?, |item, country| {
            item.headquarter_countries.push(country);
        });
        wikidata.fill(ask("wdt:P856 ?value")?, |item, address| {
            let shortest = item
                .company
                .website
                .take()
                .into_iter()
                .chain(website(&address));
            item.company.website = shortest.min_by_key(String::len);
        });
        wikidata.fill(ask("wdt:P1278 ?value")?, |item, lei| {
            item.company.lei = Some(lei);
        });

        let english = r#"?thing . ?thing rdfs:label ?value FILTER(LANG(?value) = "en")"#;
        wikidata.fill(ask(&format!("wdt:P159 {english}"))?, |item, city| {
            if !item.headquarters.contains(&city) {
                item.headquarters.push(city);
            }
        });
        wikidata.fill(ask(&format!("wdt:P452 {english}"))?, |item, industry| {
            item.company.industry = Some(industry);
        });
        wikidata.fill(ask(&format!("wdt:P749 {english}"))?, |item, parent| {
            item.company.parent = Some(parent);
        });

        for (id, item) in &mut wikidata.items {
            item.company.wikidata = Some(id.clone());
            if let [country] = &item.countries[..] {
                item.company.country = Some(country.clone());
            }
            let places = &item.headquarter_countries;
            let is_abroad = |country| !places.is_empty() && !places.contains(country);
            let is_wrong = item.company.country.as_ref().is_some_and(is_abroad);
            if let [city] = &item.headquarters[..]
                && !is_wrong
            {
                item.company.address = Some(city.clone());
            }
        }
        Ok(wikidata)
    }

    fn fill(&mut self, rows: Vec<(Id, String)>, set: impl Fn(&mut Item, String)) {
        for (id, value) in rows {
            if let Some(item) = self.items.get_mut(&id) {
                set(item, literal(&value).0.to_owned());
            }
        }
    }

    fn add_label(&mut self, id: &str, label: &str, is_wanted: impl Fn(&str) -> bool) {
        let (text, language) = literal(label);
        let Some(item) = self.items.get_mut(id) else {
            return;
        };

        let rank = LANGUAGES.iter().position(|known| *known == language);
        let rank = rank.unwrap_or(LANGUAGES.len());
        if item.label_rank.is_none_or(|best| rank < best) {
            item.label_rank = Some(rank);
            text.clone_into(&mut item.company.name);
        }

        let name = normalize(text);
        let short = without_legal_form(&name).to_owned();
        for name in [name, short] {
            if is_wanted(&name) {
                item.labels.insert(name.clone());
                self.names.entry(name).or_default().insert(id.to_owned());
            }
        }
    }

    fn add_name(&mut self, id: &str, name: &str, is_wanted: impl Fn(&str) -> bool) {
        if self.items.contains_key(id) && is_wanted(name) {
            let ids = self.names.entry(name.to_owned()).or_default();
            ids.insert(id.to_owned());
        }
    }

    pub fn companies(&self) -> impl Iterator<Item = &Company> {
        self.items.values().map(|item| &item.company)
    }

    pub fn find(
        &self,
        brand: &str,
        occurrence: &Occurrence,
        namesakes: u32,
    ) -> Option<&Company> {
        let ids = self.names.get(brand)?;
        let mut candidates: Vec<(&Id, &Item)> = ids
            .iter()
            .filter_map(|id| Some((id, self.items.get(id)?)))
            .collect();
        candidates.sort_by_key(|(id, item)| (Reverse(item.sitelinks), *id));

        let (id, best) = candidates
            .iter()
            .find(|(_, item)| self.is_certain(item, brand, occurrence, namesakes))?;
        let is_best_home = self.is_home(best, occurrence);
        let has_rival = candidates.iter().any(|(other, rival)| {
            let is_related = other == id
                || best.owners.contains(other)
                || rival.owners.contains(id)
                || rival.owners.iter().any(|owner| best.owners.contains(owner));
            let is_known = rival.sitelinks * DOMINANCE >= best.sitelinks;
            let is_plausible = self.share_at_home(rival, occurrence) >= RIVAL_SHARE
                || !is_best_home && has_website(rival, brand);
            !is_related && is_known && is_plausible
        });
        if has_rival {
            return None;
        }
        self.company_of(best)
    }

    fn is_certain(
        &self,
        item: &Item,
        brand: &str,
        occurrence: &Occurrence,
        namesakes: u32,
    ) -> bool {
        let products = occurrence.products();
        let has_label = item.labels.contains(brand);
        let has_website = has_website(item, brand);
        let is_home = self.is_home(item, occurrence);
        let is_famous = item.sitelinks >= FAMOUS;
        let is_brand = has_label && !item.is_company && item.owners.len() == 1;

        let is_world_brand = has_label
            && has_website
            && is_famous
            && products >= MANY_PRODUCTS / 10
            && products >= namesakes * 3;
        let is_large_brand = has_label
            && products >= MANY_PRODUCTS
            && products >= namesakes * 50
            && (is_home || has_website && item.countries.is_empty())
            && (is_famous && has_website || !occurrence.has_other_manufacturers())
            && (item.sitelinks >= KNOWN || has_website && namesakes <= 1);
        let is_small_brand = products >= FEWEST_PRODUCTS
            && (namesakes <= 1 || products >= namesakes * 10)
            && namesakes <= MOST_NAMESAKES
            && !occurrence.has_other_manufacturers()
            && is_home
            && (has_website || is_brand);
        is_world_brand || is_large_brand || is_small_brand
    }

    fn is_home(&self, item: &Item, occurrence: &Occurrence) -> bool {
        self.share_at_home(item, occurrence) >= HOME_SHARE
    }

    fn share_at_home(&self, item: &Item, occurrence: &Occurrence) -> f64 {
        let owners = item.owners.iter().filter_map(|owner| self.items.get(owner));
        let countries = owners.flat_map(|owner| &owner.countries);
        item.countries
            .iter()
            .chain(countries)
            .map(|country| occurrence.share_registered_in(country))
            .fold(0.0, f64::max)
    }

    fn company_of<'a>(&'a self, item: &'a Item) -> Option<&'a Company> {
        match &item.owners[..] {
            _ if item.is_company => Some(&item.company),
            [owner] => Some(&self.items.get(owner)?.company),
            _ => (!item.headquarters.is_empty()).then_some(&item.company),
        }
    }
}

fn has_website(item: &Item, brand: &str) -> bool {
    let compact = brand.replace(' ', "");
    let website = item.company.website.as_deref().unwrap_or_default();
    let host = website.split('/').nth(2).unwrap_or_default();
    host.split('.').any(|part| part.replace('-', "") == compact)
}

fn literal(value: &str) -> (&str, &str) {
    let quoted = value
        .strip_prefix('"')
        .and_then(|rest| rest.rsplit_once('"'));
    let (text, suffix) = quoted.unwrap_or((value, ""));
    (text, suffix.trim_start_matches('@'))
}

fn rows(pattern: &str) -> Result<Vec<(Id, String)>> {
    let query = format!("{NAMESPACES} SELECT ?item ?value WHERE {{ {pattern} }}");
    let query: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let answer = fetch(&agent(), &format!("{SERVICE}{query}"))?;
    let table = String::from_utf8(answer)?;

    let mut lines = table.lines();
    ensure!(lines.next() == Some("?item\t?value"), "wrong answer");
    let rows = lines.map(|line| {
        let (item, value) = line.split_once('\t').context("wrong row")?;
        Ok((identifier(item).to_owned(), identifier(value).to_owned()))
    });
    rows.collect()
}

fn identifier(value: &str) -> &str {
    let address = value
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'));
    let Some(address) = address else {
        return value;
    };
    address
        .strip_prefix("http://www.wikidata.org/entity/")
        .unwrap_or(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, country: &str, website: &str, owners: &[&str]) -> Item {
        Item {
            company: Company {
                name: label.into(),
                website: Some(website.into()),
                ..Company::default()
            },
            labels: HashSet::from([normalize(label)]),
            countries: vec![country.into()],
            owners: owners.iter().map(|owner| owner.to_string()).collect(),
            is_company: owners.is_empty(),
            ..Item::default()
        }
    }

    fn find(items: Vec<Item>, namesakes: u32) -> Option<String> {
        let mut wikidata = Wikidata::default();
        for (position, item) in items.into_iter().enumerate() {
            let id = format!("Q{position}");
            for label in &item.labels {
                let ids = wikidata.names.entry(label.clone()).or_default();
                ids.insert(id.clone());
            }
            wikidata.items.insert(id, item);
        }
        let mut occurrence = Occurrence::default();
        (0..5).for_each(|_| occurrence.count(Some("DE")));
        let company = wikidata.find("frosch", &occurrence, namesakes);
        company.map(|company| company.name.clone())
    }

    #[test]
    fn finds_the_owner_of_a_brand() {
        let items = vec![
            item("Werner & Mertz", "DE", "https://werner-mertz.de", &[]),
            item("Frosch", "DE", "https://frosch.de", &["Q0"]),
        ];
        assert_eq!(find(items, 0).unwrap(), "Werner & Mertz");
    }

    #[test]
    fn says_nothing_when_unsure() {
        let frosch = |country, website| item("Frosch", country, website, &[]);
        let right = "https://www.frosch.de";
        assert!(find(vec![frosch("DE", right)], 0).is_some());
        assert_eq!(find(vec![frosch("DE", right)], 9), None);
        assert_eq!(find(vec![frosch("JP", right)], 0), None);
        assert_eq!(find(vec![frosch("DE", "https://sport.de")], 0), None);
        assert_eq!(
            find(vec![frosch("DE", right), frosch("DE", right)], 0),
            None
        );
    }

    #[test]
    fn reads_literals_and_identifiers() {
        assert_eq!(literal("\"Frosch\"@de"), ("Frosch", "de"));
        assert_eq!(identifier("<http://www.wikidata.org/entity/Q5>"), "Q5");
        assert_eq!(identifier("<https://frosch.de/>"), "https://frosch.de/");
    }
}

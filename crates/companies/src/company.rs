use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Company {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub industry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lei: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub register_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vat_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wikidata: Option<String>,
}

impl Company {
    pub fn completed_by(self, other: Self) -> Self {
        Self {
            name: self.name,
            country: self.country.or(other.country),
            address: self.address.or(other.address),
            website: self.website.or(other.website),
            industry: self.industry.or(other.industry),
            parent: self.parent.or(other.parent),
            lei: self.lei.or(other.lei),
            register_number: self.register_number.or(other.register_number),
            vat_number: self.vat_number.or(other.vat_number),
            wikidata: self.wikidata.or(other.wikidata),
        }
    }
}

pub fn text(value: &str) -> Option<String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let text = words.join(" ");
    (!text.is_empty()).then_some(text)
}

pub fn address(lines: &[&str]) -> Option<String> {
    let lines: Vec<String> = lines.iter().filter_map(|line| text(line)).collect();
    let address = lines.join(", ");
    let names_a_person = address.to_lowercase().contains("c/o");
    (!address.is_empty() && !names_a_person).then_some(address)
}

pub fn website(address: &str) -> Option<String> {
    let address = address.trim().trim_end_matches('/');
    let (scheme, host) = address.split_once("://").unwrap_or(("https", address));
    let is_website = ["http", "https"].contains(&scheme)
        && host.contains('.')
        && !host.contains(|letter: char| letter.is_whitespace() || letter == '@');
    is_website.then(|| format!("{scheme}://{host}"))
}

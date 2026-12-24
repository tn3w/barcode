use std::collections::HashMap;
use std::io::{BufRead, BufReader};

use anyhow::{Context, Result, ensure};
use flate2::bufread::MultiGzDecoder;
use products::{Fact, Field, Gtin, Source};

use crate::clean::{self, Skipped};
use crate::download::{Download, agent};
use crate::facts::Facts;

const FOLDER: &str = "https://data.dws.informatik.uni-mannheim.de/structureddata/2024-12/\
                      quads/classspecific/Product";
const FILES: usize = 1658;
const MONTH: &str = "2024-12";
const DEEPEST_NESTING: usize = 4;
const LOST_ZERO_LENGTH: usize = 11;
const SHOP_NUMBER_LENGTH: usize = 8;
const BARCODES: [&str; 5] = ["gtin", "gtin8", "gtin12", "gtin13", "gtin14"];
const TEXTS: [(Field, &[&str]); 9] = [
    (Field::Name, &["name"]),
    (Field::Brand, &["brand"]),
    (Field::Manufacturer, &["manufacturer"]),
    (Field::Model, &["model", "mpn"]),
    (Field::Category, &["category"]),
    (Field::Color, &["color"]),
    (Field::Size, &["size"]),
    (Field::Material, &["material"]),
    (Field::Origin, &["countryOfOrigin"]),
];
const MEASURES: [(Field, &str); 4] = [
    (Field::Weight, "weight"),
    (Field::Width, "width"),
    (Field::Height, "height"),
    (Field::Depth, "depth"),
];
const UNITS: [(&str, &str); 9] = [
    ("KGM", "kg"),
    ("GRM", "g"),
    ("LBR", "lb"),
    ("ONZ", "oz"),
    ("MMT", "mm"),
    ("CMT", "cm"),
    ("MTR", "m"),
    ("INH", "in"),
    ("FOT", "ft"),
];
const ADDITIONAL: [(Field, &[&str]); 4] = [
    (
        Field::Color,
        &[
            "color", "colour", "farbe", "couleur", "kleur", "colore", "kolor",
        ],
    ),
    (
        Field::Size,
        &[
            "size", "größe", "taille", "maat", "talla", "taglia", "rozmiar",
        ],
    ),
    (
        Field::Material,
        &["material", "matière", "materiaal", "materiale", "materiał"],
    ),
    (
        Field::Origin,
        &["country of origin", "herkunftsland", "pays d'origine"],
    ),
];

type Best = HashMap<(Gtin, String), Fact>;

pub fn parse_share(share: &str) -> Result<(usize, usize)> {
    let (part, parts) = share.split_once('/').context("expected <part>/<parts>")?;
    let (part, parts) = (part.parse()?, parts.parse()?);
    ensure!(part < parts, "parts are counted from 0");
    Ok((part, parts))
}

pub fn collect(facts: &mut Facts, part: usize, parts: usize) -> Result<()> {
    let agent = agent();

    for file in (part..FILES).step_by(parts) {
        let address = format!("{FOLDER}/part_{file}.gz");
        let download = BufReader::new(Download::open(&agent, &address)?);
        let quads = BufReader::with_capacity(1 << 20, MultiGzDecoder::new(download));
        let mut best = Best::new();
        let result = read_quads(quads, &mut best, facts);

        println!("facts in file {file}: {}", best.len());
        best.into_values()
            .try_for_each(|fact| facts.save(Ok(fact)))?;
        result?;
    }
    Ok(())
}

fn read_quads(mut quads: impl BufRead, best: &mut Best, facts: &mut Facts) -> Result<()> {
    let mut line = Vec::new();
    let mut lines = String::new();
    let mut address = String::new();

    while quads.read_until(b'\n', &mut line)? > 0 {
        let text = String::from_utf8_lossy(&line);
        let page = text.rfind('<').map_or("", |start| &text[start..]);

        if page != address {
            save_page(&lines, &address, best, facts);
            lines.clear();
            page.clone_into(&mut address);
        }
        lines.push_str(&text);
        line.clear();
    }
    save_page(&lines, &address, best, facts);
    Ok(())
}

fn save_page(lines: &str, address: &str, best: &mut Best, facts: &mut Facts) {
    if !["/gtin", "/GTIN", "/Gtin"]
        .iter()
        .any(|name| lines.contains(name))
    {
        return;
    }
    let Some(website) = address.split('/').nth(2) else {
        return;
    };
    let website = website.to_lowercase();
    let page = Page::parse(lines);

    for (node, code) in page.barcodes() {
        let fact = parse_code(&code).and_then(|gtin| page.read_product(node, gtin));
        let mut fact = match fact {
            Ok(fact) => fact,
            Err(reason) => {
                facts.skip(reason);
                continue;
            }
        };
        fact.website = Some(website.clone());
        keep_best(best, fact, website.clone(), facts);
    }
}

fn parse_code(code: &str) -> Result<Gtin, Skipped> {
    match code.trim() {
        code if code.len() == LOST_ZERO_LENGTH => clean::product(&format!("0{code}")),
        code if code.len() == SHOP_NUMBER_LENGTH => Err(Skipped::ShopNumber),
        code => clean::product(code),
    }
}

fn keep_best(best: &mut Best, fact: Fact, website: String, facts: &mut Facts) {
    let key = (fact.gtin, website);

    if let Some(known) = best.get(&key) {
        facts.skip(Skipped::Duplicate);

        if known.fields.len() >= fact.fields.len() {
            return;
        }
    }
    best.insert(key, fact);
}

struct Page<'a> {
    nodes: HashMap<&'a str, Vec<(&'a str, &'a str)>>,
    parents: HashMap<&'a str, &'a str>,
}

impl<'a> Page<'a> {
    fn parse(lines: &'a str) -> Self {
        let mut nodes: HashMap<_, Vec<_>> = HashMap::new();
        let mut parents = HashMap::new();

        for (subject, property, object) in lines.lines().filter_map(parse_quad) {
            nodes.entry(subject).or_default().push((property, object));

            match property {
                "offers" | "hasVariant" => parents.insert(object, subject),
                "isVariantOf" => parents.insert(subject, object),
                _ => None,
            };
        }
        Self { nodes, parents }
    }

    fn barcodes(&self) -> impl Iterator<Item = (&'a str, String)> {
        self.nodes.iter().flat_map(|(node, properties)| {
            properties
                .iter()
                .filter(|(property, _)| {
                    BARCODES
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(property))
                })
                .filter_map(|(_, object)| Some((*node, literal(object)?)))
                .filter(|(_, code)| !code.trim().is_empty())
        })
    }

    fn read_product(&self, node: &str, gtin: Gtin) -> Result<Fact, Skipped> {
        let mut product =
            clean::fact(gtin, Source::WebDataCommons, MONTH, self.values(node));
        let mut node = node;

        for _ in 0..DEEPEST_NESTING {
            let Some(parent) = self.parents.get(node) else {
                break;
            };
            node = parent;
            let outer =
                clean::fact(gtin, Source::WebDataCommons, MONTH, self.values(node));
            product = merge(product, outer);
        }
        product
    }

    fn values(&self, node: &str) -> Vec<(Field, String)> {
        let mut values = self.additional(node);

        for (field, names) in TEXTS {
            let text = names.iter().find_map(|name| self.text(node, name));
            values.extend(text.map(|text| (field, text)));
        }
        for (field, name) in MEASURES {
            values.extend(self.measure(node, name).map(|text| (field, text)));
        }
        values.extend(self.audience(node).map(|text| (Field::Audience, text)));
        values.extend(self.image(node).map(|text| (Field::Image, text)));
        values.extend(self.language(node).map(|text| (Field::Language, text)));
        values
    }

    fn objects(&self, node: &str, name: &str) -> impl Iterator<Item = &'a str> {
        let properties = self.nodes.get(node).into_iter().flatten();
        properties
            .filter(move |(property, _)| property.eq_ignore_ascii_case(name))
            .map(|(_, object)| *object)
    }

    fn literal(&self, node: &str, name: &str) -> Option<String> {
        self.objects(node, name)
            .filter_map(literal)
            .find(|text| !text.trim().is_empty())
    }

    fn text(&self, node: &str, name: &str) -> Option<String> {
        self.literal(node, name).or_else(|| {
            self.objects(node, name)
                .find_map(|object| self.literal(object, "name"))
        })
    }

    fn measure(&self, node: &str, name: &str) -> Option<String> {
        self.literal(node, name).or_else(|| {
            let quantity = self.objects(node, name).next()?;
            let value = self.literal(quantity, "value")?;
            let unit = self
                .literal(quantity, "unitText")
                .or_else(|| self.literal(quantity, "unitCode"))?;
            Some(format_measure(&value, unit.trim()))
        })
    }

    fn audience(&self, node: &str) -> Option<String> {
        let audience = self.objects(node, "audience").next()?;
        literal(audience).or_else(|| {
            ["suggestedGender", "audienceType", "name"]
                .iter()
                .find_map(|name| self.literal(audience, name))
                .map(|text| text.rsplit('/').next().unwrap_or_default().to_owned())
        })
    }

    fn image(&self, node: &str) -> Option<String> {
        let addresses = self.objects(node, "image").flat_map(|image| {
            let nested = ["contentUrl", "url"].map(|name| self.objects(image, name));
            [image].into_iter().chain(nested.into_iter().flatten())
        });
        addresses
            .filter_map(|object| iri(object).or_else(|| literal(object)))
            .find(|address| address.starts_with("http"))
    }

    fn language(&self, node: &str) -> Option<String> {
        let name = self.objects(node, "name").next()?;
        let (_, tag) = name.rsplit_once("\"@")?;
        let language = tag.split(['-', '_']).next()?.to_lowercase();
        (language.len() == 2).then_some(language)
    }

    fn additional(&self, node: &str) -> Vec<(Field, String)> {
        self.objects(node, "additionalProperty")
            .filter_map(|property| {
                let name = self.literal(property, "name")?.to_lowercase();
                let name = name.trim().trim_end_matches(':');
                let (field, _) =
                    ADDITIONAL.iter().find(|(_, names)| names.contains(&name))?;
                Some((*field, self.literal(property, "value")?))
            })
            .collect()
    }
}

fn merge(
    inner: Result<Fact, Skipped>,
    outer: Result<Fact, Skipped>,
) -> Result<Fact, Skipped> {
    let (Ok(inner), Ok(mut outer)) = (inner.clone(), outer.clone()) else {
        return inner.or(outer);
    };
    outer.fields.extend(inner.fields);
    Ok(outer)
}

fn parse_quad(line: &str) -> Option<(&str, &str, &str)> {
    let (subject, rest) = line.split_once(" <")?;
    let (property, rest) = rest.split_once("> ")?;
    let (object, _) = rest.rsplit_once(" <")?;
    let name = property.rsplit(['/', '#']).next()?;
    Some((subject, name, object))
}

fn iri(object: &str) -> Option<String> {
    let address = object.strip_prefix('<')?.strip_suffix('>')?;
    Some(unescape(address))
}

fn literal(object: &str) -> Option<String> {
    let (text, _) = object.strip_prefix('"')?.rsplit_once('"')?;
    Some(unescape(text))
}

fn unescape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut letters = text.chars();

    while let Some(letter) = letters.next() {
        if letter != '\\' {
            result.push(letter);
            continue;
        }

        match letters.next() {
            Some('u') => result.extend(read_code_point(letters.by_ref().take(4))),
            Some('U') => result.extend(read_code_point(letters.by_ref().take(8))),
            Some('t' | 'n' | 'r' | 'b' | 'f') => result.push(' '),
            Some(escaped) => result.push(escaped),
            None => {}
        }
    }
    result
}

fn read_code_point(digits: impl Iterator<Item = char>) -> Option<char> {
    char::from_u32(u32::from_str_radix(&digits.collect::<String>(), 16).ok()?)
}

fn format_measure(value: &str, unit: &str) -> String {
    let value = value.trim();
    let value = value
        .parse::<f64>()
        .map_or(value.to_owned(), |number| number.to_string());
    let known = UNITS
        .iter()
        .find(|(code, _)| code.eq_ignore_ascii_case(unit));
    format!("{value} {}", known.map_or(unit, |(_, name)| name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"
_:a <http://schema.org/hasVariant> _:b <https://www.shop.de/p/1>   .
_:a <http://schema.org/brand> _:c <https://www.shop.de/p/1>   .
_:c <http://schema.org/name> "St\u00E4dtler" <https://www.shop.de/p/1>   .
_:b <http://schema.org/name> "Stift \"Noris\" < 2 mm"@de-DE <https://www.shop.de/p/1>   .
_:b <http://schema.org/mpn> "120-2" <https://www.shop.de/p/1>   .
_:b <http://schema.org/image> <https://www.shop.de/1.jpg> <https://www.shop.de/p/1>   .
_:b <http://schema.org/weight> _:d <https://www.shop.de/p/1>   .
_:d <http://schema.org/unitCode> "KGM" <https://www.shop.de/p/1>   .
_:d <http://schema.org/value> "4.0E-1"^^<http://a.b/double> <https://www.shop.de/p/1>   .
_:b <http://schema.org/additionalProperty> _:e <https://www.shop.de/p/1>   .
_:e <http://schema.org/name> "Farbe:"@de <https://www.shop.de/p/1>   .
_:e <http://schema.org/value> "gelb"@de <https://www.shop.de/p/1>   .
_:b <http://schema.org/offers> _:f <https://www.shop.de/p/1>   .
_:f <http://schema.org/gtin13> "4006381333931" <https://www.shop.de/p/1>   .
"#;

    #[test]
    fn joins_offer_product_and_group() {
        let page = Page::parse(PAGE);
        let (node, code) = page.barcodes().next().unwrap();
        let gtin = clean::product(&code).unwrap();
        let fields = page.read_product(node, gtin).unwrap().fields;

        let expected = [
            (Field::Name, "Stift \"Noris\" < 2 mm"),
            (Field::Language, "de"),
            (Field::Brand, "Städtler"),
            (Field::Model, "120-2"),
            (Field::Weight, "0.4 kg"),
            (Field::Color, "gelb"),
            (Field::Image, "https://www.shop.de/1.jpg"),
        ];
        assert_eq!(
            fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn repairs_or_refuses_codes() {
        assert_eq!(parse_code("36000291452"), clean::product("036000291452"));
        assert_eq!(parse_code("96385074"), Err(Skipped::ShopNumber));
    }

    #[test]
    fn unescapes_literals() {
        assert_eq!(
            literal(r#""a\n\"b\" \U0001F600"@en"#).unwrap(),
            "a \"b\" 😀"
        );
        assert_eq!(literal("_:node"), None);
    }

    #[test]
    fn parses_shares() {
        assert_eq!(parse_share("3/16").unwrap(), (3, 16));
        assert!(parse_share("16/16").is_err());
    }
}

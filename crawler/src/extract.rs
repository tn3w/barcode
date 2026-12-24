use std::collections::BTreeMap;
use std::panic::catch_unwind;

use products::{Fact, Field, Gtin, Source};
use scraper::{ElementRef, Html, Selector};
use serde_json::{Map, Value, json};
use url::Url;

use crate::embedded::{json_products, labelled_codes};
use crate::text;

pub const GTIN_KEYS: [&str; 11] = [
    "gtin13", "gtin", "gtin14", "gtin12", "gtin8", "ean", "EAN", "ean13", "barcode",
    "upc", "UPC",
];
const PLACEHOLDER_GTINS: [&str; 4] = [
    "1234567890128",
    "0123456789012",
    "12345670",
    "9999999999994",
];
const VARIANT_KEYS: [&str; 6] = [
    "hasVariant",
    "offers",
    "itemOffered",
    "model",
    "variants",
    "variations",
];
const OPTION_KEYS: [&str; 3] = ["option1", "options", "selectedOptions"];
const TEXT_KEYS: [&str; 5] =
    ["name", "value", "@value", "audienceType", "suggestedGender"];
const IMAGE_KEYS: [&str; 2] = ["contentUrl", "url"];
const SHORTEST_WORD: usize = 3;
const UPC_WITHOUT_ZERO: usize = 11;
const LARGEST_GTIN_8: u64 = 99_999_999;
const DEEPEST_NESTING: usize = 8;
const MAX_UNCLOSED_TAGS: usize = 20_000;
const MAX_NAMES_PER_GTIN: usize = 2;

const FIELD_KEYS: [(Field, &[&str]); 16] = [
    (Field::Name, &["name", "title"]),
    (Field::Brand, &["brand", "vendor", "manufacturer_name"]),
    (Field::Manufacturer, &["manufacturer"]),
    (Field::Model, &["mpn", "model"]),
    (Field::Category, &["category"]),
    (Field::Weight, &["weight"]),
    (Field::Width, &["width"]),
    (Field::Height, &["height"]),
    (Field::Depth, &["depth"]),
    (Field::Color, &["color"]),
    (Field::Size, &["size"]),
    (Field::Material, &["material"]),
    (Field::Audience, &["audience"]),
    (Field::Origin, &["countryOfOrigin"]),
    (Field::Image, &["image", "featured_image"]),
    (Field::Quantity, &["netContent"]),
];

type Fields = BTreeMap<Field, String>;

pub struct Page<'a> {
    pub url: &'a Url,
    pub html: &'a str,
    pub source: Source,
    pub month: &'a str,
}

pub fn extract(page: &Page) -> Vec<Fact> {
    if is_too_nested(page.html) {
        return Vec::new();
    }
    catch_unwind(|| extract_products(page)).unwrap_or_default()
}

fn is_too_nested(html: &str) -> bool {
    let closed = html.matches("</").count();
    let opened = html.matches('<').count() - closed;
    opened > closed + MAX_UNCLOSED_TAGS
}

fn extract_products(page: &Page) -> Vec<Fact> {
    let document = Html::parse_document(page.html);
    let mut products = Products::new(page.url);

    for script in document.select(&selector("script[type*='ld+json' i]")) {
        if let Some(value) = parse_json(&script.text().collect::<String>()) {
            products.collect(&value, &Fields::new());
        }
    }
    if products.found.is_empty() {
        let scopes = "[itemscope][itemtype*='schema.org/Product']";
        for scope in document.select(&selector(scopes)) {
            products.collect(&microdata(scope, 0), &Fields::new());
        }
    }

    let mut embedded = Products::new(page.url);
    embedded.accepts_any_type = true;
    for value in json_products(&document) {
        embedded.collect(&value, &Fields::new());
    }
    for (gtin, names) in embedded.found {
        products.found.entry(gtin).or_insert(names);
    }
    if products.found.is_empty()
        && let [product] = &products.without_gtin[..]
        && let [gtin] = Vec::from_iter(labelled_codes(&document))[..]
    {
        products.add(gtin, &product.clone());
    }

    let language = document
        .root_element()
        .attr("lang")
        .and_then(text::language_code);
    products.into_facts(page, language)
}

struct Products<'a> {
    url: &'a Url,
    found: BTreeMap<Gtin, Vec<Fields>>,
    without_gtin: Vec<Fields>,
    accepts_any_type: bool,
}

impl<'a> Products<'a> {
    fn new(url: &'a Url) -> Self {
        Self {
            url,
            found: BTreeMap::new(),
            without_gtin: Vec::new(),
            accepts_any_type: false,
        }
    }

    fn collect(&mut self, value: &Value, inherited: &Fields) {
        match value {
            Value::Array(items) => {
                for item in items {
                    self.collect(item, inherited);
                }
            }
            Value::Object(object) => self.collect_object(object, inherited),
            _ => {}
        }
    }

    fn collect_object(&mut self, object: &Map<String, Value>, inherited: &Fields) {
        let mut fields = Fields::new();

        if self.accepts_any_type || is_product(object) {
            fields = self.read_fields(object);
            name_variant(object, &mut fields, inherited);
            for (field, value) in inherited {
                fields.entry(*field).or_insert_with(|| value.clone());
            }
            match find_gtin(object) {
                Some(gtin) => self.add(gtin, &fields),
                None if inherited.is_empty() && fields.contains_key(&Field::Name) => {
                    self.without_gtin.push(fields.clone());
                }
                None => {}
            }
        }

        for (key, value) in object {
            if VARIANT_KEYS.contains(&key.as_str()) {
                self.collect(value, &fields);
            } else {
                self.collect(value, &Fields::new());
            }
        }
    }

    fn add(&mut self, gtin: Gtin, fields: &Fields) {
        let candidates = self.found.entry(gtin).or_default();
        let same_name = candidates
            .iter_mut()
            .find(|known| known.get(&Field::Name) == fields.get(&Field::Name));

        let Some(known) = same_name else {
            candidates.push(fields.clone());
            return;
        };
        for (field, value) in fields {
            known.entry(*field).or_insert_with(|| value.clone());
        }
    }

    fn read_fields(&self, object: &Map<String, Value>) -> Fields {
        let mut fields = Fields::new();

        for (field, keys) in FIELD_KEYS {
            let values = keys.iter().filter_map(|key| object.get(*key));
            let mut texts = values.filter_map(|value| self.read(field, value));
            if let Some(value) = texts.next() {
                fields.insert(field, value);
            }
        }
        for property in as_slice(object.get("additionalProperty")) {
            if let Some((field, value)) = self.read_property(property) {
                fields.entry(field).or_insert(value);
            }
        }
        fields
    }

    fn read_property(&self, property: &Value) -> Option<(Field, String)> {
        let label = property.get("name")?.as_str()?.trim().to_lowercase();
        let field = property_field(label.trim_end_matches(':'))?;
        let mut quantity = property.as_object()?.clone();
        quantity.remove("name");
        Some((field, self.read(field, &Value::Object(quantity))?))
    }

    fn read(&self, field: Field, value: &Value) -> Option<String> {
        let raw = match field {
            Field::Image => self.find_image(value)?,
            Field::Audience => {
                let audience = plain_text(value)?;
                audience.rsplit('/').next()?.into()
            }
            _ => plain_text(value)?,
        };
        products::clean(field, &raw)
    }

    fn find_image(&self, value: &Value) -> Option<String> {
        let image = find_text(value, &IMAGE_KEYS)?;
        let address = self.url.join(image.trim()).ok()?;
        address.scheme().starts_with("http").then(|| address.into())
    }

    fn into_facts(self, page: &Page, language: Option<String>) -> Vec<Fact> {
        let website = page.url.host_str().map(text::website);
        let is_one_product = |(_, names): &(Gtin, Vec<Fields>)| {
            let is_named = names[0].contains_key(&Field::Name)
                || names[0].contains_key(&Field::Brand);
            is_named && names.len() <= MAX_NAMES_PER_GTIN
        };

        self.found
            .into_iter()
            .filter(is_one_product)
            .map(|(gtin, mut names)| {
                let mut fields = names.swap_remove(0);
                if let Some(language) = &language {
                    fields.insert(Field::Language, language.clone());
                }
                Fact {
                    gtin,
                    source: page.source,
                    month: page.month.into(),
                    website: website.clone(),
                    fields,
                }
            })
            .collect()
    }
}

fn name_variant(object: &Map<String, Value>, fields: &mut Fields, parent: &Fields) {
    let has_options = OPTION_KEYS.iter().any(|key| object.contains_key(*key));
    let is_option = has_options && !object.contains_key("name");
    let Some(variant) = fields.remove(&Field::Name) else {
        return;
    };
    let name = match parent.get(&Field::Name) {
        Some(product) if is_option || !shares_a_word(product, &variant) => {
            format!("{product} - {variant}")
        }
        None if is_option => return,
        _ => variant,
    };
    fields.insert(Field::Name, name);
}

fn shares_a_word(left: &str, right: &str) -> bool {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    right
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| word.chars().count() >= SHORTEST_WORD)
        .any(|word| left.contains(word))
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

fn parse_json(script: &str) -> Option<Value> {
    let script = script.replace("<![CDATA[", "").replace("]]>", "");
    let start = script.find(['{', '['])?;
    let end = script.rfind(['}', ']'])?;
    let json = script.get(start..=end)?;

    serde_json::from_str(json)
        .or_else(|_| serde_json::from_str(&text::repair_json(json)))
        .ok()
}

fn microdata(scope: ElementRef, depth: usize) -> Value {
    let mut object = Map::new();
    if depth == DEEPEST_NESTING {
        return Value::Null;
    }
    let property_selector = selector("[itemprop]");
    let own_properties = scope
        .select(&property_selector)
        .filter(|property| owner(*property) == Some(scope));
    for property in own_properties {
        let value = property_value(property, depth);
        for name in property.attr("itemprop").unwrap_or_default().split(' ') {
            let values = object.entry(name).or_insert_with(|| json!([]));
            values
                .as_array_mut()
                .expect("properties are lists")
                .push(value.clone());
        }
    }
    if let Some(kind) = scope.attr("itemtype") {
        object.insert("@type".into(), kind.into());
    }
    Value::Object(object)
}

fn owner(property: ElementRef) -> Option<ElementRef> {
    property
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|element| element.attr("itemscope").is_some())
}

fn property_value(property: ElementRef, depth: usize) -> Value {
    if property.attr("itemscope").is_some() {
        return microdata(property, depth + 1);
    }
    let attribute = ["content", "src", "href"]
        .iter()
        .find_map(|name| property.attr(name));
    match attribute {
        Some(value) => value.into(),
        None => property.text().collect::<String>().into(),
    }
}

fn property_field(label: &str) -> Option<Field> {
    let field =
        match label {
            "color" | "colour" | "farbe" | "couleur" | "kleur" | "colore" | "kolor"
            | "barva" => Field::Color,
            "material" | "matière" | "materiale" | "materiaal" | "materiał"
            | "materiál" => Field::Material,
            "size" | "größe" | "taille" | "maat" | "talla" | "taglia" | "rozmiar"
            | "velikost" => Field::Size,
            "weight" | "gewicht" | "poids" | "peso" | "waga" | "hmotnost" | "vikt" => {
                Field::Weight
            }
            "width" | "breite" | "largeur" | "breedte" | "ancho" | "larghezza"
            | "szerokość" => Field::Width,
            "height" | "höhe" | "hauteur" | "hoogte" | "alto" | "altezza"
            | "wysokość" => Field::Height,
            "depth" | "tiefe" | "profondeur" | "diepte" | "profundidad" | "głębokość" => {
                Field::Depth
            }
            "net content" | "inhalt" | "contenu" | "inhoud" | "contenido"
            | "contenuto" => Field::Quantity,
            "country of origin" | "herkunftsland" | "ursprungsland"
            | "pays d'origine" => Field::Origin,
            "manufacturer" | "hersteller" | "fabricant" | "fabrikant" | "fabricante"
            | "producent" => Field::Manufacturer,
            "gender" | "geschlecht" | "geslacht" => Field::Audience,
            _ => return None,
        };
    Some(field)
}

fn is_product(object: &Map<String, Value>) -> bool {
    as_slice(object.get("@type"))
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|kind| kind.rsplit(['/', ':']).next())
        .any(|kind| kind.starts_with("Product") || kind.ends_with("Offer"))
}

fn find_gtin(object: &Map<String, Value>) -> Option<Gtin> {
    let named = GTIN_KEYS.iter().find_map(|key| {
        let gtin = parse_gtin(&plain_text(object.get(*key)?)?)?;
        let is_shop_number = gtin.number() <= LARGEST_GTIN_8 && *key != "gtin8";
        (!is_shop_number).then_some(gtin)
    });
    let from_sku = || {
        let sku = plain_text(object.get("sku")?)?;
        (sku.trim().len() == 13).then(|| parse_gtin(&sku))?
    };
    named.or_else(from_sku)
}

pub fn parse_gtin(raw: &str) -> Option<Gtin> {
    let digits = raw.trim();
    let gtin = match digits.len() {
        UPC_WITHOUT_ZERO => Gtin::parse(&format!("0{digits}")),
        _ => Gtin::parse(digits),
    }?;
    let is_unusable = gtin.is_book()
        || gtin.is_store_internal()
        || PLACEHOLDER_GTINS.contains(&gtin.to_string().as_str());
    (!is_unusable).then_some(gtin)
}

fn as_slice(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        Some(value) => std::slice::from_ref(value),
        None => &[],
    }
}

fn plain_text(value: &Value) -> Option<String> {
    let main = find_text(value, &TEXT_KEYS)?;
    let unit = ["unitText", "unitCode"]
        .iter()
        .filter_map(|key| value.get(key))
        .find_map(|unit| find_text(unit, &TEXT_KEYS));

    match unit {
        Some(unit) => Some(text::format_measure(&main, unit.trim())),
        None => Some(main),
    }
}

fn find_text(value: &Value, keys: &[&str]) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Array(items) => items.iter().find_map(|item| find_text(item, keys)),
        Value::Object(object) => keys
            .iter()
            .filter_map(|key| object.get(*key))
            .find_map(|inner| find_text(inner, keys)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(html: &str) -> Vec<Fact> {
        extract(&Page {
            url: &Url::parse("https://www.shop.de/p/1").unwrap(),
            html,
            source: Source::Crawler,
            month: "2026-12",
        })
    }

    fn json_ld(json: &str) -> Vec<Fact> {
        read(&format!(
            r#"<html lang="de-DE"><script type="application/ld+json">{json}</script>"#
        ))
    }

    fn gtins(facts: &[Fact]) -> Vec<u64> {
        facts.iter().map(|fact| fact.gtin.number()).collect()
    }

    #[test]
    fn reads_a_product_in_a_graph() {
        let facts = json_ld(
            r#"{"@graph": [{"@type": "WebPage", "name": "Shop"}, {
                "@type": ["Product"], "name": "Boss &amp; Co", "gtin13": 4006381333931,
                "brand": {"@type": "Brand", "name": "Stabilo"}, "mpn": "4006381333931",
                "image": [{"@type": "ImageObject", "name": "x", "url": "/1.jpg"}],
                "weight": {"@type": "QuantitativeValue", 
                    "value": "0.50", "unitCode": "KGM"},
                "audience": {"suggestedGender": "https://schema.org/Female"},
                "countryOfOrigin": {"@type": "Country", "name": "DE"},
                "additionalProperty": [
                    {"@type": "PropertyValue", "name": "Farbe:", "value": "gelb"},
                    {"@type": "PropertyValue", "name": "Material", "value": "n/a"}
                ]}]}"#,
        );

        let expected = [
            (Field::Name, "Boss & Co"),
            (Field::Language, "de"),
            (Field::Brand, "Stabilo"),
            (Field::Weight, "0.5 kg"),
            (Field::Color, "gelb"),
            (Field::Audience, "Female"),
            (Field::Origin, "DE"),
            (Field::Image, "https://www.shop.de/1.jpg"),
        ];
        assert_eq!(facts[0].website.as_deref(), Some("shop.de"));
        assert_eq!(
            facts[0].fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn variants_and_offers_inherit() {
        let facts = json_ld(
            r#"{"@type": "ProductGroup", "name": "Shirt", "brand": "Acme", "hasVariant": [
                {"@type": "Product", "name": "Shirt M", "size": "M",
                 "offers": {"@type": "Offer", "gtin": "4006381333931"}},
                {"@type": "Product", "size": "L", "gtin": "036000291452"},
                {"@type": "Product", "name": "Tomato / 28", "gtin13": "3600530970292"}
                ]}"#,
        );

        assert_eq!(gtins(&facts), [36000291452, 3600530970292, 4006381333931]);
        assert_eq!(facts[0].fields[&Field::Name], "Shirt");
        assert_eq!(facts[1].fields[&Field::Name], "Shirt - Tomato / 28");
        assert_eq!(facts[2].fields[&Field::Name], "Shirt M");
        assert_eq!(facts[2].fields[&Field::Brand], "Acme");
    }

    #[test]
    fn repairs_broken_json() {
        let facts = json_ld(
            "<!-- //<![CDATA[\n{\"@type\": \"Product\", \"name\": \"Two\nlines\",
            \"sku\": \"4006381333931\", } //]]> -->",
        );
        assert_eq!(facts[0].fields[&Field::Name], "Two lines");
    }

    #[test]
    fn reads_microdata() {
        let facts = read(
            r#"<html lang="en"><div itemscope itemtype="https://schema.org/Product">
                <h1 itemprop="name"> Red <b>pen</b></h1>
                <img itemprop="image" src="//cdn.shop.de/1.jpg">
                <div itemprop="brand" itemscope itemtype="https://schema.org/Brand">
                    <meta itemprop="name" content="Stabilo"></div>
                <div itemprop="offers" itemscope itemtype="https://schema.org/Offer">
                    <meta itemprop="gtin13" content="4006381333931"></div></div>"#,
        );

        assert_eq!(facts[0].fields[&Field::Name], "Red pen");
        assert_eq!(facts[0].fields[&Field::Brand], "Stabilo");
        assert_eq!(facts[0].fields[&Field::Image], "https://cdn.shop.de/1.jpg");
    }

    #[test]
    fn reads_shop_data_in_scripts() {
        let facts = read(
            r#"<script>var meta = {"product": {"title": "Shirt", "vendor": "Acme",
                "variants": [{"title": "Red / M", "option1": "Red",
                "barcode": "4006381333931"}, {"title": "Default Title",
                "option1": "Default Title", "barcode": "036000291452"}]}};</script>"#,
        );

        assert_eq!(facts[0].fields[&Field::Name], "Shirt");
        assert_eq!(facts[1].fields[&Field::Name], "Shirt - Red / M");
        assert_eq!(facts[1].fields[&Field::Brand], "Acme");
    }

    #[test]
    fn reads_escaped_shop_data() {
        for html in [
            r#"<div data-product="{&quot;name&quot;: &quot;17\&quot; TV&quot;,
                &quot;ean13&quot;: &quot;4006381333931&quot;}"></div>"#,
            r#"<script>push([1, "{\"name\": \"17\\\" TV\",
                \"ean\": \"4006381333931\"}"])</script>"#,
        ] {
            assert_eq!(read(html)[0].fields[&Field::Name], "17\" TV");
        }
    }

    #[test]
    fn reads_a_labelled_code_of_the_only_product() {
        let product =
            r#"{"@type": "Product", "name": "Pen", "offers": {"@type": "Offer"}}"#;
        let page = |codes: &str| {
            read(&format!(
                r#"<script type="application/ld+json">{product}</script>{codes}"#
            ))
        };

        let facts = page("<th>EAN Code:</th><td>4006381333931</td>");
        assert_eq!(facts[0].fields[&Field::Name], "Pen");
        assert!(page("<p>Tel. 4006381333931</p>").is_empty());
        assert!(page("EAN 4006381333931, EAN 0036000291452").is_empty());
    }

    #[test]
    fn survives_a_property_named_like_the_type() {
        let facts = read(
            r#"<div itemscope itemtype="https://schema.org/Product">
                <meta itemprop="@type" content="Product">
                <meta itemprop="name" content="Pen">
                <meta itemprop="gtin13" content="4006381333931"></div>"#,
        );
        assert_eq!(facts[0].fields[&Field::Name], "Pen");
    }

    #[test]
    fn skips_pages_that_take_minutes_to_parse() {
        assert!(read(&"<div>".repeat(300_000)).is_empty());
    }

    #[test]
    fn refuses_unusable_codes() {
        for code in [
            r#""gtin": "96385074""#,
            r#""gtin": "9780306406157""#,
            r#""gtin": "2000000000008""#,
            r#""sku": "96385074""#,
            r#""gtin": "4006381333932""#,
        ] {
            let product = format!(r#"{{"@type": "Product", "name": "Pen", {code}}}"#);
            assert!(json_ld(&product).is_empty(), "{code}");
        }
        let product = r#"{"@type": "Product", "name": "Pen", "gtin8": "96385074"}"#;
        assert_eq!(gtins(&json_ld(product)), [96385074]);
    }

    #[test]
    fn refuses_a_code_stamped_on_many_products() {
        let products = ["Pen", "Ink", "Cap"].map(|name| {
            format!(
                r#"{{"@type": "Product", "name": "{name}", "gtin": "4006381333931"}}"#
            )
        });
        assert!(json_ld(&format!("[{}]", products.join(","))).is_empty());
    }
}

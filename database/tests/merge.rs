use database::{Confidence, Product, merge_product};
use products::{Fact, Field, Gtin, Source};

const OFFER: &[(Field, &str)] = &[(Field::Name, "Stabilo Boss pink")];

fn fact(source: Source, website: &str, fields: &[(Field, &str)]) -> Fact {
    Fact {
        gtin: Gtin::parse("4006381333931").unwrap(),
        source,
        month: "2026-01".into(),
        website: (!website.is_empty()).then(|| website.into()),
        fields: fields
            .iter()
            .map(|(field, text)| (*field, (*text).into()))
            .collect(),
    }
}

fn text(product: &Product, field: Field) -> Option<&str> {
    product.fields.get(&field).map(String::as_str)
}

#[test]
fn agreement_wins_over_quality() {
    let product = merge_product(&[
        fact(Source::Crawler, "a.com", &[(Field::Color, "red")]),
        fact(Source::CommonCrawl, "b.com", &[(Field::Color, "Blue")]),
        fact(Source::Nudger, "", &[(Field::Color, "blue")]),
    ]);
    assert_eq!(text(&product, Field::Color), Some("Blue"));
}

#[test]
fn same_website_counts_once() {
    let product = merge_product(&[
        fact(Source::Crawler, "a.com", &[(Field::Color, "red")]),
        fact(Source::CommonCrawl, "b.com", &[(Field::Color, "blue")]),
        fact(Source::CommonCrawl, "b.com", &[(Field::Color, "blue")]),
    ]);
    assert_eq!(text(&product, Field::Color), Some("red"));
}

#[test]
fn quality_depends_on_the_field() {
    let fields = |text| [(Field::Color, text), (Field::Sugars, text)];
    let product = merge_product(&[
        fact(Source::OpenFacts, "", &fields("1")),
        fact(Source::Crawler, "a.com", &fields("2")),
    ]);
    assert_eq!(text(&product, Field::Sugars), Some("1"));
    assert_eq!(text(&product, Field::Color), Some("2"));
}

#[test]
fn lists_are_joined() {
    let nutrients = |text| [(Field::Labels, text), (Field::Nutrients, text)];
    let product = merge_product(&[
        fact(Source::FoodDataCentral, "", &nutrients("b=2 c=3")),
        fact(Source::OpenFacts, "", &nutrients("a=1 b=1")),
    ]);
    assert_eq!(text(&product, Field::Labels), Some("a=1 b=1 c=3"));
    assert_eq!(text(&product, Field::Nutrients), Some("a=1 b=1 c=3"));
}

#[test]
fn newer_wins_within_a_source() {
    let mut newer = fact(Source::Crawler, "b.com", &[(Field::Color, "blue")]);
    newer.month = "2026-05".into();
    let older = fact(Source::Crawler, "a.com", &[(Field::Color, "red")]);
    let product = merge_product(&[older, newer]);

    assert_eq!(text(&product, Field::Color), Some("blue"));
    assert_eq!(product.month.as_deref(), Some("2026-05"));
}

#[test]
fn language_and_website_belong_to_the_name() {
    let german = [(Field::Name, "Leuchtstift"), (Field::Language, "de-DE")];
    let french = [(Field::Name, "Surligneur"), (Field::Language, "fr")];
    let product = merge_product(&[
        fact(Source::CommonCrawl, "b.fr", &french),
        fact(Source::Crawler, "a.de", &german),
    ]);
    assert_eq!(text(&product, Field::Name), Some("Leuchtstift"));
    assert_eq!(text(&product, Field::Language), Some("de"));
    assert_eq!(product.website.as_deref(), Some("a.de"));
}

#[test]
fn letters_tell_the_language() {
    let language = |name| {
        let product = merge_product(&[fact(Source::Nudger, "", &[(Field::Name, name)])]);
        text(&product, Field::Language).map(str::to_owned)
    };
    assert_eq!(language("코트 Acme").as_deref(), None);
    assert_eq!(language("스트라이프 코트").as_deref(), Some("ko"));
    assert_eq!(language("スポーツ ソックス").as_deref(), Some("ja"));
    assert_eq!(language("Kabel 5 µm Ωμ"), None);
}

#[test]
fn abbreviated_names_are_the_last_choice() {
    let named = |source, name| fact(source, "", &[(Field::Name, name)]);
    let receipt = named(Source::ArgentinePrices, "Chocolate KINDER leche CJA-50-gr.");
    let facts = [
        receipt.clone(),
        named(Source::PriceLists, "Kinder leche"),
        named(Source::OpenFacts, "Kinder Chocolate"),
    ];
    let name = |facts: &[Fact]| merge_product(facts).fields[&Field::Name].clone();
    assert_eq!(name(&facts), "Kinder Chocolate");
    assert_eq!(name(&[receipt]), "Chocolate KINDER leche CJA-50-gr.");
}

#[test]
fn implausible_values_are_dropped() {
    let product = merge_product(&[fact(
        Source::Crawler,
        "a.com",
        &[
            (Field::Name, "Stabilo\n Boss"),
            (Field::Brand, "stabilo boss"),
            (Field::Language, "us"),
            (Field::Image, "https://a.com/1.jpg"),
            (Field::Model, "40X50CM"),
        ],
    )]);
    assert_eq!(text(&product, Field::Name), Some("Stabilo Boss"));
    assert_eq!(text(&product, Field::Brand), Some("stabilo boss"));
    assert_eq!(text(&product, Field::Language), None);
    assert_eq!(text(&product, Field::Image), None);
    assert_eq!(text(&product, Field::Model), None);
    assert_eq!(text(&product, Field::Size), Some("40X50CM"));
}

#[test]
fn independent_names_give_high_confidence() {
    let other = [(Field::Name, "STABILO BOSS highlighter")];
    let product = merge_product(&[
        fact(Source::Nudger, "", OFFER),
        fact(Source::Crawler, "a.com", &other),
    ]);
    assert_eq!(product.confidence, Confidence::High);
}

#[test]
fn unrelated_names_give_low_confidence() {
    let names = ["Garden chair", "Phone cover", "Dog food", "Red shoes"];
    let facts: Vec<Fact> = names
        .iter()
        .map(|name| fact(Source::CommonCrawl, name, &[(Field::Name, name)]))
        .collect();
    assert_eq!(merge_product(&facts).confidence, Confidence::Low);
}

#[test]
fn single_offers_of_marketplaces_are_uncertain() {
    let branded = [OFFER, &[(Field::Brand, "Stabilo")]].concat();
    let confidence =
        |source, fields| merge_product(&[fact(source, "", fields)]).confidence;

    assert_eq!(confidence(Source::Nudger, &branded), Confidence::Low);
    assert_eq!(confidence(Source::OpenFacts, OFFER), Confidence::Medium);
    let register = confidence(Source::ClothingLabels, &branded[1..]);
    assert_eq!(register, Confidence::Medium);
}

#[test]
fn same_brand_makes_translations_credible() {
    let named = |website, name| {
        let fields = [(Field::Name, name), (Field::Brand, "Kinder")];
        fact(Source::CommonCrawl, website, &fields)
    };
    let product = merge_product(&[
        named("a.de", "Schokolade Riegel"),
        named("b.fr", "Barres lait"),
        named("c.pl", "Czekolada mleczna"),
    ]);
    assert_eq!(product.confidence, Confidence::Medium);
}

#[test]
fn other_products_with_the_same_code_are_ignored() {
    let record = [(Field::Name, "Da BoogieBoys"), (Field::Brand, "Bellaphon")];
    let cake = |brand| {
        let name = (Field::Name, "Molten chocolate cakes");
        [name, (Field::Brand, brand), (Field::Quantity, "660 g")]
    };
    let quantity = |brand| {
        let facts = [
            fact(Source::Discogs, "", &record),
            fact(Source::OpenFacts, "", &cake(brand)),
        ];
        text(&merge_product(&facts), Field::Quantity).map(str::to_owned)
    };
    assert_eq!(quantity("Tesco"), None);
    assert_eq!(quantity("BELLA-PHON"), None);

    let bought = |name, brand| {
        let fields = [(Field::Name, name), (Field::Brand, brand)];
        fact(Source::Crawler, "a.com", &fields)
    };
    let cakes = |brand| {
        let facts = [
            bought("Gâteaux fondants", "TESCO"),
            fact(Source::OpenFacts, "", &cake(brand)),
        ];
        text(&merge_product(&facts), Field::Quantity).map(str::to_owned)
    };
    assert_eq!(cakes("Tes-co").as_deref(), Some("660 g"));
    assert_eq!(cakes("Lidl"), None);
}

#[test]
fn origins_of_the_facts_are_noted() {
    let mut first = fact(
        Source::OpenFacts,
        "a.com",
        &[(Field::Name, "Haferkekse"), (Field::FirstMonth, "2019-03")],
    );
    let second = fact(
        Source::FoodDataCentral,
        "b.com",
        &[(Field::Quantity, "150 g")],
    );
    let product = merge_product(&[first.clone(), second]);
    let sources = "open_facts=name food_data_central=quantity";
    assert_eq!(text(&product, Field::FieldSources), Some(sources));
    assert_eq!(text(&product, Field::FirstMonth), Some("2019-03"));
    assert_eq!(text(&product, Field::Websites), Some("2"));

    first.fields.insert(Field::FirstMonth, first.month.clone());
    let product = merge_product(&[first]);
    let noted = [Field::FieldSources, Field::FirstMonth, Field::Websites];
    assert_eq!(noted.map(|field| text(&product, field)), [None; 3]);
}

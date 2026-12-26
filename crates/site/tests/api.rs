use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use database::Database;
use products::{Fact, Field, Gtin, LABELS, ShardWriter, Source};
use serde_json::{Value, json};
use site::{Store, router};
use tempfile::TempDir;
use tower::ServiceExt;

const FILES: [&str; 3] = ["products.db", "companies.db", "search.db"];
const PEN: &str = "4006381333931";
const PENS: [&str; 3] = [PEN, "4006381333948", "4006381333955"];

fn fact(barcode: &str, name: &str) -> Fact {
    Fact {
        gtin: Gtin::parse(barcode).unwrap(),
        source: Source::OpenFacts,
        month: "2026-12".into(),
        website: None,
        fields: BTreeMap::from([
            (Field::Name, name.into()),
            (Field::Language, "de".into()),
            (Field::Weight, "0,4 kg".into()),
            (Field::Width, "1.5 cm".into()),
            (Field::Image, "food/front_en.17".into()),
            (Field::NutriScore, "a".into()),
            (Field::NovaGroup, "4".into()),
            (Field::Sugars, "1.5".into()),
            (Field::EnergyKcal, "100".into()),
            (Field::Salt, "1".into()),
            (Field::Labels, "en:eu-organic en:halal en:de-oko-999".into()),
            (Field::Allergens, "en:milk en:soybeans".into()),
            (Field::Additives, "E322i E14xx".into()),
            (Field::Countries, "DE AT".into()),
            (
                Field::Nutrients,
                "calcium_milligrams=115 alcohol_percent_by_volume=0.5".into(),
            ),
            (Field::IngredientAnalysis, "palm_oil=no vegan=maybe".into()),
            (Field::NutriScorePoints, "-3".into()),
            (Field::MonthsAfterOpening, "12".into()),
        ]),
    }
}

fn write_database(directory: &Path, name: &str) {
    write_facts(directory, &PENS.map(|barcode| fact(barcode, name)));
}

fn write_database_with_brand(directory: &Path, brand: &str) {
    let facts = PENS.map(|barcode| {
        let mut fact = fact(barcode, "Stift");
        fact.fields.insert(Field::Brand, brand.into());
        fact
    });
    write_facts(directory, &facts);
}

fn write_facts(directory: &Path, products: &[Fact]) {
    let (facts, merged) = (directory.join("facts"), directory.join("merged"));
    let mut writer = ShardWriter::create(&facts, "test").unwrap();
    for product in products {
        writer.write(product).unwrap();
    }
    writer.finish().unwrap();

    fs::create_dir_all(&merged).unwrap();
    for shard in 0..products::SHARDS {
        let output = merged.join(format!("{shard}.ndjson.zst"));
        database::merge(&facts, shard, &output).unwrap();
    }
    let new = directory.join("new.db");
    database::build(&merged, &new).unwrap();
    let new_index = directory.join("new-search.db");
    search::build(&Database::open(&new).unwrap(), &new_index).unwrap();
    fs::rename(new_index, directory.join("search.db")).unwrap();
    fs::rename(new, directory.join("products.db")).unwrap();
}

fn write_companies(directory: &Path, companies: &Value) {
    let file = fs::File::create(directory.join("companies.db")).unwrap();
    zstd::stream::copy_encode(companies.to_string().as_bytes(), file, 0).unwrap();
}

fn store(name: &str) -> (TempDir, Arc<Store>) {
    let directory = TempDir::new().unwrap();
    write_database(directory.path(), name);
    let store = open(directory.path());
    (directory, store)
}

fn open(directory: &Path) -> Arc<Store> {
    write_companies(
        directory,
        &json!({
            "built": "2026-12-24",
            "companies": [],
            "manufacturers": {},
            "brands": {},
            "prefixes": [],
        }),
    );
    Store::open(&publish(directory)).unwrap()
}

fn publish(directory: &Path) -> PathBuf {
    let release = TempDir::new_in(directory).unwrap().keep();
    for file in FILES {
        fs::copy(directory.join(file), release.join(file)).unwrap();
    }
    let (next, current) = (directory.join("next"), directory.join("current"));
    symlink(release, &next).unwrap();
    fs::rename(next, &current).unwrap();
    current
}

async fn ask(store: &Arc<Store>, request: Request<Body>) -> (u16, String, String) {
    let response = router(store.clone()).oneshot(request).await.unwrap();
    let cache = response.headers().get("cache-control").unwrap();
    let cache = cache.to_str().unwrap().to_owned();
    let status = response.status().as_u16();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, cache, String::from_utf8(body.to_vec()).unwrap())
}

async fn get(store: &Arc<Store>, path: &str) -> (u16, String, String) {
    ask(store, Request::get(path).body(Body::empty()).unwrap()).await
}

fn assert_described(schema: &str, answer: &str) -> Value {
    let description: Value =
        serde_json::from_str(include_str!("../src/openapi.json")).unwrap();
    let schema = json!({
        "$ref": format!("#/components/schemas/{schema}"),
        "components": description["components"],
    });
    let answer = serde_json::from_str(answer).unwrap();
    jsonschema::validate(&schema, &answer).unwrap();
    answer
}

#[tokio::test]
async fn answers_match_their_description() {
    let (_directory, store) = store("Stift");
    let (status, cache, body) = get(&store, &format!("/api/gtin/{PEN}")).await;
    assert_eq!((status, cache.as_str()), (200, "public, max-age=3600"));

    let folder = "https://images.openfoodfacts.org/images/products/400/638/133/3931";
    assert_eq!(
        assert_described("Product", &body),
        json!({
            "gtin": PEN,
            "name": "Stift",
            "language": "de",
            "weight_grams": 400.0,
            "width_millimeters": 15.0,
            "image_url": format!("{folder}/front_en.17.400.jpg"),
            "nutri_score": "a",
            "nova_group": 4,
            "energy_kilocalories_per_100_grams": 100.0,
            "sugars_grams_per_100_grams": 1.5,
            "salt_grams_per_100_grams": 1.0,
            "energy_kilojoules_per_100_grams": 418.4,
            "sodium_grams_per_100_grams": 0.4,
            "labels": [
                {
                    "id": "en:eu-organic",
                    "name": "EU Organic",
                    "kind": "organic",
                    "region": "European Union",
                },
                {"id": "en:halal", "name": "Halal", "kind": "diet"},
                {"id": "en:de-oko-999"},
            ],
            "allergens": ["en:milk", "en:soybeans"],
            "additives": ["E322i", "E14xx"],
            "countries": ["DE", "AT"],
            "nutrients_per_100_grams": {
                "calcium_milligrams": 115.0,
                "alcohol_percent_by_volume": 0.5,
            },
            "ingredient_analysis": {"palm_oil": "no", "vegan": "maybe"},
            "nutri_score_points": -3,
            "months_after_opening": 12,
            "issuing_country": "Germany",
            "barcode_type": "ean13",
            "completeness": 0.5,
            "sources": ["open_facts"],
            "confidence": "medium",
            "month": "2026-12",
        })
    );

    let (_, _, body) = get(&store, "/api/stats").await;
    assert_eq!(assert_described("Statistics", &body)["products"], 3);
}

#[tokio::test]
async fn derived_details_are_apart_and_described() {
    let (_directory, store) = store("Lot de 2 bouilloires noires 1,7 L");
    let (_, _, body) = get(&store, &format!("/api/gtin/{PEN}")).await;
    let product = assert_described("Product", &body);
    assert_eq!(product["derived"]["pieces"], 2);
    assert_eq!(product["derived"]["colors"], json!(["black"]));
    assert_eq!(product["category"], Value::Null);
}

#[tokio::test]
async fn food_is_read_out_of_texts() {
    let directory = TempDir::new().unwrap();
    let mut stated = fact(PEN, "Vegane Haferkekse Bio");
    stated.fields.insert(Field::FirstMonth, "2019-03".into());
    stated.fields.insert(Field::Allergens, "en:soybeans".into());
    let mut second = fact(PEN, "Vegane Haferkekse Bio");
    second.source = Source::FoodDataCentral;
    second.fields = BTreeMap::from([
        (Field::Quantity, "2 x 150 g".into()),
        (Field::Ingredients, "wheat flour, sugar".into()),
    ]);
    write_facts(directory.path(), &[stated, second]);
    let store = open(directory.path());

    let (_, _, body) = get(&store, &format!("/api/gtin/{PEN}")).await;
    let product = assert_described("Product", &body);
    let derived = &product["derived"];
    assert_eq!(derived["labels"].as_array().unwrap().len(), 1);
    assert_eq!(derived["labels"][0]["id"], "en:vegan");
    assert_eq!(derived["allergens"], json!(["en:gluten"]));
    assert_eq!(derived["quantity"], json!({"number": 300.0, "unit": "g"}));
    assert_eq!(product["first_month"], "2019-03");
    assert_eq!(
        product["field_sources"]["food_data_central"],
        json!(["quantity", "ingredients"])
    );
}

#[tokio::test]
async fn failures_are_explained_and_not_cached() {
    let (_directory, store) = store("Stift");
    for (path, expected_status, error) in [
        ("/api/gtin/123", 400, "invalid_length"),
        ("/api/gtin/4006381333932", 400, "invalid_check_digit"),
        ("/api/gtin/00000000", 400, "invalid_check_digit"),
        ("/api/gtin/40063813339e1", 400, "invalid_characters"),
        ("/api/gtin/96385074", 404, "unknown_product"),
        ("/api/gtin/9780306406157", 404, "book"),
        ("/api/prefix/400638", 400, "invalid_prefix"),
        ("/api/prefix/4006381?limit=x", 400, "invalid_request"),
        ("/api/prefix/4006381?limit=0", 400, "invalid_request"),
        ("/api/prefix/4006381?limit=101", 400, "invalid_request"),
        (
            "/api/gtin/4006381333931?fields=colour",
            400,
            "invalid_request",
        ),
        ("/api/prefix/4006381?cursor=96385074", 400, "invalid_cursor"),
        ("/api/search", 400, "invalid_request"),
        ("/api/search?q=%20-", 400, "invalid_request"),
        ("/api/search?q=stift&limit=0", 400, "invalid_request"),
        ("/api/other", 404, "unknown_page"),
    ] {
        let (status, cache, body) = get(&store, path).await;
        assert_eq!(
            (status, cache.as_str()),
            (expected_status, "no-store"),
            "{path}"
        );
        assert_eq!(assert_described("Failure", &body)["error"], error, "{path}");
    }
}

#[tokio::test]
async fn batch_answers_in_order() {
    let (_directory, store) = store("Stift");
    let post = |body: Value| {
        Request::post("/api/batch")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };

    let request = post(json!({"barcodes": ["123", PEN]}));
    let (status, _, body) = ask(&store, request).await;
    let answer = assert_described("BatchAnswer", &body);
    assert_eq!(status, 200);
    assert_eq!(answer["results"][0]["failure"]["error"], "invalid_length");
    assert_eq!(answer["results"][1]["product"]["name"], "Stift");

    for wrong in [
        json!({"barcodes": vec![PEN; 101]}),
        json!({"barcodes": []}),
        json!({"codes": []}),
    ] {
        let (status, _, body) = ask(&store, post(wrong)).await;
        assert_eq!(status, 400);
        assert_described("Failure", &body);
    }
}

#[tokio::test]
async fn prefix_has_pages() {
    let (_directory, store) = store("Stift");
    let (_, _, body) = get(&store, "/api/prefix/4006381?limit=2").await;
    let first = assert_described("ProductPage", &body);
    assert_eq!(first["products"].as_array().unwrap().len(), 2);

    let cursor = first["next_cursor"].as_str().unwrap();
    let path = format!("/api/prefix/4006381?limit=2&cursor={cursor}");
    let (_, _, body) = get(&store, &path).await;
    let second = assert_described("ProductPage", &body);
    assert_eq!(second["products"][0]["gtin"], "4006381333955");
    assert_eq!(second.get("next_cursor"), None);
}

#[tokio::test]
async fn answers_have_only_the_wanted_fields() {
    let (_directory, store) = store("Stift");
    let wanted = json!({"gtin": PEN, "name": "Stift", "countries": ["DE", "AT"]});
    let path = "/api/gtin/4006381-333931?fields=name,countries&check=1";
    let (_, _, body) = get(&store, path).await;
    assert_eq!(assert_described("Product", &body), wanted);

    let path = "/api/prefix/4006381?limit=1&fields=name,countries";
    let (_, _, body) = get(&store, path).await;
    assert_eq!(
        assert_described("ProductPage", &body)["products"][0],
        wanted
    );
}

#[tokio::test]
async fn unchanged_answers_are_not_sent_again() {
    let (_directory, store) = store("Stift");
    let path = format!("/api/gtin/{PEN}");
    let ask = async |tag: &str| {
        let request = Request::get(&path).header("if-none-match", tag);
        let request = request.body(Body::empty()).unwrap();
        router(store.clone()).oneshot(request).await.unwrap()
    };
    let first = ask("other").await;
    assert_eq!(first.status(), 200);

    let tag = first.headers()["etag"].to_str().unwrap();
    let second = ask(&format!("W/{tag}")).await;
    assert_eq!(second.status(), 304);
    assert_eq!(second.headers()["etag"], tag);
}

#[tokio::test]
async fn digital_links_lead_to_the_product() {
    let (_directory, store) = store("Stift");
    let request = Request::get("/01/04006381333931/10/ABC?17=271231");
    let request = request.body(Body::empty()).unwrap();
    let response = router(store.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), 308);
    assert_eq!(response.headers()["location"], format!("/{PEN}"));

    for page in ["/robots.txt", "/docs"] {
        assert_eq!(get(&store, page).await.0, 404);
    }
}

#[tokio::test]
async fn names_only_sources_of_existing_fields() {
    let directory = TempDir::new().unwrap();
    let mut other = fact(PEN, "Stift");
    other.source = Source::Crawler;
    other.fields = BTreeMap::from([(Field::Depth, "71,0000".into())]);
    write_facts(directory.path(), &[fact(PEN, "Stift"), other]);

    let store = open(directory.path());
    let (_, _, body) = get(&store, &format!("/api/gtin/{PEN}")).await;
    let product = assert_described("Product", &body);
    assert_eq!(product.get("depth_millimeters"), None);
    assert_eq!(product.get("field_sources"), None);
}

#[tokio::test]
async fn tools_look_up_barcodes() {
    let (_directory, store) = store("Stift");
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "look_up_barcodes",
            "arguments": {"barcodes": [PEN], "fields": ["name"]},
        },
    });
    let request = Request::post("/mcp")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(Body::from(call.to_string()))
        .unwrap();
    let response = router(store).oneshot(request).await.unwrap();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let answer: Value = serde_json::from_slice(&body).unwrap();
    let results = &answer["result"]["structuredContent"]["results"];
    assert_eq!(results[0]["product"], json!({"gtin": PEN, "name": "Stift"}));
}

#[tokio::test]
async fn finds_products_by_words() {
    let (_directory, store) = store("Grüner Stift 500 g");
    let path = "/api/search?q=GRUNER+stift&limit=2&fields=name";
    let (_, cache, body) = get(&store, path).await;
    let answer = assert_described("SearchAnswer", &body);
    assert_eq!(cache, "public, max-age=3600");
    assert_eq!(answer["products"].as_array().unwrap().len(), 2);
    assert_eq!(answer["products"][0]["name"], "Grüner Stift 500 g");

    for question in [PEN, "stift+0,5+KG", "stift+500g"] {
        let path = format!("/api/search?q={question}");
        let answer = assert_described("SearchAnswer", &get(&store, &path).await.2);
        assert_eq!(answer["products"][0]["gtin"], PEN, "{question}");
    }

    let (_, _, body) = get(&store, "/api/search?q=roter+stift").await;
    assert_eq!(
        assert_described("SearchAnswer", &body)["products"],
        json!([])
    );

    let (_, _, page) = get(&store, "/search?q=stift").await;
    assert!(page.contains("<td>Grüner Stift 500 g</td>"));
}

#[tokio::test]
async fn pages_list_products() {
    let (_directory, store) = store("Stift");
    let (_, _, page) = get(&store, "/prefix?digits=4006381&fields=name").await;
    assert!(
        PENS.iter()
            .all(|pen| page.contains(&format!("href=\"/{pen}\"")))
    );

    let path = format!("/table?barcodes={PEN}%0A96385074&fields=name,brand");
    let (_, _, page) = get(&store, &path).await;
    assert!(page.contains("<td>Stift</td>") && page.contains("No product is known"));

    for path in [
        "/search",
        "/prefix?digits=1",
        "/table",
        "/table?barcodes=1&fields=x",
    ] {
        let (status, cache, _) = get(&store, path).await;
        assert_eq!((status, cache.as_str()), (400, "no-store"), "{path}");
    }

    for (question, address) in [
        (PEN, "/4006381333931"),
        ("4006381", "/prefix?digits=4006381"),
    ] {
        let request = Request::get(format!("/search?q={question}"));
        let request = request.body(Body::empty()).unwrap();
        let response = router(store.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.headers()["location"], address);
    }
}

#[tokio::test]
async fn pages_escape_data() {
    let (_directory, store) = store("<script>alert(1)</script>");
    let (status, _, page) = get(&store, &format!("/{PEN}")).await;
    assert_eq!(status, 200);
    assert!(!page.contains("<script>") && page.contains("script"));

    assert!(page.contains("EU Organic, Halal, de-oko-999"));
    assert!(page.contains("<b>calcium:</b> 115 mg"));

    let (status, cache, page) = get(&store, "/96385074").await;
    assert_eq!((status, cache.as_str()), (404, "no-store"));
    assert!(page.contains("No product is known"));

    let (status, _, page) = get(&store, "/").await;
    assert_eq!(status, 200);
    assert!(page.contains("Open Food Facts") && page.contains("Open Database License"));
}

#[tokio::test]
async fn pages_are_markdown_if_asked_for() {
    let (_directory, store) = store("Pen <b>|</b>");
    for path in ["/", "/4006381333931", "/123"] {
        let request = Request::get(path).header("accept", "text/markdown");
        let request = request.body(Body::empty()).unwrap();
        let response = router(store.clone()).oneshot(request).await.unwrap();
        let kind = &response.headers()["content-type"];
        assert_eq!(kind, "text/markdown; charset=utf-8");

        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("# "), "{body}");
        assert!(!body.contains("](/"), "{body}");
        assert_eq!(
            body.contains("**gtin:** 4006381333931"),
            path == "/4006381333931"
        );
    }

    let (_, _, page) = get(&store, "/").await;
    assert!(page.starts_with("<!doctype html>"));
}

#[tokio::test]
async fn finds_the_product_in_an_unknown_case() {
    let (_directory, store) = store("Stift");
    let (status, _, body) = get(&store, "/api/gtin/14006381333938").await;
    let answer = assert_described("Product", &body);
    assert_eq!((status, &answer["gtin"]), (200, &json!(PEN)));
    assert_eq!(answer["case_gtin"], "14006381333938");
}

#[tokio::test]
async fn names_the_company() {
    let (directory, store) = store("Stift");
    let company = json!({
        "name": "Schwan-STABILO Schwanhäußer GmbH & Co. KG",
        "country": "DE",
        "address": "Schwanweg 1, 90562 Heroldsberg",
        "wikidata": "Q1377766",
    });
    let mut companies = json!({
        "built": "2026-12-24",
        "companies": [company],
        "manufacturers": {},
        "brands": {},
        "prefixes": [[400_638_100_000_u64, 400_638_199_999_u64, 0]],
    });
    let ask = async || {
        publish(directory.path());
        store.refresh().unwrap();
        let (_, _, body) = get(&store, &format!("/api/gtin/{PEN}")).await;
        assert_described("Product", &body)
    };

    write_companies(directory.path(), &companies);
    let answer = ask().await;
    assert_eq!(answer["derived"]["company"], company);
    assert_eq!(answer.get("company"), None);

    write_database_with_brand(directory.path(), "Stabilo");
    companies["brands"]["stabilo"] = 0.into();
    write_companies(directory.path(), &companies);
    assert_eq!(ask().await["company"], company);

    write_database_with_brand(directory.path(), "Pelikan");
    let answer = ask().await;
    assert_eq!(answer.get("company"), None);
    assert_eq!(answer["derived"].get("company"), None);
}

#[tokio::test]
async fn new_file_is_used_and_damaged_file_is_ignored() {
    let (directory, store) = store("Old");
    write_database(directory.path(), "New");
    publish(directory.path());
    store.refresh().unwrap();
    let (_, _, body) = get(&store, &format!("/api/gtin/{PEN}")).await;
    assert!(body.contains("New"));

    let damaged = directory.path().join("damaged.db");
    fs::write(&damaged, "damaged").unwrap();
    fs::rename(damaged, directory.path().join("products.db")).unwrap();
    publish(directory.path());
    assert!(store.refresh().is_err());
    assert_eq!(get(&store, &format!("/api/gtin/{PEN}")).await.0, 200);
}

#[test]
fn description_names_every_source() {
    let description: Value =
        serde_json::from_str(include_str!("../src/openapi.json")).unwrap();
    let documented = &description["components"]["schemas"]["Source"]["enum"];
    let error = serde_json::from_str::<Source>("\"\"")
        .unwrap_err()
        .to_string();
    let existing: Vec<&str> = error.split('`').skip(3).step_by(2).collect();

    assert_eq!(*documented, json!(existing));
}

#[test]
fn description_names_every_kind_of_label() {
    let description: Value =
        serde_json::from_str(include_str!("../src/openapi.json")).unwrap();
    let label = &description["components"]["schemas"]["Label"];
    let documented = label["properties"]["kind"]["enum"].as_array().unwrap();

    for (identifier, label) in LABELS.iter() {
        assert!(documented.contains(&json!(label.kind)), "{identifier}");
    }
}

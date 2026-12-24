use std::io::{BufReader, Read};

use anyhow::{Context, Result};
use csv::{ByteRecord, StringRecord};
use flate2::bufread::MultiGzDecoder;
use products::{Fact, Field, Gtin, Source};

use crate::clean::{self, Skipped};
use crate::download::{Download, agent};
use crate::facts::Facts;

const PROJECTS: [&str; 4] = ["food", "beauty", "products", "petfood"];
const MODIFIED: [&str; 2] = ["last_modified_datetime", "last_modified_t"];
const COLUMNS: [(Field, &[&str]); 21] = [
    (Field::Name, &["product_name", "generic_name"]),
    (Field::Brand, &["brands", "brands_en"]),
    (Field::Manufacturer, &["brand_owner"]),
    (Field::Category, &["main_category_en"]),
    (Field::Quantity, &["quantity"]),
    (
        Field::Origin,
        &[
            "origins_en",
            "manufacturing_places",
            "manufacturing_places_tags",
        ],
    ),
    (Field::Image, &["image_url"]),
    (Field::Ingredients, &["ingredients_text"]),
    (Field::Allergens, &["allergens_en", "allergens_tags"]),
    (Field::Labels, &["labels_en"]),
    (Field::Packaging, &["packaging_en"]),
    (Field::NutriScore, &["nutriscore_grade"]),
    (Field::NovaGroup, &["nova_group"]),
    (Field::EnergyKcal, &["energy-kcal_100g"]),
    (Field::Fat, &["fat_100g"]),
    (Field::SaturatedFat, &["saturated-fat_100g"]),
    (Field::Carbohydrates, &["carbohydrates_100g"]),
    (Field::Sugars, &["sugars_100g"]),
    (Field::Fiber, &["fiber_100g"]),
    (Field::Proteins, &["proteins_100g"]),
    (Field::Salt, &["salt_100g"]),
];

struct Columns {
    code: usize,
    modified: Vec<usize>,
    fields: Vec<(Field, Vec<usize>)>,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();

    for project in PROJECTS {
        let address = format!(
            "https://static.open{project}facts.org/data/\
             en.open{project}facts.org.products.csv.gz"
        );
        let download = BufReader::new(Download::open(&agent, &address)?);
        let rows = read_rows(MultiGzDecoder::new(download), project, facts)?;
        println!("rows of {project}: {rows}");
    }
    Ok(())
}

fn read_rows(table: impl Read, project: &str, facts: &mut Facts) -> Result<u64> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .flexible(true)
        .buffer_capacity(1 << 20)
        .from_reader(table);
    let columns = find_columns(reader.headers()?)?;
    let mut row = ByteRecord::new();
    let mut rows = 0;

    while reader.read_byte_record(&mut row)? {
        rows += 1;
        let text = StringRecord::from_byte_record_lossy(row);
        facts.save(read_product(&text, &columns, project))?;
        row = text.into_byte_record();
    }
    Ok(rows)
}

fn find_columns(headers: &StringRecord) -> Result<Columns> {
    let find = |name: &str| headers.iter().position(|header| header == name);
    let fields = COLUMNS
        .map(|(field, names)| {
            (field, names.iter().filter_map(|name| find(name)).collect())
        })
        .to_vec();

    Ok(Columns {
        code: find("code").context("no column code")?,
        modified: MODIFIED.iter().filter_map(|name| find(name)).collect(),
        fields,
    })
}

fn read_product(
    row: &StringRecord,
    columns: &Columns,
    project: &str,
) -> Result<Fact, Skipped> {
    let value = |position: usize| row.get(position).unwrap_or_default();
    let gtin = clean::product(value(columns.code))?;
    let month = columns
        .modified
        .iter()
        .filter_map(|position| value(*position).get(..7))
        .find(|month| month.contains('-'))
        .unwrap_or_default();

    let values = columns.fields.iter().filter_map(|(field, positions)| {
        let mut texts = positions.iter().map(|position| value(*position));
        let text = texts.find(|text| !text.is_empty())?;
        Some((*field, simplify(*field, text, gtin, project)))
    });
    clean::fact(gtin, Source::OpenFacts, month, values)
}

fn simplify(field: Field, text: &str, gtin: Gtin, project: &str) -> String {
    match field {
        Field::Image => shorten_image(text, gtin, project),
        Field::Brand => first_brand(text),
        Field::Category if is_project_name(text) => String::new(),
        Field::Category
        | Field::Origin
        | Field::Allergens
        | Field::Labels
        | Field::Packaging => remove_languages(text),
        _ => text.to_owned(),
    }
}

fn first_brand(text: &str) -> String {
    let brand = text.split(',').find(|brand| !brand.trim().is_empty());
    remove_language(brand.unwrap_or_default()).to_owned()
}

fn is_project_name(category: &str) -> bool {
    let category = category.to_lowercase().replace('-', " ");
    category.starts_with("open ") && category.ends_with(" facts")
}

fn remove_languages(list: &str) -> String {
    let items: Vec<&str> = list.split(',').map(remove_language).collect();
    items.join(", ")
}

fn remove_language(item: &str) -> &str {
    let item = item.trim();

    match item.split_once(':') {
        Some((language, text)) if language.len() == 2 => text,
        _ => item,
    }
}

fn shorten_image(address: &str, gtin: Gtin, project: &str) -> String {
    let digits = format!("{:013}", gtin.number());
    let folder = format!(
        "https://images.open{project}facts.org/images/products/{}/{}/{}/{}/",
        &digits[..3],
        &digits[3..6],
        &digits[6..9],
        &digits[9..]
    );
    let name = address
        .strip_prefix(&folder)
        .and_then(|name| name.strip_suffix(".400.jpg"));

    match name {
        Some(name) => format!("{project}/{name}"),
        None => address.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
code\tlast_modified_datetime\tlast_modified_t\t\
product_name\tbrands\tlabels_en\timage_url\tsugars_100g
00001373\t1797502058\t2026-12-17T10:07:38Z\t\
\"Vegetarian \"\"Bo Kho\"\"\"\tTetley, Other Inc.\t\
No gluten,fr:Point vert\t\
https://images.openfoodfacts.org/images/products/000/000/000/1373/front_en.17.400.jpg\t\
15.385964912280702";

    #[test]
    fn reads_products() {
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(b'\t')
            .from_reader(TABLE.as_bytes());
        let columns = find_columns(reader.headers().unwrap()).unwrap();
        let row = reader.records().next().unwrap().unwrap();
        let fact = read_product(&row, &columns, "food").unwrap();

        let expected = [
            (Field::Name, "Vegetarian \"Bo Kho\""),
            (Field::Brand, "Tetley"),
            (Field::Labels, "No gluten, Point vert"),
            (Field::Image, "food/front_en.17"),
            (Field::Sugars, "15.39"),
        ];
        assert_eq!(fact.month, "2026-12");
        assert_eq!(
            fact.fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn keeps_unknown_image_addresses() {
        let gtin = Gtin::parse("4006381333931").unwrap();
        let address =
            "https://images.openfoodfacts.org/images/products/1/front_en.3.400.jpg";
        assert_eq!(shorten_image(address, gtin, "food"), address);
    }

    #[test]
    fn ignores_project_names() {
        assert!(is_project_name("open-pet-food-facts"));
        assert!(!is_project_name("Open sandwiches"));
    }
}

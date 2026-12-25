use std::collections::BTreeMap;

use products::{Fact, Field, Gtin, Source, clean, make_consistent};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skipped {
    InvalidBarcode,
    Book,
    StoreInternal,
    InventedBarcode,
    SecondHand,
    NoNameOrBrand,
    Duplicate,
}

pub fn product(code: &str) -> Result<Gtin, Skipped> {
    let gtin = Gtin::parse(code).ok_or(Skipped::InvalidBarcode)?;

    if gtin.is_book() {
        return Err(Skipped::Book);
    }
    if gtin.is_store_internal() {
        return Err(Skipped::StoreInternal);
    }
    Ok(gtin)
}

pub fn fact<Text: AsRef<str>>(
    gtin: Gtin,
    source: Source,
    month: &str,
    values: impl IntoIterator<Item = (Field, Text)>,
) -> Result<Fact, Skipped> {
    let mut fields: BTreeMap<Field, String> = values
        .into_iter()
        .filter_map(|(field, text)| Some((field, clean(field, text.as_ref())?)))
        .collect();

    if !fields.contains_key(&Field::Name) && !fields.contains_key(&Field::Brand) {
        return Err(Skipped::NoNameOrBrand);
    }
    make_consistent(&mut fields);
    Ok(Fact {
        gtin,
        source,
        month: month.to_owned(),
        website: None,
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_a_product_with_name_or_brand() {
        assert_eq!(product("9780306406157"), Err(Skipped::Book));
        assert_eq!(product("2000000000008"), Err(Skipped::StoreInternal));

        let gtin = product("4006381333931").unwrap();
        let fact = |field| fact(gtin, Source::Nudger, "2025-02", [(field, "Stabilo")]);
        assert_eq!(fact(Field::Model), Err(Skipped::NoNameOrBrand));
        assert_eq!(fact(Field::Brand).unwrap().fields[&Field::Brand], "Stabilo");
    }
}

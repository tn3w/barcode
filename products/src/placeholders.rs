const PLACEHOLDERS: [&str; 25] = [
    "aucun",
    "aucune",
    "default",
    "default title",
    "does not apply",
    "empty",
    "false",
    "k.a.",
    "keine angabe",
    "n.a.",
    "n/a",
    "n/d",
    "nan",
    "nicht zutreffend",
    "no-content",
    "none",
    "not applicable",
    "not available",
    "not specified",
    "null",
    "tbd",
    "test",
    "true",
    "undefined",
    "unknown",
];
const NO_BRANDS: [&str; 43] = [
    "autre",
    "autres",
    "brand",
    "cyrillus fr",
    "divers",
    "diverse",
    "fnac fr",
    "generic",
    "generico",
    "generique",
    "generisch",
    "genérico",
    "générique",
    "import",
    "inconnu",
    "manomano fr",
    "marque aucune",
    "marque generique",
    "marque générique",
    "marque inconnue",
    "na",
    "nema podatak",
    "no brand",
    "no name",
    "no-brand",
    "nobrand",
    "non communique",
    "non communiqué",
    "noname",
    "oem",
    "ohne marke",
    "online store",
    "other",
    "recordcityjp",
    "rm nije definisana",
    "s/d",
    "sans marque",
    "sans nom",
    "sin marca",
    "unbranded",
    "unbranded generic",
    "unbranded/generic",
    "unknown",
];

pub fn is_placeholder(text: &str) -> bool {
    let text = text.to_lowercase();
    !text.contains(char::is_alphanumeric)
        || text.starts_with("http://")
        || text.starts_with("https://")
        || PLACEHOLDERS.contains(&text.as_str())
}

pub fn is_no_brand(text: &str) -> bool {
    NO_BRANDS.contains(&text.to_lowercase().as_str())
}

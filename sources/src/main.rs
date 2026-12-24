mod argentine_prices;
mod bnf;
mod clean;
mod discogs;
mod eu_medical_devices;
mod facts;
mod food_data_central;
mod medical_devices;
mod medicines;
mod musicbrainz;
mod nudger;
mod nutrients;
mod open_facts;
mod open_product_data;
mod price_lists;
mod pricelists;
mod product_recalls;
mod product_registers;
mod safety_gate;
mod table;
mod taxonomy;
mod uhtt;

use std::env;
use std::path::Path;

use anyhow::{Result, bail};

use crate::facts::Facts;
use sources::download;

const USAGE: &str = "sources nudger <directory>
sources open-facts <directory>
sources food-data-central <directory>
sources medical-devices <directory>
sources price-lists <directory>
sources clothing-labels <directory>
sources medicines <directory>
sources supplement-labels <directory>
sources energy-star <directory>
sources eu-ecolabel <directory>
sources discogs <directory>
sources musicbrainz <directory>
sources open-product-data <directory>
sources bnf <directory>
sources eu-medical-devices <directory>
sources argentine-prices <directory>
sources safety-gate <directory>
sources product-recalls <directory>
sources uhtt <directory>
sources pricelists <directory>";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    match arguments[..] {
        [kind, directory] => collect(kind, Path::new(directory)),
        _ => bail!("{USAGE}"),
    }
}

fn collect(kind: &str, directory: &Path) -> Result<()> {
    let collect = match kind {
        "nudger" => nudger::collect,
        "open-facts" => open_facts::collect,
        "food-data-central" => food_data_central::collect,
        "medical-devices" => medical_devices::collect,
        "price-lists" => price_lists::collect,
        "clothing-labels" => product_registers::collect_clothing_labels,
        "medicines" => medicines::collect,
        "supplement-labels" => product_registers::collect_supplement_labels,
        "energy-star" => product_registers::collect_energy_star,
        "eu-ecolabel" => product_registers::collect_eu_ecolabel,
        "discogs" => discogs::collect,
        "musicbrainz" => musicbrainz::collect,
        "open-product-data" => open_product_data::collect,
        "bnf" => bnf::collect,
        "eu-medical-devices" => eu_medical_devices::collect,
        "argentine-prices" => argentine_prices::collect,
        "safety-gate" => safety_gate::collect,
        "product-recalls" => product_recalls::collect,
        "uhtt" => uhtt::collect,
        "pricelists" => pricelists::collect,
        _ => bail!("{USAGE}"),
    };
    let mut facts = Facts::create(directory, kind)?;
    collect(&mut facts)?;
    facts.finish()
}

mod bnf;
mod clean;
mod discogs;
mod download;
mod facts;
mod food_data_central;
mod medical_devices;
mod medicines;
mod musicbrainz;
mod nudger;
mod open_facts;
mod open_product_data;
mod price_lists;
mod product_registers;
mod table;
mod web_data_commons;

use std::env;
use std::path::Path;

use anyhow::{Result, bail};

use crate::facts::Facts;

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
sources web-data-commons <part>/<parts> <directory>";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    match arguments[..] {
        [kind, directory] => collect(kind, Path::new(directory)),
        ["web-data-commons", share, directory] => {
            let (part, parts) = web_data_commons::parse_share(share)?;
            let name = format!("web-data-commons-{part}");
            let mut facts = Facts::create(Path::new(directory), &name)?;
            web_data_commons::collect(&mut facts, part, parts)?;
            facts.finish()
        }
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
        _ => bail!("{USAGE}"),
    };
    let mut facts = Facts::create(directory, kind)?;
    collect(&mut facts)?;
    facts.finish()
}

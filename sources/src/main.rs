mod bnf;
mod clean;
mod discogs;
mod download;
mod facts;
mod musicbrainz;
mod nudger;
mod open_facts;
mod open_product_data;
mod web_data_commons;

use std::env;
use std::path::Path;

use anyhow::{Result, bail};

use crate::facts::Facts;

const USAGE: &str = "sources nudger <directory>
sources open-facts <directory>
sources discogs <directory>
sources open-product-data <directory>
sources bnf <directory>
sources musicbrainz <directory>
sources web-data-commons <part>/<parts> <directory>";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    match arguments[..] {
        ["web-data-commons", share, directory] => {
            let (part, parts) = web_data_commons::parse_share(share)?;
            let name = format!("web-data-commons-{part}");
            let mut facts = Facts::create(Path::new(directory), &name)?;
            web_data_commons::collect(&mut facts, part, parts)?;
            facts.finish()
        }
        [kind, directory] => {
            let collect = match kind {
                "nudger" => nudger::collect,
                "open-facts" => open_facts::collect,
                "discogs" => discogs::collect,
                "open-product-data" => open_product_data::collect,
                "bnf" => bnf::collect,
                "musicbrainz" => musicbrainz::collect,
                _ => bail!("{USAGE}"),
            };
            let mut facts = Facts::create(Path::new(directory), kind)?;
            collect(&mut facts)?;
            facts.finish()
        }
        _ => bail!("{USAGE}"),
    }
}

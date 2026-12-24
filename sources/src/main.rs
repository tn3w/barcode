mod clean;
mod download;
mod facts;
mod nudger;
mod open_facts;
mod web_data_commons;

use std::env;
use std::path::Path;

use anyhow::{Result, bail};

use crate::facts::Facts;

const USAGE: &str = "sources nudger <directory>
sources open-facts <directory>
sources web-data-commons <part>/<parts> <directory>";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    match arguments[..] {
        ["nudger", directory] => {
            let mut facts = Facts::create(Path::new(directory), "nudger")?;
            nudger::collect(&mut facts)?;
            facts.finish()
        }
        ["open-facts", directory] => {
            let mut facts = Facts::create(Path::new(directory), "open-facts")?;
            open_facts::collect(&mut facts)?;
            facts.finish()
        }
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

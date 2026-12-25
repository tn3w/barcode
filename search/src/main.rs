use std::env;
use std::path::Path;

use anyhow::{Result, bail};
use database::Database;

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [database, output] = arguments.as_slice() else {
        bail!("usage: search <database-file> <output-file>");
    };
    let database = Database::open(Path::new(database))?;
    search::build(&database, Path::new(output))
}

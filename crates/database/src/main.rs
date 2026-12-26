use std::env;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use database::Database;
use products::Gtin;

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let started = Instant::now();

    match arguments[..] {
        ["merge", facts, shard, output] => {
            let shard = shard.parse()?;
            let products = database::merge(Path::new(facts), shard, Path::new(output))?;
            println!("shard {shard}: {products} products");
        }
        ["build", merged, output] => {
            let metadata = database::build(Path::new(merged), Path::new(output))?;
            println!("{}", serde_json::to_string_pretty(&metadata)?);
        }
        ["check", file, ref barcodes @ ..] => check(Path::new(file), barcodes)?,
        ["metadata", file] => {
            let database = Database::open(Path::new(file))?;
            println!("{}", serde_json::to_string_pretty(database.metadata())?);
            return Ok(());
        }
        ["export", file] => return export(Path::new(file)),
        _ => bail!(
            "usage: database merge <facts-directory> <shard> <output-file>\n\
             \x20      database build <merged-directory> <output-file>\n\
             \x20      database check <file> [barcode...]\n\
             \x20      database export <file>\n\
             \x20      database metadata <file>"
        ),
    }
    eprintln!("{:.1} s", started.elapsed().as_secs_f32());
    Ok(())
}

fn export(file: &Path) -> Result<()> {
    let database = Database::open(file)?;
    let mut output = BufWriter::new(io::stdout().lock());
    for product in database.products() {
        serde_json::to_writer(&mut output, &product?)?;
        writeln!(output)?;
    }
    Ok(output.flush()?)
}

fn check(file: &Path, barcodes: &[&str]) -> Result<()> {
    let database = Database::open(file)?;
    database.check()?;

    for barcode in barcodes {
        let gtin = Gtin::parse(barcode).with_context(|| format!("wrong {barcode}"))?;
        let product = database.lookup(gtin)?;
        let product = product.with_context(|| format!("{barcode} is missing"))?;
        println!("{}", serde_json::to_string(&product)?);
    }
    println!("{} products are readable", database.metadata().products);
    Ok(())
}

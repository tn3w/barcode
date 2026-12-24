use std::io;

use anyhow::Result;
use details::derive;

fn main() -> Result<()> {
    for line in io::stdin().lines() {
        let line = line?;
        let (brand, name) = line.split_once('\t').unwrap_or(("", &line));
        let details = derive(name, Some(brand).filter(|brand| !brand.is_empty()));
        println!("{name}\n    {}", serde_json::to_string(&details)?);
    }
    Ok(())
}

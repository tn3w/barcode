use std::io;

use anyhow::Result;
use details::{Texts, derive};

fn main() -> Result<()> {
    for line in io::stdin().lines() {
        let line = line?;
        let (brand, name) = line.split_once('\t').unwrap_or(("", &line));
        let details = derive(Texts {
            name,
            brand: Some(brand).filter(|brand| !brand.is_empty()),
            ..Texts::default()
        });
        println!("{name}\n    {}", serde_json::to_string(&details)?);
    }
    Ok(())
}

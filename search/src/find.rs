use std::cmp::Reverse;

use anyhow::Result;
use database::{Database, Product, Texts};
use products::Field;

use crate::words::has_word;
use crate::{Index, words};

const FEWEST_BLOCKS: usize = 64;
const MOST_BLOCKS: usize = 512;
const SCALE: usize = 1000;

impl Index {
    pub fn find(
        &self,
        database: &Database,
        question: &str,
        limit: usize,
    ) -> Result<Vec<Product>> {
        let wanted = words(question);
        let blocks = self.blocks_with(&wanted)?;
        let mut found: Vec<(usize, Product)> = Vec::new();

        for (position, block) in blocks.into_iter().take(MOST_BLOCKS).enumerate() {
            if position >= FEWEST_BLOCKS && found.len() >= limit {
                break;
            }
            let mut scores = Vec::new();
            let products = database.read_texts(block, |texts| {
                let score = score(texts, &wanted);
                scores.extend(score);
                score.is_some()
            })?;
            found.extend(scores.into_iter().zip(products));
        }
        found.sort_by_key(|(score, product)| (Reverse(*score), product.gtin));
        let products = found.into_iter().map(|(_, product)| product);
        Ok(products.take(limit).collect())
    }
}

fn score(texts: &Texts, wanted: &[String]) -> Option<usize> {
    let name = texts.get(Field::Name);
    let brand = texts.get(Field::Brand);
    let is_known = |word: &String| has_word(name, word) || has_word(brand, word);
    let is_found = wanted.iter().all(is_known);

    is_found.then(|| {
        let share = wanted.len() * SCALE / words(name).len().max(wanted.len());
        share * (1 + texts.sources)
    })
}

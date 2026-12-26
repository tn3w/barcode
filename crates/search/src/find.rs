use std::cmp::Reverse;
use std::collections::HashSet;

use anyhow::Result;
use database::{Database, Product, Texts};
use products::{Field, Gtin};
use rayon::prelude::*;

use crate::Index;
use crate::words::{compact, is_measure, questions, spell, spell_measures, title};

const BLOCKS_AT_ONCE: usize = 256;
const MOST_ROUNDS: usize = 2;
const SCALE: usize = 1000;
const SCORE_OF_BRAND: usize = 10;

type Score = (usize, usize);

struct Question {
    text: String,
    words: Vec<String>,
    certain: Vec<String>,
}

impl Index {
    pub fn find(
        &self,
        database: &Database,
        text: &str,
        limit: usize,
    ) -> Result<Vec<Product>> {
        let mut found: Vec<(Score, Gtin)> = Vec::new();
        for words in questions(text) {
            if found.len() >= limit {
                break;
            }
            let blocks = self.blocks_with(&words)?;
            let question = Question {
                text: title(text),
                certain: words.iter().filter_map(|word| certain(word)).collect(),
                words: words.iter().map(|word| format!(" {word} ")).collect(),
            };
            search(database, &blocks, &question, limit, &mut found)?;
        }
        found
            .into_iter()
            .filter_map(|(_, gtin)| database.lookup(gtin).transpose())
            .collect()
    }
}

fn search(
    database: &Database,
    blocks: &[usize],
    question: &Question,
    limit: usize,
    found: &mut Vec<(Score, Gtin)>,
) -> Result<()> {
    let known: HashSet<Gtin> = found.iter().map(|(_, gtin)| *gtin).collect();
    for blocks in blocks.chunks(BLOCKS_AT_ONCE).take(MOST_ROUNDS) {
        if found.len() >= limit {
            break;
        }
        let hits: Vec<Vec<(Score, Gtin)>> = blocks
            .par_iter()
            .map(|block| question.hits(database, *block))
            .collect::<Result<_>>()?;
        let hits = hits.into_iter().flatten();
        found.extend(hits.filter(|(_, gtin)| !known.contains(gtin)));
    }
    found.sort_unstable_by_key(|(score, gtin)| (Reverse(*score), *gtin));
    found.truncate(limit);
    Ok(())
}

impl Question {
    fn hits(&self, database: &Database, block: usize) -> Result<Vec<(Score, Gtin)>> {
        let mut hits = Vec::new();
        database.read_texts(block, |texts| {
            hits.extend(self.score(&texts).map(|score| (score, texts.gtin)));
        })?;
        Ok(hits)
    }

    fn score(&self, texts: &Texts) -> Option<Score> {
        if !self.is_possible(texts) {
            return None;
        }

        let name = spell(texts.get(Field::Name));
        let mut missing = self.words.iter().filter(|word| !name.contains(*word));
        if let Some(first) = missing.next() {
            let mut others = spell(texts.get(Field::Brand));
            others.push_str(&spell_measures(texts.get(Field::Quantity)));
            let is_known = |word: &String| others.contains(word);
            if !is_known(first) || !missing.all(is_known) {
                return None;
            }
        }

        let own = name.split('|').next().unwrap_or_default();
        let matches = self.words.iter().filter(|word| name.contains(*word));
        let length = own.split_whitespace().count().max(self.words.len());
        let share = matches.count() * SCALE / length.max(1);
        let score = (share + SCORE_OF_BRAND) * (1 + texts.sources);
        let brand = title(texts.get(Field::Brand));
        Some((self.closeness(&name, own, &brand), score))
    }

    fn is_possible(&self, texts: &Texts) -> bool {
        let mut present = String::new();
        for field in [Field::Name, Field::Brand] {
            compact(texts.get(field), &mut present);
        }
        self.certain.iter().all(|word| present.contains(word))
    }

    fn closeness(&self, name: &str, own: &str, brand: &str) -> usize {
        let without_brand = own.strip_prefix(brand.trim_end()).unwrap_or(own);
        let titles = [own, without_brand];
        if titles.contains(&self.text.as_str()) {
            return 3;
        }
        if titles.iter().any(|title| title.starts_with(&self.text)) {
            return 2;
        }
        usize::from(name.contains(&self.text) || brand.starts_with(&self.text))
    }
}

fn certain(word: &str) -> Option<String> {
    let mut certain = String::new();
    compact(word, &mut certain);
    (!is_measure(word)).then_some(certain)
}

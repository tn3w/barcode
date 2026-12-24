use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Result, ensure};
use products::{Fact, Field, ShardWriter};

const MAX_NAMES_PER_WEBSITE: usize = 3;

pub struct Output {
    state: Mutex<State>,
}

struct State {
    writer: ShardWriter,
    names: HashMap<u64, Vec<u64>>,
    written: usize,
}

impl Output {
    pub fn create(directory: &Path, name: &str) -> Result<Self> {
        let state = Mutex::new(State {
            writer: ShardWriter::create(directory, name)?,
            names: HashMap::new(),
            written: 0,
        });
        Ok(Self { state })
    }

    pub fn write(&self, facts: &[Fact]) -> Result<usize> {
        let mut state = self.state.lock().expect("no writer panicked");
        let mut new_facts = 0;

        for fact in facts {
            if state.is_new(fact) {
                state.writer.write(fact)?;
                new_facts += 1;
            }
        }
        state.written += new_facts;
        Ok(new_facts)
    }

    pub fn finish(self) -> Result<()> {
        let state = self.state.into_inner().expect("no writer panicked");
        println!("{} facts in total", state.written);
        state.writer.finish()?;
        ensure!(state.written > 0, "found nothing");
        Ok(())
    }
}

impl State {
    fn is_new(&mut self, fact: &Fact) -> bool {
        let product = hash(&(fact.gtin, &fact.website));
        let name = hash(&fact.fields.get(&Field::Name));
        let names = self.names.entry(product).or_default();

        let is_new = names.len() < MAX_NAMES_PER_WEBSITE && !names.contains(&name);
        if is_new {
            names.push(name);
        }
        is_new
    }
}

pub fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

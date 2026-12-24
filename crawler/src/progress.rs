use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Result;

pub struct Progress {
    finished: HashSet<String>,
    file: Mutex<File>,
}

impl Progress {
    pub fn open(directory: &Path, name: &str) -> Result<Self> {
        fs::create_dir_all(directory)?;
        let mut finished = HashSet::new();
        for file in fs::read_dir(directory)? {
            let tasks = fs::read_to_string(file?.path())?;
            finished.extend(tasks.lines().map(str::to_owned));
        }

        let file = Mutex::new(File::create(directory.join(name))?);
        Ok(Self { finished, file })
    }

    pub fn is_finished(&self, task: &str) -> bool {
        self.finished.contains(task)
    }

    pub fn finish(&self, task: &str) -> Result<()> {
        let mut file = self.file.lock().expect("no writer panicked");
        Ok(writeln!(file, "{task}")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_tasks_of_earlier_runs() {
        let directory = tempfile::tempdir().unwrap();
        let first = Progress::open(directory.path(), "first").unwrap();
        first.finish("shop.de").unwrap();
        assert!(!first.is_finished("shop.de"));

        let second = Progress::open(directory.path(), "second").unwrap();
        assert!(second.is_finished("shop.de"));
        assert!(!second.is_finished("shop.fr"));
    }
}

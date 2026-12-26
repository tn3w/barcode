use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

pub struct Parts {
    parts: Vec<(u64, File)>,
    size: u64,
}

impl Parts {
    pub fn open(path: &Path) -> Result<Self> {
        let mut parts = Vec::new();
        let mut size = 0;
        for path in paths(path) {
            let file = File::open(path)?;
            let start = size;
            size += file.metadata()?.len();
            parts.push((start, file));
        }
        ensure!(!parts.is_empty(), "file is missing");
        Ok(Self { parts, size })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn read(&self, offset: u64, length: usize) -> Result<Vec<u8>> {
        let mut bytes = vec![0; length];
        let mut filled = 0;
        while filled < length {
            let position = offset + filled as u64;
            let next = self.parts.partition_point(|(start, _)| *start <= position);
            let (start, file) = &self.parts[next - 1];
            let count = file.read_at(&mut bytes[filled..], position - start)?;
            ensure!(count > 0, "file is too short");
            filled += count;
        }
        Ok(bytes)
    }
}

fn paths(path: &Path) -> Vec<PathBuf> {
    if path.exists() {
        return vec![path.into()];
    }
    let parts = (0..).map(|part| path.with_added_extension(format!("{part:03}")));
    parts.take_while(|part| part.exists()).collect()
}

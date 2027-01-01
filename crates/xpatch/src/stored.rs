use anyhow::{Context, Result};
use std::fs::File;
use std::io::{self, BufWriter, Read as _, Seek as _, SeekFrom, Write as _};
use std::ops::Range;
use std::path::Path;

/// The text of a function in the file.
pub struct Stored {
    /// The first line.
    pub signature: String,
    pub place: Range<u64>,
}

/// Keeps the translated functions in a file, because they are too large for the memory.
pub struct StoredFunctions {
    file: BufWriter<File>,
    functions: Vec<Stored>,
    end: u64,
}

impl StoredFunctions {
    pub fn create(path: &Path) -> Result<Self> {
        let file = File::options().read(true).write(true).create_new(true).open(path);
        let file = file.with_context(|| format!("create {}", path.display()))?;
        Ok(Self { file: BufWriter::new(file), functions: Vec::new(), end: 0 })
    }

    pub fn add(&mut self, text: &str) -> io::Result<()> {
        self.file.write_all(text.as_bytes())?;
        let place = self.end..self.end + text.len() as u64;
        self.end = place.end;
        let signature = text.lines().next().unwrap_or_default().to_string();
        self.functions.push(Stored { signature, place });
        Ok(())
    }

    /// Returns a list of the functions and the file that contains them.
    pub fn finish(self) -> Result<(Vec<Stored>, File)> {
        let file = self.file.into_inner().context("store the translated functions")?;
        Ok((self.functions, file))
    }
}

pub fn read(mut file: &File, place: &Range<u64>) -> io::Result<String> {
    let mut text = String::new();
    file.seek(SeekFrom::Start(place.start))?;
    file.take(place.end - place.start).read_to_string(&mut text)?;
    Ok(text)
}

use anyhow::{Context, Result};
use lz4_flex::block::{compress_prepend_size, decompress_size_prepended};
use rayon::prelude::*;
use std::ops::Range;

/// More of them together take less memory, but it takes longer to read a single one.
const FUNCTIONS_PER_GROUP: usize = 64;

/// The text of a function in its group.
pub struct Stored {
    /// The first line.
    pub signature: String,
    group: usize,
    place: Range<usize>,
}

impl Stored {
    pub fn bytes(&self) -> usize {
        self.place.len()
    }
}

/// Compresses the translated functions, because they can be larger than the memory.
#[derive(Default)]
pub struct StoredFunctions {
    pub functions: Vec<Stored>,
    groups: Vec<Vec<u8>>,
}

impl StoredFunctions {
    pub fn add(&mut self, texts: &[String]) {
        let compress = |texts: &[String]| compress_prepend_size(texts.concat().as_bytes());
        let groups: Vec<_> = texts.par_chunks(FUNCTIONS_PER_GROUP).map(compress).collect();
        for (texts, group) in texts.chunks(FUNCTIONS_PER_GROUP).zip(groups) {
            let mut end = 0;
            for text in texts {
                let place = end..end + text.len();
                end = place.end;
                let signature = text.lines().next().unwrap_or_default().to_string();
                self.functions.push(Stored { signature, group: self.groups.len(), place });
            }
            self.groups.push(group);
        }
    }

    pub fn reader(&self) -> Reader<'_> {
        Reader { functions: self, group: None }
    }
}

/// Keeps the last group, because functions are read in their order.
pub struct Reader<'a> {
    functions: &'a StoredFunctions,
    group: Option<(usize, String)>,
}

impl Reader<'_> {
    pub fn read(&mut self, function: &Stored) -> Result<&str> {
        if self.group.as_ref().is_none_or(|(number, _)| *number != function.group) {
            let bytes = decompress_size_prepended(&self.functions.groups[function.group])
                .context("read a translated function")?;
            self.group = Some((function.group, String::from_utf8(bytes)?));
        }
        let text = self.group.as_ref().and_then(|(_, text)| text.get(function.place.clone()));
        text.context("read a translated function")
    }
}

#[cfg(test)]
mod tests {
    use super::{FUNCTIONS_PER_GROUP, StoredFunctions};

    #[test]
    fn functions_of_all_groups_are_read() {
        let texts: Vec<_> = (0..FUNCTIONS_PER_GROUP + 5)
            .map(|i| format!("define {i}\n{}}}\n", "x".repeat(i)))
            .collect();
        let mut stored = StoredFunctions::default();
        stored.add(&texts[..3]);
        stored.add(&texts[3..]);
        let mut reader = stored.reader();
        for (function, text) in stored.functions.iter().zip(&texts) {
            assert_eq!(reader.read(function).unwrap(), text);
            assert_eq!(Some(function.signature.as_str()), text.lines().next());
        }
        assert_eq!(stored.functions.len(), texts.len());
    }
}

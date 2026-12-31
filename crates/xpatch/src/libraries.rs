use anyhow::{Context, Result};
use macho::{Cache, Image};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Where the libraries are that are translated.
pub struct Libraries {
    cache: Option<Cache>,
}

pub fn file_name(path: &Path) -> Result<String> {
    let name = path.file_name().and_then(|name| name.to_str());
    Ok(name.context("invalid library filename")?.to_string())
}

impl Libraries {
    pub fn open(cache: Option<&Path>) -> Result<Self> {
        let cache =
            cache.map(|path| Cache::open(path).with_context(|| format!("open {}", path.display())));
        Ok(Self { cache: cache.transpose()? })
    }

    pub fn load(&self, path: &Path) -> Result<Image> {
        let image = match (&self.cache, path.to_str()) {
            (Some(cache), Some(name)) if cache.contains(name) => Image::from_cache(cache, name),
            _ => {
                let data = fs::read(path).with_context(|| format!("read {}", path.display()))?;
                Image::parse(&data)
            }
        };
        let mut image = image.with_context(|| format!("parse {}", path.display()))?;
        image.remove_constants(|addr, word| isa::decode(addr, word).is_ok())?;
        image.share_types()?;
        Ok(image)
    }

    /// Also returns the hashes of the functions.
    pub fn load_with_hashes(&self, path: &Path) -> Result<(Image, BTreeMap<u64, u64>)> {
        let image = self.load(path)?;
        let mut hashes = BTreeMap::new();
        for &start in &image.functions {
            let words = image.function_words(start)?;
            hashes.insert(start, macho::fingerprint_words(&words));
        }
        Ok((image, hashes))
    }

    pub fn names(&self) -> Result<impl Iterator<Item = &str>> {
        Ok(self.cache.as_ref().context("choose a shared cache with --cache")?.names())
    }

    /// The path of the library with this file name in the shared cache.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let mut paths = self.cache.as_ref()?.names().map(PathBuf::from);
        paths.find(|path| path.file_name().is_some_and(|other| other == name))
    }

    /// The path that other libraries on the disk are relative to.
    pub fn canonical_path(&self, path: &Path) -> Result<PathBuf> {
        if self.cache.as_ref().is_some_and(|c| path.to_str().is_some_and(|name| c.contains(name))) {
            return Ok(path.to_path_buf());
        }
        path.canonicalize().with_context(|| format!("read {}", path.display()))
    }
}

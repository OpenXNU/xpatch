use crate::assembly::join_functions;
use anyhow::{Context, Result, ensure};
use macho::{Cache, Image, Method};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Where the libraries are that are translated.
pub struct Libraries {
    cache: Option<Cache>,
    /// Libraries of macOS that are not translated. If there are none, no library of macOS is
    /// expected to be translated.
    native: Vec<String>,
}

pub fn file_name(path: &Path) -> Result<String> {
    let name = path.file_name().and_then(|name| name.to_str());
    Ok(name.context("invalid library filename")?.to_string())
}

impl Libraries {
    pub fn open(cache: Option<&Path>, native: Vec<String>) -> Result<Self> {
        ensure!(native.is_empty() || cache.is_some(), "--native needs --cache");
        let cache =
            cache.map(|path| Cache::open(path).with_context(|| format!("open {}", path.display())));
        Ok(Self { cache: cache.transpose()?, native })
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
        image.leave_out_retain_variants();
        image.leave_out_stack_checks();
        join_functions(&mut image)?;
        image.share_types()?;
        if let Some(cache) = self.cache.as_ref().filter(|_| self.has_translated_macos()) {
            let is_native = |name: &str| self.native.iter().any(|native| native == name);
            image.use_translated_macos(cache, is_native)?;
            image.add_names(patch::native_name);
        }
        Ok(image)
    }

    /// Also returns the hashes of the functions.
    pub fn load_with_hashes(&self, path: &Path) -> Result<(Image, BTreeMap<u64, u64>)> {
        let image = self.load(path)?;
        let hash =
            |&start: &u64| Ok((start, macho::fingerprint_words(&image.function_words(start)?)));
        let hashes = image.functions.par_iter().map(hash).collect::<Result<_>>()?;
        Ok((image, hashes))
    }

    /// The types of methods in macOS, if its libraries are translated.
    pub fn method_types(&self, selectors: &BTreeSet<&String>) -> Result<Vec<Method>> {
        match self.cache.as_ref().filter(|_| self.has_translated_macos()) {
            Some(cache) => Ok(cache.method_types(selectors)?),
            None => Ok(Vec::new()),
        }
    }

    /// Makes `method_types` fast for many libraries.
    pub fn remember_methods(&self) -> Result<()> {
        let cache = self.cache.as_ref().filter(|_| self.has_translated_macos());
        cache.map_or(Ok(()), |cache| Ok(cache.remember_methods()?))
    }

    /// The size of the code of a library, or of the file if it is not in the shared cache.
    pub fn code_bytes(&self, path: &Path) -> Result<u64> {
        match (&self.cache, path.to_str()) {
            (Some(cache), Some(name)) if cache.contains(name) => Ok(cache.code_bytes(name)?),
            _ => Ok(fs::metadata(path).with_context(|| format!("read {}", path.display()))?.len()),
        }
    }

    pub fn has_translated_macos(&self) -> bool {
        !self.native.is_empty()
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

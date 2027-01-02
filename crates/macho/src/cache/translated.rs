//! If all libraries of macOS are translated, they can call each other with the registers of arm64.
use super::file::Cache;
use crate::Image;
use crate::fixups::Fixup;
use crate::linkage::LinkedLibrary;
use crate::parse::MachoError;
use crate::swift::MANGLED_PREFIX;
use crate::symbols::Reexport;
use object::macho::{BIND_SPECIAL_DYLIB_SELF, BindDylib};
use std::collections::BTreeSet;

impl Image {
    /// Treats all libraries of the cache as translated, apart from the ones that `is_native`
    /// accepts.
    pub fn use_translated_macos(
        &mut self,
        cache: &Cache,
        is_native: impl Fn(&str) -> bool,
    ) -> Result<(), MachoError> {
        let mut translated = BTreeSet::new();
        for fixup in &mut self.fixups {
            let Fixup::Bind { symbol, library: number, .. } = fixup else {
                continue;
            };
            if self.linkage.library(*number).is_none()
                && let Some(found) = cache.number_of_owner(&self.linkage.libraries, symbol)?
            {
                *number = found;
            }
            let Some(library) = self.linkage.library(*number) else {
                continue;
            };
            let owner = cache.owner(library, symbol)?;
            if owner.is_some_and(|(owner, _)| !is_native(&owner)) {
                translated.insert(symbol.clone());
            }
        }
        self.foreign_imports.extend(translated);
        for reexport in self.reexports.iter_mut().filter(|reexport| reexport.is_renamed()) {
            let Some(library) = self.linkage.library(reexport.library) else {
                continue;
            };
            let owner = cache.owner(library, &reexport.original)?;
            let Some((owner, addr)) = owner.filter(|(owner, _)| !is_native(owner)) else {
                continue;
            };
            reexport.is_shared = !reexport.original.starts_with(MANGLED_PREFIX)
                && cache.is_function(&owner, addr)?;
        }
        Ok(())
    }

    /// Exports functions under a second name, if `new_name` returns one.
    pub fn add_names(&mut self, new_name: impl Fn(&str) -> Option<String>) {
        let names = self.exports.keys().filter_map(|original| {
            let (name, original) = (new_name(original)?, original.clone());
            let library = BIND_SPECIAL_DYLIB_SELF;
            let is_new = !self.exports.contains_key(&name);
            is_new.then_some(Reexport { name, library, original, is_shared: false })
        });
        let names: Vec<_> = names.collect();
        self.reexports.extend(names);
    }
}

impl Cache {
    /// The name of the library that the function or variable is in, and its address.
    fn owner(
        &self,
        library: &LinkedLibrary,
        name: &str,
    ) -> Result<Option<(String, u64)>, MachoError> {
        self.find_definition(&library.name, name, &mut BTreeSet::new())
    }

    /// Some imports do not say which library they are from.
    fn number_of_owner(
        &self,
        libraries: &[LinkedLibrary],
        name: &str,
    ) -> Result<Option<BindDylib>, MachoError> {
        for (library, number) in libraries.iter().zip(1..) {
            if self.owner(library, name)?.is_some() {
                return Ok(Some(BindDylib(number)));
            }
        }
        Ok(None)
    }
}

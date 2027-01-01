//! If all libraries of macOS are translated, they can call each other with the registers of arm64.
use super::file::Cache;
use crate::Image;
use crate::fixups::Fixup;
use crate::linkage::LinkedLibrary;
use crate::parse::MachoError;
use crate::symbols::Reexport;
use object::macho::BIND_SPECIAL_DYLIB_SELF;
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
        for fixup in &self.fixups {
            let Fixup::Bind { symbol, library, .. } = fixup else {
                continue;
            };
            let owner = match self.linkage.library(*library) {
                Some(library) => cache.owner(std::slice::from_ref(library), symbol)?,
                None => cache.owner(&self.linkage.libraries, symbol)?,
            };
            if owner.is_some_and(|owner| !is_native(&owner)) {
                translated.insert(symbol.clone());
            }
        }
        self.foreign_imports.extend(translated);
        Ok(())
    }

    /// Exports functions under a second name, if `new_name` returns one.
    pub fn add_names(&mut self, new_name: impl Fn(&str) -> Option<String>) {
        let names = self.exports.keys().filter_map(|original| {
            let (name, original) = (new_name(original)?, original.clone());
            Some(Reexport { name, library: BIND_SPECIAL_DYLIB_SELF, original })
        });
        self.reexports.extend(names);
    }
}

impl Cache {
    fn owner(&self, libraries: &[LinkedLibrary], name: &str) -> Result<Option<String>, MachoError> {
        for library in libraries {
            let found = self.find_definition(&library.name, name, &mut BTreeSet::new())?;
            if let Some((owner, _)) = found {
                return Ok(Some(owner));
            }
        }
        Ok(None)
    }
}

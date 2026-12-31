use crate::Image;
use crate::fixups::{Fixup, foreign_imports};
use crate::linkage::{LinkKind, LinkedLibrary};
use object::macho::{BIND_SPECIAL_DYLIB_WEAK_LOOKUP, BindDylib};

impl Image {
    /// Takes the symbols that `is_provided` accepts from the library `new_name` instead of
    /// `name`. Returns whether there are any.
    pub fn replace_library(
        &mut self,
        name: &str,
        new_name: &str,
        is_provided: impl Fn(&str) -> bool,
    ) -> bool {
        let Ok(number) = i32::try_from(self.linkage.libraries.len() + 1).map(BindDylib) else {
            return false;
        };
        let linkage = &self.linkage;
        // C++ functions that can have copies in several libraries do not say where they are from.
        let is_replaced = |library| match linkage.library(library) {
            Some(library) => library.name == name,
            None => library == BIND_SPECIAL_DYLIB_WEAK_LOOKUP,
        };
        let exports = &self.exports;
        let mut is_used = false;
        for fixup in &mut self.fixups {
            if let Fixup::Bind { symbol, library, .. } = fixup
                && is_replaced(*library)
                && is_provided(symbol)
                && !exports.contains_key(symbol)
            {
                *library = number;
                is_used = true;
            }
        }
        if is_used {
            let library = LinkedLibrary { name: new_name.to_owned(), kind: LinkKind::Required };
            self.linkage.libraries.push(library);
            self.foreign_imports = foreign_imports(&self.fixups, &self.linkage);
        }
        is_used
    }
}

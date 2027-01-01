//! Reads libraries of macOS, which are only in the shared cache of dyld.
//!
//! The linker of the cache removes the pointer tables and stubs of a library, and uses common ones
//! for all libraries. `borrow` puts the used parts of them back.
mod borrow;
mod code;
mod exports;
mod file;
mod method_types;
mod objc;
mod resolvers;
mod shared_file;
mod thread_vars;
mod translated;
mod variants;

pub(crate) use code::{jumps, words};
pub use file::Cache;

use crate::Image;
use crate::commands::parse_commands;
use crate::exceptions::Tables;
use crate::fixups::Fixup;
use crate::parse::{Contents, MachoError};
use crate::symbols;
use object::LittleEndian as LE;
use object::macho::MachHeader64;
use object::read::macho::MachHeader as _;

/// They belong to libobjc, but contain the names and selectors of all libraries.
const COMMON_SEGMENTS: [&str; 2] = ["__OBJC_RO", "__OBJC_RW"];

impl Image {
    pub fn from_cache(cache: &Cache, name: &str) -> Result<Self, MachoError> {
        let bytes = cache.header(name)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        let mut commands = parse_commands(header, bytes.as_slice(), |segment| {
            cache.read(segment.vmaddr.get(LE), segment.filesize.get(LE).min(segment.vmsize.get(LE)))
        })?;
        commands.segments.retain(|segment| !COMMON_SEGMENTS.contains(&segment.name.as_str()));
        thread_vars::restore(&mut commands)?;
        let linkedit = commands.linkedit;
        let data = cache.part(linkedit)?;
        let mut functions = commands.functions(data)?;
        let mut exports = commands.regular_exports(data)?;
        let resolved = symbols::with_resolvers(commands.exports(data)?, commands.text_base)?;
        exports.extend(cache.resolved_exports(resolved, &functions)?);
        let weak_exports = symbols::weak_exports(commands.exports(data)?)?;
        let absolute_exports = symbols::absolute_exports(commands.exports(data)?)?;
        let reexports = symbols::reexports(commands.exports(data)?)?;
        let local_names = symbols::local_functions(data, commands.symtab)?;
        let mut imports = cache.imports(commands.symtab, linkedit, &commands.linkage.libraries)?;

        imports.protocols.extend(cache.listed_protocols(&commands)?);
        let mut outside = cache.outside(&commands, &imports)?;
        outside.addresses.extend(cache.swift_references(&commands, &exports, &functions)?);
        let mut objc = cache.restore_objc(&commands)?;
        objc.write(&mut commands);
        let resolved = cache.resolved_pointers(&commands)?;
        objc.pointers.extend(resolved.into_iter().map(|(slot, target)| (slot, Some(target))));
        outside.addresses.extend(&objc.strings);
        let (stubs, own_stubs) = outside.stubs(cache, &imports, &exports);
        let exceptions = Tables::new(&commands.segments, commands.text_base, |slot| {
            cache.find_target(&commands.segments, &imports, slot)
        });
        let exceptions = exceptions.read(&commands.sections, &exports)?;
        let lazy_libraries = commands.lazy_libraries(data)?;
        let borrowed =
            cache.borrow(&mut commands, &imports, &outside, &lazy_libraries, &objc.pointers)?;
        functions.extend(borrowed.copied_stubs);
        functions.extend(own_stubs);
        functions.extend(outside.lazy_functions(cache, &commands.sections));
        let pointed = borrowed.fixups.iter().filter_map(|fixup| match *fixup {
            Fixup::Rebase { target, .. } => Some(target),
            _ => None,
        });
        outside.called.extend(pointed);
        functions.extend(outside.local_functions(cache, &commands.sections));
        functions.sort_unstable();
        functions.dedup();
        Contents {
            commands,
            functions,
            exports,
            weak_exports,
            absolute_exports,
            reexports,
            stubs,
            fixups: borrowed.fixups,
            lost_pointers: borrowed.lost_pointers,
            optional_imports: imports.optional,
            local_names,
            exceptions,
            lazy_libraries,
            direct_selectors: objc.selectors,
            method_offsets: objc.offsets,
        }
        .into_image()
    }
}

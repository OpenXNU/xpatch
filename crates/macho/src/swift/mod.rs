//! Finds the relative pointers in the metadata of Swift. The layouts are described in
//! `include/swift/ABI/Metadata.h` of the Swift repository.
mod async_functions;
mod calls;
mod conformances;
mod contexts;
mod enums;
mod functions;
mod generics;
mod key_paths;
mod layout_strings;
mod mangling;
mod names;
mod own_types;
mod references;
mod retain;

pub use mangling::SwiftArgs;
pub use references::Reference;
pub use retain::Retain;

use crate::fixups::Fixup;
use crate::parse::{Image, MachoError, Section, Segment};
use arm64::RegSet;
use enums::{UNUSED_ON_ARM64, UNUSED_ON_X86_64};
use own_types::OwnTypes;
use references::{References, section_words};
use std::collections::{BTreeMap, BTreeSet};

const SECTION_PREFIX: &str = "__swift5_";
const TYPES: &str = "__swift5_types";
const MORE_TYPES: &str = "__swift5_types2";
const REPLACEMENTS: &str = "__swift5_replace";
const OPAQUE_REPLACEMENTS: &str = "__swift5_replac2";
const ACCESSIBLE: &str = "__swift5_acfuncs";
const PROTOCOLS: &str = "__swift5_protos";
const CONFORMANCES: &str = "__swift5_proto";
const NAMES: &str = "__swift5_typeref";
const ENUMS: &str = "__swift5_mpenum";
const CONSTANTS: &str = "__const";
const OPAQUE_TYPE_SUFFIX: &str = "MQ";
const PROPERTY_SUFFIX: &str = "MV";
const REPLACEABLE_SUFFIX: &str = "FTx";
const OBJC_PREFIX: &str = "__objc_";
/// The builder of a shared cache stores the hash of the code of libcorecrypto here.
const CODE_HASH: &str = "__fips_hmacs";
const SEG_TEXT: &str = "__TEXT";
pub const MANGLED_PREFIX: &str = "$s";
/// The end of the types of async functions in their names.
const ASYNC_TYPES: [&str; 2] = ["YaF", "YaKF"];
/// Functions that call a method which later versions can move.
const DISPATCH_SUFFIX: &str = "Tj";
const ASYNC_RUNTIME: [&str; 7] = [
    "swift_distributed_execute_target",
    "swift_task_switch",
    "swift_task_future_wait",
    "swift_asyncLet_get",
    "swift_asyncLet_finish",
    "swift_continuation_await",
    "swift_taskGroup_wait",
];
/// In the names of all functions, after their types.
const FUNCTION: char = 'F';
pub(crate) const CLOSURE: &str = "fU";
/// Reads the captured values of a closure and calls it.
const FORWARDER: &str = "TA";
pub(crate) const WITNESS_SUFFIX: &str = "TW";
const METHOD_SUFFIX: &str = "Tq";
/// None of these functions has arguments on the stack.
const RUNTIME_ARGS: [u32; 6] = [8; 6];
const RUNTIME_PREFIX: &str = "swift_";

struct Metadata<'a> {
    refs: References<'a>,
    witnesses: Vec<(u64, u64)>,
}

impl Metadata<'_> {
    fn read_section(&mut self, section: &Section) -> Result<(), MachoError> {
        match section.sectname.as_str() {
            NAMES => self.read_names(section),
            TYPES | MORE_TYPES | PROTOCOLS => section_words(section).try_for_each(|at| {
                let context = self.refs.indirectable_with_flag(at)?;
                context.map_or(Ok(()), |context| self.read_context(context))
            }),
            CONFORMANCES => section_words(section).try_for_each(|at| {
                let conformance = self.refs.direct(at)?;
                conformance.map_or(Ok(()), |conformance| self.read_conformance(conformance))
            }),
            REPLACEMENTS => self.read_replacements(section),
            OPAQUE_REPLACEMENTS => self.read_opaque_replacements(section),
            ACCESSIBLE => self.read_accessible(section),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Swift {
    pub references: BTreeMap<u64, Reference>,
    pub async_functions: BTreeSet<u64>,
    /// The data that pointers to async functions point to, with the functions.
    pub async_records: BTreeMap<u64, u64>,
    /// References to requirements of protocols, with the functions for them.
    witnesses: Vec<(u64, u64)>,
    /// Names of closures and witnesses. There are none in stripped libraries.
    pub(crate) local_names: BTreeMap<u64, String>,
    /// Names of public enums whose values are different in native code.
    pub fixed_enums: Vec<String>,
}

pub(crate) fn read(
    sections: &[Section],
    segments: &[Segment],
    fixups: &[Fixup],
    exports: &BTreeMap<String, u64>,
    functions: &[u64],
) -> Result<Swift, MachoError> {
    let mut metadata = Metadata { refs: References::new(segments, fixups), witnesses: Vec::new() };
    for section in sections {
        metadata.read_section(section)?;
    }
    if let Some(names) = sections.iter().find(|section| section.sectname == NAMES) {
        for section in sections.iter().filter(|section| section.sectname == CONSTANTS) {
            metadata.find_key_paths(section, names)?;
        }
    }
    for (name, &addr) in exports.iter().filter(|(name, _)| name.starts_with(MANGLED_PREFIX)) {
        if name.ends_with(OPAQUE_TYPE_SUFFIX) {
            metadata.read_context(addr)?;
        } else if name.ends_with(PROPERTY_SUFFIX) {
            metadata.read_property(addr)?;
        } else if name.ends_with(REPLACEABLE_SUFFIX) {
            metadata.refs.direct(addr)?;
        }
    }
    let has_swift = sections.iter().any(is_swift);
    let mut swift = Swift::default();
    for section in sections.iter().filter(|section| section.sectname == ENUMS) {
        let enums = metadata.read_enums(section, exports, UNUSED_ON_ARM64)?;
        swift.fixed_enums.extend(enums);
    }
    if has_swift {
        metadata.find_async_functions(sections, functions, &mut swift)?;
        metadata.find_layout_functions(sections, functions)?;
        let runtime = exports.iter().filter(|(name, _)| is_async_runtime(name));
        swift.async_functions.extend(runtime.map(|(_, &addr)| addr));
    }
    Ok(Swift { references: metadata.refs.found, witnesses: metadata.witnesses, ..swift })
}

fn is_async_runtime(name: &str) -> bool {
    ASYNC_RUNTIME.iter().any(|prefix| name.starts_with(prefix))
}

/// Finds public enums of an `x86_64` library whose values are different in translated code.
pub(crate) fn native_enums(
    sections: &[Section],
    segments: &[Segment],
    exports: &BTreeMap<String, u64>,
) -> Result<Vec<String>, MachoError> {
    let mut metadata = Metadata { refs: References::new(segments, &[]), witnesses: Vec::new() };
    let mut enums = Vec::new();
    for section in sections.iter().filter(|section| section.sectname == ENUMS) {
        enums.extend(metadata.read_enums(section, exports, UNUSED_ON_X86_64)?);
    }
    Ok(enums)
}

/// Closures end with `fU_` or `fU1_`, and their forwarders with `TA` or `TA.1` after that.
pub(crate) fn is_closure(name: &str) -> bool {
    let is_number = |text: &str| text.bytes().all(|c| c.is_ascii_digit());
    let Some((_, end)) = name.rsplit_once(CLOSURE) else {
        return false;
    };
    let Some((index, end)) = end.split_once('_') else {
        return false;
    };
    let copy = end.strip_prefix(FORWARDER).map(|end| end.strip_prefix('.').unwrap_or(end));
    is_number(index) && (end.is_empty() || copy.is_some_and(is_number))
}

pub(crate) fn is_forwarder(name: &str) -> bool {
    is_closure(name) && !name.ends_with('_')
}

fn is_swift(section: &Section) -> bool {
    section.sectname.starts_with(SECTION_PREFIX)
}

impl Image {
    /// Sections that the runtime of Objective-C or Swift looks for, and the hash that is changed
    /// after linking.
    pub fn runtime_sections(&self, segment: &str) -> impl Iterator<Item = &Section> {
        self.sections.iter().filter(move |section| {
            let is_objc = section.sectname.starts_with(OBJC_PREFIX) && segment != SEG_TEXT;
            let is_named = is_objc || is_swift(section) || section.sectname == CODE_HASH;
            section.segname == segment && is_named
        })
    }

    /// Small libraries with Swift code have no section for it.
    #[must_use]
    pub fn has_swift(&self) -> bool {
        let is_mangled = |name: &String| name.starts_with(MANGLED_PREFIX);
        self.sections.iter().any(is_swift)
            || self.stubs.values().any(is_mangled)
            || self.exports.keys().any(is_mangled)
    }

    /// Stubs of functions that are only called from async functions, which they replace.
    #[must_use]
    pub fn async_stubs(&self) -> BTreeSet<u64> {
        let is_async = |name: &str| {
            let is_mangled = name.starts_with(MANGLED_PREFIX);
            is_mangled && ASYNC_TYPES.iter().any(|suffix| name.contains(suffix))
                || is_async_runtime(name)
        };
        self.stubs.iter().filter(|(_, name)| is_async(name)).map(|(&addr, _)| addr).collect()
    }

    /// The arguments of the functions and stubs that have a name. `inputs` tells which registers a
    /// function reads before it writes them.
    #[must_use]
    pub fn swift_args(&self, inputs: impl Fn(u64) -> RegSet) -> BTreeMap<u64, SwiftArgs> {
        if !self.has_swift() {
            return BTreeMap::new();
        }
        let types = OwnTypes::new(self, &inputs);
        let functions = self.exports.iter().map(|(name, &addr)| (addr, name.as_str()));
        let functions = functions.filter(|&(addr, _)| self.is_function(addr));
        let stubs = self.stubs.iter().map(|(&addr, name)| (addr, name.as_str()));
        let witnesses = &self.swift.local_names;
        let witnesses = witnesses.iter().filter(|(_, name)| !is_closure(name));
        let witnesses = witnesses.map(|(&addr, name)| (addr, name.as_str()));
        let named = witnesses.chain(functions).chain(stubs).chain(self.named_methods());
        let runtime = self.stubs.iter().filter(|(_, name)| is_async_runtime(name));
        let runtime = runtime.map(|(&addr, _)| {
            (addr, SwiftArgs { sizes: vec![RUNTIME_ARGS.to_vec()], ..SwiftArgs::default() })
        });
        named
            .filter(|(_, name)| name.starts_with(MANGLED_PREFIX))
            .filter_map(|(addr, name)| {
                let args = mangling::arguments(name, &types);
                let mut args = args.or_else(|| name.contains(FUNCTION).then(SwiftArgs::default))?;
                if inputs(addr).contains(own_types::SELF) {
                    args.set_changes_self();
                }
                Some((addr, args))
            })
            .chain(runtime)
            .chain(self.closures(&types))
            .collect()
    }

    fn closures(&self, types: &OwnTypes<'_>) -> impl Iterator<Item = (u64, SwiftArgs)> {
        let names = &self.swift.local_names;
        let forwarded: BTreeSet<&str> = names
            .values()
            .filter(|name| is_forwarder(name))
            .filter_map(|name| Some(name.rsplit_once(FORWARDER)?.0))
            .collect();
        let closures = names
            .iter()
            .filter(move |(_, name)| is_closure(name) && !forwarded.contains(&name[..]));
        closures.filter_map(|(&addr, name)| Some((addr, mangling::closure_arguments(name, types)?)))
    }

    /// The number of async functions that could be closures or witnesses, if the library was stripped.
    #[must_use]
    pub fn count_unnamed_async(&self) -> usize {
        if !self.swift.local_names.is_empty() {
            return 0;
        }
        let exports: BTreeSet<&u64> = self.exports.values().collect();
        self.swift.async_records.values().filter(|addr| !exports.contains(addr)).count()
    }

    /// Methods that other code finds through the description of a class or protocol.
    fn named_methods(&self) -> Vec<(u64, &str)> {
        let refs = References::new(&self.segments, &self.fixups);
        let descriptions: BTreeMap<u64, &str> = self
            .exports
            .iter()
            .filter(|(name, _)| name.ends_with(METHOD_SUFFIX))
            .map(|(name, &addr)| (addr, name.as_str()))
            .collect();
        let imports: BTreeMap<u64, &str> = self
            .fixups
            .iter()
            .filter_map(|fixup| match fixup {
                Fixup::Bind { vmaddr, symbol, .. } => Some((*vmaddr, symbol.as_str())),
                Fixup::Rebase { .. } => None,
            })
            .collect();
        let own = descriptions
            .iter()
            .filter_map(|(&addr, &name)| Some((refs.peek(addr + references::WORD).ok()??, name)));
        let witnesses = self.swift.witnesses.iter().filter_map(|&(requirement, function)| {
            let target = self.swift.references.get(&requirement)?;
            let name = if target.tag == 0 {
                descriptions.get(&target.target)
            } else {
                let own = refs.pointer(target.target).and_then(|addr| descriptions.get(&addr));
                own.or_else(|| imports.get(&target.target))
            };
            Some((function, *name?))
        });
        // The description of an async method has the address of its record.
        let function = |addr| self.swift.async_records.get(&addr).copied().unwrap_or(addr);
        own.chain(witnesses).map(|(addr, name)| (function(addr), name)).collect()
    }

    /// Stubs of functions that can be called without knowing their types.
    #[must_use]
    pub fn swift_stubs(&self) -> BTreeMap<u64, String> {
        let retains = self.retain_stubs();
        let stubs = self
            .stubs
            .iter()
            .filter(|(addr, name)| self.is_swift_function(name) && !retains.contains_key(addr));
        stubs.map(|(&addr, name)| (addr, name.clone())).collect()
    }

    /// Swift uses the same registers for the arguments on both architectures, apart from their
    /// names. This is not the case for C functions that take or return structs.
    #[must_use]
    pub fn is_swift_function(&self, name: &str) -> bool {
        (name.starts_with(MANGLED_PREFIX) || name.starts_with(RUNTIME_PREFIX)) && self.has_swift()
    }
}

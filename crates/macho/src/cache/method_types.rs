use super::file::{Cache, Contents};
use crate::commands::parse_commands;
use crate::objc::{METHOD_SECTION, Method, method_list};
use crate::parse::MachoError;
use object::LittleEndian as LE;
use object::macho::{MH_DYLIB, MachHeader64};
use object::read::macho::MachHeader as _;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The addresses of the types of all methods, by their selector.
pub(super) type MethodTypes = HashMap<String, Vec<u64>>;

struct Search<'a> {
    contents: &'a Contents,
    /// The address of the first selector.
    shared: u64,
    is_wanted: &'a (dyn Fn(&str) -> bool + Sync),
    /// The addresses of selectors and types. Every selector is only once in the cache, and has no
    /// set if it is not wanted.
    found: HashMap<u64, Option<HashSet<u64>>>,
}

impl Cache {
    /// The types of all methods with these selectors, without duplicates.
    pub fn method_types(&self, selectors: &BTreeSet<&String>) -> Result<Vec<Method>, MachoError> {
        let found;
        let methods = match self.methods.get() {
            Some(methods) => methods,
            None => {
                found = self.find_methods(&|name| selectors.contains(&name.to_string()))?;
                &found
            }
        };
        let mut out = Vec::new();
        for &selector in selectors {
            let places = methods.get(selector).into_iter().flatten();
            let types: BTreeSet<String> =
                places.map(|&addr| text(&self.contents, addr)).collect::<Result<_, _>>()?;
            out.extend(types.into_iter().map(|types| Method {
                selector: selector.clone(),
                types,
                function: None,
            }));
        }
        Ok(out)
    }

    /// Makes `method_types` fast for many libraries.
    pub fn remember_methods(&self) -> Result<(), MachoError> {
        let found = self.find_methods(&|_| true)?;
        self.methods.get_or_init(|| found);
        Ok(())
    }

    fn find_methods(
        &self,
        is_wanted: &(dyn Fn(&str) -> bool + Sync),
    ) -> Result<MethodTypes, MachoError> {
        let (contents, shared, starts) = (&self.contents, self.selectors, self.starts());
        let search = |starts: &[u64]| {
            let mut search = Search { contents, shared, is_wanted, found: HashMap::new() };
            starts.iter().try_for_each(|&start| search.library(start))?;
            Ok(search.found)
        };
        let per_thread = starts.len().div_ceil(rayon::current_num_threads()).max(1);
        let parts: Vec<_> =
            starts.par_chunks(per_thread).map(search).collect::<Result<_, MachoError>>()?;
        let mut found: HashMap<u64, HashSet<u64>> = HashMap::new();
        for (selector, types) in parts.into_iter().flatten() {
            if let Some(types) = types {
                found.entry(selector).or_default().extend(types);
            }
        }
        let named = |(selector, types): (u64, HashSet<u64>)| {
            Ok((text(contents, selector)?, types.into_iter().collect()))
        };
        found.into_par_iter().map(named).collect()
    }
}

fn text(contents: &Contents, addr: u64) -> Result<String, MachoError> {
    let mut bytes = contents.string(addr)?;
    bytes.pop();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl Search<'_> {
    fn library(&mut self, start: u64) -> Result<(), MachoError> {
        let bytes = self.contents.header(start)?;
        let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
        if header.filetype.get(LE) != MH_DYLIB {
            return Ok(());
        }
        let commands = parse_commands(header, bytes.as_slice(), |_| Ok(Vec::new()))?;
        for section in commands.sections.iter().filter(|section| section.sectname == METHOD_SECTION)
        {
            self.section(section.addr, &self.contents.read(section.addr, section.size)?)?;
        }
        Ok(())
    }

    fn section(&mut self, start: u64, bytes: &[u8]) -> Result<(), MachoError> {
        let word = |addr: u64| {
            let at = usize::try_from(addr - start).ok();
            let word = at.and_then(|at| bytes.get(at..)).and_then(|rest| rest.first_chunk());
            word.map(|&word| u32::from_le_bytes(word))
                .ok_or_else(|| MachoError::invalid("a list of methods leaves its section"))
        };
        for list in method_list::find_all(start..start + bytes.len() as u64, word)? {
            let flags = word(list)?;
            if flags & method_list::SHARED_SELECTORS == 0 {
                continue;
            }
            let entry_bytes = u64::from(flags & method_list::ENTRY_BYTES_MASK);
            for i in 0..u64::from(word(list + method_list::COUNT)?) {
                let name = list + method_list::HEADER_BYTES + i * entry_bytes;
                let types = name + method_list::TYPES;
                let (name, offset) = (word(name)?.cast_signed(), word(types)?.cast_signed());
                let is_shared = flags & method_list::SHARED_TYPES != 0;
                let base = if is_shared { self.shared } else { types };
                let selector = self.shared.wrapping_add_signed(name.into());
                let types = base.wrapping_add_signed(offset.into());
                if !self.found.contains_key(&selector) {
                    let is_wanted = (self.is_wanted)(&text(self.contents, selector)?);
                    self.found.insert(selector, is_wanted.then(HashSet::new));
                }
                if let Some(Some(known)) = self.found.get_mut(&selector) {
                    known.insert(types);
                }
            }
        }
        Ok(())
    }
}

use super::file::Cache;
use crate::commands::parse_commands;
use crate::objc::{METHOD_SECTION, Method, method_list};
use crate::parse::MachoError;
use object::LittleEndian as LE;
use object::macho::{MH_DYLIB, MachHeader64};
use object::read::macho::MachHeader as _;
use std::collections::{BTreeSet, HashMap};

/// The methods of all libraries that have one of these selectors.
struct Search<'a> {
    cache: &'a Cache,
    selectors: &'a BTreeSet<&'a String>,
    /// Every selector is only once in the cache.
    seen: HashMap<u64, Option<&'a String>>,
    found: BTreeSet<(&'a String, String)>,
}

impl Cache {
    /// The types of all methods with these selectors, without duplicates.
    pub fn method_types(&self, selectors: &BTreeSet<&String>) -> Result<Vec<Method>, MachoError> {
        let (seen, found) = (HashMap::new(), BTreeSet::new());
        let mut search = Search { cache: self, selectors, seen, found };
        for name in self.names() {
            let bytes = self.header(name)?;
            let header = MachHeader64::<LE>::parse(bytes.as_slice(), 0)?;
            if header.filetype.get(LE) != MH_DYLIB {
                continue;
            }
            let commands = parse_commands(header, bytes.as_slice(), |_| Ok(Vec::new()))?;
            let sections = commands.sections.iter();
            for section in sections.filter(|section| section.sectname == METHOD_SECTION) {
                search.section(section.addr, &self.read(section.addr, section.size)?)?;
            }
        }
        let found = search.found.into_iter();
        Ok(found
            .map(|(selector, types)| Method { selector: selector.clone(), types, function: None })
            .collect())
    }
}

impl Search<'_> {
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
                let shared = self.cache.selectors;
                let Some(selector) = self.selector(shared.wrapping_add_signed(name.into()))? else {
                    continue;
                };
                let is_shared = flags & method_list::SHARED_TYPES != 0;
                let base = if is_shared { shared } else { types };
                let types = self.text(base.wrapping_add_signed(offset.into()))?;
                self.found.insert((selector, types));
            }
        }
        Ok(())
    }

    fn text(&self, addr: u64) -> Result<String, MachoError> {
        let mut bytes = self.cache.string(addr)?;
        bytes.pop();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

impl<'a> Search<'a> {
    fn selector(&mut self, addr: u64) -> Result<Option<&'a String>, MachoError> {
        if let Some(&selector) = self.seen.get(&addr) {
            return Ok(selector);
        }
        let selector = self.selectors.get(&self.text(addr)?).copied();
        self.seen.insert(addr, selector);
        Ok(selector)
    }
}

use super::exports::Library;
use super::method_types::MethodTypes;
use super::shared_file::open_shared;
use crate::parse::MachoError;
use core::ops::Range;
use memmap2::Mmap;
use object::LittleEndian as LE;
use object::macho::{
    DYLD_CACHE_SLIDE_V5_PAGE_ATTR_NO_REBASE, DyldCacheHeader, DyldCacheMappingAndSlideInfo,
    DyldCacheSlideInfo5, DyldCacheSlidePointer5,
};
use object::read::macho::DyldSubCacheSlice;
use object::{ReadRef, U16};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

const POINTER_BYTES: u64 = 8;
const HIGH_BITS: u32 = 56;
const SLIDE_VERSION: u32 = 5;
/// Where the header of the prepared Objective-C data has the offset of the first selector.
const FIRST_SELECTOR: u64 = 48;
const SHORT_STRING_BYTES: u64 = 1 << 8;
const MAX_STRING_BYTES: u64 = 1 << 17;

/// The file in which macOS keeps its libraries, with all of its parts.
pub struct Cache {
    pub(super) contents: Contents,
    images: BTreeMap<String, u64>,
    /// Frameworks can also be linked without their version.
    short_names: BTreeMap<String, u64>,
    /// The address of the first selector.
    pub(super) selectors: u64,
    pub(super) libraries: RwLock<BTreeMap<String, Arc<Library>>>,
    /// The segments of all libraries.
    areas: OnceLock<Vec<Range<u64>>>,
    /// Pointers to functions with variants, and the function to use.
    pub(super) variants: BTreeMap<u64, u64>,
    pub(super) methods: OnceLock<MethodTypes>,
}

#[derive(Default)]
pub(super) struct Contents {
    files: Vec<Mmap>,
    mappings: Vec<Mapping>,
}

struct Mapping {
    addrs: Range<u64>,
    offset: u64,
    part: usize,
    is_code: bool,
    slide: Option<Slide>,
}

/// Where the pointers of each page start.
struct Slide {
    base: u64,
    page_bytes: u64,
    starts: Vec<u16>,
}

fn open(path: &Path) -> Result<Mmap, MachoError> {
    open_shared(path).map_err(|error| MachoError::invalid(format!("{}: {error}", path.display())))
}

fn read_slide<'a, R: ReadRef<'a>>(
    data: R,
    mapping: &DyldCacheMappingAndSlideInfo<LE>,
) -> Result<Option<Slide>, MachoError> {
    if mapping.slide_info_file_size.get(LE) == 0 {
        return Ok(None);
    }
    let damaged = |()| MachoError::invalid("the pointers of the shared cache are damaged");
    let mut offset = mapping.slide_info_file_offset.get(LE);
    let info: &DyldCacheSlideInfo5<LE> = data.read(&mut offset).map_err(damaged)?;
    if info.version.get(LE) != SLIDE_VERSION {
        return Err(MachoError::invalid("only the shared caches of arm64e are supported"));
    }
    let count = info.page_starts_count.get(LE) as usize;
    let starts = data.read_slice::<U16<LE>>(&mut offset, count).map_err(damaged)?;
    Ok(Some(Slide {
        base: info.value_add.get(LE),
        page_bytes: info.page_size.get(LE).into(),
        starts: starts.iter().map(|start| start.get(LE)).collect(),
    }))
}

impl Contents {
    fn mapping(&self, addr: u64) -> Result<&Mapping, MachoError> {
        let index = self.mappings.partition_point(|mapping| mapping.addrs.end <= addr);
        let mapping = self.mappings.get(index).filter(|mapping| mapping.addrs.contains(&addr));
        mapping.ok_or_else(|| MachoError::invalid(format!("{addr:#x} is not in the shared cache")))
    }

    pub(super) fn read(&self, addr: u64, len: u64) -> Result<Vec<u8>, MachoError> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let mapping = self.mapping(addr)?;
        if len > mapping.addrs.end - addr {
            return Err(MachoError::invalid(format!("{addr:#x} (+{len}) leaves its mapping")));
        }
        let offset = mapping.offset + (addr - mapping.addrs.start);
        let bytes = (&*self.files[mapping.part]).read_bytes_at(offset, len);
        bytes.map(<[u8]>::to_vec).map_err(|()| MachoError::invalid("the shared cache is too short"))
    }

    /// A string with the zero at its end. `object` only reads strings of a few kilobytes, and the
    /// types of Objective-C can be longer.
    pub(super) fn string(&self, addr: u64) -> Result<Vec<u8>, MachoError> {
        let available = self.mapping(addr)?.addrs.end - addr;
        let mut len = SHORT_STRING_BYTES;
        loop {
            let mut bytes = self.read(addr, len.min(available))?;
            if let Some(end) = bytes.iter().position(|&byte| byte == 0) {
                bytes.truncate(end + 1);
                return Ok(bytes);
            }
            if len >= available.min(MAX_STRING_BYTES) {
                return Err(MachoError::invalid(format!("no end of the string at {addr:#x}")));
            }
            len *= 8;
        }
    }
}

fn without_version(name: &str) -> Option<String> {
    let (framework, version) = name.rsplit_once("/Versions/")?;
    Some(format!("{framework}/{}", version.split_once('/')?.1))
}

impl Cache {
    /// Opens the first file, the others have to be next to it.
    pub fn open(path: &Path) -> Result<Self, MachoError> {
        let main = open(path)?;
        let header = DyldCacheHeader::<LE>::parse(&*main)?;
        header.parse_magic()?;
        let mut images = BTreeMap::new();
        for image in header.images(LE, &*main)? {
            let name = String::from_utf8_lossy(image.path(LE, &*main)?).into_owned();
            images.insert(name, image.address.get(LE));
        }
        let Some(DyldSubCacheSlice::V2(others)) = header.subcaches(LE, &*main)? else {
            return Err(MachoError::invalid("shared caches of this version are not supported"));
        };
        let mut paths = Vec::new();
        for other in others {
            let suffix = other.file_suffix.split(|&byte| byte == 0).next().unwrap_or_default();
            let mut path = OsString::from(path);
            path.push(String::from_utf8_lossy(suffix).as_ref());
            paths.push(path);
        }
        let objc = header.objc_opts_offset.get(LE);
        let mut cache = Self {
            contents: Contents::default(),
            short_names: images
                .iter()
                .filter_map(|(name, &start)| Some((without_version(name)?, start)))
                .collect(),
            images,
            selectors: 0,
            variants: BTreeMap::new(),
            methods: OnceLock::new(),
            libraries: RwLock::default(),
            areas: OnceLock::new(),
        };
        cache.add_part(main)?;
        for path in paths {
            cache.add_part(open(Path::new(&path))?)?;
        }
        cache.contents.mappings.sort_by_key(|mapping| mapping.addrs.start);
        // All offsets in this data start at the first mapping.
        let start = cache.contents.mappings.first().map_or(0, |mapping| mapping.addrs.start);
        cache.variants = cache.read_variants(start)?;
        let offset = cache.read(start + objc + FIRST_SELECTOR, POINTER_BYTES)?;
        cache.selectors =
            start + offset.first_chunk().map_or(0, |&bytes| u64::from_le_bytes(bytes));
        Ok(cache)
    }

    fn add_part(&mut self, data: Mmap) -> Result<(), MachoError> {
        let header = DyldCacheHeader::<LE>::parse(&*data)?;
        let mappings: &[DyldCacheMappingAndSlideInfo<LE>] = (&*data)
            .read_slice_at(
                header.mapping_with_slide_offset.get(LE).into(),
                header.mapping_with_slide_count.get(LE) as usize,
            )
            .map_err(|()| MachoError::invalid("the shared cache is damaged"))?;
        for mapping in mappings {
            let start = mapping.address.get(LE);
            self.contents.mappings.push(Mapping {
                addrs: start..start + mapping.size.get(LE),
                offset: mapping.file_offset.get(LE),
                part: self.contents.files.len(),
                is_code: mapping.init_prot.get(LE).0 & object::macho::VM_PROT_EXECUTE.0 != 0,
                slide: read_slide(&*data, mapping)?,
            });
        }
        self.contents.files.push(data);
        Ok(())
    }

    /// The names of all libraries.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.images.keys().map(String::as_str)
    }

    pub(super) fn start_of(&self, name: &str) -> Result<u64, MachoError> {
        self.find(name)
            .ok_or_else(|| MachoError::invalid(format!("{name} is not in the shared cache")))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    fn find(&self, name: &str) -> Option<u64> {
        self.images.get(name).or_else(|| self.short_names.get(name)).copied()
    }

    /// The file with this address, whose offsets the load commands of a library use.
    pub(super) fn part(&self, addr: u64) -> Result<&[u8], MachoError> {
        Ok(&self.contents.files[self.contents.mapping(addr)?.part])
    }

    pub(super) fn is_code(&self, addr: u64) -> bool {
        self.contents.mapping(addr).is_ok_and(|mapping| mapping.is_code)
    }

    pub(super) fn is_data(&self, addr: u64) -> bool {
        self.contents.mapping(addr).is_ok_and(|mapping| mapping.slide.is_some())
    }

    /// Pointers can also belong to all libraries.
    pub(super) fn belongs_to_library(&self, addr: u64) -> bool {
        let areas = self.areas.get_or_init(|| {
            let mut areas: Vec<_> =
                self.names().flat_map(|name| self.areas_of(name).unwrap_or_default()).collect();
            areas.sort_by_key(|area| area.start);
            areas
        });
        let next = areas.partition_point(|area| area.start <= addr);
        next.checked_sub(1).is_some_and(|index| areas[index].contains(&addr))
    }

    /// Data that has no pointers and belongs to all libraries, which are strings.
    pub(super) fn is_constant(&self, addr: u64) -> bool {
        self.contents.mapping(addr).is_ok_and(|mapping| !mapping.is_code && mapping.slide.is_none())
    }

    pub(super) fn read(&self, addr: u64, len: u64) -> Result<Vec<u8>, MachoError> {
        self.contents.read(addr, len)
    }

    pub(super) fn string(&self, addr: u64) -> Result<Vec<u8>, MachoError> {
        self.contents.string(addr)
    }

    /// Where the libraries start.
    pub(super) fn starts(&self) -> Vec<u64> {
        self.images.values().copied().collect()
    }

    /// The addresses and values of all pointers in a range.
    pub(super) fn pointers(&self, range: Range<u64>) -> Result<Vec<(u64, u64)>, MachoError> {
        let mut out = Vec::new();
        if range.is_empty() {
            return Ok(out);
        }
        let mapping = self.contents.mapping(range.start)?;
        let Some(slide) = &mapping.slide else {
            return Ok(out);
        };
        let start = mapping.addrs.start;
        let first = (range.start - start) / slide.page_bytes;
        let last = (range.end - 1 - start) / slide.page_bytes;
        for page in first..=last {
            let begin = slide.starts.get(usize::try_from(page).unwrap_or(usize::MAX));
            let Some(&begin) =
                begin.filter(|&&begin| begin != DYLD_CACHE_SLIDE_V5_PAGE_ATTR_NO_REBASE)
            else {
                continue;
            };
            let page = start + page * slide.page_bytes;
            let bytes = self.read(page, slide.page_bytes)?;
            let mut at = u64::from(begin);
            while let Some(raw) = bytes.get(at as usize..).and_then(|rest| rest.first_chunk()) {
                let pointer = DyldCacheSlidePointer5(u64::from_le_bytes(*raw));
                let tag = if pointer.is_auth() { 0 } else { pointer.high8() << HIGH_BITS };
                if range.contains(&(page + at)) {
                    out.push((page + at, (slide.base + pointer.runtime_offset()) | tag));
                }
                if pointer.next() == 0 {
                    break;
                }
                at += pointer.next() * POINTER_BYTES;
            }
        }
        Ok(out)
    }

    pub(super) fn pointer(&self, addr: u64) -> Result<Option<u64>, MachoError> {
        let found = self.pointers(addr..addr + POINTER_BYTES)?;
        let found = found.iter().find(|&&(at, _)| at == addr).map(|&(_, target)| target);
        Ok(found.or_else(|| self.variants.get(&addr).copied()))
    }

    /// Pointers to optional functions and variables that do not exist.
    pub(super) fn is_null(&self, addr: u64) -> Result<bool, MachoError> {
        let is_aligned = addr.is_multiple_of(POINTER_BYTES);
        let has_target = !is_aligned || self.has_variants(addr);
        Ok(!has_target && self.read(addr, POINTER_BYTES)?.iter().all(|&byte| byte == 0))
    }
}

#[cfg(test)]
mod tests {
    use super::without_version;

    #[test]
    fn frameworks_have_a_name_without_a_version() {
        let name =
            without_version("/S/Kit.framework/Versions/A/Frameworks/B.framework/Versions/C/B");
        let expected = "/S/Kit.framework/Versions/A/Frameworks/B.framework/B";
        assert_eq!(name.as_deref(), Some(expected));
        assert_eq!(without_version("/usr/lib/libz.1.dylib"), None);
    }
}

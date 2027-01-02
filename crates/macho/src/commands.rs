use crate::lazy::{self, LC_LAZY_LOAD_DYLIB_INFO, LazyLibrary};
use crate::linkage::{FileKind, Linkage};
use crate::parse::{MAIN, MachoError, Section, Segment};
use crate::symbols;
use object::macho::{
    self, DyldInfoCommand, DysymtabCommand, LinkeditDataCommand, MachHeader64, Section64,
    SegmentCommand64, SymtabCommand,
};
use object::read::macho::{
    ExportsTrieIterator, LoadCommandVariant, MachHeader, Section as _, Segment as _,
};
use object::{LittleEndian, ReadRef};
use std::collections::BTreeMap;

const MAX_SEGMENT_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const SELECTOR_STUBS: &str = "__objc_stubs";
const SELECTOR_STUB_BYTES: usize = 32;
/// The name for the start of a program, which the linker defines.
const PROGRAM_HEADER: &str = "_mh_execute_header";

pub(crate) struct Commands<'a> {
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    /// Also of the segments that are left out above.
    pub segment_addrs: Vec<u64>,
    pub text_base: u64,
    /// The address of the symbols and similar tables.
    pub linkedit: u64,
    pub linkage: Linkage,
    pub lazy_libraries: Vec<&'a LinkeditDataCommand<LittleEndian>>,
    pub func_starts: Option<&'a LinkeditDataCommand<LittleEndian>>,
    pub exports_trie: Option<&'a LinkeditDataCommand<LittleEndian>>,
    pub chained_fixups: Option<&'a LinkeditDataCommand<LittleEndian>>,
    pub dyld_info: Option<&'a DyldInfoCommand<LittleEndian>>,
    pub symtab: Option<&'a SymtabCommand<LittleEndian>>,
    pub dysymtab: Option<&'a DysymtabCommand<LittleEndian>>,
}

impl Commands<'_> {
    pub fn lazy_libraries<'d>(
        &self,
        data: impl ReadRef<'d>,
    ) -> Result<Vec<LazyLibrary>, MachoError> {
        let commands = self.lazy_libraries.iter();
        commands.map(|command| lazy::read(data, command, self.text_base)).collect()
    }

    pub fn functions<'d>(&self, data: impl ReadRef<'d>) -> Result<Vec<u64>, MachoError> {
        let mut functions = match (self.func_starts, &self.linkage.kind) {
            (Some(starts), _) => {
                symbols::parse_function_starts(data, starts, self.text_base, &self.sections)?
            }
            (None, FileKind::Program { main, .. }) => {
                symbols::find_functions(data, &self.sections, self.text_base + main)?
            }
            _ => return Err(MachoError::invalid("missing LC_FUNCTION_STARTS")),
        };
        functions.extend(selector_stubs(&self.sections));
        functions.sort_unstable();
        Ok(functions)
    }

    pub fn exports<'d>(
        &self,
        data: impl ReadRef<'d>,
    ) -> Result<Option<ExportsTrieIterator<'d>>, MachoError> {
        symbols::exports_trie(data, self.exports_trie, self.dyld_info)
    }

    /// Includes `main` of a program, although nothing has to export it.
    pub fn regular_exports<'d>(
        &self,
        data: impl ReadRef<'d>,
    ) -> Result<BTreeMap<String, u64>, MachoError> {
        let mut exports = symbols::regular_exports(self.exports(data)?, self.text_base)?;
        if let FileKind::Program { main, .. } = self.linkage.kind {
            if main == 0 {
                return Err(MachoError::invalid("the program has no main function"));
            }
            exports.remove(PROGRAM_HEADER);
            exports.insert(MAIN.to_string(), self.text_base + main);
        }
        Ok(exports)
    }
}

/// `read` returns the content of a segment, without the zeros at its end.
pub(crate) fn parse_commands<'a>(
    header: &MachHeader64<LittleEndian>,
    data: &'a [u8],
    read: impl Fn(&SegmentCommand64<LittleEndian>) -> Result<Vec<u8>, MachoError>,
) -> Result<Commands<'a>, MachoError> {
    let endian = LittleEndian;
    let mut cmds = Commands {
        segments: Vec::new(),
        sections: Vec::new(),
        text_base: 0,
        linkedit: 0,
        segment_addrs: Vec::new(),
        linkage: Linkage::new(header.filetype(endian))?,
        lazy_libraries: Vec::new(),
        func_starts: None,
        exports_trie: None,
        chained_fixups: None,
        dyld_info: None,
        symtab: None,
        dysymtab: None,
    };
    let mut iter = header.load_commands(endian, data, 0)?;
    while let Some(cmd) = iter.next()? {
        match cmd.variant()? {
            LoadCommandVariant::Segment64(seg, sec_data) => {
                add_segment(seg, sec_data, &mut cmds, &read)?;
            }
            LoadCommandVariant::DyldInfo(info) => cmds.dyld_info = Some(info),
            LoadCommandVariant::Symtab(sym) => cmds.symtab = Some(sym),
            LoadCommandVariant::Dysymtab(dysym) => cmds.dysymtab = Some(dysym),
            LoadCommandVariant::LinkeditData(ld) => match ld.cmd.get(endian) {
                macho::LC_FUNCTION_STARTS => cmds.func_starts = Some(ld),
                macho::LC_DYLD_EXPORTS_TRIE => cmds.exports_trie = Some(ld),
                macho::LC_DYLD_CHAINED_FIXUPS => cmds.chained_fixups = Some(ld),
                _ => {}
            },
            _ if cmd.cmd() == LC_LAZY_LOAD_DYLIB_INFO => cmds.lazy_libraries.push(cmd.data()?),
            _ => cmds.linkage.read(cmd)?,
        }
    }
    Ok(cmds)
}

pub(crate) fn segment_content(
    data: &[u8],
    segment: &SegmentCommand64<LittleEndian>,
) -> Result<Vec<u8>, MachoError> {
    let len = segment.filesize(LittleEndian).min(segment.vmsize(LittleEndian));
    let content = data.read_bytes_at(segment.fileoff(LittleEndian), len);
    let content = content.map_err(|()| MachoError::invalid("segment extends past end of file"))?;
    Ok(content.to_vec())
}

fn add_segment(
    seg: &SegmentCommand64<LittleEndian>,
    sec_data: &[u8],
    cmds: &mut Commands<'_>,
    read: impl Fn(&SegmentCommand64<LittleEndian>) -> Result<Vec<u8>, MachoError>,
) -> Result<(), MachoError> {
    let endian = LittleEndian;
    let name = String::from_utf8_lossy(seg.name()).into_owned();
    let vmaddr = seg.vmaddr(endian);
    let vmsize = seg.vmsize(endian);
    let fileoff = seg.fileoff(endian);
    let filesize = seg.filesize(endian);
    cmds.segment_addrs.push(vmaddr);
    if name == macho::SEG_TEXT {
        cmds.text_base = vmaddr;
    } else if name == macho::SEG_LINKEDIT {
        cmds.linkedit = vmaddr;
    }
    if name != macho::SEG_LINKEDIT && name != macho::SEG_PAGEZERO && vmsize > 0 {
        if vmsize > MAX_SEGMENT_BYTES {
            return Err(MachoError::invalid(format!("segment {name} too large")));
        }
        let vmsize_usize =
            usize::try_from(vmsize).map_err(|_| MachoError::invalid("vmsize overflow"))?;
        let mut content = read(seg)?;
        content.resize(vmsize_usize, 0);
        cmds.segments.push(Segment {
            name,
            vmaddr,
            vmsize,
            fileoff,
            filesize,
            writable: (seg.initprot.get(endian).0 & macho::VM_PROT_WRITE.0) != 0,
            content,
        });
    }
    let secs: &[Section64<LittleEndian>] = seg.sections(endian, sec_data)?;
    for s in secs {
        cmds.sections.push(Section {
            sectname: String::from_utf8_lossy(s.name()).into_owned(),
            segname: String::from_utf8_lossy(s.segment_name()).into_owned(),
            addr: s.addr.get(endian),
            size: s.size.get(endian),
            align: 1u64.checked_shl(s.align.get(endian)).unwrap_or(1),
            offset: s.offset.get(endian),
            flags: s.flags.get(endian).0,
            reserved1: s.reserved1.get(endian),
            reserved2: s.reserved2.get(endian),
        });
    }
    Ok(())
}

fn selector_stubs(sections: &[Section]) -> impl Iterator<Item = u64> {
    sections.iter().filter(|section| section.sectname == SELECTOR_STUBS).flat_map(|section| {
        (section.addr..section.addr + section.size).step_by(SELECTOR_STUB_BYTES)
    })
}

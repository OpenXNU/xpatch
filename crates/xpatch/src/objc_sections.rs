use crate::split_info;
use anyhow::{Context, Result, bail, ensure};
use lift::IMAGE_SECTION;
use macho::Image;
use object::macho::{
    LC_CODE_SIGNATURE, LC_SEGMENT_64, LC_SEGMENT_SPLIT_INFO, LC_SYMTAB, LinkeditDataCommand,
    LoadCommand, MachHeader64, N_SECT, Nlist64, Section64, SegmentCommand64, SymtabCommand,
};
use object::pod::{bytes_of, from_bytes, from_bytes_mut, slice_from_bytes, slice_from_bytes_mut};
use object::read::macho::{Nlist as _, Section as _};
use object::{LittleEndian as LE, Pod};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// Room for more section headers, which the linker has to leave free.
pub const HEADER_PAD: &str = "0x2000";

/// The runtimes of Objective-C and Swift find classes, types and so on by the names of their
/// sections.
/// The linker would move sections around, but the translated code relies on the distances between
/// them. So each segment is linked as one section, and gets its original section headers here.
pub fn restore(file: &mut [u8], image: &Image) -> Result<()> {
    let header_bytes = size_of::<MachHeader64<LE>>();
    let header: MachHeader64<LE> = *view(file, 0)?;
    let mut new = Commands { numbers: vec![Vec::new()], ..Commands::default() };
    let mut at = header_bytes;
    for _ in 0..header.ncmds.get(LE) {
        let command: &LoadCommand<LE> = view(file, at)?;
        let bytes = command.cmdsize.get(LE) as usize;
        let raw = file.get(at..at + bytes).context("load command outside the file")?;
        match command.cmd.get(LE) {
            LC_SYMTAB => new.symtab = Some(*view(file, at)?),
            LC_CODE_SIGNATURE => new.signature = Some(*view(file, at)?),
            LC_SEGMENT_SPLIT_INFO => new.split_info = Some(*view(file, at)?),
            _ => {}
        }
        if command.cmd.get(LE) == LC_SEGMENT_64 {
            new.add_segment(raw, image)?;
        } else {
            new.bytes.extend_from_slice(raw);
        }
        at += bytes;
    }
    let end = header_bytes + new.bytes.len();
    ensure!(end <= new.first_section.unwrap_or(0), "no room for the section headers");
    file[header_bytes..at].fill(0);
    file[header_bytes..end].copy_from_slice(&new.bytes);
    let header: &mut MachHeader64<LE> = view_mut(file, 0)?;
    header.sizeofcmds.set(LE, u32::try_from(new.bytes.len())?);
    if let Some(symtab) = new.symtab {
        renumber_symbols(file, &symtab, &new.numbers)?;
    }
    if let Some(split_info) = new.split_info {
        split_info::renumber_sections(file, &split_info, &new.numbers)?;
    }
    if let Some(signature) = new.signature {
        update_signature(file, signature.dataoff.get(LE) as usize)?;
    }
    Ok(())
}

#[derive(Default)]
struct Commands {
    bytes: Vec<u8>,
    first_section: Option<usize>,
    /// Numbers and addresses of the new sections, by the number of the old one. They start at 1.
    numbers: Vec<Vec<(usize, u64)>>,
    section_count: usize,
    symtab: Option<SymtabCommand<LE>>,
    signature: Option<LinkeditDataCommand<LE>>,
    split_info: Option<LinkeditDataCommand<LE>>,
}

impl Commands {
    fn add_segment(&mut self, raw: &[u8], image: &Image) -> Result<()> {
        let mut segment: SegmentCommand64<LE> = *view(raw, 0)?;
        let old: &[Section64<LE>] =
            slice(raw, size_of::<SegmentCommand64<LE>>(), segment.nsects.get(LE) as usize)?;
        let mut sections = Vec::new();
        for section in old {
            let offset = section.offset.get(LE) as usize;
            if offset != 0 {
                self.first_section = Some(self.first_section.map_or(offset, |o| o.min(offset)));
            }
            let new = if section.name() == IMAGE_SECTION.as_bytes() {
                split(section, image)?
            } else {
                vec![*section]
            };
            let addresses = new.iter().map(|section| section.addr.get(LE));
            self.numbers.push((self.section_count + 1..).zip(addresses).collect());
            self.section_count += new.len();
            sections.extend(new);
        }
        let bytes = size_of_val(&segment) + size_of_val(sections.as_slice());
        segment.cmdsize.set(LE, u32::try_from(bytes)?);
        segment.nsects.set(LE, u32::try_from(sections.len())?);
        self.bytes.extend_from_slice(bytes_of(&segment));
        for section in &sections {
            self.bytes.extend_from_slice(bytes_of(section));
        }
        Ok(())
    }
}

fn split(whole: &Section64<LE>, image: &Image) -> Result<Vec<Section64<LE>>> {
    let name = String::from_utf8_lossy(whole.segment_name()).into_owned();
    let segment = image
        .segments
        .iter()
        .find(|segment| segment.name == name)
        .with_context(|| format!("segment {name} is not in the library"))?;
    let mut named: Vec<_> = image.runtime_sections(&name).filter(|s| s.size > 0).collect();
    named.sort_by_key(|section| section.addr);

    let mut out = Vec::new();
    let mut add = |range: Range<u64>, name: &str, align: u64, flags: u32| -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let start = range.start - segment.vmaddr;
        let mut section = *whole;
        section.sectname = [0; 16];
        section.sectname[..name.len()].copy_from_slice(name.as_bytes());
        section.addr.set(LE, whole.addr.get(LE) + start);
        section.size.set(LE, range.end - range.start);
        section.offset.set(LE, whole.offset.get(LE) + u32::try_from(start)?);
        section.align.set(LE, align.trailing_zeros());
        section.flags.set(LE, object::macho::SectionFlags(flags));
        out.push(section);
        Ok(())
    };
    let mut done = segment.vmaddr;
    for section in named {
        ensure!(section.addr >= done, "section {} overlaps another one", section.sectname);
        add(done..section.addr, IMAGE_SECTION, 1, 0)?;
        done = section.addr + section.size;
        add(section.addr..done, &section.sectname, section.align, section.flags)?;
    }
    add(done..segment.vmaddr + whole.size.get(LE), IMAGE_SECTION, 1, 0)?;
    Ok(out)
}

fn renumber_symbols(
    file: &mut [u8],
    symtab: &SymtabCommand<LE>,
    numbers: &[Vec<(usize, u64)>],
) -> Result<()> {
    let start = symtab.symoff.get(LE) as usize;
    let bytes = file.get_mut(start..).context("symbols outside the file")?;
    let (symbols, _) = slice_from_bytes_mut::<Nlist64<LE>>(bytes, symtab.nsyms.get(LE) as usize)
        .ok()
        .context("symbols outside the file")?;
    for symbol in symbols {
        if symbol.is_stab() || symbol.n_type().typ() != N_SECT {
            continue;
        }
        let value = symbol.n_value.get(LE);
        let new = numbers.get(usize::from(symbol.n_sect)).and_then(|sections| {
            let after = sections.iter().position(|&(_, addr)| addr > value);
            sections.get(after.unwrap_or(sections.len()).saturating_sub(1))
        });
        let &(number, _) = new.context("symbol in an unknown section")?;
        symbol.n_sect = u8::try_from(number).context("too many sections")?;
    }
    Ok(())
}

/// Offsets in the signature, which is big-endian.
mod code_directory {
    pub const MAGIC: u32 = 0xfade_0c02;
    pub const HASH_OFFSET: usize = 16;
    pub const CODE_SLOTS: usize = 28;
    pub const CODE_LIMIT: usize = 32;
    pub const HASH_TYPE: usize = 37;
    pub const PAGE_SHIFT: usize = 39;
    pub const SHA256: u8 = 2;
}
/// Magic number, size and count come before the list of parts, each with a type and an offset.
const FIRST_PART_OFFSET: usize = 16;

fn update_signature(file: &mut [u8], start: usize) -> Result<()> {
    ensure!(start <= file.len(), "signature outside the file");
    let (code, signature) = file.split_at_mut(start);
    let number = |signature: &[u8], at: usize| -> Result<usize> {
        let bytes = signature.get(at..).and_then(<[u8]>::first_chunk);
        Ok(u32::from_be_bytes(*bytes.context("signature is too short")?) as usize)
    };
    let directory = number(signature, FIRST_PART_OFFSET)?;
    let directory = signature.get_mut(directory..).context("signature is too short")?;
    if number(directory, 0)? != code_directory::MAGIC as usize
        || directory.get(code_directory::HASH_TYPE) != Some(&code_directory::SHA256)
    {
        bail!("unknown kind of signature");
    }
    let hashes = number(directory, code_directory::HASH_OFFSET)?;
    let slots = number(directory, code_directory::CODE_SLOTS)?;
    let limit = number(directory, code_directory::CODE_LIMIT)?;
    let page = 1 << directory[code_directory::PAGE_SHIFT];
    let hash_bytes = <Sha256 as Digest>::output_size();
    let slots = directory
        .get_mut(hashes..hashes + slots * hash_bytes)
        .context("signature is too short")?
        .chunks_exact_mut(hash_bytes);
    let code = code.get(..limit).context("signature covers more than the file")?;
    for (page, slot) in code.chunks(page).zip(slots) {
        slot.copy_from_slice(&Sha256::digest(page));
    }
    Ok(())
}

pub fn view<T: Pod>(data: &[u8], at: usize) -> Result<&T> {
    let value = data.get(at..).and_then(|data| from_bytes(data).ok());
    Ok(value.context("Mach-O file is too short")?.0)
}

pub fn view_mut<T: Pod>(data: &mut [u8], at: usize) -> Result<&mut T> {
    let value = data.get_mut(at..).and_then(|data| from_bytes_mut(data).ok());
    Ok(value.context("Mach-O file is too short")?.0)
}

fn slice<T: Pod>(data: &[u8], at: usize, count: usize) -> Result<&[T]> {
    let values = data.get(at..).and_then(|data| slice_from_bytes(data, count).ok());
    Ok(values.context("Mach-O file is too short")?.0)
}

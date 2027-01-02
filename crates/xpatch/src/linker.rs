use crate::build::BuildOpts;
use crate::linked_file;
use crate::objc_sections::{self, HEADER_PAD};
use crate::toolchain::ALIGN_FUNCTIONS;
use anyhow::{Context, Result};
use macho::{FileKind, Fixup, Image, LinkKind, LinkedLibrary, Section, ThreadVar};
use object::macho::{S_ATTR_PURE_INSTRUCTIONS, S_ATTR_SOME_INSTRUCTIONS, SEG_TEXT};
use patch::compiler::{MACOS_VERSION, X86_64_TARGET, find_tool, run};
use patch::{Compiler, shared_symbol};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// These are in libSystem. The code for exclusive accesses and for the counter uses them.
const RUNTIME_SYMBOLS: [&str; 2] = ["_mach_absolute_time", "__tlv_bootstrap"];
/// Sections with constants that compilers and linkers create. Programs look up all others by their
/// names, for example the one with an Info.plist.
const GENERATED_SECTIONS: [&str; 16] = [
    "__const",
    "__cstring",
    "__dof_",
    "__eh_frame",
    "__fips_hmacs",
    "__gcc_except_tab",
    "__init_offsets",
    "__lazy_helpers",
    "__literal",
    "__objc_",
    "__oslogstring",
    "__swift",
    "__text",
    "__thread_starts",
    "__unwind_info",
    "__ustring",
];

/// What the new file is like, apart from its code.
pub struct Output<'a> {
    /// The file name of the original.
    pub name: &'a str,
    pub image: &'a Image,
    pub shared_exports: Vec<String>,
}

pub fn link(
    compiler: &Compiler,
    output: &Output<'_>,
    objects: &[PathBuf],
    out: &Path,
    opts: &BuildOpts,
) -> Result<()> {
    let image = output.image;
    let numbers = absolute_symbols(compiler, image)?;
    run(link_command(compiler, output, opts)?.args(objects).args(numbers).arg("-o").arg(out))?;
    let is_upward = |library: &LinkedLibrary| library.kind == LinkKind::Upward;
    let has_upward = image.linkage.libraries.iter().any(is_upward);
    if has_upward || !image.weak_exports.is_empty() || has_runtime_sections(image) {
        let mut file = fs::read(out).context("read linked file")?;
        if has_upward {
            linked_file::mark_upward_libraries(&mut file, image)?;
        }
        if !image.weak_exports.is_empty() {
            linked_file::mark_weak_exports(&mut file, &image.weak_exports)?;
        }
        objc_sections::restore(&mut file, image)?;
        let permissions = fs::metadata(out).context("read linked file")?.permissions();
        // macOS remembers the signature of an existing file.
        fs::remove_file(out).context("replace linked file")?;
        fs::write(out, file).context("write linked file")?;
        fs::set_permissions(out, permissions).context("write linked file")?;
    }
    Ok(())
}

fn absolute_symbols(compiler: &Compiler, image: &Image) -> Result<Option<PathBuf>> {
    if image.absolute_exports.is_empty() {
        return Ok(None);
    }
    let symbols = image.absolute_exports.iter();
    let code: String = symbols
        .map(|(name, value)| format!(".globl \"_{name}\"\n\"_{name}\" = {value:#x}\n"))
        .collect();
    let (source, object) = (compiler.tmp.join("numbers.s"), compiler.tmp.join("numbers.o"));
    fs::write(&source, code).context("write assembly file")?;
    run(compiler.clang(X86_64_TARGET).arg("-c").arg(&source).arg("-o").arg(&object))?;
    Ok(Some(object))
}

fn has_runtime_sections(image: &Image) -> bool {
    image.segments.iter().any(|segment| image.runtime_sections(&segment.name).next().is_some())
}

pub fn link_command(
    compiler: &Compiler,
    &Output { name, image, ref shared_exports }: &Output<'_>,
    opts: &BuildOpts,
) -> Result<Command> {
    let exports = compiler.tmp.join("exports");
    let types = image.shared_types.values().map(|ty| &ty.symbol);
    let reexports = image.reexports.iter().filter(|reexport| reexport.is_renamed());
    let shared = reexports.clone().filter(|reexport| reexport.is_shared);
    let shared: Vec<String> = shared.map(|reexport| shared_symbol(&reexport.name)).collect();
    let reexports = reexports.map(|reexport| &reexport.name);
    let names = image
        .exports
        .keys()
        .chain(image.absolute_exports.keys())
        .chain(shared_exports)
        .chain(types)
        .chain(reexports)
        .chain(&shared);
    let symbols: String = names.map(|name| format!("_{name}\n")).collect();
    fs::write(&exports, symbols).context("write export list")?;

    let mut cmd = match &opts.linker {
        Some(linker) => Command::new(linker),
        None => lld(opts)?,
    };
    cmd.args(["-arch", "x86_64", "-x", "-adhoc_codesign"]);
    match &image.linkage.kind {
        FileKind::Program { stack_bytes, .. } => {
            cmd.arg("-execute");
            if *stack_bytes != 0 {
                cmd.args(["-stack_size", &format!("{stack_bytes:#x}")]);
            }
        }
        FileKind::Library(own_name) => {
            let name = if own_name.is_empty() { name } else { own_name };
            cmd.args(["-dylib", "-install_name", name]);
        }
        FileKind::Plugin => _ = cmd.arg("-bundle"),
    }
    cmd.args(["-platform_version", "macos", MACOS_VERSION, &sdk_version(image.linkage.sdk)]);
    for symbol in RUNTIME_SYMBOLS {
        cmd.args(["-U", symbol]);
    }
    cmd.arg("-exported_symbols_list").arg(&exports);
    if has_runtime_sections(image) {
        cmd.args(["-headerpad", HEADER_PAD]);
    }
    if image.has_imports {
        cmd.args(["-undefined", "dynamic_lookup"]);
    }
    for path in &image.linkage.search_paths {
        cmd.args(["-rpath", path]);
    }
    add_named_sections(&mut cmd, compiler, image)?;
    for (i, library) in image.linkage.libraries.iter().enumerate() {
        let stub = compiler.tmp.join(format!("library_{i}.tbd"));
        fs::write(&stub, library_stub(image, library)).context("write library stub")?;
        let is_reexported = opts.linker.is_none()
            && image.reexports.iter().any(|reexport| {
                !reexport.is_renamed() && image.linkage.library(reexport.library) == Some(library)
            });
        cmd.arg(match library.kind {
            _ if is_reexported => "-reexport_library",
            LinkKind::Required | LinkKind::Upward => "-needed_library",
            LinkKind::Optional => "-weak_library",
            LinkKind::Exported => "-reexport_library",
        });
        cmd.arg(stub);
    }
    if opts.linker.is_some() {
        let names = compiler.tmp.join("reexports");
        fs::write(&names, reexported_symbols(image)).context("write re-export list")?;
        cmd.arg("-reexported_symbols_list").arg(names);
    }
    Ok(cmd)
}

fn lld(opts: &BuildOpts) -> Result<Command> {
    let mut cmd = Command::new(find_tool("ld64.lld")?);
    cmd.args(ALIGN_FUNCTIONS).arg(format!("--thinlto-jobs={}", opts.runner.threads));
    if let Some(cpu) = &opts.cpu {
        cmd.args(["-mcpu", cpu]);
    }
    Ok(cmd)
}

/// lld can only export all symbols of another library.
fn reexported_symbols(image: &Image) -> String {
    let mut out = String::new();
    for reexport in image.reexports.iter().filter(|reexport| !reexport.is_renamed()) {
        out += &format!("_{}\n", reexport.name);
        if reexport.is_shared {
            out += &format!("_{}\n", shared_symbol(&reexport.name));
        }
    }
    out
}

/// 13.0 is stored as 0x000d0000.
fn sdk_version(sdk: u32) -> String {
    match sdk.to_be_bytes() {
        [_, 0, ..] => MACOS_VERSION.to_string(),
        [_, major, minor, _] => format!("{major}.{minor}"),
    }
}

fn add_named_sections(cmd: &mut Command, compiler: &Compiler, image: &Image) -> Result<()> {
    let has_name = |section: &&Section| {
        section.segname == SEG_TEXT
            && section.size > 0
            && !GENERATED_SECTIONS.iter().any(|name| section.sectname.starts_with(name))
            && section.flags & (S_ATTR_PURE_INSTRUCTIONS.0 | S_ATTR_SOME_INSTRUCTIONS.0) == 0
    };
    for section in image.sections.iter().filter(has_name) {
        let path = compiler.tmp.join(format!("section{}", section.sectname));
        let bytes = image.read_vm(section.addr, usize::try_from(section.size)?)?;
        fs::write(&path, bytes).with_context(|| format!("write {}", section.sectname))?;
        cmd.args(["-sectcreate", SEG_TEXT, &section.sectname]).arg(path);
    }
    Ok(())
}

/// Tells the linker which symbols come from the library. It looks up all others, which only the
/// generated code uses, in every library.
fn library_stub(image: &Image, library: &LinkedLibrary) -> String {
    let thread_vars = &image.thread_vars.vars;
    let mut symbols = BTreeSet::new();
    let mut thread_symbols = BTreeSet::new();
    for fixup in &image.fixups {
        if let Fixup::Bind { vmaddr, symbol, library: number, .. } = fixup
            && image.linkage.library(*number) == Some(library)
            && !image.exports.contains_key(symbol)
        {
            let is_thread_var = matches!(thread_vars.get(vmaddr), Some(ThreadVar::Imported { .. }));
            let names = if is_thread_var { &mut thread_symbols } else { &mut symbols };
            names.insert(symbol.as_str());
        }
    }
    let reexports = image.reexports.iter();
    let reexports =
        reexports.filter(|reexport| image.linkage.library(reexport.library) == Some(library));
    let reexports: Vec<_> = reexports.collect();
    symbols.extend(reexports.iter().map(|reexport| reexport.original.as_str()));
    let reexported = reexports.iter().filter(|reexport| reexport.is_shared);
    let called = symbols.iter().copied().filter(|name| image.foreign_imports.contains(*name));
    let shared = called.chain(reexported.map(|reexport| reexport.original.as_str()));
    let shared: Vec<String> = shared.map(shared_symbol).collect();
    symbols.extend(shared.iter().map(String::as_str));
    let list = |names: &BTreeSet<&str>| {
        names.iter().map(|name| format!("'_{name}'")).collect::<Vec<_>>().join(", ")
    };
    format!(
        "--- !tapi-tbd\ntbd-version: 4\ntargets: [ x86_64-macos ]\ninstall-name: '{}'\n\
         exports:\n  - targets: [ x86_64-macos ]\n    symbols: [ {} ]\n    \
         thread-local-symbols: [ {} ]\n...\n",
        library.name,
        list(&symbols),
        list(&thread_symbols)
    )
}

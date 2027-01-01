use crate::jobs::Runner;
use crate::libcxx::Libcxx;
use crate::libraries::Libraries;
use crate::linker;
use crate::linker::Output;
use crate::match_patch::{self, Prepared};
use crate::method_types::TypeSources;
use crate::split::split;
use crate::stored::StoredFunctions;
use crate::toolchain::{self, Lto, MAX_OPT_LEVEL};
use crate::unsupported;
use anyhow::{Context, Result, bail};
use lift::{CodeOptions, LiftOutput, Undeclared};
use macho::Image;
use patch::{Compiler, GlueRequest};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Seek as _, Write as _};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

/// The name for code that runs on all CPUs that macOS for x86_64 supports.
const ANY_CPU: &str = "any";
const THIS_CPU: &str = "native";
const FMA_FUNCTIONS: [&str; 2] = ["fma", "fmaf"];
const HALF_CONVERSIONS_C: &str = include_str!("half_conversions.c");

#[derive(Clone)]
pub struct BuildOpts {
    pub lto: Lto,
    pub opt_level: u8,
    pub runner: Arc<Runner>,
    /// Without one, the code runs on all CPUs.
    pub cpu: Option<String>,
    pub types: TypeSources,
    pub verbose: bool,
    pub trap_unsupported: bool,
    pub libcxx: Option<Libcxx>,
    /// All files that use the exported functions are translated too.
    pub is_bundle: bool,
}

/// Libraries are translated on the machine that uses them, unless it has another architecture.
pub fn select_cpu(name: Option<String>) -> Option<String> {
    match name {
        Some(name) => (name != ANY_CPU).then_some(name),
        None => cfg!(target_arch = "x86_64").then(|| THIS_CPU.to_string()),
    }
}

/// Without an instruction for it, LLVM calls `fma`, and these functions would call themselves.
fn check_fma(image: &Image, cpu: Option<&str>) -> Result<()> {
    let defined = FMA_FUNCTIONS.iter().find(|&&name| image.exports.contains_key(name));
    if let (Some(name), None) = (defined, cpu) {
        bail!("{name} needs a CPU with FMA instructions, build with --cpu haswell or a newer one");
    }
    Ok(())
}

struct Translated {
    prep: Prepared,
    lifted: LiftOutput,
    functions: StoredFunctions,
    glue: String,
    entries: String,
}

fn translate(
    compiler: &Compiler,
    libraries: &Libraries,
    library: &Path,
    types: &TypeSources,
    options: CodeOptions<'_>,
    trap_unsupported: bool,
    change_image: impl FnOnce(&mut Image) -> Result<()>,
) -> Result<Translated> {
    let mut functions = StoredFunctions::create(&compiler.tmp.join("functions.ll"))?;
    let mut prep =
        match_patch::prepare(compiler, libraries, library, types, trap_unsupported, change_image)?;
    let callable = lift::Callable {
        exports: &prep.places,
        unexported: &prep.unexported,
        untyped: &prep.untyped_exports,
        shared: &prep.shared_imports,
        noreturn: &prep.noreturn,
        guessed: &prep.guessed_imports,
    };
    let lifted = lift::emit_module(
        &prep.image,
        &mut prep.decoded,
        callable,
        &prep.patches,
        &prep.abis,
        options,
        &mut |text| functions.add(text),
    )?;
    unsupported::check_functions(&lifted.trapped, trap_unsupported)?;
    for ty in &prep.abis.unknown_types {
        eprintln!(
            "warning: the optional arguments of `{ty}` are not known, calls through pointers to \
             such functions may not work"
        );
    }
    let glue = patch::emit_glue_c(&GlueRequest {
        abis: &prep.abis,
        exports: &lifted.export_bridges,
        natives: &lifted.native_bridges,
        entries: &lifted.entries,
        initializers: &lifted.initializers,
        optional: &prep.image.optional_imports,
        text_bytes: prep.image.text_size,
        typed_sends: lifted.typed_sends,
        has_send_variants: !prep.image.objc.send_variants.is_empty(),
        has_swift: prep.image.has_swift(),
        lazy_libraries: &prep.image.lazy_libraries,
        uses_fenv: prep.image.imports().iter().any(|name| patch::is_fenv(name)),
    });
    let entries = {
        let renamed = prep.image.reexports.iter().filter(|reexport| reexport.is_renamed());
        patch::emit_entries_c(&lifted.entries, &renamed.collect::<Vec<_>>())
    };
    Ok(Translated { prep, lifted, functions, glue, entries })
}

pub fn cmd_list(libraries: &Libraries, library: Option<&Path>) -> Result<()> {
    let Some(library) = library else {
        return print_lines(libraries.names()?);
    };
    let (image, hashes) = libraries.load_with_hashes(library)?;
    let names: BTreeMap<u64, &str> =
        image.exports.iter().map(|(name, &addr)| (addr, name.as_str())).collect();
    print_lines(image.functions.iter().map(|start| {
        let name = names.get(start).unwrap_or(&"-");
        format!("{start:#x} {:016x} {name}", hashes[start])
    }))
}

fn print_lines(mut lines: impl Iterator<Item = impl Display>) -> Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let printed = lines.try_for_each(|line| writeln!(out, "{line}")).and_then(|()| out.flush());
    // Programs like `head` do not read everything.
    printed.or_else(|error| match error.kind() {
        ErrorKind::BrokenPipe => Ok(()),
        _ => Err(error.into()),
    })
}

pub fn cmd_ir(
    libraries: &Libraries,
    library: &Path,
    patch_dir: &Path,
    out: &Path,
    types: &TypeSources,
    glue_out: Option<&Path>,
) -> Result<()> {
    let tmp = TempDir::new().context("create temp directory")?;
    let compiler = Compiler::new(tmp.path(), patch_dir)?;
    let cpu = toolchain::cpu_attributes(&compiler, None)?;
    let options = CodeOptions { cpu_attributes: &cpu, whole_vectors: false };
    let translated = translate(&compiler, libraries, library, types, options, false, |_| Ok(()))?;
    let (_, functions) = translated.functions.finish()?;
    write_module(out, &translated.lifted.ir, &functions)?;
    if let Some(path) = glue_out {
        write(path, &(include_generated(&translated.glue, tmp.path())? + &translated.entries))?;
    }
    Ok(())
}

fn write_module(path: &Path, ir: &str, mut functions: &File) -> Result<()> {
    let mut write = || {
        let mut out = File::create(path)?;
        out.write_all(ir.as_bytes())?;
        functions.rewind()?;
        io::copy(&mut functions, &mut out)
    };
    write().with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

fn include_generated(text: &str, tmp: &Path) -> Result<String> {
    let mut out = String::new();
    for line in text.lines() {
        let path =
            line.strip_prefix("#include \"").map(|rest| Path::new(rest.trim_end_matches('"')));
        if let Some(path) = path.filter(|path| path.starts_with(tmp)) {
            let header = fs::read_to_string(path).context("read generated header")?;
            out.push_str(&include_generated(&header, tmp)?);
        } else if line != "#pragma once" {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out)
}

fn compile(
    compiler: &Compiler,
    prep: &Prepared,
    output: &Output<'_>,
    [ir, glue, entries]: [String; 3],
    functions: StoredFunctions,
    opts: &BuildOpts,
) -> Result<Vec<PathBuf>> {
    let parts = toolchain::count_parts(&prep.image);
    let is_split = parts > 1 || opts.lto == Lto::Off;
    let lto = if is_split && opts.lto == Lto::Full { Lto::Thin } else { opts.lto };
    let opts = &BuildOpts { lto, ..opts.clone() };
    let no_lto = &BuildOpts { lto: Lto::Off, ..opts.clone() };

    let mut jobs = Vec::new();
    for (name, text, opts) in [
        ("glue", glue.as_str(), opts),
        ("half_conversions", HALF_CONVERSIONS_C, no_lto),
        ("entries", entries.as_str(), opts),
    ] {
        let path = compiler.tmp.join(format!("{name}.c"));
        write(&path, text)?;
        if name != "entries" || !is_split {
            jobs.push(toolchain::compile_c(compiler, &path, &format!("{name}.o"), opts));
        }
    }
    let (functions, file) = functions.finish()?;
    let source = |i| compiler.tmp.join(format!("lifted_{i}.ll"));
    let count = if is_split {
        // The data and the entries have relative pointers to each other.
        let entries = toolchain::assembly_ir(compiler, &compiler.tmp.join("entries.c"))?;
        split(&ir, (&functions, &file), parts as u64, |i, text| {
            write(&source(i), &if i == 0 { text + &entries } else { text })
        })?
    } else {
        write_module(&source(0), &ir, &file)?;
        1
    };
    // The compilers need the memory.
    drop(ir);
    for i in 0..count {
        let has_data = is_split && i == 0;
        let opts = if has_data { no_lto } else { opts };
        jobs.push(toolchain::compile_ir(compiler, &source(i), opts));
    }
    for (i, patch) in prep.patches.values().enumerate() {
        jobs.push(toolchain::compile_patch(compiler, patch, &format!("patch_{i}.o"), opts)?);
    }
    let objects = opts.runner.run_all(jobs)?;
    if opts.lto == Lto::Thin {
        return toolchain::optimize_parts(compiler, output, objects, opts);
    }
    Ok(objects)
}

pub fn cmd_build(
    libraries: &Libraries,
    library: &Path,
    patch_dir: &Path,
    out: &Path,
    opts: &BuildOpts,
) -> Result<()> {
    let tmp = TempDir::new().context("create temp directory")?;
    let compiler = Compiler::new(tmp.path(), patch_dir)?;
    let cpu = toolchain::cpu_attributes(&compiler, opts.cpu.as_deref())?;
    let whole_vectors = opts.opt_level < MAX_OPT_LEVEL;
    let Translated { mut prep, lifted, functions, glue, entries } = translate(
        &compiler,
        libraries,
        library,
        &opts.types,
        CodeOptions { cpu_attributes: &cpu, whole_vectors },
        opts.trap_unsupported,
        |image| {
            check_fma(image, opts.cpu.as_deref())?;
            opts.libcxx.as_ref().map_or(Ok(()), |libcxx| libcxx.use_in(image, out))
        },
    )?;
    warn_undeclared(&prep, &lifted.undeclared, opts);
    warn_guessed(&prep.guessed_imports);
    warn_unknown_args(&prep.image, &lifted.unknown_args);
    let unknown = lifted.unknown_selectors.difference(&prep.simple_selectors).collect();
    note_selectors(&unknown, opts.verbose);

    let translated = mem::take(&mut prep.decoded).len() - prep.patches.len();
    let output =
        Output { name: &prep.lib_name, image: &prep.image, shared_exports: lifted.shared_exports };
    let objects = compile(&compiler, &prep, &output, [lifted.ir, glue, entries], functions, opts)?;
    linker::link(&compiler, &output, &objects, out, opts)?;
    println!("{}: {} translated, {} replaced", prep.lib_name, translated, prep.patches.len());
    Ok(())
}

fn warn_undeclared(prep: &Prepared, undeclared: &[Undeclared], opts: &BuildOpts) {
    let verbose = opts.verbose;
    let undeclared = undeclared.iter().filter(|f| !(opts.is_bundle && f.is_only_exported));
    let undeclared: Vec<_> = undeclared.collect();
    let shown: Vec<_> = undeclared.iter().filter(|f| verbose || f.problem.is_some()).collect();
    if !shown.is_empty() {
        eprintln!(
            "warning: these functions are used through pointers. Declare them in signatures.h if \
             code outside of the library calls them:"
        );
    }
    for f in &shown {
        let name = patch::function_name(prep.hashes[&f.start]);
        let problem = f.problem.map(|problem| format!(" ({problem})")).unwrap_or_default();
        eprintln!("  {:#x} {name}{problem}", f.start);
    }
    let hidden = undeclared.len() - shown.len();
    if hidden > 0 {
        eprintln!(
            "note: {hidden} functions without a declaration seem to take only integers and \
             pointers, use --verbose to list them"
        );
    }
}

fn warn_guessed(imports: &BTreeMap<u64, String>) {
    let names: BTreeSet<&str> = imports.values().map(String::as_str).collect();
    if !names.is_empty() {
        let names = Vec::from_iter(names).join(", ");
        eprintln!(
            "warning: these functions are not declared. Calls of them do not work if they are \
             variadic, or take or return a struct: {names}"
        );
    }
}

fn warn_unknown_args(image: &Image, functions: &[u64]) {
    let unnamed = image.count_unnamed_async();
    if unnamed > 0 {
        eprintln!(
            "warning: the library is stripped, so the arguments of {unnamed} async functions are not known. Calls from native code crash if one has 8 or more integer arguments and does not use the last ones"
        );
    }
    if functions.is_empty() {
        return;
    }
    eprintln!(
        "warning: these async functions could have arguments that they do not use. Calls from \
         native code crash in this case:"
    );
    for start in functions {
        let name = image.exports.iter().find(|&(_, addr)| addr == start);
        eprintln!("  {start:#x} {}", name.map_or("-", |(name, _)| name));
    }
}

fn note_selectors(selectors: &BTreeSet<&String>, verbose: bool) {
    if selectors.is_empty() {
        return;
    }
    if !verbose {
        eprintln!(
            "note: the types of {} Objective-C methods are not known, use --verbose to list them",
            selectors.len()
        );
        return;
    }
    eprintln!(
        "note: declare these methods with MESSAGE in signatures.h if they take or return structs, \
         or are variadic:"
    );
    for selector in selectors {
        eprintln!("  {selector}");
    }
}

fn write(path: &Path, text: &str) -> Result<()> {
    fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

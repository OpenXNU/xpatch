use crate::build::BuildOpts;
use crate::jobs::{Input, Job};
use crate::linker::{Output, link_command};
use anyhow::{Context, Result};
use arm64::INSN_BYTES;
use macho::Image;
use patch::compiler::{X86_64_TARGET, run};
use patch::{Compiler, PatchKind, PatchSpec};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Penryn is the oldest CPU that macOS for x86_64 supports. All Macs that run its last version
/// are close to Skylake.
const ANY_CPU: [&str; 2] = ["-march=penryn", "-mtune=skylake"];
/// Smaller parts do not make the build faster, because functions are copied between them.
const INSNS_PER_PART: u64 = 8_000;
const MAX_PARTS: usize = 256;
pub const MAX_OPT_LEVEL: u8 = 2;
const RUST_OPT_LEVEL: u8 = 3;
/// 32 bytes. Without it, the speed of a loop can change by half when other code gets longer.
pub const ALIGN_FUNCTIONS: [&str; 2] = ["-mllvm", "-align-all-functions=5"];
const BITCODE: [&[u8]; 2] = [b"BC\xc0\xde", b"\xde\xc0\x17\x0b"];
const CPU_ATTRIBUTES: [&str; 3] = ["target-cpu", "target-features", "tune-cpu"];

fn cpu_args(cpu: Option<&str>) -> Vec<String> {
    match cpu {
        Some(cpu) => vec![format!("-march={cpu}")],
        None => ANY_CPU.map(String::from).to_vec(),
    }
}

/// The attributes that clang gives to functions in C. LLVM only inlines functions into each other
/// if these are compatible.
pub fn cpu_attributes(compiler: &Compiler, cpu: Option<&str>) -> Result<String> {
    let source = compiler.tmp.join("cpu.c");
    let ir = compiler.tmp.join("cpu.ll");
    fs::write(&source, "void function(void) {}\n").context("write C file")?;
    let mut cmd = compiler.clang(X86_64_TARGET);
    run(cmd.args(cpu_args(cpu)).args(["-S", "-emit-llvm"]).arg(&source).arg("-o").arg(&ir))?;
    let ir = fs::read_to_string(&ir).context("read LLVM IR")?;
    let attributes = CPU_ATTRIBUTES.iter().filter_map(|name| {
        let start = ir.find(&format!("\"{name}\"=\""))?;
        ir[start..].split_inclusive('"').take(4).collect::<String>().into()
    });
    Ok(attributes.collect::<Vec<_>>().join(" "))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lto {
    Off,
    /// Optimizes the whole library at once, on one core.
    Full,
    /// Optimizes the parts of the library separately, and copies small functions between them.
    Thin,
}

/// Does not depend on the machine, so that all machines build the same library.
pub fn count_parts(image: &Image) -> usize {
    let parts = image.text_size / INSN_BYTES / INSNS_PER_PART;
    usize::try_from(parts).unwrap_or(MAX_PARTS).clamp(1, MAX_PARTS)
}

pub fn compile_ir<'a>(
    compiler: &Compiler,
    text: Input<'a>,
    object: &str,
    opts: &BuildOpts,
) -> Job<'a> {
    let job = compile_ir_file(compiler, Path::new("-"), compiler.tmp.join(object), opts);
    Job { input: Some(text), ..job }
}

fn compile_ir_file(
    compiler: &Compiler,
    source: &Path,
    out: PathBuf,
    opts: &BuildOpts,
) -> Job<'static> {
    let mut cmd = Command::new(&compiler.clang);
    cmd.args(["-target", X86_64_TARGET, "-Wno-override-module", "-x", "ir"]);
    compile(cmd, source, out, opts)
}

/// The assembly in a C file, written as LLVM IR.
pub fn assembly_ir(compiler: &Compiler, source: &Path) -> Result<String> {
    let mut cmd = compiler.clang(X86_64_TARGET);
    let ir = run(cmd.args(["-S", "-emit-llvm", "-o", "-"]).arg(source))?;
    let ir = String::from_utf8(ir).context("read LLVM IR")?;
    Ok(ir.split_inclusive('\n').filter(|line| line.starts_with("module asm ")).collect())
}

pub fn compile_c(
    compiler: &Compiler,
    source: &Path,
    object: &str,
    opts: &BuildOpts,
) -> Job<'static> {
    let mut cmd = compiler.clang(X86_64_TARGET);
    cmd.arg("-fexceptions");
    compile(cmd, source, compiler.tmp.join(object), opts)
}

pub fn compile_patch(
    compiler: &Compiler,
    patch: &PatchSpec,
    object: &str,
    opts: &BuildOpts,
) -> Result<Job<'static>> {
    if patch.kind == PatchKind::C {
        return Ok(compile_c(compiler, &patch.path, object, opts));
    }
    let out = compiler.tmp.join(object);
    let mut cmd = compiler.rustc()?;
    let level = if opts.opt_level < MAX_OPT_LEVEL { opts.opt_level } else { RUST_OPT_LEVEL };
    cmd.arg(format!("-Copt-level={level}"));
    if let Some(cpu) = &opts.cpu {
        cmd.arg(format!("-Ctarget-cpu={cpu}"));
    }
    cmd.arg("--emit=obj").arg(&patch.path).arg("-o").arg(&out);
    Ok(Job { cmd, out, input: None })
}

fn compile(mut cmd: Command, source: &Path, out: PathBuf, opts: &BuildOpts) -> Job<'static> {
    cmd.arg(format!("-O{}", opts.opt_level));
    match opts.lto {
        Lto::Off => {}
        Lto::Full => _ = cmd.arg("-flto"),
        Lto::Thin => _ = cmd.arg("-flto=thin"),
    }
    cmd.args(cpu_args(opts.cpu.as_deref()));
    cmd.arg("-c").arg(source).arg("-o").arg(&out);
    Job { cmd, out, input: None }
}

/// Compiles the parts after ThinLTO has decided which functions to copy between them. lld could do
/// that too, but it does not vectorize straight-line code, and loses `__eh_frame`.
pub fn optimize_parts(
    compiler: &Compiler,
    output: &Output<'_>,
    objects: Vec<PathBuf>,
    opts: &BuildOpts,
) -> Result<Vec<PathBuf>> {
    let mut cmd = link_command(compiler, output, opts)?;
    cmd.arg("--thinlto-index-only").args(&objects);
    run(cmd.arg("-o").arg(compiler.tmp.join("unused")))?;
    let (parts, mut objects): (Vec<_>, Vec<_>) =
        objects.into_iter().partition(|path| is_bitcode(path));
    let opts = &BuildOpts { lto: Lto::Off, ..opts.clone() };
    let jobs = parts.iter().map(|part| {
        let mut index = part.clone().into_os_string();
        index.push(".thinlto.bc");
        let mut job = compile_ir_file(compiler, part, part.with_extension("final.o"), opts);
        let mut argument = OsString::from("-fthinlto-index=");
        argument.push(index);
        job.cmd.arg(argument).args(ALIGN_FUNCTIONS);
        job
    });
    objects.extend(opts.runner.run_all(jobs.collect())?);
    Ok(objects)
}

fn is_bitcode(path: &Path) -> bool {
    fs::read(path).is_ok_and(|file| BITCODE.iter().any(|magic| file.starts_with(magic)))
}

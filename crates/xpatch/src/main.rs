#![forbid(unsafe_code)]

mod assembly;
mod batch;
mod build;
mod bundle;
mod decode;
mod jobs;
mod libcxx;
mod libraries;
mod linked_file;
mod linker;
mod match_patch;
mod method_types;
mod native_users;
mod objc_sections;
mod patches;
mod split;
mod split_info;
mod stored;
mod toolchain;
mod unsupported;

use anyhow::{Context, Result};
use build::BuildOpts;
use clap::{Parser, Subcommand};
use jobs::Runner;
use libcxx::Libcxx;
use libraries::Libraries;
use method_types::TypeSources;
use mimalloc::MiMalloc;
use rayon::ThreadPoolBuilder;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{process, thread};
use toolchain::{Lto, MAX_OPT_LEVEL};

/// Returns memory to the system when a large library is done, which the compilers then use.
#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

#[derive(Parser)]
#[command(name = "xpatch", about = "Translates arm64 programs and libraries for macOS to x86_64")]
struct Cli {
    /// Read libraries of macOS from this shared cache, by the names that programs use for them
    #[arg(long, global = true, value_name = "FILE")]
    cache: Option<PathBuf>,
    /// The path of a library in the shared cache that is not translated, can be repeated. All
    /// others are expected to be translated too, and are called with the registers of arm64
    #[arg(long, global = true, value_name = "LIBRARY")]
    native_library: Vec<String>,
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the functions and fingerprints in an arm64 dylib, or the libraries in the shared cache
    List { library: Option<PathBuf> },
    /// Create a patch for a function
    NewPatch {
        library: PathBuf,
        /// The name, hash or address of the function
        function: String,
        /// A name for a function that does not have one
        #[arg(long)]
        name: Option<String>,
        patch_dir: PathBuf,
    },
    /// Find patches whose functions are different in a new version of the libraries
    CheckPatches {
        /// Add the new hashes, after you have reviewed the patches
        #[arg(long)]
        accept: bool,
        patch_dir: PathBuf,
        /// Libraries that are not in the shared cache
        libraries: Vec<PathBuf>,
    },
    /// Count the unsupported instructions in arm64 dylibs
    Scan {
        #[arg(required = true)]
        libraries: Vec<PathBuf>,
    },
    /// Find x86_64 files that cannot be used together with translated Swift libraries
    CheckNative {
        /// Programs and libraries that are not translated
        #[arg(long, required = true, num_args = 1..)]
        native: Vec<PathBuf>,
        /// The arm64 dylibs that are translated
        #[arg(required = true)]
        libraries: Vec<PathBuf>,
    },
    /// Download the declarations of the frameworks of macOS
    FetchDeclarations,
    /// Show live A64 instruction coverage
    Coverage,
    /// Emit lifted LLVM IR (and optional C ABI glue)
    Ir {
        #[command(flatten)]
        types: TypeSources,
        #[arg(long)]
        glue: Option<PathBuf>,
        library: PathBuf,
        patch_dir: PathBuf,
        output: PathBuf,
    },
    /// Translate an arm64 program, library or app, and replace the patched functions
    Build {
        #[command(flatten)]
        args: BuildArgs,
        /// A translated libc++, which programs written in C++ need. It is copied into the app, or
        /// next to the new file
        #[arg(long, value_name = "LIBRARY")]
        libcxx: Option<PathBuf>,
        library: PathBuf,
        patch_dir: PathBuf,
        output: PathBuf,
    },
    /// Translate many programs and libraries, each to its own path in the output directory
    BuildLibraries {
        #[command(flatten)]
        args: BuildArgs,
        patch_dir: PathBuf,
        output: PathBuf,
        #[arg(required = true)]
        libraries: Vec<PathBuf>,
    },
}

#[derive(clap::Args)]
struct BuildArgs {
    /// Use the instructions of this CPU, or `any` for all CPUs that macOS supports.
    /// The default is the CPU of this machine
    #[arg(long)]
    cpu: Option<String>,
    #[command(flatten)]
    types: TypeSources,
    #[arg(long)]
    no_lto: bool,
    /// Lower levels build much faster, but the new file is slower. They also disable link-time
    /// optimization
    #[arg(short = 'O', long, value_name = "LEVEL", default_value_t = MAX_OPT_LEVEL,
          value_parser = clap::value_parser!(u8).range(0..=i64::from(MAX_OPT_LEVEL)))]
    opt_level: u8,
    /// Link with Apple's ld at this path instead of lld, for libraries in a shared cache
    #[arg(long, value_name = "PATH")]
    linker: Option<PathBuf>,
    /// How many threads to use. The default is one for each core
    #[arg(short, long)]
    jobs: Option<NonZero<usize>>,
    /// List all functions that are used through pointers and not declared
    #[arg(short, long)]
    verbose: bool,
    /// Crash when an unsupported instruction is reached instead of stopping the build
    #[arg(long)]
    trap_unsupported: bool,
}

fn main() {
    if let Err(err) = run(Cli::parse()) {
        eprintln!("error: {err:#}");
        process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let files = Libraries::open(cli.cache.as_deref(), cli.native_library)?;
    match cli.cmd {
        Command::List { library } => build::cmd_list(&files, library.as_deref()),
        Command::NewPatch { library, function, name, patch_dir } => {
            patches::cmd_new(&files, &library, &function, name.as_deref(), &patch_dir)
        }
        Command::CheckPatches { accept, patch_dir, libraries } => {
            patches::cmd_check(&files, &patch_dir, &libraries, accept)
        }
        Command::Scan { libraries } => unsupported::cmd_scan(&files, &libraries),
        Command::CheckNative { native, libraries } => {
            native_users::cmd_check_native(&files, &libraries, &native)
        }
        Command::FetchDeclarations => fetch_declarations(),
        Command::Coverage => {
            print_coverage();
            Ok(())
        }
        Command::Ir { types, glue, library, patch_dir, output } => {
            build::cmd_ir(&files, &library, &patch_dir, &output, &types, glue.as_deref())
        }
        Command::Build { args, libcxx, library, patch_dir, output } => {
            let is_bundle = library.is_dir();
            let directory = if is_bundle {
                bundle::library_directory(&library, &output)
            } else {
                output.parent().unwrap_or(Path::new("")).to_path_buf()
            };
            let libcxx = libcxx.map(|path| Libcxx::read(path, directory)).transpose()?;
            let opts = BuildOpts { libcxx, is_bundle, ..args.options()? };
            let build = if is_bundle { bundle::cmd_build } else { build::cmd_build };
            build(&files, &library, &patch_dir, &output, &opts)
        }
        Command::BuildLibraries { args, patch_dir, output, libraries } => {
            batch::cmd_build_libraries(&files, &libraries, &patch_dir, &output, &args.options()?)
        }
    }
}

impl BuildArgs {
    fn options(self) -> Result<BuildOpts> {
        let is_fast = self.no_lto || self.opt_level < MAX_OPT_LEVEL;
        let threads =
            self.jobs.or_else(|| thread::available_parallelism().ok()).map_or(1, NonZero::get);
        ThreadPoolBuilder::new().num_threads(threads).build_global()?;
        Ok(BuildOpts {
            lto: if is_fast { Lto::Off } else { Lto::Full },
            opt_level: self.opt_level,
            runner: Arc::new(Runner::new(threads)),
            cpu: build::select_cpu(self.cpu),
            types: self.types,
            verbose: self.verbose,
            trap_unsupported: self.trap_unsupported,
            libcxx: None,
            linker: self.linker,
            is_bundle: false,
        })
    }
}

fn fetch_declarations() -> Result<()> {
    let directory = patch::data_directory().context("HOME is not set")?;
    let found = declarations::create()?;
    patch::store_declarations(&directory, &found.functions, &found.methods)
        .with_context(|| format!("write {}", directory.display()))?;
    println!("{}: declarations of the frameworks", directory.display());
    Ok(())
}

fn print_coverage() {
    print_rows("available in", &isa::coverage::by_availability());
    println!();
    let classes = isa::coverage::by_class();
    print_rows("class", &classes);
    let total = isa::ClassCoverage {
        name: "TOTAL",
        supported: classes.iter().map(|row| row.supported).sum(),
        total: classes.iter().map(|row| row.total).sum(),
    };
    print_row(&total);
    println!("\nNot counted:");
    for group in isa::coverage::EXCLUDED_GROUPS {
        println!("  - {group}");
    }
}

fn print_rows(title: &str, rows: &[isa::ClassCoverage]) {
    println!("{title:<14} {:>9} {:>7} {:>8}", "supported", "total", "pct");
    rows.iter().for_each(print_row);
}

fn print_row(row: &isa::ClassCoverage) {
    let percent = f64::from(row.supported) * 100.0 / f64::from(row.total);
    println!("{:<14} {:>9} {:>7} {percent:>7.1}%", row.name, row.supported, row.total);
}

use crate::cpu::{ENTRY_BYTES, ENTRY_MARK, ENTRY_TABLE, TEXT_SYMBOL, X86_64_LAYOUT, shared_symbol};
use crate::glue::GlueRequest;
use core::fmt::Write as _;
use macho::{LazyLibrary, Reexport};

const SYMBOL_H: &str = include_str!("symbol.h");
const RUNTIME_C: &str = include_str!("runtime.c");
const TYPE_ENCODING_C: &str = include_str!("type_encoding.c");
const SENDS_C: &str = include_str!("sends.c");
const FENV_C: &str = include_str!("fenv.c");
const LAZY_C: &str = include_str!("lazy.c");
const POINTER_TYPES_C: &str = include_str!("pointer_types.c");

#[derive(Debug, Clone)]
pub struct Entry {
    pub cpu_symbol: String,
    pub c_symbol: Option<String>,
    /// Exported names of a function whose types are not known.
    pub exports: Vec<String>,
}

pub(crate) fn emit_runtime(out: &mut String, req: &GlueRequest<'_>) {
    for entry in req.entries {
        let _ = writeln!(out, "void {}(struct xpatch_cpu *cpu);", entry.cpu_symbol);
    }
    let _ = writeln!(
        out,
        "#define TEXT_BYTES {}\n#define ENTRY_BYTES {ENTRY_BYTES}\n\
         #define ENTRY_MARK \"{ENTRY_MARK}\"\n\
         #define ENTRY_COUNT {}\nextern const uint8_t {TEXT_SYMBOL}[];\n\
         __attribute__((used)) void (*const __xpatch_cpu_functions[])(struct xpatch_cpu *) = {{",
        req.text_bytes,
        req.entries.len()
    );
    for entry in req.entries {
        let _ = writeln!(out, "\t{},", entry.cpu_symbol);
    }
    out.push_str("\t0\n};\n");
    if req.has_swift {
        let _ = writeln!(out, "#define SWIFT\n#define NATIVE_LAYOUT {X86_64_LAYOUT}");
    }
    if !req.abis.function_types.is_empty() {
        out.push_str("#define POINTER_TYPES\n");
    }
    if req.typed_sends > 0 {
        let _ = writeln!(out, "#define TYPED_SENDS {}", req.typed_sends);
    }
    out.push_str(SYMBOL_H);
    out.push_str(RUNTIME_C);
    if req.uses_fenv {
        out.push_str(FENV_C);
    }
    if !req.lazy_libraries.is_empty() {
        out.push_str(LAZY_C);
        emit_lazy_libraries(out, req.lazy_libraries);
    }
    if !req.abis.function_types.is_empty() {
        out.push_str(POINTER_TYPES_C);
    }
    if req.typed_sends > 0 {
        if req.has_send_variants {
            out.push_str("#define SEND_VARIANTS\n");
            out.push_str(TYPE_ENCODING_C);
        }
        out.push_str(SENDS_C);
    }

    if !req.initializers.is_empty() {
        emit_initializers(out, req.initializers);
    }
}

fn emit_lazy_libraries(out: &mut String, libraries: &[LazyLibrary]) {
    let mut table = String::new();
    for (i, library) in libraries.iter().enumerate() {
        let names: String = library.names.iter().map(|name| format!("\"{name}\", ")).collect();
        let _ = writeln!(
            out,
            "extern _Atomic uint32_t {};\nextern void *_Atomic {}[];\n\
             static const char *const xp_lazy_names_{i}[] = {{{names}0}};",
            lazy_flag_symbol(i),
            lazy_pointers_symbol(i)
        );
        let _ = writeln!(
            table,
            "\t{{\"{}\", &{}, {}, xp_lazy_names_{i}}},",
            library.path,
            lazy_flag_symbol(i),
            lazy_pointers_symbol(i)
        );
    }
    let _ = writeln!(out, "const struct xp_lazy_library xp_lazy_libraries[] = {{\n{table}}};");
}

#[must_use]
pub fn lazy_flag_symbol(library: usize) -> String {
    format!("__xpatch_lazy_flag_{library}")
}

#[must_use]
pub fn lazy_pointers_symbol(library: usize) -> String {
    format!("__xpatch_lazy_pointers_{library}")
}

/// The table is in its own file, because relative pointers to it only work in the same object. The
/// code in front of it returns the functions that take the registers of arm64.
pub fn emit_entries_c(entries: &[Entry], renamed: &[&Reexport]) -> String {
    let mut out = String::from(SYMBOL_H);
    let _ = writeln!(
        out,
        "__asm__(\".text\\n.globl \" SYMBOL(\"{ENTRY_TABLE}\") \"\\n.p2align 4\\n\"\n\
         \t\"leaq \" SYMBOL(\"__xpatch_cpu_functions\") \"(%rip), %rax\\nretq\\n.p2align 4\\n\"\n\
         \tSYMBOL(\"{ENTRY_TABLE}\") \":\\n\""
    );
    for (i, entry) in entries.iter().enumerate() {
        for name in &entry.exports {
            let name = format!("\\\"\" SYMBOL(\"{name}\") \"\\\"");
            let _ = writeln!(out, "\t\".globl {name}\\n{name}:\\n\"");
        }
        let target = entry.c_symbol.as_deref().unwrap_or("__xpatch_enter");
        let _ = writeln!(
            out,
            "\t\"movl ${i}, %r11d\\njmp.d32 \" SYMBOL(\"{target}\") \"\\n.ascii \\\"{ENTRY_MARK}\\\"\\n\""
        );
    }
    let shared = renamed.iter().filter(|reexport| reexport.is_shared);
    let shared =
        shared.map(|reexport| (shared_symbol(&reexport.name), shared_symbol(&reexport.original)));
    let renamed = renamed.iter().map(|reexport| (reexport.name.clone(), reexport.original.clone()));
    for (name, original) in renamed.chain(shared) {
        let _ = writeln!(
            out,
            "\t\".globl \" SYMBOL(\"{name}\") \"\\n\" SYMBOL(\"{name}\") \":\\n\"\n\
             \t\"jmp \" SYMBOL(\"{original}\") \"\\n\""
        );
    }
    out.push_str(");\n");
    out
}

fn emit_initializers(out: &mut String, entries: &[usize]) {
    out.push_str(
        "typedef void initializer(int, char **, char **, char **);\n\
         __attribute__((constructor)) static void initialize(int argc, char **argv, char **envp, \
         char **apple) {\n",
    );
    for entry in entries {
        let _ = writeln!(
            out,
            "\t((initializer *)({ENTRY_TABLE} + {entry} * ENTRY_BYTES))(argc, argv, envp, apple);"
        );
    }
    out.push_str("}\n");
}

#![forbid(unsafe_code)]

mod abi;
mod arm64_layout;
mod ast;
pub mod compiler;
mod convert;
mod copy;
mod cpu;
mod declaration;
mod error;
mod function_types;
mod glue;
mod llvm_types;
mod messages;
mod object_file;
mod records;
mod runtime;
mod spec;
mod system;
mod type_encoding;
mod type_info;
mod variadic;

pub use abi::{ArrayElement, Names, NativeAbi, ResolvedAbis, TypeKind, find_header, resolve_abis};
pub use arm64_layout::Arm64Layout;
pub use compiler::Compiler;
pub use cpu::{
    CALL_POINTER, CPU_ALIGN, CPU_BYTES, ENTRY_BYTES, ENTRY_TABLE, STACK_LAYOUT, TEXT_SYMBOL,
    TYPED_SENDS_TABLE, X86_64_LAYOUT, cpu_offset, native_symbol, original_symbol, shared_symbol,
    translated_symbol,
};
pub use error::PatchError;
pub use glue::{Export, GlueRequest, emit_glue_c};
pub use messages::{Messages, Variant, send_name};
pub use runtime::{Entry, emit_entries_c, lazy_flag_symbol, lazy_pointers_symbol};
pub use spec::{PatchKind, PatchSpec, function_name, load_patches, patches_of};
pub use system::{
    LAZY_LOAD, OptionalStyle, add_system_declarations, data_directory, has_fetched_declarations,
    is_fenv, is_noreturn, native_name, optional_args_of_methods, store_declarations,
    system_declaration, system_methods, takes_list, x86_64_name,
};
pub use variadic::{DirectRegs, OptionalArgs, Variadic};

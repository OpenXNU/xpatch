#![forbid(unsafe_code)]

mod cache;
mod commands;
mod dyld_info;
mod exceptions;
mod fat;
pub mod fingerprint;
pub mod fixups;
mod init;
mod lazy;
mod linkage;
mod memory;
mod native;
mod objc;
pub mod parse;
mod reader;
mod replace;
mod shared_types;
mod swift;
mod symbols;
mod thread_vars;
mod unwind;

pub use cache::Cache;
pub use exceptions::{CallSite, ExceptionTable, Handler, TypeInfo};
pub use fingerprint::fingerprint_words;
pub use fixups::Fixup;
pub use lazy::LazyLibrary;
pub use linkage::{FileKind, LinkKind, Linkage, LinkedLibrary};
pub use native::NativeFile;
pub use objc::{Method, ObjC, Send, SendVariant};
pub use parse::{Image, MachoError, Section, Segment, has_arm64_code};
pub use shared_types::{SharedType, TYPE_NAME_NOT_UNIQUE};
pub use swift::{MANGLED_PREFIX, Reference, Retain, Swift, SwiftArgs};
pub use symbols::Reexport;
pub use thread_vars::{ThreadVar, ThreadVars};

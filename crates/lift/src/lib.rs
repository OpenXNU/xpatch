#![forbid(unsafe_code)]

mod addresses;
mod async_functions;
mod cpu;
mod data;
mod exceptions;
mod fp_environment;
mod func;
mod functions;
mod labels;
mod module;
mod plan;
mod pointer_calls;
mod ret_shape;
mod select_chain;
mod set_jump;
mod shared;
mod slots;
mod swift_calls;
mod typed_sends;
mod undeclared;

pub use data::IMAGE_SECTION;
pub use module::{Callable, CodeOptions, LiftOutput, emit_module};
pub use undeclared::Undeclared;

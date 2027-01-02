#![forbid(unsafe_code)]

mod async_args;
mod async_functions;
mod call_slots;
mod code_refs;
mod direct_calls;
mod exits;
mod flow;
mod frame;
mod frame_index;
mod function;
mod indirect;
mod jump_table;
mod known_values;
mod liveness;
mod messages;
mod noreturn;
mod outlined;
mod plan_error;
mod prologue;
mod register_use;
mod registers;
mod saved_stack;
mod saved_vectors;
mod select_chain;
mod signatures;
mod solve;
mod stack_args;

pub use async_args::{AsyncAbi, AsyncArgs, AsyncExit};
pub use code_refs::find_code_refs;
pub use exits::{Shared, Surroundings};
pub use frame::{STACK_ALIGN, continues_in, uses_caller_stack};
pub use function::{DecodedFn, LandingPad, Message, SelectChain, SymbolAddress};
pub use liveness::{
    Convention, EntryAbi, FnPlan, NativeCallRegs, Outside, ProgramPlan, SwiftFunctions,
    plan_program,
};
pub use messages::resolve_messages;
pub use outlined::{find_outlined, inline_functions};
pub use plan_error::PlanError;
pub use select_chain::split_select_chains;
pub use stack_args::StackSlots;

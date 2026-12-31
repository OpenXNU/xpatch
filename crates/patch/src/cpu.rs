use arm64::PhysReg;

/// Offsets in `struct xpatch_cpu`, which `glue` declares for C and checks against these.
pub const CPU_BYTES: u64 = VEC_OFFSET + 32 * VEC_BYTES;
pub const CPU_ALIGN: u64 = VEC_BYTES;
pub(crate) const VEC_OFFSET: u64 = 32 * GP_BYTES;
const GP_BYTES: u64 = 8;
const VEC_BYTES: u64 = 16;

/// `sp` is stored after x30 as if it were x31.
#[must_use]
pub const fn cpu_offset(reg: PhysReg) -> u64 {
    match reg {
        PhysReg::Gp(n) => n as u64 * GP_BYTES,
        PhysReg::Vec(n) => VEC_OFFSET + n as u64 * VEC_BYTES,
    }
}

/// Code for macOS does not use x18, so its place says how arguments are stored on the stack. One
/// bit for each byte is set if an argument starts there, and zero means eight bytes each.
pub const STACK_LAYOUT: PhysReg = PhysReg::Gp(18);
/// The caller is native. No other layout starts with an unused byte.
pub const X86_64_LAYOUT: u64 = 2;

pub const ENTRY_TABLE: &str = "__xpatch_entries";
pub const ENTRY_BYTES: u64 = 16;
/// The last bytes of each entry, which other translated files recognise.
pub(crate) const ENTRY_MARK: &str = "xptch";
pub const CALL_POINTER: &str = "__xpatch_call";
pub const TYPED_SENDS_TABLE: &str = "__xpatch_typed_sends";
pub const TEXT_SYMBOL: &str = "__xpatch_text";

#[must_use]
pub fn translated_symbol(name: &str) -> String {
    format!("__xpatch_tr_{name}")
}

#[must_use]
pub fn native_symbol(name: &str) -> String {
    format!("__xpatch_nat_{name}")
}

/// Other translated files call the function with this name. It takes the registers of arm64, so
/// nobody has to know its type.
#[must_use]
pub fn shared_symbol(name: &str) -> String {
    format!("xpatch${name}")
}

#[must_use]
pub fn original_symbol(name: &str) -> String {
    format!("original_{name}")
}

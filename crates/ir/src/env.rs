use crate::ops::Cast;
use crate::trace::{ByteRange, LiftTrace};
use crate::{Half, IrBuilder, IrType, Label, LiftError, Val};
use arm64::{Reg, SpReg, VecReg, Width};

pub trait Resolver {
    fn pc_rel_addr(&mut self, ir: &mut IrBuilder, target: u64) -> Result<Val, LiftError>;
    fn emit_jump(&mut self, env: &mut LiftEnv, target: u64) -> Result<(), LiftError>;
    fn emit_cond_jump(
        &mut self,
        env: &mut LiftEnv,
        taken: Val,
        target: u64,
        fall: Label,
    ) -> Result<(), LiftError>;
    fn emit_call(&mut self, env: &mut LiftEnv, target: u64, tail: bool) -> Result<(), LiftError>;
    fn emit_indirect(
        &mut self,
        env: &mut LiftEnv,
        target: Val,
        tail: bool,
    ) -> Result<(), LiftError>;
    fn emit_ret(&mut self, env: &mut LiftEnv);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemAccess {
    Shared,
    Stack,
}

pub struct LiftEnv {
    pub ir: IrBuilder,
    pub addr: u64,
    pub terminated: bool,
    pub private_frame: bool,
    pub base_is_frame: bool,
    pub index_in_frame: bool,
    pub arg_address: Option<Val>,
    /// `sp` is the real stack pointer, for functions that change it by an unknown amount.
    pub real_stack: bool,
    pub trace: LiftTrace,
}

impl LiftEnv {
    #[must_use]
    pub fn new(ir: IrBuilder) -> Self {
        Self {
            ir,
            addr: 0,
            terminated: false,
            private_frame: false,
            base_is_frame: false,
            index_in_frame: false,
            arg_address: None,
            real_stack: false,
            trace: LiftTrace::default(),
        }
    }

    pub fn read_gp(&mut self, r: Reg, w: Width) -> Val {
        if r.is_zero() {
            return Val::Int(0);
        }
        self.trace.reads.insert(r);
        let v = self.ir.load_slot(r);
        self.ir.cast(Cast::Trunc, IrType::I64, v, IrType::from_width(w))
    }

    pub fn read_sp_or_gp(&mut self, r: SpReg, w: Width) -> Val {
        self.trace.reads.insert(r);
        let v = self.ir.load_slot(r);
        self.ir.cast(Cast::Trunc, IrType::I64, v, IrType::from_width(w))
    }

    pub fn write_gp(&mut self, r: Reg, w: Width, val: impl Into<Val>) {
        if r.is_zero() {
            return;
        }
        self.trace.writes.insert(r);
        let v = self.ir.cast(Cast::Zext, IrType::from_width(w), val, IrType::I64);
        self.ir.store_slot(r, v);
    }

    pub fn write_sp_or_gp(&mut self, r: SpReg, w: Width, val: Val) {
        self.trace.writes.insert(r);
        let v = self.ir.cast(Cast::Zext, IrType::from_width(w), val, IrType::I64);
        self.ir.store_slot(r, v);
        if r.is_sp() && self.real_stack {
            let sp = self.ir.int_to_ptr(v);
            self.ir.emit_void(format_args!("call void @llvm.stackrestore.p0(ptr {sp})"));
        }
    }

    pub fn read_vec(&mut self, v: VecReg, ty: IrType) -> Val {
        self.trace.reads.insert(v);
        let raw = self.ir.load_whole_slot(v);
        self.ir.cast(Cast::Bitcast, IrType::V128, raw, ty)
    }

    pub fn write_vec(&mut self, v: VecReg, ty: IrType, val: Val) {
        self.trace.writes.insert(v);
        let raw = self.ir.cast(Cast::Bitcast, ty, val, IrType::V128);
        self.ir.store_whole_slot(v, raw);
    }

    pub fn read_vec_low(&mut self, v: VecReg) -> Val {
        self.trace.reads.insert(v);
        self.ir.load_half(v, Half::Low, IrType::I64)
    }

    pub fn write_vec_low(&mut self, v: VecReg, low: impl Into<Val>) {
        self.trace.writes.insert(v);
        self.ir.store_half(v, Half::Low, low);
        self.ir.store_half(v, Half::High, 0);
    }

    pub fn read_fp(&mut self, v: VecReg, w: Width) -> Val {
        let bits = self.read_vec_low(v);
        let ty = IrType::from_width(w);
        let bits = self.ir.cast(Cast::Trunc, IrType::I64, bits, ty);
        self.ir.cast(Cast::Bitcast, ty, bits, IrType::fp_from_width(w))
    }

    pub fn write_fp(&mut self, v: VecReg, w: Width, val: Val) {
        let ty = IrType::from_width(w);
        let bits = self.ir.cast(Cast::Bitcast, IrType::fp_from_width(w), val, ty);
        let bits = self.ir.cast(Cast::Zext, ty, bits, IrType::I64);
        self.write_vec_low(v, bits);
    }

    pub fn guest_load(&mut self, ty: IrType, ptr: Val, access: MemAccess) -> Val {
        let volatile = self.volatile(access);
        self.ir.emit_val(format_args!("load{volatile} {ty}, ptr {ptr}, align 1"))
    }

    pub fn guest_store(&mut self, ty: IrType, val: Val, ptr: Val, access: MemAccess) {
        let volatile = self.volatile(access);
        self.ir.emit_void(format_args!("store{volatile} {ty} {val}, ptr {ptr}, align 1"));
    }

    /// A relaxed atomic access is a plain `ldr` or `str` in the binary, so LLVM must not
    /// remove or merge any access to memory that another thread could use.
    fn volatile(&self, access: MemAccess) -> &'static str {
        if access == MemAccess::Stack && self.private_frame { "" } else { " volatile" }
    }

    pub fn note_sp_access(&mut self, off: i64, bytes: u32) {
        self.trace.sp.access = Some(ByteRange::new(off, bytes));
    }
}

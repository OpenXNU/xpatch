use crate::ops::{BinOp, Cast, Icmp, Overflow};
use crate::registers::Registers;
use crate::{Flag, IrType, Val};
use core::fmt::{self, Write};
use std::mem;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label(pub u64);

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bb_{:x}", self.0)
    }
}

#[derive(Default)]
pub struct IrBuilder {
    buf: String,
    /// Only what is known besides the text is needed.
    has_no_text: bool,
    next_id: u32,
    pub unwind_to: Option<String>,
    /// The function uses the rounding mode or the exception flags.
    pub strict_fp: bool,
    /// Loads and stores vectors at once. The text is shorter, but scalar code can be slower.
    pub whole_vectors: bool,
    pub(crate) registers: Registers,
    pub(crate) used_flags: Vec<Flag>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Low = 0,
    High = 1,
}

impl IrBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Writing the text takes most of the time, so this one does not.
    #[must_use]
    pub fn without_text() -> Self {
        Self { has_no_text: true, ..Self::default() }
    }

    #[must_use]
    pub fn finish(self) -> String {
        self.buf
    }

    /// Removes the text so far.
    pub fn take(&mut self) -> String {
        mem::take(&mut self.buf)
    }

    pub fn fresh(&mut self) -> Val {
        let id = self.next_id;
        self.next_id += 1;
        Val::Temp(id)
    }

    fn write(&mut self, text: fmt::Arguments<'_>) {
        if !self.has_no_text {
            let _ = self.buf.write_fmt(text);
        }
    }

    pub fn raw_line(&mut self, line: &str) {
        self.write(format_args!("{line}\n"));
    }

    /// The length of the text so far.
    pub fn position(&self) -> usize {
        self.buf.len()
    }

    pub(crate) fn insert(&mut self, place: usize, text: &str) {
        self.buf.insert_str(place, text);
    }

    pub fn label(&mut self, name: impl fmt::Display) {
        self.start_block();
        self.write(format_args!("{name}:\n"));
    }

    pub fn emit_val(&mut self, rhs: fmt::Arguments<'_>) -> Val {
        let v = self.fresh();
        self.write(format_args!("  {v} = {rhs}\n"));
        v
    }

    pub fn emit_void(&mut self, stmt: fmt::Arguments<'_>) {
        self.write(format_args!("  {stmt}\n"));
    }

    pub fn call(&mut self, callee: fmt::Arguments<'_>) -> Val {
        self.prepare_unwind();
        let v = self.fresh();
        self.write(format_args!("  {v} = "));
        self.write_call(callee);
        v
    }

    pub fn call_void(&mut self, callee: fmt::Arguments<'_>) {
        self.prepare_unwind();
        self.write(format_args!("  "));
        self.write_call(callee);
    }

    fn prepare_unwind(&mut self) {
        if self.unwind_to.is_some() {
            self.store_registers();
        }
    }

    fn write_call(&mut self, callee: fmt::Arguments<'_>) {
        if let Some(unwind) = self.unwind_to.clone() {
            let Val::Temp(next) = self.fresh() else {
                return;
            };
            self.write(format_args!(
                "invoke {callee}\n    to label %next_{next} unwind label %{unwind}\nnext_{next}:\n"
            ));
        } else {
            self.write(format_args!("call {callee}\n"));
        }
    }

    pub fn load(&mut self, ty: IrType, ptr: impl fmt::Display) -> Val {
        self.emit_val(format_args!("load {ty}, ptr {ptr}"))
    }

    pub fn store(&mut self, ty: IrType, val: impl fmt::Display, ptr: impl fmt::Display) {
        self.emit_void(format_args!("store {ty} {val}, ptr {ptr}"));
    }

    pub fn ptr_offset(&mut self, ptr: impl fmt::Display, off: impl Into<Val>) -> Val {
        self.emit_val(format_args!("getelementptr i8, ptr {ptr}, i64 {}", off.into()))
    }

    pub fn not(&mut self, ty: IrType, v: Val) -> Val {
        if let IrType::Vec(n, _) = ty {
            let one = self.insert_lane(ty, Val::Poison, -1, 0);
            let mask = self.shuffle(ty, one, Val::Poison, &vec![0; usize::from(n)]);
            return self.binop(BinOp::Xor, ty, v, mask);
        }
        self.binop(BinOp::Xor, ty, v, ty.all_ones())
    }

    pub fn neg(&mut self, ty: IrType, v: Val) -> Val {
        self.binop(BinOp::Sub, ty, 0, v)
    }

    pub fn icmp(&mut self, pred: Icmp, ty: IrType, a: impl Into<Val>, b: impl Into<Val>) -> Val {
        self.emit_val(format_args!("icmp {pred} {ty} {}, {}", a.into(), b.into()))
    }

    pub fn int_to_ptr(&mut self, addr: impl Into<Val>) -> Val {
        self.cast(Cast::IntToPtr, IrType::I64, addr, IrType::Ptr)
    }

    pub fn ptr_to_int(&mut self, ptr: Val) -> Val {
        self.cast(Cast::PtrToInt, IrType::Ptr, ptr, IrType::I64)
    }

    pub fn select(
        &mut self,
        cond: Val,
        ty: IrType,
        yes: impl Into<Val>,
        no: impl Into<Val>,
    ) -> Val {
        self.emit_val(format_args!("select i1 {cond}, {ty} {}, {ty} {}", yes.into(), no.into()))
    }

    pub fn with_overflow(&mut self, op: Overflow, ty: IrType, a: Val, b: Val) -> (Val, Val) {
        let pair = self.emit_val(format_args!(
            "call {{ {ty}, i1 }} @llvm.{op}.with.overflow.{ty}({ty} {a}, {ty} {b})"
        ));
        let mut part = |i| self.emit_val(format_args!("extractvalue {{ {ty}, i1 }} {pair}, {i}"));
        (part(0), part(1))
    }

    pub fn extract_lane(&mut self, ty: IrType, v: Val, lane: u8) -> Val {
        self.emit_val(format_args!("extractelement {ty} {v}, i32 {lane}"))
    }

    pub fn insert_lane(&mut self, ty: IrType, v: Val, elem: impl Into<Val>, lane: u8) -> Val {
        let elem_ty = ty.lane();
        self.emit_val(format_args!("insertelement {ty} {v}, {elem_ty} {}, i32 {lane}", elem.into()))
    }

    pub fn shuffle(&mut self, ty: IrType, a: Val, b: Val, lanes: &[u8]) -> Val {
        let mask: Vec<String> = lanes.iter().map(|l| format!("i32 {l}")).collect();
        self.emit_val(format_args!(
            "shufflevector {ty} {a}, {ty} {b}, <{} x i32> <{}>",
            lanes.len(),
            mask.join(", ")
        ))
    }

    pub fn trap(&mut self) {
        self.emit_void(format_args!("call void @llvm.trap()"));
        self.emit_void(format_args!("unreachable"));
        self.forget_registers();
    }

    pub fn ret(&mut self, value: fmt::Arguments<'_>) {
        self.emit_void(format_args!("ret {value}"));
        self.forget_registers();
    }

    pub fn br(&mut self, target: impl fmt::Display) {
        self.store_registers();
        self.emit_void(format_args!("br label %{target}"));
    }

    pub fn br_cond(&mut self, cond: Val, yes: Label, no: Label) {
        self.store_registers();
        self.emit_void(format_args!("br i1 {cond}, label %{yes}, label %{no}"));
    }

    pub fn switch<T: fmt::Display>(
        &mut self,
        ty: IrType,
        value: Val,
        otherwise: impl fmt::Display,
        cases: impl IntoIterator<Item = (T, Label)>,
    ) {
        self.store_registers();
        let cases = cases.into_iter().map(|(case, to)| format!("{ty} {case}, label %{to}"));
        let cases = cases.collect::<Vec<_>>().join(" ");
        self.emit_void(format_args!("switch {ty} {value}, label %{otherwise} [ {cases} ]"));
    }
}

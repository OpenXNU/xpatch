use crate::ops::{BinOp, Cast, Icmp, Overflow};
use crate::{IrType, Slot, Val};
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
    next_id: u32,
    pub unwind_to: Option<String>,
    /// The function uses the rounding mode or the exception flags.
    pub strict_fp: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    Low = 0,
    High = 8,
}

impl IrBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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

    pub fn raw_line(&mut self, line: &str) {
        self.buf.push_str(line);
        self.buf.push('\n');
    }

    pub fn label(&mut self, name: impl fmt::Display) {
        let _ = writeln!(self.buf, "{name}:");
    }

    pub fn emit_val(&mut self, rhs: fmt::Arguments<'_>) -> Val {
        let v = self.fresh();
        let _ = writeln!(self.buf, "  {v} = {rhs}");
        v
    }

    pub fn emit_void(&mut self, stmt: fmt::Arguments<'_>) {
        let _ = writeln!(self.buf, "  {stmt}");
    }

    pub fn call(&mut self, callee: fmt::Arguments<'_>) -> Val {
        let v = self.fresh();
        let _ = write!(self.buf, "  {v} = ");
        self.write_call(callee);
        v
    }

    pub fn call_void(&mut self, callee: fmt::Arguments<'_>) {
        self.buf.push_str("  ");
        self.write_call(callee);
    }

    fn write_call(&mut self, callee: fmt::Arguments<'_>) {
        if let Some(unwind) = self.unwind_to.clone() {
            let Val::Temp(next) = self.fresh() else {
                return;
            };
            let _ = writeln!(
                self.buf,
                "invoke {callee}\n    to label %next_{next} unwind label %{unwind}\nnext_{next}:"
            );
        } else {
            let _ = writeln!(self.buf, "call {callee}");
        }
    }

    pub fn alloca_slot(&mut self, slot: impl Into<Slot>, init: impl fmt::Display) {
        let slot = slot.into();
        let _ = writeln!(self.buf, "  %{slot} = alloca {}", slot.ty());
        self.store_slot_expr(slot, init);
    }

    /// Reads a vector in two halves. LLVM then keeps the halves in separate registers if no
    /// instruction uses the whole vector, and does not have to clear the upper one again.
    pub fn load_slot(&mut self, slot: impl Into<Slot>) -> Val {
        let slot = slot.into();
        if slot.ty() == IrType::V128 {
            let low = self.load_half(slot, Half::Low, IrType::I64);
            let high = self.load_half(slot, Half::High, IrType::I64);
            let vector = self.insert_lane(IrType::V128, Val::Undef, low, 0);
            return self.insert_lane(IrType::V128, vector, high, 1);
        }
        self.load_whole_slot(slot)
    }

    pub fn load_whole_slot(&mut self, slot: impl Into<Slot>) -> Val {
        let slot = slot.into();
        self.emit_val(format_args!("load {}, ptr %{slot}", slot.ty()))
    }

    pub fn store_slot(&mut self, slot: impl Into<Slot>, val: impl Into<Val>) {
        self.store_slot_expr(slot, val.into());
    }

    pub fn store_whole_slot(&mut self, slot: impl Into<Slot>, val: Val) {
        let slot = slot.into();
        self.emit_void(format_args!("store {} {val}, ptr %{slot}", slot.ty()));
    }

    pub fn load_half(&mut self, slot: impl Into<Slot>, half: Half, ty: IrType) -> Val {
        let ptr = self.half_address(slot.into(), half);
        self.load(ty, ptr)
    }

    pub fn store_half(&mut self, slot: impl Into<Slot>, half: Half, val: impl Into<Val>) {
        let ptr = self.half_address(slot.into(), half);
        self.store(IrType::I64, val.into(), ptr);
    }

    fn half_address(&mut self, slot: Slot, half: Half) -> Val {
        self.ptr_offset(format_args!("%{slot}"), half as u32)
    }

    pub fn store_slot_expr(&mut self, slot: impl Into<Slot>, expr: impl fmt::Display) {
        let slot = slot.into();
        if slot.ty() == IrType::V128 {
            for (lane, half) in [Half::Low, Half::High].into_iter().enumerate() {
                let val =
                    self.emit_val(format_args!("extractelement {} {expr}, i32 {lane}", slot.ty()));
                self.store_half(slot, half, val);
            }
            return;
        }
        self.emit_void(format_args!("store {} {expr}, ptr %{slot}", slot.ty()));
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
    }

    pub fn br(&mut self, target: impl fmt::Display) {
        self.emit_void(format_args!("br label %{target}"));
    }

    pub fn br_cond(&mut self, cond: Val, yes: Label, no: Label) {
        self.emit_void(format_args!("br i1 {cond}, label %{yes}, label %{no}"));
    }
}

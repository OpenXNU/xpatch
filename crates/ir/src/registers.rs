//! Keeps the values of the registers inside of a block, so that the text only has a load for the
//! first use and a store for the last change.
use crate::{Half, IrBuilder, IrType, Slot, Val};
use arm64::PhysReg;

const GP_CELLS: usize = 33;
const FLAG_CELLS: usize = 5;
const VECTORS: usize = 32;
const CELLS_PER_VECTOR: usize = 3;
const HALF_BYTES: u32 = 8;
const CELLS: usize = GP_CELLS + FLAG_CELLS + VECTORS * CELLS_PER_VECTOR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The whole register, or both halves of a vector.
    Whole,
    Half(Half),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Stored,
    Changed,
    /// Like `Changed`, but the vector has to be stored at once.
    ChangedAtOnce,
}

#[derive(Debug, Clone, Copy)]
struct Cell {
    slot: Slot,
    part: Part,
    val: Val,
    state: State,
}

pub(crate) struct Registers {
    cells: [Option<Cell>; CELLS],
    used: Vec<usize>,
}

impl Default for Registers {
    fn default() -> Self {
        Self { cells: [None; CELLS], used: Vec::new() }
    }
}

fn index(slot: Slot, part: Part) -> usize {
    match slot {
        Slot::Reg(PhysReg::Gp(number)) => usize::from(number),
        Slot::Flag(flag) => GP_CELLS + flag as usize,
        Slot::Reg(PhysReg::Vec(number)) => {
            let part = match part {
                Part::Whole => 0,
                Part::Half(Half::Low) => 1,
                Part::Half(Half::High) => 2,
            };
            GP_CELLS + FLAG_CELLS + usize::from(number) * CELLS_PER_VECTOR + part
        }
    }
}

impl Registers {
    fn get(&self, slot: Slot, part: Part) -> Option<Cell> {
        self.cells[index(slot, part)]
    }

    fn set(&mut self, slot: Slot, part: Part, val: Val, state: State) {
        let index = index(slot, part);
        if self.cells[index].replace(Cell { slot, part, val, state }).is_none() {
            self.used.push(index);
        }
    }

    fn forget(&mut self, slot: Slot, part: Part) {
        let index = index(slot, part);
        if self.cells[index].take().is_some() {
            self.used.retain(|&used| used != index);
        }
    }

    fn is_changed(&self) -> bool {
        self.used.iter().any(|&i| self.cells[i].is_some_and(|cell| cell.state != State::Stored))
    }
}

impl IrBuilder {
    /// Returns a vector that is made of two halves. LLVM then keeps the halves in separate
    /// registers if no instruction uses the whole vector, and does not have to clear the upper one
    /// again.
    pub fn load_slot(&mut self, slot: impl Into<Slot>) -> Val {
        let slot = slot.into();
        if self.whole_vectors && slot.ty() == IrType::V128 {
            return self.load_whole_slot(slot);
        }
        if let Some(cell) = self.registers.get(slot, Part::Whole) {
            return cell.val;
        }
        let val =
            if slot.ty() == IrType::V128 { self.join_halves(slot) } else { self.load_from(slot) };
        self.registers.set(slot, Part::Whole, val, State::Stored);
        val
    }

    pub fn load_whole_slot(&mut self, slot: impl Into<Slot>) -> Val {
        let slot = slot.into();
        if let Some(cell) = self.registers.get(slot, Part::Whole) {
            return cell.val;
        }
        let halves = [Half::Low, Half::High].map(|half| self.registers.get(slot, Part::Half(half)));
        let val = if halves.iter().all(Option::is_some) {
            self.join_halves(slot)
        } else {
            halves.into_iter().flatten().for_each(|cell| self.write_back(cell));
            self.load_from(slot)
        };
        self.registers.set(slot, Part::Whole, val, State::Stored);
        val
    }

    fn join_halves(&mut self, slot: Slot) -> Val {
        let low = self.load_half(slot, Half::Low);
        let high = self.load_half(slot, Half::High);
        let vector = self.insert_lane(IrType::V128, Val::Undef, low, 0);
        self.insert_lane(IrType::V128, vector, high, 1)
    }

    pub fn load_half(&mut self, slot: impl Into<Slot>, half: Half) -> Val {
        let (slot, part) = (slot.into(), Part::Half(half));
        if let Some(cell) = self.registers.get(slot, part) {
            return cell.val;
        }
        let val = match self.registers.get(slot, Part::Whole) {
            Some(whole) => self.extract_lane(IrType::V128, whole.val, half as u8),
            None => self.load(IrType::I64, half_address(slot, half)),
        };
        self.registers.set(slot, part, val, State::Stored);
        val
    }

    pub fn store_slot(&mut self, slot: impl Into<Slot>, val: impl Into<Val>) {
        let state = if self.whole_vectors { State::ChangedAtOnce } else { State::Changed };
        self.change(slot.into(), val.into(), state);
    }

    pub fn store_whole_slot(&mut self, slot: impl Into<Slot>, val: Val) {
        self.change(slot.into(), val, State::ChangedAtOnce);
    }

    fn change(&mut self, slot: Slot, val: Val, state: State) {
        self.forget_halves(slot);
        self.registers.set(slot, Part::Whole, val, state);
    }

    fn forget_halves(&mut self, slot: Slot) {
        if slot.ty() == IrType::V128 {
            self.registers.forget(slot, Part::Half(Half::Low));
            self.registers.forget(slot, Part::Half(Half::High));
        }
    }

    pub fn store_half(&mut self, slot: impl Into<Slot>, half: Half, val: impl Into<Val>) {
        let slot = slot.into();
        if let Some(whole) = self.registers.get(slot, Part::Whole) {
            self.write_back(whole);
            self.registers.forget(slot, Part::Whole);
        }
        self.registers.set(slot, Part::Half(half), val.into(), State::Changed);
    }

    /// The value can be any expression, so it is stored immediately.
    pub fn store_slot_expr(&mut self, slot: impl Into<Slot>, expr: impl std::fmt::Display) {
        let slot = slot.into();
        self.forget_halves(slot);
        self.registers.forget(slot, Part::Whole);
        if slot.ty() != IrType::V128 || self.whole_vectors {
            self.store_to(slot, expr);
            return;
        }
        for half in [Half::Low, Half::High] {
            let lane = half as u8;
            let val =
                self.emit_val(format_args!("extractelement {} {expr}, i32 {lane}", slot.ty()));
            self.store(IrType::I64, val, half_address(slot, half));
        }
    }

    pub fn alloca_slot(&mut self, slot: impl Into<Slot>, init: impl std::fmt::Display) {
        let slot = slot.into();
        self.declare_slot(slot);
        self.store_slot_expr(slot, init);
    }

    pub fn alloca_empty_slot(&mut self, slot: impl Into<Slot>) {
        let slot = slot.into();
        self.declare_slot(slot);
        if slot.ty() == IrType::V128 && !self.whole_vectors {
            for half in [Half::Low, Half::High] {
                self.store(IrType::I64, 0, half_address(slot, half));
            }
        } else {
            self.store_to(slot, Val::Zero);
        }
    }

    fn declare_slot(&mut self, slot: Slot) {
        self.emit_void(format_args!("%{slot} = alloca {}", slot.ty()));
        if slot.ty() == IrType::V128 {
            self.emit_void(format_args!(
                "%{slot}.h = getelementptr i8, ptr %{slot}, i64 {HALF_BYTES}"
            ));
        }
    }

    fn load_from(&mut self, slot: Slot) -> Val {
        self.note_flag(slot);
        self.load(slot.ty(), format_args!("%{slot}"))
    }

    fn store_to(&mut self, slot: Slot, val: impl std::fmt::Display) {
        self.note_flag(slot);
        self.store(slot.ty(), val, format_args!("%{slot}"));
    }

    fn note_flag(&mut self, slot: Slot) {
        if let Slot::Flag(flag) = slot
            && !self.used_flags.contains(&flag)
        {
            self.used_flags.push(flag);
        }
    }

    /// Adds the flags that the function uses to its start, which ends at `place`.
    pub fn declare_flags(&mut self, place: usize) {
        let mut text = String::new();
        for flag in std::mem::take(&mut self.used_flags) {
            text += &format!("  %{flag} = alloca i1\n  store i1 false, ptr %{flag}\n");
        }
        self.insert(place, &text);
    }

    /// Has to happen before other blocks run.
    pub fn store_registers(&mut self) {
        for i in 0..self.registers.used.len() {
            if let Some(cell) = self.registers.cells[self.registers.used[i]] {
                self.write_back(cell);
            }
        }
    }

    fn write_back(&mut self, cell: Cell) {
        let Cell { slot, part, val, state } = cell;
        if state == State::Stored {
            return;
        }
        match part {
            Part::Half(half) => self.store(IrType::I64, val, half_address(slot, half)),
            Part::Whole if slot.ty() == IrType::V128 && state == State::Changed => {
                for half in [Half::Low, Half::High] {
                    let val = self.load_half(slot, half);
                    self.store(IrType::I64, val, half_address(slot, half));
                }
            }
            Part::Whole => self.store_to(slot, val),
        }
        self.registers.set(slot, part, val, State::Stored);
    }

    /// The values of other blocks are not known.
    pub(crate) fn start_block(&mut self) {
        assert!(!self.registers.is_changed(), "the last block lost the values of registers");
        self.forget_registers();
    }

    /// Nothing uses the registers of a function that returns.
    pub fn forget_registers(&mut self) {
        for index in self.registers.used.drain(..) {
            self.registers.cells[index] = None;
        }
    }
}

fn half_address(slot: Slot, half: Half) -> String {
    match half {
        Half::Low => format!("%{slot}"),
        Half::High => format!("%{slot}.h"),
    }
}

#[cfg(test)]
mod tests {
    use crate::{Flag, Half, IrBuilder, Label, Val};
    use arm64::{PhysReg, VecReg};

    #[test]
    fn a_block_loads_and_stores_each_register_once() {
        let mut ir = IrBuilder::new();
        ir.label("entry");
        let x = ir.load_slot(PhysReg::Gp(0));
        ir.store_slot(PhysReg::Gp(0), 1);
        ir.store_slot(PhysReg::Gp(0), 2);
        assert_eq!((x, ir.load_slot(PhysReg::Gp(0))), (Val::Temp(0), Val::Int(2)));
        ir.br(Label(4));
        ir.label(Label(4));
        ir.load_slot(PhysReg::Gp(0));
        let text = "entry:\n  %t0 = load i64, ptr %x0\n  store i64 2, ptr %x0\n  br label %bb_4\n\
                    bb_4:\n  %t1 = load i64, ptr %x0\n";
        assert_eq!(ir.finish().replace("%r0", "%x0"), text);
    }

    #[test]
    fn halves_and_whole_vectors_agree() {
        let v0 = VecReg::from_bits(0);
        let mut ir = IrBuilder::new();
        let old = ir.load_whole_slot(v0);
        ir.store_half(v0, Half::High, 7);
        assert_eq!(ir.load_half(v0, Half::High), Val::Int(7));
        let new = ir.load_whole_slot(v0);
        assert_ne!(old, new);
        ir.store_slot(v0, old);
        assert_eq!(ir.load_whole_slot(v0), old);
        ir.store_registers();
        let text = ir.finish();
        assert!(text.contains("store i64 7, ptr %v0.h\n  %t1 = load <2 x i64>, ptr %v0\n"));
        assert!(text.ends_with("store i64 %t3, ptr %v0.h\n"), "{text}");
    }

    #[test]
    fn whole_vectors_are_not_split() {
        let v0 = VecReg::from_bits(0);
        let mut ir = IrBuilder::new();
        ir.whole_vectors = true;
        let old = ir.load_slot(v0);
        ir.store_slot(v0, old);
        ir.store_registers();
        ir.store_slot_expr(v0, "%p");
        let text = "  %t0 = load <2 x i64>, ptr %v0\n  store <2 x i64> %t0, ptr %v0\n  \
                    store <2 x i64> %p, ptr %v0\n";
        assert_eq!(ir.finish(), text);
    }

    #[test]
    #[should_panic(expected = "lost the values")]
    fn blocks_cannot_lose_changes() {
        let mut ir = IrBuilder::new();
        ir.store_slot(Flag::Zero, true);
        ir.label("next");
    }
}

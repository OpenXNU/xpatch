use crate::ops::{BinOp, Cast, Icmp, Overflow};
use crate::slot::Flag;
use crate::{IrType, LiftEnv, Val};
use arm64::Cond;

#[derive(Debug, Clone, Copy)]
pub struct Flags {
    pub n: Val,
    pub z: Val,
    pub c: Val,
    pub v: Val,
    pub lt: Val,
}

impl LiftEnv {
    pub fn read_flags(&mut self) -> Flags {
        Flags {
            n: self.flag(Flag::Negative),
            z: self.flag(Flag::Zero),
            c: self.flag(Flag::Carry),
            v: self.flag(Flag::Overflow),
            lt: self.flag(Flag::Less),
        }
    }

    pub fn write_flags(&mut self, f: Flags) {
        self.trace.writes_flags = true;
        self.ir.store_slot(Flag::Negative, f.n);
        self.ir.store_slot(Flag::Zero, f.z);
        self.ir.store_slot(Flag::Carry, f.c);
        self.ir.store_slot(Flag::Overflow, f.v);
        self.ir.store_slot(Flag::Less, f.lt);
    }

    pub fn set_logic_flags(&mut self, ty: IrType, res: Val) {
        let n = self.ir.icmp(Icmp::Slt, ty, res, 0);
        let z = self.ir.icmp(Icmp::Eq, ty, res, 0);
        self.write_flags(Flags { n, z, c: false.into(), v: false.into(), lt: n });
    }

    pub fn set_add_flags(&mut self, ty: IrType, a: Val, b: Val) -> Val {
        let (res, c) = self.ir.with_overflow(Overflow::UnsignedAdd, ty, a, b);
        let (_, v) = self.ir.with_overflow(Overflow::SignedAdd, ty, a, b);
        let n = self.ir.icmp(Icmp::Slt, ty, res, 0);
        let z = self.ir.icmp(Icmp::Eq, ty, res, 0);
        // a + b < 0 without overflow is a < -b, except that -MIN is MIN again.
        let neg_b = self.ir.neg(ty, b);
        let b_is_min = self.ir.icmp(Icmp::Eq, ty, b, ty.signed_min());
        let less = self.ir.icmp(Icmp::Slt, ty, a, neg_b);
        let lt = self.ir.binop(BinOp::Or, IrType::I1, b_is_min, less);
        self.write_flags(Flags { n, z, c, v, lt });
        res
    }

    pub fn set_sub_flags(&mut self, ty: IrType, a: Val, b: Val) -> Val {
        let (res, v) = self.ir.with_overflow(Overflow::SignedSub, ty, a, b);
        let n = self.ir.icmp(Icmp::Slt, ty, res, 0);
        let z = self.ir.icmp(Icmp::Eq, ty, res, 0);
        let c = self.ir.icmp(Icmp::Uge, ty, a, b);
        let lt = self.ir.icmp(Icmp::Slt, ty, a, b);
        self.write_flags(Flags { n, z, c, v, lt });
        res
    }

    pub fn add_with_carry(&mut self, ty: IrType, a: Val, b: Val, sub: bool, flags: bool) -> Val {
        let op2 = if sub { self.ir.not(ty, b) } else { b };
        let cin_bit = self.flag(Flag::Carry);
        let cin = self.ir.cast(Cast::Zext, IrType::I1, cin_bit, ty);
        if !flags {
            let sum = self.ir.binop(BinOp::Add, ty, a, op2);
            return self.ir.binop(BinOp::Add, ty, sum, cin);
        }
        let (u1, uc1) = self.ir.with_overflow(Overflow::UnsignedAdd, ty, a, op2);
        let (res, uc2) = self.ir.with_overflow(Overflow::UnsignedAdd, ty, u1, cin);
        let (s1, sv1) = self.ir.with_overflow(Overflow::SignedAdd, ty, a, op2);
        let (_, sv2) = self.ir.with_overflow(Overflow::SignedAdd, ty, s1, cin);
        let c = self.ir.binop(BinOp::Or, IrType::I1, uc1, uc2);
        let v = self.ir.binop(BinOp::Xor, IrType::I1, sv1, sv2);
        let n = self.ir.icmp(Icmp::Slt, ty, res, 0);
        let z = self.ir.icmp(Icmp::Eq, ty, res, 0);
        let lt = self.ir.binop(BinOp::Xor, IrType::I1, n, v);
        self.write_flags(Flags { n, z, c, v, lt });
        res
    }

    pub fn eval_cond(&mut self, cond: Cond) -> Val {
        match cond {
            Cond::Eq => self.flag(Flag::Zero),
            Cond::Ne => self.not_flag(Flag::Zero),
            Cond::Cs => self.flag(Flag::Carry),
            Cond::Cc => self.not_flag(Flag::Carry),
            Cond::Mi => self.flag(Flag::Negative),
            Cond::Pl => self.not_flag(Flag::Negative),
            Cond::Vs => self.flag(Flag::Overflow),
            Cond::Vc => self.not_flag(Flag::Overflow),
            Cond::Hi => {
                let (c, nz) = (self.flag(Flag::Carry), self.not_flag(Flag::Zero));
                self.ir.binop(BinOp::And, IrType::I1, c, nz)
            }
            Cond::Ls => {
                let (nc, z) = (self.not_flag(Flag::Carry), self.flag(Flag::Zero));
                self.ir.binop(BinOp::Or, IrType::I1, nc, z)
            }
            Cond::Ge => self.not_flag(Flag::Less),
            Cond::Lt => self.flag(Flag::Less),
            Cond::Gt => {
                let (ge, nz) = (self.not_flag(Flag::Less), self.not_flag(Flag::Zero));
                self.ir.binop(BinOp::And, IrType::I1, ge, nz)
            }
            Cond::Le => {
                let (lt, z) = (self.flag(Flag::Less), self.flag(Flag::Zero));
                self.ir.binop(BinOp::Or, IrType::I1, lt, z)
            }
            Cond::Al | Cond::Nv => true.into(),
        }
    }

    fn flag(&mut self, flag: Flag) -> Val {
        self.trace.reads_flags = true;
        self.ir.load_slot(flag)
    }

    fn not_flag(&mut self, flag: Flag) -> Val {
        let v = self.flag(flag);
        self.ir.not(IrType::I1, v)
    }
}

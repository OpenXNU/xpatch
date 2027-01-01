use abi::SelectChain;
use ir::{IrType, Label, LiftEnv};

pub fn emit(env: &mut LiftEnv, chain: &SelectChain, otherwise: Label) {
    let value = env.read_gp(chain.reg, chain.width);
    let cases = chain.cases.iter().map(|&(value, target)| (value, Label(target)));
    env.ir.switch(IrType::from_width(chain.width), value, otherwise, cases);
}

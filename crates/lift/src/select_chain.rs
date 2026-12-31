use abi::SelectChain;
use ir::{IrType, Label, LiftEnv};

pub fn emit(env: &mut LiftEnv, chain: &SelectChain, otherwise: Label) {
    let ty = IrType::from_width(chain.width);
    let value = env.read_gp(chain.reg, chain.width);
    let cases: Vec<String> = chain
        .cases
        .iter()
        .map(|&(value, target)| format!("{ty} {value}, label %{}", Label(target)))
        .collect();
    env.ir
        .emit_void(format_args!("switch {ty} {value}, label %{otherwise} [ {} ]", cases.join(" ")));
}

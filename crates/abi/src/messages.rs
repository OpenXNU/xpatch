use crate::function::DecodedFn;
use arm64::{INSN_BYTES, Reg};
use isa::Insn;
use isa::add_sub::AddSub;
use isa::branch::Branch;
use macho::Image;
use std::collections::{BTreeMap, BTreeSet};

/// Not an argument, and the stubs of the linker use it in the same way.
const TARGET: Reg = Reg::X16;

/// Replaces the calls of `objc_msgSend`. If the types for the selector are known, the new target
/// stands for them. Otherwise it becomes a call through a pointer, which works for simple types.
/// Returns the selectors without known types.
pub fn resolve_messages(image: &Image, funcs: &mut BTreeMap<u64, DecodedFn>) -> BTreeSet<String> {
    let mut unknown = BTreeSet::new();
    for f in funcs.values_mut().filter(|f| !f.messages.is_empty()) {
        f.built_addresses = None;
        let mut free = f.free_address();
        for (addr, message) in core::mem::take(&mut f.messages) {
            let Some(i) = f.insns.iter().position(|&(other, _)| other == addr) else {
                continue;
            };
            let insn = f.insns[i].1;
            let is_tail =
                matches!(insn, Insn::Branch(Branch::Uncond { .. } | Branch::JumpReg { .. }));
            let selector = message.selector.and_then(|addr| image.objc.selectors.get(&addr));
            let typed =
                selector.and_then(|name| image.objc.typed_sends.get(&(message.send, name.clone())));
            if let Some(&target) = typed {
                f.insns[i].1 = Insn::Branch(if is_tail {
                    Branch::Uncond { target }
                } else {
                    Branch::Call { target }
                });
                continue;
            }
            unknown.extend(selector.cloned());
            let Insn::Branch(Branch::Call { target } | Branch::Uncond { target }) = insn else {
                continue;
            };
            f.insns[i].1 = Insn::Branch(Branch::Uncond { target: free });
            let load = AddSub::PcRel { rd: TARGET, target, page: false };
            f.insns.push((free, Insn::AddSub(load)));
            free += INSN_BYTES;
            if is_tail {
                f.insns.push((free, Insn::Branch(Branch::JumpReg { rn: TARGET })));
            } else {
                f.insns.push((free, Insn::Branch(Branch::CallReg { rn: TARGET })));
                if let Some(landing_pad) = f.landing_pads.remove(&addr) {
                    f.landing_pads.insert(free, landing_pad);
                }
                free += INSN_BYTES;
                f.insns.push((free, Insn::Branch(Branch::Uncond { target: addr + INSN_BYTES })));
            }
            free += INSN_BYTES;
        }
    }
    unknown
}

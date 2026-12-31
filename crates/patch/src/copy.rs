use crate::arm64_layout::Place;
use core::fmt::Write as _;

pub(crate) fn emit_store(out: &mut String, place: Place, extended: bool, var: &str) {
    match place {
        Place::Gp { first, .. } if extended => {
            let _ = writeln!(out, "\tcpu->x[{first}] = (uint64_t){var};");
        }
        _ => emit_copy(out, place, var, Direction::ToCpu),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    ToCpu,
    FromCpu,
}

pub(crate) fn emit_copy(out: &mut String, place: Place, var: &str, direction: Direction) {
    if direction == Direction::ToCpu {
        emit_clear(out, place);
    }
    let mut copy = |cpu: &str, value: &str, bytes: &str| {
        let (to, from) = if direction == Direction::ToCpu { (cpu, value) } else { (value, cpu) };
        let _ = writeln!(out, "\t__builtin_memcpy({to}, {from}, {bytes});");
    };
    match place {
        Place::Gp { first, .. } => {
            copy(&format!("&cpu->x[{first}]"), &format!("&{var}"), &format!("sizeof({var})"));
        }
        Place::Stack { offset } => copy(
            &format!("(uint8_t *)cpu->sp + {offset}"),
            &format!("&{var}"),
            &format!("sizeof({var})"),
        ),
        Place::Fp { first, count, elem_bytes } => {
            for i in 0..count {
                let offset = u32::from(i) * elem_bytes;
                copy(
                    &format!("cpu->v[{}]", first + i),
                    &format!("(uint8_t *)&{var} + {offset}"),
                    &elem_bytes.to_string(),
                );
            }
        }
    }
}

fn emit_clear(out: &mut String, place: Place) {
    let (first, count, bank) = match place {
        Place::Gp { first, count } => (first, count, "x"),
        Place::Fp { first, count, .. } => (first, count, "v"),
        Place::Stack { .. } => return,
    };
    for reg in first..first + count {
        let _ = writeln!(
            out,
            "\t__builtin_memset(&cpu->{bank}[{reg}], 0, sizeof(cpu->{bank}[{reg}]));"
        );
    }
}

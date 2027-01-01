use crate::abi::{NativeAbi, TypeKind};
use crate::arm64_layout::{Place, Ret};
use crate::declaration::{Declaration, VA_LIST_POINTER};
use crate::function_types::TYPE_PREFIX;
use core::fmt::Write as _;
use std::collections::BTreeMap;

pub(crate) const VARIADIC_C: &str = include_str!("variadic.c");
pub(crate) const FORMAT_OBJECTS_C: &str = include_str!("format_objects.c");
/// The type of format strings that are objects, in the declarations of system functions.
pub(crate) const FORMAT_OBJECT: &str = "xp_format";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Variadic {
    VaList(String),
    Integers,
    Direct(DirectRegs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionalArgs {
    Printf(usize),
    /// The format string is an object.
    PrintfObject(usize),
    Scanf(usize),
    UntilNull,
    Integers,
}

const INTEGER_ARGS: [&str; 13] = [
    "__fcntl",
    "__fcntl_nocancel",
    "fcntl",
    "guarded_open_dprotected_np",
    "guarded_open_np",
    "ioctl",
    "open",
    "open_dprotected_np",
    "openat",
    "openat_dprotected_np",
    "sem_open",
    "semctl",
    "shm_open",
];
const INTEGER_ARGS_ANNOTATION: &str = "\"xpatch integer args\"";
const MAX_INTEGER_ARGS: usize = 8;

pub(crate) fn find_variadic(
    name: &str,
    declaration: &Declaration,
    others: Option<&BTreeMap<String, Declaration>>,
) -> Result<Variadic, String> {
    let optional_args = read_optional_args(name, declaration);
    if optional_args == Some(OptionalArgs::Integers) {
        return Ok(Variadic::Integers);
    }
    let count = declaration.params.len() + 1;
    let names = va_list_names(name);
    let takes_list = |other: &&String| {
        others.and_then(|others| others.get(*other)).is_some_and(|d| d.params.len() == count)
    };
    if let Some(other) = names.iter().find(takes_list) {
        Ok(Variadic::VaList(other.clone()))
    } else if optional_args.is_some_and(|args| !matches!(args, OptionalArgs::PrintfObject(_))) {
        Ok(Variadic::Direct(DirectRegs::default()))
    } else {
        Err(format!("variadic function; also declare {}, which takes a va_list", names[0]))
    }
}

/// `vprintf` for `printf`, `__vsnprintf_chk` for `__snprintf_chk`, `NSLogv` for `NSLog` and
/// `CFStringCreateWithFormatAndArguments` for `CFStringCreateWithFormat`.
pub(crate) fn va_list_names(name: &str) -> [String; 3] {
    let base = name.trim_start_matches('_');
    let underscores = &name[..name.len() - base.len()];
    [format!("{underscores}v{base}"), format!("{name}v"), format!("{name}AndArguments")]
}

pub(crate) fn read_optional_args(name: &str, declaration: &Declaration) -> Option<OptionalArgs> {
    // The part after `$` selects a variant.
    if name.split('$').next().is_some_and(|base| INTEGER_ARGS.contains(&base)) {
        return Some(OptionalArgs::Integers);
    }
    read_attributes(&declaration.attributes).or_else(|| guess_from_name(name, declaration))
}

fn read_attributes(attributes: &[String]) -> Option<OptionalArgs> {
    attributes.iter().find_map(|attribute| {
        if attribute.starts_with("AnnotateAttr") && attribute.ends_with(INTEGER_ARGS_ANNOTATION) {
            return Some(OptionalArgs::Integers);
        }
        let mut words = attribute.split_whitespace().rev();
        let (last, index, kind) = (words.next()?, words.next()?, words.next());
        if attribute.starts_with("SentinelAttr") {
            return ((index, last) == ("0", "0")).then_some(OptionalArgs::UntilNull);
        }
        let index = index.parse::<usize>().ok()?.checked_sub(1)?;
        match kind? {
            "printf" => Some(OptionalArgs::Printf(index)),
            "scanf" => Some(OptionalArgs::Scanf(index)),
            _ => None,
        }
    })
}

/// Finds functions such as `vfprintf` and `__snprintf_chk`, which headers often declare without
/// an attribute. The format string is in front of the arguments.
fn guess_from_name(name: &str, declaration: &Declaration) -> Option<OptionalArgs> {
    let index = find_format(declaration)?;
    if declaration.params[index] == FORMAT_OBJECT {
        return Some(OptionalArgs::PrintfObject(index));
    }
    if name.contains("printf") || name.starts_with(TYPE_PREFIX) {
        Some(OptionalArgs::Printf(index))
    } else if name.contains("scanf") {
        Some(OptionalArgs::Scanf(index))
    } else {
        None
    }
}

pub(crate) fn find_format(declaration: &Declaration) -> Option<usize> {
    let params = declaration.params.as_slice();
    if let Some(index) = params.iter().position(|param| param == FORMAT_OBJECT) {
        return Some(index);
    }
    let (last, others) = params.split_last()?;
    let format = if declaration.variadic {
        last
    } else if last == VA_LIST_POINTER {
        others.last()?
    } else {
        return None;
    };
    let index = params.len() - if declaration.variadic { 1 } else { 2 };
    format.starts_with("const char *").then_some(index)
}

pub(crate) fn emit_format(out: &mut String, abi: &NativeAbi, var: usize) -> Option<String> {
    let takes_list = matches!(abi.variadic, Some(Ok(Variadic::VaList(_) | Variadic::Direct(_))))
        || abi.types.params.contains(&TypeKind::VaList);
    if takes_list && abi.declaration.params[var] == FORMAT_OBJECT {
        return Some(format!("xp_use_double_in_object(a{var})"));
    }
    match abi.optional_args {
        Some(OptionalArgs::Printf(i) | OptionalArgs::Scanf(i)) if i == var && takes_list => {
            let _ = writeln!(out, "\tchar format[xp_format_bytes(a{i})];");
            Some(format!("xp_use_double(a{i}, format)"))
        }
        _ => None,
    }
}

/// Writes the optional arguments into `words`, as arm64 code expects them. There are none if the
/// condition is false.
pub(crate) fn emit_words(
    out: &mut String,
    args: OptionalArgs,
    list: &str,
    offset: u32,
    condition: &str,
) {
    let list_args = match args {
        OptionalArgs::Printf(i) => format!("xp_list_args(a{i}"),
        OptionalArgs::PrintfObject(i) => format!("xp_list_object_args(a{i}"),
        _ => String::new(),
    };
    let count = match args {
        OptionalArgs::Printf(_) | OptionalArgs::PrintfObject(_) => format!("{list_args}, 0)"),
        OptionalArgs::Scanf(i) => format!("xp_count_scanf_args(a{i})"),
        OptionalArgs::UntilNull => format!("xp_count_until_null({list})"),
        OptionalArgs::Integers => MAX_INTEGER_ARGS.to_string(),
    };
    let first = offset / 8;
    let _ = writeln!(
        out,
        "\tsize_t count = {condition} ? {count} : 0;\n\t_Alignas(16) uint64_t words[{first} + count + 1];"
    );
    let _ = match args {
        OptionalArgs::Printf(_) | OptionalArgs::PrintfObject(_) => writeln!(
            out,
            "\tuint8_t kinds[count + 1];\n\t__builtin_memset(kinds, XP_INTEGER_ARG, sizeof(kinds));\n\
             \tif (count) {list_args}, kinds);\n\
             \txp_read_printf_args(words + {first}, count, kinds, {list});"
        ),
        _ => writeln!(out, "\txp_read_integer_args(words + {first}, count, {list});"),
    };
}

pub(crate) fn integer_args(offset: u32) -> impl Iterator<Item = String> {
    (0..MAX_INTEGER_ARGS).map(move |i| format!("xp_stack_word(cpu, {offset}, {i})"))
}

/// As in `variadic.c`.
const MAX_DIRECT_REST: usize = 32;
const INT_REGS: usize = 6;
const DOUBLE_REGS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirectRegs {
    ints: usize,
    doubles: usize,
}

impl DirectRegs {
    pub(crate) fn find(abi: &NativeAbi) -> Result<Self, String> {
        let (mut ints, mut doubles) = (usize::from(abi.layout.ret == Ret::Memory), 0);
        for (param, kind) in abi.layout.params.iter().zip(&abi.types.params) {
            match param.place {
                Place::Gp { count: 1, .. } if *kind == TypeKind::Same && !param.by_ref => {
                    ints += 1;
                }
                Place::Fp { count: 1, .. } if *kind == TypeKind::Same => doubles += 1,
                _ => return Err("the types before the optional arguments are not supported".into()),
            }
        }
        Ok(Self { ints: INT_REGS.saturating_sub(ints), doubles: DOUBLE_REGS - doubles })
    }
}

/// Passes the optional arguments in the registers and on the stack where x86_64 code looks for
/// them. All registers for integers are filled, so everything after them goes to the stack.
pub(crate) fn emit_direct_args(
    out: &mut String,
    args: Option<OptionalArgs>,
    regs: DirectRegs,
    offset: u32,
) -> Vec<String> {
    let DirectRegs { ints, doubles } = regs;
    let words = format!("(const uint64_t *)(cpu->sp + {offset})");
    let (count, format) = match args {
        Some(OptionalArgs::Printf(i)) => (format!("xp_list_args(a{i}, 0)"), format!("a{i}")),
        Some(OptionalArgs::Scanf(i)) => (format!("xp_count_scanf_args(a{i})"), "0".to_string()),
        _ => (format!("xp_count_words({words})"), "0".to_string()),
    };
    let _ = writeln!(
        out,
        "\tstruct xp_direct_args direct = {{ 0 }};\n\
         \txp_split_args(&direct, {ints}, {doubles}, {count}, {format}, {words});"
    );
    let names = |array: &str, count| -> Vec<String> {
        (0..count).map(|i| format!("direct.{array}[{i}]")).collect()
    };
    [names("ints", ints), names("doubles", doubles), names("rest", MAX_DIRECT_REST)].concat()
}

use crate::PatchError;
use crate::abi::{ArrayElement, TypeKind, TypeKinds, write_includes};
use crate::compiler::{Compiler, run};
use crate::convert::array_item;
use crate::declaration::{Declaration, param_type, return_type};
use crate::object_file::ObjectFile;
use crate::records::{Records, arm64_struct};
use core::fmt::Write as _;
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn probe_source(
    header: Option<&Path>,
    declarations: &BTreeMap<String, Declaration>,
) -> String {
    let mut out = String::new();
    write_includes(&mut out, header);
    let (mut types, mut addresses) = (String::new(), String::new());
    for (name, declaration) in declarations {
        declaration.write_type_names(&mut out, name);
        let _ = writeln!(types, "\tTYPE_INFO({}),", return_type(name));
        for i in 0..declaration.params.len() {
            let _ = writeln!(types, "\tTYPE_INFO({}),", param_type(name, i));
        }
        let _ = writeln!(addresses, "\t(void *){name},");
    }
    let _ = write!(out, "{TYPE_INFO}{types}}};\nvoid *functions[] = {{\n{addresses}}};\n");
    out
}

const TYPE_INFO: &str = "\
#define IS(type, other) __builtin_types_compatible_p(type, other)
#define LONG_DOUBLE(type) (IS(type, long double) ? 1 : IS(type, _Complex long double) ? 2 : 0)
#define POINTS_TO(type, target) (IS(type, target *) || IS(type, const target *))
#define TYPE_INFO(type) { \\
\tsizeof(type), LONG_DOUBLE(type), IS(type, xpatch_va_list), \\
\tPOINTS_TO(type, long double) ? 1 : POINTS_TO(type, _Complex long double) ? 2 : \\
\tIS(type, va_list *) ? 3 : 0 }
__attribute__((used, section(\"__DATA,__xpatch\")))
static const struct { uint64_t bytes, long_double, va_list, pointer; } types[] = {
";

pub(crate) struct TypeInfo {
    pub bytes: u64,
    long_double: Option<&'static str>,
    is_va_list: bool,
    points_to: Option<Target>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    LongDouble(&'static str),
    VaList,
}

const DOUBLE: &str = "double";
const COMPLEX_DOUBLE: &str = "_Complex double";

/// The return type comes first.
pub(crate) fn probe_types(
    compiler: &Compiler,
    probe: &Path,
    target: &str,
    declarations: &BTreeMap<String, Declaration>,
) -> Result<BTreeMap<String, Vec<TypeInfo>>, PatchError> {
    let object = compiler.tmp.join("probe.o");
    run(compiler.clang(target).arg("-c").arg(probe).arg("-o").arg(&object))?;
    let info = ObjectFile::read(&object)?.info;
    let words: Vec<u64> =
        info.as_chunks().0.iter().map(|&bytes| u64::from_le_bytes(bytes)).collect();
    let mut types =
        words.as_chunks().0.iter().map(|&[bytes, long_double, va_list, points_to]| TypeInfo {
            bytes,
            long_double: match long_double {
                0 => None,
                1 => Some(DOUBLE),
                _ => Some(COMPLEX_DOUBLE),
            },
            is_va_list: va_list != 0,
            points_to: match points_to {
                0 => None,
                1 => Some(Target::LongDouble(DOUBLE)),
                2 => Some(Target::LongDouble(COMPLEX_DOUBLE)),
                _ => Some(Target::VaList),
            },
        });
    let mut out = BTreeMap::new();
    for (name, declaration) in declarations {
        let count = declaration.params.len() + 1;
        let found: Vec<TypeInfo> = types.by_ref().take(count).collect();
        if found.len() != count {
            return Err(PatchError::new(probe, "type information is missing"));
        }
        out.insert(name.clone(), found);
    }
    Ok(out)
}

pub(crate) fn compare_types(
    declaration: &Declaration,
    arm64: &[TypeInfo],
    x86_64: &[TypeInfo],
    records: &Records,
) -> Result<TypeKinds, String> {
    let mut kinds = arm64.iter().zip(x86_64).zip(declaration.types()).enumerate().map(
        |(position, ((arm64, x86_64), ty))| {
            let points_to_struct = records.points_to_long_double(ty);
            if x86_64.points_to == Some(Target::VaList) {
                return Err("pointers to va_list are not supported".to_string());
            }
            if x86_64.points_to.is_some() || points_to_struct {
                let is_array = position > 0 && declaration.arrays.contains_key(&(position - 1));
                if !is_array {
                    return Err(format!(
                        "{ty} points to a long double; use ARRAY to give the number of elements"
                    ));
                }
                let element = match x86_64.points_to {
                    Some(Target::LongDouble(ty)) => ArrayElement::LongDouble(ty),
                    _ => ArrayElement::Struct,
                };
                return Ok(TypeKind::Array { element, is_const: points_to_const(ty) });
            }
            Ok(if let Some(ty) = x86_64.long_double {
                TypeKind::LongDouble(ty)
            } else if x86_64.is_va_list {
                TypeKind::VaList
            } else if arm64.bytes != x86_64.bytes {
                TypeKind::Struct
            } else {
                TypeKind::Same
            })
        },
    );
    let ret = kinds.next().ok_or("type information is missing")??;
    Ok(TypeKinds { ret, params: kinds.collect::<Result<_, _>>()? })
}

fn points_to_const(ty: &str) -> bool {
    ty.starts_with("const ") || ty.contains(" const *")
}

pub(crate) fn write_arm64_structs(
    function: &str,
    declaration: &Declaration,
    kinds: &TypeKinds,
    arm64: &[TypeInfo],
    records: &Records,
) -> Result<String, String> {
    let mut out = String::new();
    let kinds = std::iter::once(&kinds.ret).chain(&kinds.params);
    let types = declaration.types().zip(declaration.type_names(function));
    for (((ty, name), kind), arm64) in types.zip(kinds).zip(arm64) {
        if let TypeKind::Array { element, .. } = kind {
            let item = array_item(&name);
            let _ = writeln!(out, "typedef __typeof_unqual__(*({name})0) {item};");
            if *element == ArrayElement::Struct {
                let target = ty.trim_end().trim_end_matches('*');
                out.push_str(&records.write_arm64_struct(target, &item)?);
            }
        } else if *kind == TypeKind::Struct {
            out.push_str(&records.write_arm64_struct(ty, &name)?);
            let _ = writeln!(
                out,
                "_Static_assert(sizeof({}) == {}, \"layout on arm64\");",
                arm64_struct(&name),
                arm64.bytes
            );
        }
    }
    Ok(out)
}

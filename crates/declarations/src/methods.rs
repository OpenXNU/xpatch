use crate::collect::{Crate, Method};
use crate::types::{Record, Ty, Types};
use std::collections::{BTreeMap, BTreeSet};
use syn::{FnArg, GenericArgument, PathArguments, ReturnType, Type};

/// These parameters only exist in Rust.
const MARKER: &str = "MainThreadMarker";
const ERROR_SUFFIX: &str = "_";
const INTEGER_REGISTERS: usize = 6;
const DOUBLE_REGISTERS: usize = 8;

/// Methods whose arguments or results x86_64 passes in another way than arm64.
pub fn write(types: &Types<'_>, crates: &[Crate]) -> String {
    let mut found: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
    for (i, found_crate) in crates.iter().enumerate() {
        for method in &found_crate.methods {
            if let Some((selector, types, needs_types)) = describe(types, i, method) {
                found.entry(selector).or_default().insert(types, needs_types);
            }
        }
    }
    found.values_mut().for_each(merge_equal);
    found.retain(|_, variants| variants.values().any(|&needed| needed));
    let lines = found.iter().flat_map(|(selector, variants)| {
        variants.keys().map(move |types| format!("{selector} {types}\n"))
    });
    lines.collect()
}

fn describe(types: &Types<'_>, from: usize, method: &Method) -> Option<(String, String, bool)> {
    let (selector, all) = read(types, from, method)?;
    let args: String = all[1..].iter().map(|ty| encode(types, ty)).collect::<Option<_>>()?;
    let text = format!("{}@:{args}", encode(types, &all[0])?);
    Some((selector, text, needs_types(types, &all)))
}

/// Leaves out types that need the same code. The sign of a large integer does not matter, and neither
/// does an unused result.
fn merge_equal(variants: &mut BTreeMap<String, bool>) {
    let key = |types: &str| types.replace('Q', "q").replace('I', "i");
    let args = |types: &str| key(types).split_once('@').map(|(_, args)| args.to_owned());
    let is_simple = |types: &str| types.find('@').is_some_and(|len| len == 1);
    let all: Vec<String> = variants.keys().cloned().collect();
    let mut seen = BTreeSet::new();
    for types in &all {
        let has_result = |other: &String| {
            !other.starts_with('v') && is_simple(other) && args(other) == args(types)
        };
        if !seen.insert(key(types)) || (types.starts_with("v@") && all.iter().any(has_result)) {
            variants.remove(types);
        }
    }
}

fn read(types: &Types<'_>, from: usize, method: &Method) -> Option<(String, Vec<Ty>)> {
    let returns_error = method.selector.ends_with(ERROR_SUFFIX);
    let selector = method.selector.trim_end_matches(ERROR_SUFFIX).to_owned();
    let ret = match &method.signature.output {
        ReturnType::Default => Ty::Scalar("void", 'v'),
        ReturnType::Type(_, ty) if returns_error => match success(ty) {
            Some(Type::Tuple(_)) => Ty::Scalar("_Bool", 'B'),
            Some(ty) => types.resolve(from, ty)?,
            None => return None,
        },
        ReturnType::Type(_, ty) => types.resolve(from, ty)?,
    };
    let mut all = vec![ret];
    for param in &method.signature.inputs {
        let FnArg::Typed(param) = param else { continue };
        let is_name = |name: &str| matches!(&*param.pat, syn::Pat::Ident(pat) if pat.ident == name);
        let is_marker = matches!(&*param.ty, Type::Path(path) if path.path.segments.last().is_some_and(|s| s.ident == MARKER));
        if !is_name("this") && !is_marker {
            all.push(types.resolve(from, &param.ty)?);
        }
    }
    if returns_error {
        all.push(Ty::Pointer);
    }
    let count = selector.matches(':').count();
    if count + 1 != all.len() { None } else { Some((selector, all)) }
}

fn success(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let PathArguments::AngleBracketed(args) = &path.path.segments.last()?.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    }
}

fn encode(types: &Types<'_>, ty: &Ty) -> Option<String> {
    Some(match ty {
        Ty::Scalar(_, code) => code.to_string(),
        Ty::Pointer | Ty::Function(_) => "^v".to_owned(),
        Ty::Array(ty, count) => format!("[{count}{}]", encode(types, ty)?),
        Ty::Record(owner, name) => {
            let Record { fields, is_union, .. } = types.fields(*owner, name)?;
            let fields: String =
                fields.iter().map(|(_, ty)| encode(types, ty)).collect::<Option<_>>()?;
            if is_union { format!("({name}={fields})") } else { format!("{{{name}={fields}}}") }
        }
    })
}

/// The integers and doubles that the struct is made of, or `None` if it is not a pair of one kind.
fn simple_parts(types: &Types<'_>, ty: &Ty) -> Option<(usize, usize)> {
    match ty {
        Ty::Scalar(_, 'f') => None,
        Ty::Scalar(_, 'd') => Some((0, 1)),
        Ty::Scalar(_, 'q' | 'Q') | Ty::Pointer | Ty::Function(_) => Some((1, 0)),
        Ty::Scalar(..) => None,
        Ty::Array(ty, count) => {
            let (integers, doubles) = simple_parts(types, ty)?;
            let count = usize::try_from(*count).ok()?;
            Some((integers * count, doubles * count))
        }
        Ty::Record(owner, name) => {
            let Record { fields, is_union, .. } = types.fields(*owner, name)?;
            let mut sum = (0, 0);
            for (_, ty) in fields.iter().filter(|_| !is_union) {
                let (integers, doubles) = simple_parts(types, ty)?;
                sum = (sum.0 + integers, sum.1 + doubles);
            }
            (!is_union && matches!(sum, (1..=2, 0) | (0, 1..=2))).then_some(sum)
        }
    }
}

fn needs_types(types: &Types<'_>, all: &[Ty]) -> bool {
    let is_record = |ty: &&Ty| matches!(ty, Ty::Record(..));
    if !all.iter().any(|ty| is_record(&ty)) {
        return false;
    }
    let mut sum = (2, 0);
    for (i, ty) in all.iter().enumerate() {
        let parts = match ty {
            Ty::Record(..) => match simple_parts(types, ty) {
                Some(parts) => parts,
                None => return true,
            },
            Ty::Scalar(_, 'f' | 'd') => (0, 1),
            _ => (1, 0),
        };
        if i > 0 {
            sum = (sum.0 + parts.0, sum.1 + parts.1);
        }
    }
    all[1..].iter().any(|ty| is_record(&ty))
        && (sum.0 > INTEGER_REGISTERS || sum.1 > DOUBLE_REGISTERS)
}

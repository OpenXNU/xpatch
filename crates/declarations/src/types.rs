use crate::collect::{Crate, Definition};
use std::collections::{BTreeMap, BTreeSet};
use syn::{Expr, FnArg, GenericArgument, Lit, PathArguments, ReturnType, Signature, Type};

const MAX_DEPTH: usize = 32;
/// A type and its code in the types of Objective-C methods.
const SCALARS: [(&[&str], &str, char); 14] = [
    (&["bool", "Bool"], "_Bool", 'B'),
    (&["i8", "c_schar", "c_char"], "signed char", 'c'),
    (&["u8", "c_uchar", "sa_family_t"], "unsigned char", 'C'),
    (&["i16", "c_short"], "short", 's'),
    (&["u16", "c_ushort", "mode_t"], "unsigned short", 'S'),
    (
        &[
            "i32",
            "c_int",
            "kern_return_t",
            "pid_t",
            "boolean_t",
            "dev_t",
            "cpu_type_t",
            "mach_error_t",
        ],
        "int",
        'i',
    ),
    (
        &[
            "u32",
            "c_uint",
            "mach_port_t",
            "uid_t",
            "gid_t",
            "id_t",
            "socklen_t",
            "natural_t",
            "task_t",
        ],
        "unsigned",
        'I',
    ),
    (&["isize", "NSInteger", "c_long"], "long", 'q'),
    (&["usize", "NSUInteger", "c_ulong", "vm_address_t"], "unsigned long", 'Q'),
    (&["i64", "c_longlong", "off_t"], "long long", 'q'),
    (&["u64", "c_ulonglong", "mach_vm_address_t", "mach_vm_size_t"], "unsigned long long", 'Q'),
    (&["f32", "c_float"], "float", 'f'),
    (&["f64", "c_double", "CGFloat"], "double", 'd'),
    (&["c_void"], "void", 'v'),
];
/// These only contain a pointer.
const POINTERS: [&str; 6] =
    ["NonNull", "Retained", "CFRetained", "DispatchRetained", "Allocated", "Sel"];
const WRAPPERS: [&str; 4] = ["Option", "UnsafeCell", "Cell", "MaybeUninit"];

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Scalar(&'static str, char),
    Pointer,
    Function(String),
    Record(usize, String),
    Array(Box<Ty>, u64),
}

pub struct Record {
    pub fields: Vec<(String, Ty)>,
    pub is_union: bool,
    packing: Option<u64>,
}

pub struct Line {
    pub text: String,
    pub records: Vec<(usize, String)>,
}

pub struct Types<'a> {
    crates: &'a [Crate],
    owners: BTreeMap<&'a str, usize>,
}

impl<'a> Types<'a> {
    pub fn new(crates: &'a [Crate]) -> Self {
        let mut owners = BTreeMap::new();
        for (i, found) in crates.iter().enumerate() {
            for name in found.definitions.keys() {
                owners.entry(name.as_str()).or_insert(i);
            }
        }
        Self { crates, owners }
    }

    pub fn resolve(&self, from: usize, ty: &Type) -> Option<Ty> {
        let mut records = Vec::new();
        self.find(from, ty, &mut records, 0)
    }

    /// The fields of a struct or union.
    pub fn fields(&self, owner: usize, name: &str) -> Option<Record> {
        let Some(Definition::Record { fields, is_union, packing }) =
            self.crates[owner].definitions.get(name)
        else {
            return None;
        };
        let fields =
            fields.iter().map(|(field, ty)| Some((field.clone(), self.resolve(owner, ty)?)));
        Some(Record {
            fields: fields.collect::<Option<_>>()?,
            is_union: *is_union,
            packing: *packing,
        })
    }

    fn find(
        &self,
        from: usize,
        ty: &Type,
        records: &mut Vec<(usize, String)>,
        depth: usize,
    ) -> Option<Ty> {
        if depth > MAX_DEPTH {
            return None;
        }
        match ty {
            Type::Reference(_) | Type::Ptr(_) => Some(Ty::Pointer),
            Type::Paren(ty) => self.find(from, &ty.elem, records, depth),
            Type::Group(ty) => self.find(from, &ty.elem, records, depth),
            Type::Tuple(ty) if ty.elems.is_empty() => Some(Ty::Scalar("void", 'v')),
            Type::Never(_) => Some(Ty::Scalar("_Noreturn void", 'v')),
            Type::BareFn(function) => {
                if function.variadic.is_some() {
                    return Some(Ty::Pointer);
                }
                let ret = match &function.output {
                    ReturnType::Default => "void".to_owned(),
                    ReturnType::Type(_, ty) => self.c_name(from, ty, records, depth)?,
                };
                let params = function
                    .inputs
                    .iter()
                    .map(|param| self.c_name(from, &param.ty, records, depth));
                let params = params.collect::<Option<Vec<_>>>()?.join(", ");
                let params = if params.is_empty() { "void" } else { &params };
                Some(Ty::Function(format!("{ret} (*)({params})")))
            }
            Type::Array(array) => {
                let count = length(&array.len)?;
                Some(Ty::Array(Box::new(self.find(from, &array.elem, records, depth + 1)?), count))
            }
            Type::Path(path) => self.find_name(from, path, records, depth),
            _ => None,
        }
    }

    fn find_name(
        &self,
        from: usize,
        path: &syn::TypePath,
        records: &mut Vec<(usize, String)>,
        depth: usize,
    ) -> Option<Ty> {
        let last = path.path.segments.last()?;
        let name = last.ident.to_string();
        if POINTERS.contains(&name.as_str()) {
            return Some(Ty::Pointer);
        }
        if WRAPPERS.contains(&name.as_str())
            && let PathArguments::AngleBracketed(args) = &last.arguments
            && let Some(GenericArgument::Type(inner)) = args.args.first()
        {
            return self.find(from, inner, records, depth + 1);
        }
        if let Some((_, c, code)) =
            SCALARS.iter().find(|(names, ..)| names.contains(&name.as_str()))
        {
            return Some(Ty::Scalar(c, *code));
        }
        let owner = if self.crates[from].definitions.contains_key(&name) {
            Some(&from)
        } else {
            self.owners.get(name.as_str())
        };
        let &owner = owner?;
        match &self.crates[owner].definitions[&name] {
            Definition::Alias(ty) => self.find(owner, ty, records, depth + 1),
            Definition::Record { fields, .. } => {
                for (_, ty) in fields {
                    self.find(owner, ty, records, depth + 1)?;
                }
                records.push((owner, name.clone()));
                Some(Ty::Record(owner, name))
            }
        }
    }

    fn c_name(
        &self,
        from: usize,
        ty: &Type,
        records: &mut Vec<(usize, String)>,
        depth: usize,
    ) -> Option<String> {
        Some(match self.find(from, ty, records, depth + 1)? {
            Ty::Scalar(name, _) => name.to_owned(),
            Ty::Pointer | Ty::Function(_) => "void *".to_owned(),
            Ty::Record(_, name) => format!("xp_{name}"),
            Ty::Array(..) => return None,
        })
    }

    pub fn declaration(&self, from: usize, name: &str, signature: &Signature) -> Option<Line> {
        let mut records = Vec::new();
        let ret = match &signature.output {
            ReturnType::Default => "void".to_owned(),
            ReturnType::Type(_, ty) => self.c_name(from, ty, &mut records, 0)?,
        };
        let mut params = Vec::new();
        for param in &signature.inputs {
            let FnArg::Typed(param) = param else { return None };
            params.push(match self.find(from, &param.ty, &mut records, 0)? {
                Ty::Function(text) => text,
                _ => self.c_name(from, &param.ty, &mut records, 0)?,
            });
        }
        let params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        let space = if ret.ends_with('*') { "" } else { " " };
        Some(Line { text: format!("{ret}{space}{name}({params});"), records })
    }
}

fn length(len: &Expr) -> Option<u64> {
    match len {
        Expr::Lit(value) => match &value.lit {
            Lit::Int(value) => value.base10_parse().ok(),
            _ => None,
        },
        Expr::Cast(cast) => length(&cast.expr),
        Expr::Paren(inner) => length(&inner.expr),
        _ => None,
    }
}

/// The definitions of structs, in an order that C accepts.
#[derive(Default)]
pub struct Records {
    pub definitions: String,
    done: BTreeSet<String>,
}

impl Records {
    pub fn add_all(&mut self, types: &Types<'_>, records: &[(usize, String)]) -> Option<()> {
        records.iter().try_for_each(|(owner, name)| self.add(types, *owner, name))
    }

    fn add(&mut self, types: &Types<'_>, owner: usize, name: &str) -> Option<()> {
        if !self.done.insert(name.to_owned()) {
            return Some(());
        }
        let Record { fields, is_union, packing } = types.fields(owner, name)?;
        let mut text = String::new();
        for (field, ty) in fields {
            let (mut ty, mut suffix) = (ty, String::new());
            while let Ty::Array(inner, count) = ty {
                suffix += &format!("[{count}]");
                ty = *inner;
            }
            let ty = match ty {
                Ty::Scalar(name, _) => name.to_owned(),
                Ty::Record(owner, name) => {
                    self.add(types, owner, &name)?;
                    format!("xp_{name}")
                }
                _ => "void *".to_owned(),
            };
            text += &format!(" {ty} {field}{suffix};");
        }
        let kind = if is_union { "union" } else { "struct" };
        let packing = packing.map(|size| format!(" __attribute__((packed, aligned({size})))"));
        let packing = packing.unwrap_or_default();
        self.definitions += &format!("typedef {kind}{packing} {{{text} }} xp_{name};\n");
        Some(())
    }
}

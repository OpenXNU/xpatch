use crate::PatchError;
use crate::ast::{AstNode, read_ast};
use crate::compiler::{Compiler, write};
use crate::type_encoding::{Structs, works_without_types};
use core::fmt::Write as _;
use macho::{Method, Send};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MESSAGE_ANNOTATION: &str = "\"xpatch message ";
pub(crate) const FORMAT_METHODS_C: &str = include_str!("format_methods.c");
pub(crate) const TRANSLATED_SENDS_C: &str = include_str!("translated_sends.c");
const FUNCTION_PREFIX: &str = "xpatch_method_";
pub(crate) const STRUCT_SEND: &str = "objc_msgSend_stret";
const LONG_DOUBLE: &str = "x86_fp80";
const SUPER_SUFFIX: &str = "$super";

#[derive(Debug, Default)]
pub struct Messages {
    pub header: Option<PathBuf>,
    pub selectors: BTreeMap<String, String>,
    pub methods: BTreeMap<u64, String>,
    /// Selectors with different types in several classes. The class of the object decides.
    pub variants: BTreeMap<String, Vec<Variant>>,
    /// Selectors with different types that work without a declaration.
    pub simple: BTreeSet<String>,
}

/// One of the types that methods with the same selector have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// In the encoding of the Objective-C runtime.
    pub types: String,
    pub function: String,
}

impl Messages {
    /// Finds the types of the methods in the library, and of those from `others` that it uses.
    pub fn find(
        compiler: &Compiler,
        header: Option<&Path>,
        own: &[Method],
        others: &[Method],
        used: &BTreeSet<&String>,
    ) -> Result<Self, PatchError> {
        let declared = header.map(|header| read_declared(compiler, header)).transpose()?;
        let declared = declared.unwrap_or_default();
        let mut structs = Structs::default();
        let mut functions: BTreeMap<Vec<String>, String> = BTreeMap::new();
        let mut selectors: BTreeMap<&String, Candidates> = BTreeMap::new();
        let mut out = Self::default();
        for (i, method) in own.iter().chain(others).enumerate() {
            let is_own = i < own.len();
            let mut is_simple = false;
            let function = if let Some(function) = declared.get(&method.selector) {
                function.clone()
            } else if let Some(types) = structs.method_types(&method.types) {
                is_simple = works_without_types(&types);
                let next = format!("{FUNCTION_PREFIX}{}", functions.len());
                functions.entry(types).or_insert(next).clone()
            } else {
                continue;
            };
            if let Some(addr) = method.function.filter(|_| is_own) {
                out.methods.insert(addr, function.clone());
            }
            let candidates = selectors.entry(&method.selector).or_default();
            candidates.needs_types |= !is_simple;
            candidates.all.entry(function).or_insert_with(|| method.types.clone());
        }
        selectors.retain(|selector, _| used.contains(selector));
        out.choose(selectors);
        out.selectors.extend(declared);
        out.selectors.retain(|selector, _| used.contains(selector));

        let mut text = String::from("#pragma once\n");
        if let Some(header) = header {
            let _ = writeln!(text, "#include \"{}\"", header.display());
        }
        text.push_str(&structs.definitions);
        for (types, name) in &functions {
            let params = if types.len() > 1 { types[1..].join(", ") } else { "void".to_string() };
            let _ = writeln!(text, "{} {name}({params});", types[0]);
        }
        for function in out.functions() {
            let _ = writeln!(text, "extern __typeof__({function}) {function}{SUPER_SUFFIX};");
        }
        let path = compiler.tmp.join("messages.h");
        write(&path, &text)?;
        out.header = Some(path);
        Ok(out)
    }

    /// Tells if the types of a method only come from the library.
    #[must_use]
    pub fn is_undeclared(&self, method: u64) -> bool {
        self.methods.get(&method).is_some_and(|name| name.starts_with(FUNCTION_PREFIX))
    }

    #[must_use]
    pub fn has_types(&self, selector: &String) -> bool {
        self.selectors.contains_key(selector) || self.variants.contains_key(selector)
    }

    /// The functions with the types for calls of methods.
    #[must_use]
    pub fn functions(&self) -> BTreeSet<&String> {
        let variants = self.variants.values().flatten().map(|variant| &variant.function);
        self.selectors.values().chain(variants).collect()
    }

    fn choose(&mut self, selectors: BTreeMap<&String, Candidates>) {
        for (selector, Candidates { all, needs_types }) in selectors {
            let is_unique = all.len() == 1;
            if is_unique {
                self.selectors.extend(all.into_keys().map(|function| (selector.clone(), function)));
            } else if needs_types {
                let variants = all.into_iter().map(|(function, types)| Variant { types, function });
                self.variants.insert(selector.clone(), variants.collect());
            }
            if !is_unique {
                self.simple.insert(selector.clone());
            }
        }
    }
}

/// The functions with the types of the methods that have the same selector.
#[derive(Default)]
struct Candidates {
    all: BTreeMap<String, String>,
    needs_types: bool,
}

#[must_use]
pub fn send_name(send: Send, function: &str) -> String {
    match send {
        Send::ToObject => function.to_string(),
        Send::ToSuper => format!("{function}{SUPER_SUFFIX}"),
    }
}

/// x86_64 has functions of their own for results in memory and in the x87 registers.
pub(crate) fn send_symbol(ir: &str, send: Send, function: &str) -> &'static str {
    let marker = format!(" @{function}(");
    let (ret, params) = ir.lines().find_map(|line| line.split_once(&marker)).unwrap_or_default();
    match (send, params.contains(" sret(")) {
        (Send::ToObject, false) if ret.trim_end().ends_with(LONG_DOUBLE) => "objc_msgSend_fpret",
        (Send::ToObject, true) => STRUCT_SEND,
        (Send::ToSuper, true) => "objc_msgSendSuper2_stret",
        (send, false) => send.symbol(),
    }
}

fn read_declared(
    compiler: &Compiler,
    header: &Path,
) -> Result<BTreeMap<String, String>, PatchError> {
    let nodes = read_ast(compiler, header)?;
    let functions = nodes.iter().filter(|node| node.kind == "FunctionDecl");
    Ok(functions
        .filter_map(|node| Some((declared_selector(node)?.to_string(), node.name.clone())))
        .collect())
}

pub(crate) fn declared_selector(node: &AstNode) -> Option<&str> {
    let found = node.attributes.iter().find_map(|text| text.split_once(MESSAGE_ANNOTATION))?.1;
    Some(found.trim_end_matches('"'))
}

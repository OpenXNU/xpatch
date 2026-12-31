use crate::ast::AstNode;
use core::fmt::Write as _;
use std::collections::BTreeMap;

pub(crate) const VA_LIST_POINTER: &str = "xpatch_va_list";

const RETURNS_THIS_ANNOTATION: &str = "\"xpatch returns this\"";
const ARRAY_ANNOTATION: &str = "\"xpatch array ";

#[derive(Debug, Clone, Default)]
pub struct Declaration {
    pub ty: String,
    pub params: Vec<String>,
    pub variadic: bool,
    pub noreturn: bool,
    pub from_header: bool,
    pub(crate) attributes: Vec<String>,
    pub(crate) param_names: Vec<String>,
    pub(crate) arrays: BTreeMap<usize, String>,
}

pub(crate) fn read_declarations(
    nodes: &[AstNode],
    from_header: bool,
) -> impl Iterator<Item = (String, Declaration)> {
    nodes.iter().filter(|node| node.kind == "FunctionDecl").map(move |node| {
        let noreturn = node.ty.qual_type.contains("noreturn")
            || node.inner.iter().any(|child| child.kind.ends_with("NoReturnAttr"));
        let params: Vec<_> =
            node.inner.iter().filter(|child| child.kind == "ParmVarDecl").collect();
        let declaration = Declaration {
            ty: spell(&node.ty.qual_type),
            params: params.iter().map(|param| spell(&param.ty.qual_type)).collect(),
            variadic: node.variadic,
            noreturn,
            from_header,
            attributes: node.attributes.clone(),
            param_names: params.iter().map(|param| param.name.clone()).collect(),
            arrays: params
                .iter()
                .enumerate()
                .filter_map(|(i, param)| Some((i, read_array(&param.attributes)?)))
                .collect(),
        };
        (node.name.clone(), declaration)
    })
}

/// clang prints a `va_list` parameter with the name of a struct that C code cannot refer to.
pub(crate) fn spell(ty: &str) -> String {
    ty.replace("struct __va_list_tag *", VA_LIST_POINTER)
}

fn read_array(attributes: &[String]) -> Option<String> {
    let count = attributes.iter().find_map(|text| text.split_once(ARRAY_ANNOTATION))?.1;
    Some(count.trim_end_matches('"').to_string())
}

impl Declaration {
    pub(crate) fn types(&self) -> impl Iterator<Item = &str> {
        let ret = self.ty.split_once(" (").map_or(self.ty.as_str(), |(ret, _)| ret);
        std::iter::once(ret).chain(self.params.iter().map(String::as_str))
    }

    pub(crate) fn returns_this(&self) -> bool {
        self.attributes.iter().any(|text| text.ends_with(RETURNS_THIS_ANNOTATION))
    }

    pub(crate) fn array_counts(&self) -> Result<BTreeMap<usize, String>, String> {
        let count = |text: &String| {
            if text.bytes().all(|b| b.is_ascii_digit()) {
                return Ok(text.clone());
            }
            let param = self.param_names.iter().position(|name| name == text);
            param.map(|i| format!("a{i}")).ok_or_else(|| format!("no parameter is called {text}"))
        };
        self.arrays.iter().map(|(&i, text)| Ok((i, count(text)?))).collect()
    }

    pub(crate) fn type_names(&self, function: &str) -> Vec<String> {
        let params = (0..self.params.len()).map(|i| param_type(function, i));
        std::iter::once(return_type(function)).chain(params).collect()
    }

    pub(crate) fn write_type_names(&self, out: &mut String, function: &str) {
        if !self.from_header {
            let _ = writeln!(out, "extern __typeof__({}) {function};", self.ty);
        }
        let mut args = Vec::new();
        for (i, ty) in self.params.iter().enumerate() {
            let name = param_type(function, i);
            let _ = writeln!(out, "typedef __typeof_unqual__({ty}) {name};");
            args.push(format!("*({name} *)0"));
        }
        let ret = return_type(function);
        let _ = writeln!(out, "typedef __typeof__({function}({})) {ret};", args.join(", "));
    }
}

pub(crate) fn param_type(function: &str, index: usize) -> String {
    format!("__xp_p_{function}_{index}")
}

pub(crate) fn return_type(function: &str) -> String {
    format!("__xp_r_{function}")
}

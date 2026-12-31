use crate::PatchError;
use crate::compiler::{Compiler, X86_64_TARGET, run};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AstNode {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub tag_used: String,
    #[serde(rename = "type")]
    pub ty: AstType,
    pub decl: AstDecl,
    pub variadic: bool,
    pub is_bitfield: bool,
    pub inner: Vec<Self>,
    /// Lines about attributes from the text output of clang, which has their arguments.
    #[serde(skip)]
    pub attributes: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AstType {
    pub qual_type: String,
    pub desugared_qual_type: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct AstDecl {
    pub id: String,
    pub kind: String,
}

pub(crate) fn read_ast(compiler: &Compiler, source: &Path) -> Result<Vec<AstNode>, PatchError> {
    let dump = |option| {
        let mut cmd = compiler.clang(X86_64_TARGET);
        cmd.args(["-fsyntax-only", "-Xclang", option, "-x", "c"]).arg(source);
        run(&mut cmd).map_err(|e| PatchError::new(source, e.reason))
    };
    let mut unit: AstNode = serde_json::from_slice(&dump("-ast-dump=json")?)
        .map_err(|e| PatchError::new(source, e.to_string()))?;
    if unit.inner.iter().any(has_attributes) {
        let text = dump("-ast-dump")?;
        let attributes = read_attributes(&String::from_utf8_lossy(&text));
        for node in unit.inner.iter_mut().filter(|node| node.kind == "FunctionDecl") {
            let params = node.inner.iter_mut().filter(|child| child.kind == "ParmVarDecl");
            for (i, param) in params.enumerate() {
                param.attributes = find_attributes(&attributes, &node.name, i + 1);
            }
            node.attributes = find_attributes(&attributes, &node.name, 0);
        }
    }
    Ok(unit.inner)
}

const INDENT: usize = 2;
const FUNCTION_DEPTH: usize = 1;
const ATTRIBUTES_WITH_ARGS: [&str; 3] = ["FormatAttr", "SentinelAttr", "AnnotateAttr"];

fn has_attributes(node: &AstNode) -> bool {
    let is_one = |node: &AstNode| ATTRIBUTES_WITH_ARGS.contains(&node.kind.as_str());
    node.inner.iter().any(|child| is_one(child) || child.inner.iter().any(is_one))
}

type Attributes = BTreeMap<(String, usize), Vec<String>>;

fn find_attributes(attributes: &Attributes, function: &str, param: usize) -> Vec<String> {
    attributes.get(&(function.to_string(), param)).cloned().unwrap_or_default()
}

fn read_attributes(text: &str) -> Attributes {
    let mut out = Attributes::new();
    let mut function = String::new();
    let mut params = 0;
    for line in text.lines() {
        let node = line.trim_start_matches([' ', '|', '`', '-']);
        let depth = (line.len() - node.len()) / INDENT;
        if depth == FUNCTION_DEPTH {
            params = 0;
            let before_type = node.split(" '").next().unwrap_or_default();
            function = before_type.rsplit(' ').next().unwrap_or_default().to_string();
        } else if depth == FUNCTION_DEPTH + 1 && node.starts_with("ParmVarDecl ") {
            params += 1;
        } else if ATTRIBUTES_WITH_ARGS.iter().any(|name| node.starts_with(name)) {
            let param = if depth > FUNCTION_DEPTH + 1 { params } else { 0 };
            out.entry((function.clone(), param)).or_default().push(node.to_string());
        }
    }
    out
}

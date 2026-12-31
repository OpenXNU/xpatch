use crate::ast::{AstNode, read_ast};
use crate::compiler::{Compiler, write};
use crate::declaration::{Declaration, param_type, return_type, spell};
use crate::{PatchError, abi};
use std::collections::BTreeMap;
use std::path::Path;

const SUGAR: [&str; 9] = [
    "TypeOfType",
    "TypeOfExprType",
    "ElaboratedType",
    "TypedefType",
    "QualType",
    "ParenType",
    "AttributedType",
    "AdjustedType",
    "DecayedType",
];

#[derive(Default)]
pub(crate) struct FunctionTypes {
    /// Types that another one uses come first.
    pub declarations: Vec<Declaration>,
    /// Type by the name of the function and the position of the pointer, where 0 is the result.
    pub uses: BTreeMap<(String, usize), usize>,
    by_spelling: BTreeMap<String, usize>,
}

pub(crate) const TYPE_PREFIX: &str = "xpatch_type_";

pub(crate) fn type_name(index: usize) -> String {
    format!("{TYPE_PREFIX}{index}")
}

impl FunctionTypes {
    pub fn find(
        compiler: &Compiler,
        header: Option<&Path>,
        declarations: &BTreeMap<String, Declaration>,
    ) -> Result<Self, PatchError> {
        let mut source = String::new();
        abi::write_includes(&mut source, header);
        for (name, declaration) in declarations {
            declaration.write_type_names(&mut source, name);
        }
        let path = compiler.tmp.join("types.c");
        write(&path, &source)?;
        let nodes = read_ast(compiler, &path)?;
        let typedefs: BTreeMap<&str, &AstNode> = nodes
            .iter()
            .filter(|node| node.kind == "TypedefDecl")
            .map(|node| (node.name.as_str(), node))
            .collect();

        let mut out = Self::default();
        for (name, declaration) in declarations {
            let names = (0..declaration.params.len()).map(|i| param_type(name, i));
            for (position, ty) in std::iter::once(return_type(name)).chain(names).enumerate() {
                let function = typedefs.get(ty.as_str()).and_then(|node| node.inner.first());
                if let Some(function) = function.and_then(pointed_function) {
                    let index = out.add(function);
                    out.uses.insert((name.clone(), position), index);
                }
            }
        }
        Ok(out)
    }

    fn add(&mut self, function: &AstNode) -> usize {
        let ty = spell(&function.ty.qual_type);
        if let Some(&index) = self.by_spelling.get(&ty) {
            return index;
        }
        let nested: Vec<(usize, usize)> = function
            .inner
            .iter()
            .enumerate()
            .filter_map(|(position, ty)| Some((position, self.add(pointed_function(ty)?))))
            .collect();
        let index = self.declarations.len();
        for (position, inner) in nested {
            self.uses.insert((type_name(index), position), inner);
        }
        let params = function.inner.iter().skip(1).map(|param| spell(&param.ty.qual_type));
        self.declarations.push(Declaration {
            params: params.collect(),
            variadic: function.variadic,
            noreturn: ty.contains("noreturn"),
            ty: ty.clone(),
            ..Declaration::default()
        });
        self.by_spelling.insert(ty, index);
        index
    }
}

fn pointed_function(ty: &AstNode) -> Option<&AstNode> {
    let pointer = without_sugar(ty)?;
    let target = without_sugar(pointer.inner.first()?)?;
    (pointer.kind == "PointerType" && target.kind == "FunctionProtoType").then_some(target)
}

fn without_sugar(mut node: &AstNode) -> Option<&AstNode> {
    while SUGAR.contains(&node.kind.as_str()) {
        node = node.inner.iter().find(|child| child.kind.ends_with("Type"))?;
    }
    Some(node)
}

//! Splits a module into parts that can be compiled at the same time. The first one contains all
//! data, because LLVM can only write the distance between two symbols that it defines. Functions that
//! data has relative pointers to get a weak placeholder there, which the linker replaces.
use crate::stored::{Stored, StoredFunctions};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// Internal functions with this prefix are small, so each part gets its own copy.
const HELPER_PREFIX: &str = "__xpatch_";
const RELATIVE: &str = "i32 trunc (";
const ALIAS: &str = " = alias ";

#[derive(Default)]
struct Module<'a> {
    /// Lines that every part needs.
    header: Vec<&'a str>,
    functions: Vec<(&'a str, &'a str)>,
    globals: Vec<(&'a str, &'a str)>,
    declarations: BTreeMap<&'a str, &'a str>,
}

struct Function<'a> {
    name: &'a str,
    signature: &'a str,
    body: Body<'a>,
}

enum Body<'a> {
    Text(&'a str),
    Stored(&'a Stored),
}

impl Function<'_> {
    fn size(&self) -> usize {
        match &self.body {
            Body::Text(text) => text.len(),
            Body::Stored(stored) => stored.bytes(),
        }
    }
}

pub struct Parts<'a> {
    header: Vec<&'a str>,
    symbols: Symbols<'a>,
    aliases: Aliases<'a>,
    data: Vec<(&'a str, &'a str)>,
    placeholders: Vec<(&'a str, String)>,
    functions: Vec<Function<'a>>,
    stored: &'a StoredFunctions,
    /// The functions of each part after the first one.
    ranges: Vec<Range<usize>>,
}

impl<'a> Parts<'a> {
    /// Splits the module in `ir` and the stored functions.
    pub fn new(ir: &'a str, stored: &'a StoredFunctions, parts: usize) -> Self {
        let module = Module::parse(ir);
        let (copied, own): (Vec<_>, Vec<_>) =
            module.functions.iter().copied().partition(|(name, text)| is_helper(name, text));
        let in_module = own.into_iter().map(|(name, text)| Function {
            name,
            signature: text.lines().next().unwrap_or_default(),
            body: Body::Text(text),
        });
        let outside = stored.functions.iter().filter_map(|function| {
            let signature = &function.signature;
            let name = references(signature).next()?;
            Some(Function { name, signature, body: Body::Stored(function) })
        });
        let functions: Vec<_> = outside.chain(in_module).collect();
        let signatures = functions.iter().map(|f| (f.name, f.signature)).collect();
        let (aliases, data) = module.aliases_and_data(&signatures);
        let is_elsewhere = |name: &&str| signatures.contains_key(name) || aliases.is_alias(name);
        let placeholders: BTreeSet<_> = module.relative_pointers().filter(is_elsewhere).collect();
        Self {
            placeholders: placeholders.into_iter().map(|name| (name, placeholder(name))).collect(),
            ranges: ranges(&functions, parts),
            header: module.header,
            symbols: Symbols {
                declarations: module.declarations,
                globals: module.globals.into_iter().collect(),
                functions: signatures,
                helpers: copied.into_iter().collect(),
            },
            aliases,
            data,
            functions,
            stored,
        }
    }

    pub fn count(&self) -> usize {
        1 + self.ranges.len()
    }

    pub fn text(&self, part: usize) -> Result<String> {
        let Some(range) = part.checked_sub(1).map(|index| self.ranges[index].clone()) else {
            return Ok(self.symbols.part(&self.header, &self.data, &self.placeholders));
        };
        let mut reader = self.stored.reader();
        let functions = self.functions[range].iter().map(|function| {
            let text = match function.body {
                Body::Text(text) => text.to_string(),
                Body::Stored(stored) => reader.read(stored)?.to_string(),
            };
            Ok((function.name, text))
        });
        let functions = functions.collect::<Result<Vec<_>>>()?;
        let aliases = self.aliases.of(functions.iter().map(|(name, _)| *name));
        Ok(self.symbols.part(&self.header, &aliases, &functions))
    }
}

/// Divides the functions into parts of about the same size.
fn ranges(functions: &[Function<'_>], parts: usize) -> Vec<Range<usize>> {
    let bytes_per_part = functions.iter().map(Function::size).sum::<usize>() / parts + 1;
    let (mut out, mut start, mut size) = (Vec::new(), 0, 0);
    for (i, function) in functions.iter().enumerate() {
        size += function.size();
        if size >= bytes_per_part {
            out.push(start..i + 1);
            (start, size) = (i + 1, 0);
        }
    }
    if start < functions.len() {
        out.push(start..functions.len());
    }
    out
}

fn is_helper(name: &str, text: &str) -> bool {
    name.starts_with(HELPER_PREFIX) && text.starts_with("define internal ")
}

impl<'a> Module<'a> {
    fn parse(ir: &'a str) -> Self {
        let mut module = Self::default();
        let mut rest = ir;
        while !rest.is_empty() {
            let (item, after) = rest.split_at(item_length(rest));
            rest = after;
            let item = item.trim_end();
            let Some(name) = references(item).next() else {
                module.header.push(item);
                continue;
            };
            if item.starts_with("define ") {
                module.functions.push((name, item));
            } else if item.starts_with("declare ")
                || item.contains(" = external ")
                || item.contains(" = extern_weak ")
            {
                module.declarations.insert(name, item);
            } else {
                module.globals.push((name, item));
            }
        }
        module
    }

    fn relative_pointers(&self) -> impl Iterator<Item = &'a str> {
        self.globals.iter().flat_map(|(_, text)| {
            text.split(RELATIVE).skip(1).filter_map(|value| references(value).next())
        })
    }

    /// An alias of a function only works in the object that contains the function.
    fn aliases_and_data(
        &self,
        functions: &BTreeMap<&str, &str>,
    ) -> (Aliases<'a>, Vec<(&'a str, &'a str)>) {
        let mut aliases = Aliases::default();
        let mut data = Vec::new();
        for &(name, text) in &self.globals {
            let target = references(text).nth(1).filter(|_| text.contains(ALIAS));
            match target.filter(|target| functions.contains_key(target)) {
                Some(target) => {
                    aliases.names.insert(name);
                    aliases.by_function.entry(target).or_default().push((name, text));
                }
                None => data.push((name, text)),
            }
        }
        (aliases, data)
    }
}

#[derive(Default)]
struct Aliases<'a> {
    names: BTreeSet<&'a str>,
    by_function: BTreeMap<&'a str, Vec<(&'a str, &'a str)>>,
}

impl<'a> Aliases<'a> {
    fn is_alias(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    fn of<'f>(&self, functions: impl Iterator<Item = &'f str>) -> Vec<(&'a str, &'a str)> {
        functions.filter_map(|name| self.by_function.get(name)).flatten().copied().collect()
    }
}

fn placeholder(name: &str) -> String {
    format!("define weak hidden void @\"{name}\"() nounwind {{\n  unreachable\n}}")
}

/// The length of a function, or of a global variable and the lines that belong to it.
fn item_length(ir: &str) -> usize {
    if ir.starts_with("define ") {
        return ir.find("\n}").map_or(ir.len(), |end| end + "\n}".len());
    }
    let continues = |line: &&str| line.starts_with([' ', ']']);
    let mut lines = ir.split_inclusive('\n');
    let first = lines.next().map_or(0, str::len);
    first + lines.take_while(continues).map(str::len).sum::<usize>()
}

/// The names of all global symbols in the text.
fn references(text: &str) -> impl Iterator<Item = &str> {
    text.split('@').skip(1).filter_map(|rest| match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => rest.split(|c: char| !c.is_alphanumeric() && !"_.$-".contains(c)).next(),
    })
}

struct Symbols<'a> {
    declarations: BTreeMap<&'a str, &'a str>,
    globals: BTreeMap<&'a str, &'a str>,
    /// Their first lines.
    functions: BTreeMap<&'a str, &'a str>,
    helpers: BTreeMap<&'a str, &'a str>,
}

impl Symbols<'_> {
    /// Adds everything that the globals and functions of the part use.
    fn part(
        &self,
        header: &[&str],
        globals: &[(&str, &str)],
        functions: &[(&str, String)],
    ) -> String {
        let mut out = header.join("\n");
        out.push('\n');
        let functions = functions.iter().map(|(name, text)| (*name, text.as_str()));
        let own = globals.iter().copied().chain(functions);
        let mut done: BTreeSet<&str> = own.clone().map(|(name, _)| name).collect();
        let mut texts: Vec<&str> = own.map(|(_, text)| text).collect();
        for text in &texts {
            out.push_str(&share(text));
            out.push('\n');
        }
        while let Some(text) = texts.pop() {
            for name in references(text) {
                if done.contains(name) {
                    continue;
                }
                done.insert(name);
                if let Some(helper) = self.helpers.get(name) {
                    out.push_str(helper);
                    texts.push(helper);
                } else if let Some(function) = self.functions.get(name) {
                    out.push_str(&declare_function(function));
                } else if let Some(global) = self.globals.get(name) {
                    out.push_str(&declare_global(name, global));
                } else if let Some(declaration) = self.declarations.get(name) {
                    out.push_str(declaration);
                }
                out.push('\n');
            }
        }
        out
    }
}

/// Makes a symbol visible to the other parts.
fn share(text: &str) -> String {
    if text.starts_with("define ") {
        text.replacen("define internal ", "define hidden ", 1)
    } else {
        text.replacen(" = internal ", " = hidden ", 1)
    }
}

fn declare_function(signature: &str) -> String {
    let line = signature.trim_end_matches('{');
    let line = line.split(" personality ").next().unwrap_or_default();
    line.replacen("define internal ", "declare dso_local hidden ", 1).replacen(
        "define ",
        "declare dso_local ",
        1,
    )
}

fn declare_global(name: &str, text: &str) -> String {
    let start = &text[..text.find(['<', '[', '{', ',']).unwrap_or(text.len())];
    let visibility =
        if start.contains(" internal ") || start.contains(" hidden ") { "hidden " } else { "" };
    let thread_local = if start.contains(" thread_local ") { "thread_local " } else { "" };
    let kind = if start.contains(" constant ") { "constant" } else { "global" };
    // The one of another file can replace a weak symbol.
    let place = if start.contains(" weak ") { "" } else { "dso_local " };
    format!("@\"{name}\" = external {place}{visibility}{thread_local}{kind} i8")
}

#[cfg(test)]
mod tests {
    use super::Parts;
    use crate::stored::StoredFunctions;

    const MODULE: &str = r#"target triple = "x86_64-apple-macos13"
define internal i64 @__xpatch_helper(i64 %x) {
  %state = load i64, ptr @state
  ret i64 %state
}
@state = internal thread_local global i64 0
@data = internal global <{ i32 }> <{ i32 trunc (i64 sub (i64 ptrtoint (ptr @d_2 to i64), i64 ptrtoint (ptr @data to i64)) to i32) }>
@other = alias void (), ptr @d_3
declare i32 @person(...)
attributes #0 = { uwtable }
"#;
    const FUNCTIONS: [&str; 3] = [
        "define internal i64 @d_1(i64 %x) #0 {\n  %y = call i64 @__xpatch_helper(i64 %x)\n  %z = call i64 @d_2(i64 %y)\n  ret i64 %z\n}\n",
        "define internal i64 @d_2(i64 %x) #0 {\n  %y = call i64 @d_3(i64 %x)\n  ret i64 %y\n}\n",
        "define internal i64 @d_3(i64 %x) #0 personality ptr @person {\n  ret i64 %x\n}\n",
    ];

    #[test]
    fn data_gets_placeholders_for_functions() {
        let mut stored = StoredFunctions::default();
        stored.add(&FUNCTIONS.map(String::from));
        let parts = Parts::new(MODULE, &stored, 2);
        let parts: Vec<_> = (0..parts.count()).map(|i| parts.text(i).unwrap()).collect();
        let [data, first, second] = parts.as_slice() else { panic!("{} parts", parts.len()) };
        assert!(data.contains("@data = hidden global"));
        assert!(data.contains("define weak hidden void @\"d_2\"() nounwind {"));
        assert!(!data.contains("@d_3") && !data.contains("@__xpatch_helper"));

        assert!(first.contains("define hidden i64 @d_1("));
        assert!(first.contains("define hidden i64 @d_2("));
        assert!(first.contains("declare dso_local hidden i64 @d_3(i64 %x) #0\n"));
        assert!(first.contains("define internal i64 @__xpatch_helper("));
        let state = r#"@"state" = external dso_local hidden thread_local global i8"#;
        assert!(first.contains(state));

        assert!(second.contains("define hidden i64 @d_3("));
        assert!(second.contains("@other = alias void (), ptr @d_3"));
        assert!(second.contains("declare i32 @person(...)"));
        assert!(parts.iter().all(|part| part.contains("attributes #0")));
    }
}

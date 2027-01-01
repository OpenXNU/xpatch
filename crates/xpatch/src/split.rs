//! Splits a module into parts that can be compiled at the same time. The first one contains all
//! data, because the distance between two symbols has to be known when their object is written.
use crate::stored::{self, Stored};
use anyhow::{Context as _, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::mem;
use std::ops::Range;

/// Internal functions with this prefix are small, so each part gets its own copy.
const HELPER_PREFIX: &str = "__xpatch_";
const RELATIVE: &str = "i32 trunc (";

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
    Stored(&'a Range<u64>),
}

impl Function<'_> {
    fn size(&self) -> u64 {
        match &self.body {
            Body::Text(text) => text.len() as u64,
            Body::Stored(place) => place.end - place.start,
        }
    }
}

/// Splits the module in `ir` and the functions in `file`. Gives the parts to `write` one after the
/// other, because together they are as large as the module. Returns their number.
pub fn split(
    ir: &str,
    (stored, file): (&[Stored], &File),
    parts: u64,
    mut write: impl FnMut(usize, String) -> Result<()>,
) -> Result<usize> {
    let module = Module::parse(ir);
    let (copied, mut own): (Vec<_>, Vec<_>) =
        module.functions.iter().copied().partition(|(name, text)| is_helper(name, text));
    let in_module = own.drain(..).map(|(name, text)| Function {
        name,
        signature: text.lines().next().unwrap_or_default(),
        body: Body::Text(text),
    });
    let in_file = stored.iter().filter_map(|Stored { signature, place }| {
        let name = references(signature).next()?;
        Some(Function { name, signature, body: Body::Stored(place) })
    });
    let functions: Vec<_> = in_file.chain(in_module).collect();

    let symbols = Symbols {
        declarations: &module.declarations,
        globals: module.globals.iter().copied().collect(),
        functions: functions.iter().map(|f| (f.name, f.signature)).collect(),
        helpers: copied.into_iter().collect(),
    };
    let text = |function: &Function<'_>| match &function.body {
        Body::Text(text) => Ok((*text).to_string()),
        Body::Stored(place) => stored::read(file, place).context("read a translated function"),
    };
    let near_data = module.functions_near_data();
    let (first, rest): (Vec<_>, Vec<_>) =
        functions.iter().partition(|function| near_data.contains(function.name));
    let first: Vec<_> = first.into_iter().map(|f| Ok((f.name, text(f)?))).collect::<Result<_>>()?;
    write(0, symbols.part(&module.header, &module.globals, &first))?;

    let bytes: u64 = rest.iter().map(|function| function.size()).sum();
    let bytes_per_part = bytes / parts + 1;
    let (mut count, mut size) = (1, 0);
    let mut part = Vec::new();
    for function in rest {
        size += function.size();
        part.push((function.name, text(function)?));
        if size >= bytes_per_part {
            write(count, symbols.part(&module.header, &[], &mem::take(&mut part)))?;
            count += 1;
            size = 0;
        }
    }
    if !part.is_empty() {
        write(count, symbols.part(&module.header, &[], &part))?;
        count += 1;
    }
    Ok(count)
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

    /// Aliases and relative pointers only work in the object that contains the function.
    fn functions_near_data(&self) -> BTreeSet<&'a str> {
        let relative = self.globals.iter().flat_map(|(_, text)| {
            text.split(RELATIVE).skip(1).filter_map(|value| references(value).next())
        });
        let aliases = self.globals.iter().filter(|(_, text)| text.contains(" = alias "));
        let aliases = aliases.filter_map(|(_, text)| references(text).nth(1));
        relative.chain(aliases).collect()
    }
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
    declarations: &'a BTreeMap<&'a str, &'a str>,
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
    use super::split;
    use crate::stored::StoredFunctions;

    const MODULE: &str = r#"target triple = "x86_64-apple-macos13"
define internal i64 @__xpatch_helper(i64 %x) {
  %state = load i64, ptr @state
  ret i64 %state
}
@state = internal thread_local global i64 0
@data = internal global <{ i32 }> <{ i32 trunc (i64 sub (i64 ptrtoint (ptr @d_2 to i64), i64 ptrtoint (ptr @data to i64)) to i32) }>
declare i32 @person(...)
attributes #0 = { uwtable }
"#;
    const FUNCTIONS: [&str; 3] = [
        "define internal i64 @d_1(i64 %x) #0 {\n  %y = call i64 @__xpatch_helper(i64 %x)\n  %z = call i64 @d_2(i64 %y)\n  ret i64 %z\n}\n",
        "define internal i64 @d_2(i64 %x) #0 {\n  %y = call i64 @d_3(i64 %x)\n  ret i64 %y\n}\n",
        "define internal i64 @d_3(i64 %x) #0 personality ptr @person {\n  ret i64 %x\n}\n",
    ];

    #[test]
    fn functions_near_data_stay_with_it() {
        let mut parts = Vec::new();
        let tmp = tempfile::tempdir().unwrap();
        let mut stored = StoredFunctions::create(&tmp.path().join("functions.ll")).unwrap();
        FUNCTIONS.iter().for_each(|text| stored.add(text).unwrap());
        let (functions, file) = stored.finish().unwrap();
        let write = |_, part| {
            parts.push(part);
            Ok(())
        };
        assert_eq!(split(MODULE, (&functions, &file), 2, write).unwrap(), 3);
        assert_eq!(parts.len(), 3);
        assert!(parts[0].contains("@data = hidden global"));
        assert!(parts[0].contains("define hidden i64 @d_2("));
        assert!(parts[0].contains("declare dso_local hidden i64 @d_3(i64 %x) #0\n"));
        assert!(!parts[0].contains("@__xpatch_helper"));

        assert!(parts[1].contains("define hidden i64 @d_1("));
        assert!(parts[1].contains("declare dso_local hidden i64 @d_2("));
        assert!(parts[1].contains("define internal i64 @__xpatch_helper("));
        let state = r#"@"state" = external dso_local hidden thread_local global i8"#;
        assert!(parts[1].contains(state));

        assert!(parts[2].contains("define hidden i64 @d_3("));
        assert!(parts[2].contains("declare i32 @person(...)"));
        assert!(parts.iter().all(|part| part.contains("attributes #0")));
    }
}

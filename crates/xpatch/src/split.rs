//! Splits a module into parts that can be compiled at the same time. The first one contains all
//! data, because LLVM can only write the distance between two symbols that it defines. Functions that
//! data has relative pointers to get a weak placeholder there, which the linker replaces.
use crate::stored::{self, Stored};
use anyhow::{Context as _, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::mem;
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
    let (aliases, data) = module.aliases_and_data(&symbols.functions);
    let is_elsewhere = |name: &&str| symbols.functions.contains_key(name) || aliases.is_alias(name);
    let placeholders: Vec<_> = module
        .relative_pointers()
        .filter(is_elsewhere)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|name| (name, placeholder(name)))
        .collect();
    write(0, symbols.part(&module.header, &data, &placeholders))?;

    let text = |function: &Function<'_>| match &function.body {
        Body::Text(text) => Ok((*text).to_string()),
        Body::Stored(place) => stored::read(file, place).context("read a translated function"),
    };
    let bytes: u64 = functions.iter().map(Function::size).sum();
    let bytes_per_part = bytes / parts + 1;
    let (mut count, mut size) = (1, 0);
    let mut part = Vec::new();
    let write_part =
        |count, part: &[(&str, String)], write: &mut dyn FnMut(usize, String) -> Result<()>| {
            let aliases = aliases.of(part.iter().map(|(name, _)| *name));
            write(count, symbols.part(&module.header, &aliases, part))
        };
    for function in &functions {
        size += function.size();
        part.push((function.name, text(function)?));
        if size >= bytes_per_part {
            write_part(count, &mem::take(&mut part), &mut write)?;
            count += 1;
            size = 0;
        }
    }
    if !part.is_empty() {
        write_part(count, &part, &mut write)?;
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

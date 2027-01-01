use core::fmt::Write as _;
use std::collections::{BTreeMap, BTreeSet};

const POINTER: &str = "void *";
const REGISTER_ARGS: usize = 8;
const QUALIFIERS: [char; 8] = ['r', 'n', 'N', 'o', 'O', 'R', 'V', 'A'];

/// Tells if a call works like one of an unknown function pointer. All arguments have to be in
/// registers, and each in one of its own.
pub(crate) fn works_without_types(types: &[String]) -> bool {
    let is_simple = |ty: &String| {
        !["xpatch_struct", "_Complex", "long double", "__int128", "unsigned __int128"]
            .iter()
            .any(|prefix| ty.starts_with(prefix))
    };
    types.len() <= REGISTER_ARGS + 1 && types.iter().all(is_simple)
}

#[derive(Default)]
pub(crate) struct Structs {
    pub definitions: String,
    names: BTreeMap<String, String>,
    /// Structs without any data.
    empty: BTreeSet<String>,
}

impl Structs {
    /// Returns the result and the arguments of a method as C types. There is none if the encoding
    /// leaves out something that has to be known, like the type of a vector or the fields of a
    /// struct.
    pub fn method_types(&mut self, encoding: &str) -> Option<Vec<String>> {
        let mut parser = Parser { text: encoding, structs: self };
        let mut types = Vec::new();
        while !parser.text.is_empty() {
            let ty = parser.ty()?;
            if parser.structs.empty.contains(&ty) {
                return None;
            }
            types.push(ty);
            // Size of all arguments, or the offset of this one.
            let is_offset = |c: char| c.is_ascii_digit() || c == '-' || c == '+';
            parser.text = parser.text.trim_start_matches(is_offset);
        }
        (!types.is_empty()).then_some(types)
    }

    fn define(&mut self, keyword: &str, fields: &str) -> String {
        let definition = format!("{keyword} {{ {fields}}}");
        let count = self.names.len();
        let definitions = &mut self.definitions;
        self.names
            .entry(definition)
            .or_insert_with_key(|definition| {
                let name = format!("xpatch_struct_{count}");
                let _ = writeln!(definitions, "typedef {definition} {name};");
                name
            })
            .clone()
    }
}

struct Parser<'a> {
    text: &'a str,
    structs: &'a mut Structs,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<char> {
        let c = self.text.chars().next()?;
        self.text = &self.text[c.len_utf8()..];
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let rest = self.text.strip_prefix(c);
        self.text = rest.unwrap_or(self.text);
        rest.is_some()
    }

    fn ty(&mut self) -> Option<String> {
        self.text = self.text.trim_start_matches(QUALIFIERS);
        let name = match self.next()? {
            'v' => "void",
            'c' => "signed char",
            'C' => "unsigned char",
            'B' => "_Bool",
            's' => "short",
            'S' => "unsigned short",
            // `long` only stands for 32 bits here.
            'i' | 'l' => "int",
            'I' | 'L' => "unsigned",
            'q' => "long long",
            'Q' => "unsigned long long",
            't' => "__int128",
            'T' => "unsigned __int128",
            'f' => "float",
            'd' => "double",
            'D' => "long double",
            'j' => return Some(format!("_Complex {}", self.ty()?)),
            '*' | '#' | ':' => POINTER,
            '@' => {
                self.skip_object();
                POINTER
            }
            '^' => {
                self.skip_target()?;
                POINTER
            }
            '{' => return self.record('}', "struct"),
            '(' => return self.record(')', "union"),
            _ => return None,
        };
        Some(name.to_string())
    }

    fn skip_object(&mut self) {
        if self.eat('?') {
            if self.text.starts_with('<') {
                self.skip_group('<', '>');
            }
        } else if let Some((_, rest)) =
            self.text.strip_prefix('"').and_then(|name| name.split_once('"'))
        {
            self.text = rest;
        }
    }

    /// It does not matter what a pointer points to, and that can be a type that is not known.
    fn skip_target(&mut self) -> Option<()> {
        self.text = self.text.trim_start_matches(QUALIFIERS);
        match self.text.chars().next()? {
            '{' => self.skip_group('{', '}'),
            '(' => self.skip_group('(', ')'),
            '[' => self.skip_group('[', ']'),
            c => {
                self.next();
                match c {
                    '^' | 'j' => self.skip_target()?,
                    '@' => self.skip_object(),
                    'b' => self.text = self.text.trim_start_matches(|c: char| c.is_ascii_digit()),
                    _ => {}
                }
            }
        }
        Some(())
    }

    fn skip_group(&mut self, open: char, close: char) {
        let mut depth = 0;
        while let Some(c) = self.next() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
            }
            if depth == 0 {
                return;
            }
        }
    }

    /// The name can be a C++ template with any characters except for `=`.
    fn record(&mut self, close: char, keyword: &str) -> Option<String> {
        let (name, fields) = self.text.split_once('=')?;
        if name.contains(close) {
            return None;
        }
        self.text = fields;
        let mut out = String::new();
        let mut count = 0;
        let mut is_empty = true;
        while !self.eat(close) {
            let field = self.field(&format!("f{count}"))?;
            let ty = field.split_once(' ').map_or("", |(ty, _)| ty);
            is_empty &= self.structs.empty.contains(ty) || field.contains("[0]");
            let _ = write!(out, "{field} ");
            count += 1;
        }
        let name = self.structs.define(keyword, &out);
        if is_empty {
            self.structs.empty.insert(name.clone());
        }
        Some(name)
    }

    fn field(&mut self, name: &str) -> Option<String> {
        if !self.eat('[') {
            return Some(format!("{} {name};", self.ty()?));
        }
        let digits = self.text.find(|c: char| !c.is_ascii_digit())?;
        let (count, rest) = self.text.split_at(digits);
        self.text = rest;
        let field = self.field(&format!("{name}[{count}]"))?;
        self.eat(']').then_some(field)
    }
}

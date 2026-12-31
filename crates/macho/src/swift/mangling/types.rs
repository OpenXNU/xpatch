//! How types are passed to functions.
use super::layout::{Layout, POINTER_BYTES};

/// `Bool`, `UnicodeScalar`, `Double`, `Float`, `Int`, `Character`, `String`, `Substring`, `UInt` and
/// the raw pointers.
const NOT_GENERIC: &[u8] = b"bcdfiJSsuVvWw";

#[derive(Debug, Clone)]
pub(crate) enum Kind {
    Class,
    Protocol,
    Tuple(Vec<Type>),
    Value,
    /// Its size is only known when the program runs.
    Generic,
}

#[derive(Debug, Clone)]
pub(crate) struct Type {
    pub(crate) kind: Kind,
    /// The names of the module and the types that this one is in, and its own.
    pub(crate) path: Option<String>,
    /// Generic parameters of a function can be read from this value.
    pub(super) has_metadata: bool,
    /// Methods of generic structs and enums get the metadata of the parameters.
    pub(crate) is_maybe_generic: bool,
    layout: Option<Layout>,
}

impl Type {
    fn new(kind: Kind, layout: Option<Layout>) -> Self {
        Self { kind, path: None, has_metadata: false, is_maybe_generic: false, layout }
    }

    pub(crate) fn value(layout: Option<Layout>) -> Self {
        Self::new(Kind::Value, layout)
    }

    pub(crate) fn named(self, path: Option<String>) -> Self {
        Self { path, ..self }
    }

    pub(super) fn pointer() -> Self {
        Self::value(Some(Layout::pointers(1)))
    }

    pub(super) fn closure() -> Self {
        Self::value(Some(Layout::pointers(2)))
    }

    pub(super) fn address() -> Self {
        Self::value(Some(Layout::address()))
    }

    pub(super) fn generic() -> Self {
        Self::new(Kind::Generic, Some(Layout::address()))
    }

    pub(super) fn tuple(elements: Vec<Self>) -> Self {
        let has_metadata = elements.iter().any(|element| element.has_metadata);
        Self { has_metadata, ..Self::new(Kind::Tuple(elements), None) }
    }

    pub(crate) fn nominal(kind: Kind) -> Self {
        let layout = matches!(kind, Kind::Class).then(|| Layout::pointers(1));
        let is_maybe_generic = matches!(kind, Kind::Value);
        Self { is_maybe_generic, ..Self::new(kind, layout) }
    }

    /// A type of the standard library with a short name.
    pub(super) fn standard(letter: u8, is_concurrency: bool) -> Self {
        let layout = match (is_concurrency, letter) {
            (true, b'A' | b'F' | b'f' | b'I' | b'i') => return Self::nominal(Kind::Protocol),
            (true, b'M') => return Self::nominal(Kind::Class),
            (true, b'T' | b'C' | b'c') => Layout::pointers(1),
            (true, _) => return Self::value(None),
            (false, b'O' | b'P' | b'p' | b'V' | b'v') => Layout::raw_pointer(),
            (false, b'a' | b'D' | b'h') => Layout::pointers(1),
            (false, b'S' | b'J') => Layout::pointers(2),
            (false, b's') => Layout::pointers(4),
            (false, b'b') => Layout::bool(),
            (false, b'c') => Layout::integer(4),
            (false, b'i' | b'u') => Layout::integer(POINTER_BYTES),
            (false, b'R' | b'r' | b'W' | b'w') => {
                Layout::of_struct(vec![Layout::integer(POINTER_BYTES); 2])
            }
            (false, b'd') => Layout::float(8),
            (false, b'f') => Layout::float(4),
            (
                false,
                b'B' | b'E' | b'e' | b'F' | b'G' | b'H' | b'j' | b'K' | b'k' | b'L' | b'l' | b'M'
                | b'm' | b'Q' | b'T' | b't' | b'U' | b'X' | b'x' | b'Y' | b'y' | b'Z' | b'z',
            ) => return Self::nominal(Kind::Protocol),
            (false, _) => return Self::value(None),
        };
        let is_known = !is_concurrency && NOT_GENERIC.contains(&letter);
        // Its index is the only common type inside of these.
        let path = (!is_concurrency && letter == b'S').then(|| "Swift.String".to_owned());
        Self { is_maybe_generic: !is_known, path, ..Self::value(Some(layout)) }
    }

    pub(super) fn library(name: &str, kind: Kind) -> Self {
        let bytes = match name {
            "StaticString" => {
                let words = vec![Layout::integer(8), Layout::integer(8), Layout::integer(1)];
                return Self::new(kind, Some(Layout::of_struct(words)));
            }
            "Int8" | "UInt8" => 1,
            "Int16" | "UInt16" => 2,
            "Int32" | "UInt32" => 4,
            "Int64" | "UInt64" | "String.Index" => 8,
            "Hasher" => return Self::new(kind, None),
            _ => return Self::nominal(kind),
        };
        Self::new(kind, Some(Layout::integer(bytes)))
    }

    pub(super) fn metatype(self) -> Self {
        // Structs and enums do not need a value for this, unless they are generic.
        let layout = matches!(self.kind, Kind::Class | Kind::Generic).then(|| Layout::pointers(1));
        Self { has_metadata: true, ..Self::value(layout) }
    }

    pub(super) fn bound(self) -> Self {
        Self { has_metadata: matches!(self.kind, Kind::Class), ..self }
    }

    pub(super) fn optional(self) -> Self {
        let layout = self.layout().map(|layout| layout.optional());
        let kind = if matches!(self.kind, Kind::Generic) { Kind::Generic } else { Kind::Value };
        Self { path: None, has_metadata: self.has_metadata, ..Self::new(kind, layout) }
    }

    pub(crate) fn layout(&self) -> Option<Layout> {
        let Kind::Tuple(elements) = &self.kind else {
            return self.layout.clone();
        };
        Some(Layout::of_struct(elements.iter().map(Self::layout).collect::<Option<_>>()?))
    }

    /// The parts of a tuple are passed separately. There is nothing for those that are not known.
    pub(super) fn values(&self) -> Vec<Option<Layout>> {
        match &self.kind {
            Kind::Tuple(elements) => elements.iter().flat_map(Self::values).collect(),
            _ => vec![self.layout.clone()],
        }
    }
}

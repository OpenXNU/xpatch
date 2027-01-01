//! Reads the arguments of a function from its mangled name, see `docs/ABI/Mangling.rst` in the
//! Swift repository. Only the parts of the grammar that are common in functions are supported.
mod arguments;
mod identifiers;
mod layout;
mod results;
mod signatures;
mod types;

pub use arguments::SwiftArgs;
pub(super) use layout::Layout;
pub(super) use results::{first, results};
pub(super) use types::{Kind, Type};

use super::MANGLED_PREFIX;
use super::own_types::OwnTypes;
use crate::swift::{CLOSURE, WITNESS_SUFFIX, is_forwarder};
use identifiers::Identifiers;
use signatures::C_MODULE;

const DIRECT_REFERENCE: u8 = 1;
const INDIRECT_REFERENCE: u8 = 2;
/// The compiler does not combine more of the same substitutions.
const MAX_REPEATS: usize = 2048;
const STANDARD_LIBRARY: &str = "Swift";
const GETTER: &str = "vg";
const SUBSCRIPT_GETTER: &str = "cig";

#[derive(Debug, Clone)]
enum Node {
    Empty,
    First,
    Variadic,
    /// `async`, `throws` and `@Sendable`.
    Effect(char),
    Identifier(String),
    Type(Type),
    /// How many pointers a generic requirement or signature adds to the arguments.
    Requirement(usize),
    Signature(usize),
    /// A function or variable that contains the closure.
    Entity,
}

struct Parser<'a> {
    text: &'a [u8],
    addr: u64,
    types: &'a OwnTypes<'a>,
    at: usize,
    stack: Vec<Node>,
    substitutions: Vec<Node>,
    identifiers: Identifiers,
    has_associated_type: bool,
}

/// Returns `None` if the name cannot be read.
pub(super) fn arguments(name: &str, types: &OwnTypes<'_>) -> Option<SwiftArgs> {
    let text = name.strip_prefix(MANGLED_PREFIX)?;
    let (text, is_witness) =
        text.strip_suffix(WITNESS_SUFFIX).map_or((text, false), |text| (text, true));
    let text = text.strip_suffix("Tj").or_else(|| text.strip_suffix("Tq")).unwrap_or(text);
    let (text, is_static) = text.strip_suffix('Z').map_or((text, false), |text| (text, true));
    if let Some(text) = text.strip_suffix(SUBSCRIPT_GETTER) {
        Parser::after(text, types)?.subscript(is_static, is_witness)
    } else if let Some(text) = text.strip_suffix(GETTER) {
        Parser::after(text, types)?.getter(is_static, is_witness)
    } else {
        Parser::after(text.strip_suffix('F')?, types)?.function(is_static, is_witness)
    }
}

/// The arguments of an async closure. Its name ends with its type. Values that it captures are
/// passed after the arguments, unless a forwarder reads them from the context.
pub(super) fn closure_arguments(name: &str, types: &OwnTypes<'_>) -> Option<SwiftArgs> {
    let text = name.strip_prefix(MANGLED_PREFIX)?;
    let (text, _) = text.rsplit_once(CLOSURE)?;
    let text = text.strip_suffix('c').or_else(|| text.strip_suffix("XE"))?;
    Parser::after(text, types)?.closure(!is_forwarder(name))
}

/// Reads the mangled name of a type. In metadata, it can contain distances to other metadata.
pub(super) fn read_type(text: &[u8], addr: u64, types: &OwnTypes<'_>) -> Option<Type> {
    let mut parser = Parser::new(text, addr, types);
    parser.read()?;
    let ty = parser.pop_type()?;
    parser.stack.is_empty().then_some(ty)
}

/// Returns the type that has this property and the name of the property.
pub(super) fn owner_of_property(text: &[u8], types: &OwnTypes<'_>) -> Option<(String, String)> {
    let mut parser = Parser::new(text, 0, types);
    parser.read()?;
    match &parser.stack[..] {
        [Node::Type(owner), Node::Identifier(name), Node::Type(_)] => {
            Some((owner.path.clone()?, name.clone()))
        }
        _ => None,
    }
}

impl<'a> Parser<'a> {
    fn new(text: &'a [u8], addr: u64, types: &'a OwnTypes<'a>) -> Self {
        Self {
            text,
            at: 0,
            addr,
            types,
            stack: Vec::new(),
            substitutions: Vec::new(),
            identifiers: Identifiers::default(),
            has_associated_type: false,
        }
    }

    /// Reads all of the text.
    fn after(text: &'a str, types: &'a OwnTypes<'a>) -> Option<Self> {
        let mut parser = Self::new(text.as_bytes(), 0, types);
        parser.read()?;
        Some(parser)
    }

    fn read(&mut self) -> Option<()> {
        while self.at < self.text.len() {
            self.operator()?;
        }
        Some(())
    }

    fn operator(&mut self) -> Option<()> {
        let node = match self.next()? {
            kind @ (DIRECT_REFERENCE | INDIRECT_REFERENCE) => self.reference(kind)?,
            b'0'..=b'9' => {
                self.at -= 1;
                let name = self.identifiers.read(self.text, &mut self.at)?;
                self.substitute(Node::Identifier(name))
            }
            b'A' => self.substitution()?,
            b'C' => self.nominal(Kind::Class)?,
            b'V' | b'O' | b'a' => self.nominal(Kind::Value)?,
            b'P' => self.nominal(Kind::Protocol)?,
            b'F' => Node::Entity,
            b'G' => self.bound_generic()?,
            b'K' => Node::Effect('K'),
            b'L' => self.private_name()?,
            b'Q' => self.associated_type()?,
            b'R' => self.requirement()?,
            b'S' => self.standard()?,
            b'X' => self.special_type()?,
            b'Y' => self.annotation()?,
            b'c' => self.function_type(Type::closure())?,
            b'd' => Node::Variadic,
            b'f' => self.special_function()?,
            b'h' | b'n' => Node::Type(self.pop_type()?),
            b'l' => self.signature(1)?,
            b'r' => {
                let params = self.param_counts()?;
                self.signature(params)?
            }
            b'm' => Node::Type(self.pop_type()?.metatype()),
            b'p' => self.existential()?,
            b'q' => {
                self.generic_param()?;
                Node::Type(Type::generic())
            }
            b's' => Node::Identifier(STANDARD_LIBRARY.to_owned()),
            b't' => self.tuple()?,
            b'v' => self.accessor()?,
            b'x' => Node::Type(Type::generic()),
            b'y' => Node::Empty,
            b'z' => {
                self.pop_type()?;
                Node::Type(Type::address())
            }
            b'_' => Node::First,
            _ => return None,
        };
        self.stack.push(node);
        Some(())
    }

    fn reference(&mut self, kind: u8) -> Option<Node> {
        let distance = i32::from_le_bytes(*self.text.get(self.at..)?.first_chunk()?);
        let target = (self.addr + self.at as u64).wrapping_add_signed(distance.into());
        self.at += size_of::<i32>();
        let ty = match kind {
            DIRECT_REFERENCE => self.types.at(target)?,
            _ => self.types.imported(target)?,
        };
        Some(self.substitute(Node::Type(ty)))
    }

    fn next(&mut self) -> Option<u8> {
        let c = *self.text.get(self.at)?;
        self.at += 1;
        Some(c)
    }

    fn next_if(&mut self, expected: u8) -> bool {
        let found = self.text.get(self.at) == Some(&expected);
        self.at += usize::from(found);
        found
    }

    fn natural(&mut self) -> Option<usize> {
        identifiers::natural(self.text, &mut self.at)
    }

    fn index(&mut self) -> Option<usize> {
        if self.next_if(b'_') {
            return Some(0);
        }
        let index = self.natural()?;
        self.next_if(b'_').then_some(index + 1)
    }

    fn generic_param(&mut self) -> Option<()> {
        match self.text.get(self.at)? {
            b'z' | b's' => self.at += 1,
            b'd' => {
                self.at += 1;
                self.index()?;
                self.index()?;
            }
            _ => {
                self.index()?;
            }
        }
        Some(())
    }

    fn pop_type(&mut self) -> Option<Type> {
        match self.stack.pop()? {
            Node::Type(ty) => Some(ty),
            _ => None,
        }
    }

    fn substitute(&mut self, node: Node) -> Node {
        self.substitutions.push(node.clone());
        node
    }

    fn substitution(&mut self) -> Option<Node> {
        loop {
            let repeats = self.natural();
            let c = self.next()?;
            let index = match c {
                b'_' => return self.substitutions.get(repeats.map_or(26, |n| n + 27)).cloned(),
                b'a'..=b'z' => c - b'a',
                b'A'..=b'Z' => c - b'A',
                _ => return None,
            };
            let node = self.substitutions.get(usize::from(index))?.clone();
            self.push_repeated(&node, repeats)?;
            if c.is_ascii_uppercase() {
                return Some(node);
            }
            self.stack.push(node);
        }
    }

    /// The name of the type, sometimes with its protocol, and the generic parameter it belongs to.
    fn associated_type(&mut self) -> Option<Node> {
        match self.next()? {
            b'z' => {}
            b'y' => {
                self.index()?;
            }
            _ => return None,
        }
        if matches!(self.stack.last()?, Node::Type(Type { kind: Kind::Protocol, .. })) {
            self.stack.pop();
        }
        matches!(self.stack.pop()?, Node::Identifier(_)).then_some(())?;
        self.has_associated_type = true;
        Some(self.substitute(Node::Type(Type::generic())))
    }

    /// The last one is pushed by the caller.
    fn push_repeated(&mut self, node: &Node, repeats: Option<usize>) -> Option<()> {
        let more = repeats.unwrap_or(1).saturating_sub(1);
        (more < MAX_REPEATS).then_some(())?;
        self.stack.resize(self.stack.len() + more, node.clone());
        Some(())
    }

    fn standard(&mut self) -> Option<Node> {
        if self.next_if(b'o') {
            return Some(Node::Identifier(C_MODULE.to_owned()));
        }
        if self.next_if(b'g') {
            let optional = self.pop_type()?.optional();
            return Some(self.substitute(Node::Type(optional)));
        }
        let repeats = self.natural();
        let is_concurrency = self.next_if(b'c');
        let ty = Type::standard(self.next()?, is_concurrency);
        let node = Node::Type(ty);
        self.push_repeated(&node, repeats)?;
        Some(node)
    }

    fn nominal(&mut self, kind: Kind) -> Option<Node> {
        let Node::Identifier(name) = self.stack.pop()? else {
            return None;
        };
        let context = self.stack.pop()?;
        let context = match context {
            Node::Identifier(module) => module,
            Node::Type(ty) => ty.path?,
            _ => return None,
        };
        let path = format!("{context}.{name}");
        let in_library =
            path.strip_prefix(STANDARD_LIBRARY).and_then(|path| path.strip_prefix('.'));
        let ty = match in_library {
            Some(name) => Type::library(name, kind),
            None => self.types.find(&path, kind),
        };
        let ty = ty.named(Some(path));
        Some(self.substitute(Node::Type(ty)))
    }

    fn bound_generic(&mut self) -> Option<Node> {
        loop {
            while matches!(self.stack.last()?, Node::Type(_)) {
                self.stack.pop();
            }
            match self.stack.pop()? {
                Node::Empty => break,
                Node::First => {}
                _ => return None,
            }
        }
        let ty = self.pop_type()?.bound();
        Some(self.substitute(Node::Type(ty)))
    }

    /// The second identifier stands for the file.
    fn private_name(&mut self) -> Option<Node> {
        self.next_if(b'L').then_some(())?;
        matches!(self.stack.pop()?, Node::Identifier(_)).then_some(())?;
        let name = self.stack.pop()?;
        matches!(name, Node::Identifier(_)).then_some(name)
    }

    fn annotation(&mut self) -> Option<Node> {
        match self.next()? {
            c @ (b'a' | b'b') => Some(Node::Effect(c.into())),
            // The type of a global actor.
            b'c' => self.pop_type().map(|_| Node::Effect('c')),
            // Isolated and sending parameters.
            b'i' | b'u' => Some(Node::Type(self.pop_type()?)),
            _ => None,
        }
    }

    fn special_type(&mut self) -> Option<Node> {
        match self.next()? {
            b'E' | b'A' | b'K' => self.function_type(Type::closure()),
            b'B' | b'C' => self.function_type(Type::pointer()),
            b'l' => {
                self.pop_protocols()?.is_empty().then_some(Node::Type(Type::nominal(Kind::Class)))
            }
            _ => None,
        }
    }
}

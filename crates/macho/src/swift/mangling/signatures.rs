//! The parts of a function type.
use super::types::{Kind, Type};
use super::{Layout, Node, Parser, STANDARD_LIBRARY};

pub(super) const C_MODULE: &str = "__C";
/// Protocols without functions are not passed to generic functions.
const MARKER_PROTOCOLS: [&str; 5] =
    ["Sendable", "SendableMetatype", "Copyable", "Escapable", "BitwiseCopyable"];

#[derive(Default)]
pub(super) struct Protocol {
    is_marker: bool,
    is_error: bool,
    is_class_bound: Option<bool>,
}

impl Parser<'_> {
    pub(super) fn pop_protocol(&mut self) -> Option<Protocol> {
        let (module, name) = match self.stack.pop()? {
            Node::Type(Type { kind: Kind::Protocol, path: Some(path), .. }) => {
                let (module, name) = path.rsplit_once('.')?;
                (module.to_owned(), name.to_owned())
            }
            // One of the standard library with a short name.
            Node::Type(Type { kind: Kind::Protocol, .. }) => {
                return Some(Protocol { is_class_bound: Some(false), ..Protocol::default() });
            }
            Node::Identifier(name) => match self.stack.pop()? {
                Node::Identifier(module) if module == C_MODULE => return None,
                Node::Identifier(module) => (module, name),
                Node::Type(ty) => (ty.path?, name),
                _ => return None,
            },
            _ => return None,
        };
        let is_standard = module == STANDARD_LIBRARY;
        let is_class_bound = if is_standard {
            Some(false)
        } else {
            self.types.is_class_bound(&format!("{module}.{name}"))
        };
        Some(Protocol {
            is_marker: is_standard && MARKER_PROTOCOLS.contains(&name.as_str()),
            is_error: is_standard && name == "Error",
            is_class_bound,
        })
    }

    pub(super) fn pop_protocols(&mut self) -> Option<Vec<Protocol>> {
        let mut protocols = Vec::new();
        while !matches!(self.stack.last()?, Node::Empty) {
            let is_first = matches!(self.stack.last()?, Node::First);
            if is_first {
                self.stack.pop();
            }
            protocols.push(self.pop_protocol()?);
            if is_first {
                return Some(protocols);
            }
        }
        self.stack.pop();
        Some(protocols)
    }

    /// Protocols for classes only are passed as the object and a pointer for each conformance.
    pub(super) fn existential(&mut self) -> Option<Node> {
        let protocols = self.pop_protocols()?;
        if let [Protocol { is_error: true, .. }] = protocols[..] {
            return Some(Node::Type(Type::nominal(Kind::Class)));
        }
        let is_class_bound =
            protocols.iter().try_fold(false, |any, protocol| Some(any | protocol.is_class_bound?));
        let conformances = protocols.iter().filter(|protocol| !protocol.is_marker).count();
        Some(Node::Type(match is_class_bound {
            Some(true) => Type::value(Some(Layout::pointers(1 + conformances))),
            Some(false) => Type::address(),
            None => Type::value(None),
        }))
    }

    pub(super) fn function_type(&mut self, ty: Type) -> Option<Node> {
        self.pop_signature()?;
        Some(Node::Type(ty))
    }

    /// Returns the parameters, the result, and whether the function is async.
    pub(super) fn pop_signature(&mut self) -> Option<(Vec<Type>, Vec<Type>, bool)> {
        let mut is_async = false;
        while let Some(&Node::Effect(effect)) = self.stack.last() {
            self.stack.pop();
            is_async |= effect == 'a';
        }
        let params = self.pop_params()?;
        Some((params, self.pop_params()?, is_async))
    }

    pub(super) fn pop_params(&mut self) -> Option<Vec<Type>> {
        match self.stack.pop()? {
            Node::Empty => Some(Vec::new()),
            Node::Type(Type { kind: Kind::Tuple(elements), .. }) => Some(elements),
            Node::Type(ty) => Some(vec![ty]),
            _ => None,
        }
    }

    pub(super) fn tuple(&mut self) -> Option<Node> {
        let mut elements = Vec::new();
        if matches!(self.stack.last()?, Node::Empty) {
            self.stack.pop();
            return Some(Node::Type(Type::tuple(elements)));
        }
        let mut is_first = false;
        while !is_first {
            is_first = matches!(self.stack.last()?, Node::First);
            if is_first {
                self.stack.pop();
            }
            let is_variadic = matches!(self.stack.last()?, Node::Variadic);
            if is_variadic {
                self.stack.pop();
            }
            if matches!(self.stack.last()?, Node::Identifier(_)) {
                self.stack.pop();
            }
            let ty = self.pop_type()?;
            elements.push(if is_variadic { Type::nominal(Kind::Class) } else { ty });
        }
        elements.reverse();
        Some(Node::Type(Type::tuple(elements)))
    }

    pub(super) fn requirement(&mut self) -> Option<Node> {
        // The other kinds start with a letter that is not used for generic parameters.
        matches!(self.text.get(self.at)?, b'z' | b'd' | b'_' | b'0'..=b'9').then_some(())?;
        self.generic_param()?;
        Some(Node::Requirement(usize::from(!self.pop_protocol()?.is_marker)))
    }

    pub(super) fn param_counts(&mut self) -> Option<usize> {
        let mut params = 0;
        while !self.next_if(b'l') {
            if !self.next_if(b'z') {
                params += self.index()? + 1;
            }
        }
        Some(params)
    }

    pub(super) fn signature(&mut self, mut pointers: usize) -> Option<Node> {
        while let Some(&Node::Requirement(more)) = self.stack.last() {
            self.stack.pop();
            pointers += more;
        }
        Some(Node::Signature(pointers))
    }

    /// Initializers, and closures with their number.
    pub(super) fn special_function(&mut self) -> Option<Node> {
        if matches!(self.next()?, b'U' | b'u' | b'A') {
            self.index()?;
        }
        Some(Node::Entity)
    }

    pub(super) fn accessor(&mut self) -> Option<Node> {
        if matches!(self.next()?, b'a' | b'l') {
            self.next()?;
        }
        Some(Node::Entity)
    }
}

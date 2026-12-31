use std::collections::BTreeMap;

const VOID: &str = "void";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlvmType {
    Void,
    Ptr,
    Int { bits: u32 },
    Fp { bytes: u32 },
    Array { count: usize, elem: Box<Self> },
    Struct(Vec<Self>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub ty: LlvmType,
    pub attributes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub ret: Value,
    pub params: Vec<Value>,
}

pub fn read_signature(ir: &str, function: &str) -> Option<Signature> {
    let structs: BTreeMap<&str, &str> =
        ir.lines().filter_map(|line| line.split_once(" = type ")).collect();
    let marker = format!(" @{function}(");
    let (ret, params) = ir
        .lines()
        .filter_map(|line| line.strip_prefix("declare ").or_else(|| line.strip_prefix("define ")))
        .find_map(|line| line.split_once(&marker))?;

    let mut ret = Parser { text: ret, structs: &structs };
    let mut attributes = Vec::new();
    let ty = loop {
        match ret.ty() {
            Some(ty) => break ty,
            None => attributes.push(ret.word()?),
        }
    };
    let ret = Value { ty, attributes };

    let mut parser = Parser { text: params, structs: &structs };
    let mut params = Vec::new();
    while !parser.eat(")") {
        if parser.eat("...") {
            continue;
        }
        let ty = parser.ty()?;
        let mut attributes = Vec::new();
        while !parser.eat(",") && !parser.text.starts_with(')') {
            attributes.push(parser.word()?);
        }
        params.push(Value { ty, attributes });
    }
    Some(Signature { ret, params })
}

struct Parser<'a> {
    text: &'a str,
    structs: &'a BTreeMap<&'a str, &'a str>,
}

impl Parser<'_> {
    fn eat(&mut self, token: &str) -> bool {
        self.text = self.text.trim_start();
        let rest = self.text.strip_prefix(token);
        self.text = rest.unwrap_or(self.text);
        rest.is_some()
    }

    fn number(&mut self) -> Option<u32> {
        self.text = self.text.trim_start();
        let end = self.text.find(|c: char| !c.is_ascii_digit()).unwrap_or(self.text.len());
        let (digits, rest) = self.text.split_at(end);
        self.text = rest;
        digits.parse().ok()
    }

    fn word(&mut self) -> Option<String> {
        self.text = self.text.trim_start();
        let mut depth = 0;
        let end = self.text.find(|c: char| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth < 0 || (depth == 0 && matches!(c, ' ' | ','))
        });
        let (word, rest) = self.text.split_at(end.unwrap_or(self.text.len()));
        self.text = rest;
        (!word.is_empty()).then(|| word.to_string())
    }

    fn ty(&mut self) -> Option<LlvmType> {
        let start = self.text;
        let ty = self.parse_type();
        if ty.is_none() {
            self.text = start;
        }
        ty
    }

    fn parse_type(&mut self) -> Option<LlvmType> {
        for (name, ty) in [
            (VOID, LlvmType::Void),
            ("ptr", LlvmType::Ptr),
            ("half", LlvmType::Fp { bytes: 2 }),
            ("float", LlvmType::Fp { bytes: 4 }),
            ("double", LlvmType::Fp { bytes: 8 }),
        ] {
            if self.eat(name) {
                return Some(ty);
            }
        }
        if self.eat("i") {
            return Some(LlvmType::Int { bits: self.number()? });
        }
        if self.eat("[") {
            let count = self.number()? as usize;
            let elem = self.eat("x").then(|| self.ty())??;
            return self.eat("]").then(|| LlvmType::Array { count, elem: Box::new(elem) });
        }
        if self.eat("<") {
            let count = self.number()?;
            let elem_bits = match self.eat("x").then(|| self.ty())?? {
                LlvmType::Int { bits } => bits,
                LlvmType::Fp { bytes } => bytes * u8::BITS,
                _ => return None,
            };
            return self.eat(">").then_some(LlvmType::Fp { bytes: count * elem_bits / u8::BITS });
        }
        if self.eat("{") {
            let mut fields = Vec::new();
            while !self.eat("}") {
                fields.push(self.ty()?);
                self.eat(",");
            }
            return Some(LlvmType::Struct(fields));
        }
        if self.text.trim_start().starts_with('%') {
            let name = self.word()?;
            let text = self.structs.get(name.as_str())?;
            return Parser { text, structs: self.structs }.ty();
        }
        None
    }
}

impl LlvmType {
    /// Number and size of the elements if this is made of up to four equal floating-point
    /// numbers or vectors, which arm64 passes in one register each.
    pub fn as_fp_elements(&self) -> Option<(u8, u32)> {
        let mut leaves = Vec::new();
        self.collect_leaves(&mut leaves);
        let LlvmType::Fp { bytes } = **leaves.first()? else {
            return None;
        };
        let equal = leaves.iter().all(|&leaf| leaf == leaves[0]);
        (equal && leaves.len() <= 4).then_some((leaves.len() as u8, bytes))
    }

    fn collect_leaves<'a>(&'a self, out: &mut Vec<&'a Self>) {
        match self {
            Self::Array { count, elem } => (0..*count).for_each(|_| elem.collect_leaves(out)),
            Self::Struct(fields) => fields.iter().for_each(|field| field.collect_leaves(out)),
            leaf => out.push(leaf),
        }
    }
}

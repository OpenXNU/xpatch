//! Which registers a value needs. Swift passes each field on its own, but combines small ones that
//! share eight bytes, see `docs/ABI/CallingConvention.rst` in the Swift repository.

pub(crate) const POINTER_BYTES: u32 = 8;
/// Larger values are passed as a pointer.
const MAX_DIRECT_VALUES: usize = 4;
/// Pointers have more unused values than any type needs.
const MANY: u32 = 1 << 12;
const UNUSED_BOOLS: u32 = 254;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Integer,
    Float,
    /// Bytes of an enum, or several values.
    Opaque,
}

#[derive(Debug, Clone, Copy)]
struct Part {
    kind: Kind,
    start: u32,
    end: u32,
}

/// The size, the fields and the number of unused values, which optionals need.
#[derive(Debug, Clone, Default)]
pub(crate) struct Layout {
    /// The size is only known when the program runs.
    pub is_address: bool,
    /// It could also have a known size that is too large for registers. Alone this is the same.
    pub is_maybe_large: bool,
    size: u32,
    align: u32,
    unused_values: u32,
    parts: Vec<Part>,
}

/// The size of each integer, and the number of floating-point values.
#[derive(Debug, Default)]
pub(super) struct Registers {
    pub integers: Vec<u32>,
    pub floats: usize,
}

impl Registers {
    pub fn is_indirect(&self) -> bool {
        self.integers.len() + self.floats > MAX_DIRECT_VALUES
    }
}

impl Layout {
    fn scalar(kind: Kind, bytes: u32) -> Self {
        let parts = vec![Part { kind, start: 0, end: bytes }];
        Self { size: bytes, align: bytes, parts, ..Self::default() }
    }

    pub fn integer(bytes: u32) -> Self {
        Self::scalar(Kind::Integer, bytes)
    }

    pub fn float(bytes: u32) -> Self {
        Self::scalar(Kind::Float, bytes)
    }

    pub fn bool() -> Self {
        Self { unused_values: UNUSED_BOOLS, ..Self::integer(1) }
    }

    pub fn pointers(count: usize) -> Self {
        Self::of_struct(vec![Self { unused_values: MANY, ..Self::integer(POINTER_BYTES) }; count])
    }

    /// Only null is not used.
    pub fn raw_pointer() -> Self {
        Self { unused_values: 1, ..Self::integer(POINTER_BYTES) }
    }

    pub fn address() -> Self {
        Self { is_address: true, ..Self::pointers(1) }
    }

    pub fn of_struct(fields: Vec<Self>) -> Self {
        if fields.iter().any(|field| field.is_address) {
            let is_maybe_large = fields.iter().any(|field| field.is_maybe_large);
            return Self { is_maybe_large, ..Self::address() };
        }
        let mut all = Self { align: 1, ..Self::default() };
        for field in fields {
            let align = field.align.max(1);
            let start = all.size.next_multiple_of(align);
            all.align = all.align.max(align);
            all.size = start + field.size;
            all.unused_values = all.unused_values.max(field.unused_values);
            let moved =
                |part: Part| Part { start: part.start + start, end: part.end + start, ..part };
            all.parts.extend(field.parts.into_iter().map(moved));
        }
        all
    }

    pub fn of_enum(size: u32, align: u32, unused_values: u32) -> Self {
        let part = Part { kind: Kind::Opaque, start: 0, end: size };
        let parts = if size == 0 { Vec::new() } else { vec![part] };
        Self { size, align, unused_values, parts, ..Self::default() }
    }

    pub fn optional(&self) -> Self {
        if self.is_address {
            return self.clone();
        }
        let size = self.size + u32::from(self.unused_values == 0);
        Self::of_enum(size, self.align, self.unused_values.saturating_sub(1))
    }

    pub fn is_indirect(&self) -> bool {
        self.is_address || self.registers().is_indirect()
    }

    pub(super) fn registers(&self) -> Registers {
        let mut parts: Vec<Part> = Vec::new();
        for &part in &self.parts {
            let mut part = part;
            if let Some(last) = parts.last_mut()
                && last.end > 0
                && last.kind != Kind::Float
                && part.kind != Kind::Float
                && (last.end - 1) / POINTER_BYTES == part.start / POINTER_BYTES
            {
                last.kind = Kind::Opaque;
                last.end = part.start;
                part.kind = Kind::Opaque;
            }
            parts.push(part);
        }
        let mut out = Registers::default();
        let mut parts = parts.into_iter().peekable();
        while let Some(mut part) = parts.next() {
            while part.kind == Kind::Opaque
                && let Some(next) =
                    parts.next_if(|next| next.kind == Kind::Opaque && next.start == part.end)
            {
                part.end = next.end;
            }
            match part.kind {
                Kind::Float => out.floats += 1,
                Kind::Integer => out.integers.push(part.end - part.start),
                Kind::Opaque => out.integers.extend(split(part.start, part.end)),
            }
        }
        out
    }
}

/// The smallest aligned integers that contain the bytes, at most one for each eight bytes.
fn split(start: u32, end: u32) -> Vec<u32> {
    let mut start = start;
    let mut out = Vec::new();
    while start < end {
        let word_end = (start / POINTER_BYTES + 1) * POINTER_BYTES;
        let last = end.min(word_end);
        let mut bytes = 1;
        while start / bytes * bytes + bytes < last {
            bytes *= 2;
        }
        out.push(bytes);
        start = last;
    }
    out
}

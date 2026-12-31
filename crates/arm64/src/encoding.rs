/// Fixed bits of an instruction, written like the encoding diagrams in the Arm manual:
/// `0` and `1` must match, `.` can be anything, spaces are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoding {
    mask: u32,
    bits: u32,
}

impl Encoding {
    #[must_use]
    pub const fn new(pattern: &str) -> Self {
        let pattern = pattern.as_bytes();
        let (mut mask, mut bits, mut len, mut i) = (0, 0, 0, 0);
        while i < pattern.len() {
            let (fixed, value) = match pattern[i] {
                b'0' => (1, 0),
                b'1' => (1, 1),
                b'.' => (0, 0),
                b' ' => {
                    i += 1;
                    continue;
                }
                _ => panic!("encoding may only contain 0, 1, . and spaces"),
            };
            mask = mask << 1 | fixed;
            bits = bits << 1 | value;
            len += 1;
            i += 1;
        }
        assert!(len == u32::BITS, "encoding must have 32 bits");
        Self { mask, bits }
    }

    #[must_use]
    pub const fn matches(self, word: u32) -> bool {
        word & self.mask == self.bits
    }
}

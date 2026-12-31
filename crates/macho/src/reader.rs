use crate::parse::MachoError;

pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    pub fn u8(&mut self) -> Result<u8, MachoError> {
        self.bytes().map(|[byte]: [u8; 1]| byte)
    }

    pub fn u32(&mut self) -> Result<u32, MachoError> {
        self.bytes().map(u32::from_le_bytes)
    }

    pub fn uleb(&mut self) -> Result<u64, MachoError> {
        self.leb().map(|(value, _, _)| value)
    }

    pub fn sleb(&mut self) -> Result<i64, MachoError> {
        let (value, bits, negative) = self.leb()?;
        let sign = if negative && bits < u64::BITS { u64::MAX << bits } else { 0 };
        Ok((value | sign).cast_signed())
    }

    fn leb(&mut self) -> Result<(u64, u32, bool), MachoError> {
        let (mut value, mut bits) = (0, 0);
        loop {
            let byte = self.u8()?;
            if bits >= u64::BITS {
                return Err(MachoError::invalid("number too large in exception table"));
            }
            value |= u64::from(byte & 0x7f) << bits;
            bits += 7;
            if byte & 0x80 == 0 {
                return Ok((value, bits, byte & 0x40 != 0));
            }
        }
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], MachoError> {
        let bytes = self
            .data
            .get(self.pos..)
            .and_then(<[u8]>::first_chunk)
            .ok_or_else(|| MachoError::invalid("exception table is cut off"))?;
        self.pos += N;
        Ok(*bytes)
    }
}

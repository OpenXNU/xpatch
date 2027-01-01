use elsa::sync::FrozenMap;
use object::ReadRef;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::unix::fs::FileExt as _;
use std::path::Path;

/// Short pieces are read together with the ones around them.
const BLOCK_BYTES: u64 = 1 << 16;
const SHORT_BYTES: u64 = 1 << 12;

/// A file that all threads can read. Everything that is read through `ReadRef` stays in memory.
pub(super) struct SharedFile {
    file: File,
    len: u64,
    pieces: FrozenMap<(u64, u64), Box<[u8]>>,
}

impl SharedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        Ok(Self { len: file.metadata()?.len(), file, pieces: FrozenMap::new() })
    }

    /// Reads data that does not have to stay in memory.
    pub fn copy(&self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if offset.checked_add(len).is_none_or(|end| end > self.len) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut bytes = vec![0; usize::try_from(len).map_err(io::Error::other)?];
        self.file.read_exact_at(&mut bytes, offset)?;
        Ok(bytes)
    }

    fn piece(&self, offset: u64, len: u64) -> Result<&[u8], ()> {
        if let Some(bytes) = self.pieces.get(&(offset, len)) {
            return Ok(bytes);
        }
        let bytes = self.copy(offset, len).map_err(|_| ())?;
        Ok(self.pieces.insert((offset, len), bytes.into_boxed_slice()))
    }

    /// At least `SHORT_BYTES` starting at the offset, unless the file ends before.
    fn around(&self, offset: u64) -> Result<&[u8], ()> {
        let start = offset - offset % BLOCK_BYTES;
        let available = self.len.checked_sub(start).ok_or(())?;
        let block = self.piece(start, available.min(BLOCK_BYTES + SHORT_BYTES))?;
        block.get(usize::try_from(offset - start).map_err(|_| ())?..).ok_or(())
    }
}

impl<'a> ReadRef<'a> for &'a SharedFile {
    fn len(self) -> Result<u64, ()> {
        Ok(self.len)
    }

    fn read_bytes_at(self, offset: u64, size: u64) -> Result<&'a [u8], ()> {
        match size {
            0 => Ok(&[]),
            1..=SHORT_BYTES => {
                self.around(offset)?.get(..usize::try_from(size).map_err(|_| ())?).ok_or(())
            }
            _ => self.piece(offset, size),
        }
    }

    fn read_bytes_at_until(self, range: Range<u64>, delimiter: u8) -> Result<&'a [u8], ()> {
        let available = range.end.checked_sub(range.start).ok_or(())?;
        let limit = usize::try_from(available.min(SHORT_BYTES)).map_err(|_| ())?;
        let bytes = self.around(range.start)?;
        let bytes = &bytes[..bytes.len().min(limit)];
        let end = bytes.iter().position(|&byte| byte == delimiter).ok_or(())?;
        Ok(&bytes[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_cross_the_end_of_a_block() {
        let path = std::env::temp_dir().join(format!("xpatch-shared-file-{}", std::process::id()));
        let size = BLOCK_BYTES * 2 + 10;
        let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = SharedFile::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let file = &file;
        for (offset, len) in [(BLOCK_BYTES - 3, SHORT_BYTES), (5, BLOCK_BYTES + 9), (size - 1, 1)] {
            let expected = &bytes[offset as usize..(offset + len) as usize];
            assert_eq!(file.read_bytes_at(offset, len), Ok(expected));
        }
        assert_eq!(file.read_bytes_at(size - 1, 2), Err(()));
        assert_eq!(file.read_bytes_at(size + BLOCK_BYTES, 1), Err(()));
        let start = BLOCK_BYTES - 1;
        let found = file.read_bytes_at_until(start..size, bytes[start as usize + 200]).unwrap();
        assert_eq!(found, &bytes[start as usize..start as usize + 200]);
        assert_eq!(
            file.read_bytes_at_until(start..start + 100, bytes[start as usize + 200]),
            Err(())
        );
    }
}

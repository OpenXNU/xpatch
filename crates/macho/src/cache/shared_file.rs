use memmap2::Mmap;
use std::fs::File;
use std::io;
use std::path::Path;

/// The system can drop the pages of a mapped file again, so large files do not fill the memory.
#[allow(unsafe_code)]
pub(super) fn open_shared(path: &Path) -> io::Result<Mmap> {
    let file = File::open(path)?;
    // SAFETY: the shared cache is never changed in place, updates of macOS write new files.
    unsafe { Mmap::map(&file) }
}

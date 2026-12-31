use anyhow::{Context, Result, ensure};
use macho::{Image, NativeFile};
use patch::shared_symbol;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::{fs, io};

const SYSTEM_NAME: &str = "/usr/lib/libc++.1.dylib";
const FILE_NAME: &str = "libc++.1.dylib";

/// A translated libc++. Programs cannot use the one of macOS, because `std::string` has another
/// layout in it.
#[derive(Clone)]
pub struct Libcxx {
    path: PathBuf,
    symbols: BTreeSet<String>,
    /// Where the copy that the program loads is.
    directory: PathBuf,
}

impl Libcxx {
    pub fn read(path: PathBuf, directory: PathBuf) -> Result<Self> {
        let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let file = NativeFile::parse(&data).with_context(|| format!("parse {}", path.display()))?;
        let symbols: BTreeSet<String> = file.exports.into_keys().collect();
        let is_translated = symbols.iter().any(|name| name.starts_with(&shared_symbol("")));
        ensure!(is_translated, "{} was not translated by xpatch", path.display());
        Ok(Self { path, symbols, directory })
    }

    /// Lets the program or library that is written to `out` load the copy.
    pub fn use_in(&self, image: &mut Image, out: &Path) -> Result<()> {
        let from = out.parent().unwrap_or(Path::new(""));
        let name = format!("@loader_path/{}", relative(from, &self.directory.join(FILE_NAME)));
        let is_provided = |symbol: &str| {
            self.symbols.contains(symbol) || self.symbols.contains(&shared_symbol(symbol))
        };
        if image.replace_library(SYSTEM_NAME, &name, is_provided) {
            self.copy().with_context(|| format!("copy {}", self.path.display()))?;
        }
        Ok(())
    }

    fn copy(&self) -> io::Result<()> {
        let out = self.directory.join(FILE_NAME);
        if out.exists() && fs::canonicalize(&out)? == fs::canonicalize(&self.path)? {
            return Ok(());
        }
        fs::create_dir_all(&self.directory)?;
        // macOS remembers the signature of an existing file.
        match fs::remove_file(&out) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        fs::copy(&self.path, &out).map(|_| ())
    }
}

/// Both paths start at the same place.
fn relative(from: &Path, to: &Path) -> String {
    let shared = from.components().zip(to.components()).take_while(|(a, b)| a == b).count();
    let up = from.components().skip(shared).map(|_| Component::ParentDir);
    let path: PathBuf = up.chain(to.components().skip(shared)).collect();
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::relative;
    use std::path::Path;

    #[test]
    fn finds_the_way_between_directories() {
        let to = Path::new("Out.app/Contents/Frameworks/libc++.1.dylib");
        let from = |path| relative(Path::new(path), to);
        assert_eq!(from("Out.app/Contents/MacOS"), "../Frameworks/libc++.1.dylib");
        assert_eq!(from("Out.app/Contents/Frameworks"), "libc++.1.dylib");
        assert_eq!(
            from("Out.app/Contents/Frameworks/A.framework/Versions/A"),
            "../../../libc++.1.dylib"
        );
    }
}

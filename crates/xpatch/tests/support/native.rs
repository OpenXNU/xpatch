use crate::support::{compiler, run};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn build_native(sources: &[PathBuf], patches: &Path, out: &Path) {
    let mut objects = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let object = out.with_extension(format!("{i}.o"));
        run(compiler(source)
            .args([patches, source])
            .args(["-O1", "-fPIC", "-c", "-o"])
            .arg(&object));
        objects.push(object);
    }
    run(Command::new("clang++")
        .args(["-shared", "-Wl,-Bsymbolic"])
        .args(objects)
        .arg("-o")
        .arg(out));
}

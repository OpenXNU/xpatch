//! Only macOS can run programs, see `tools/xpatch-macos/app` in darwin-cleanroom.
#![forbid(unsafe_code)]

use object::LittleEndian;
use object::macho::{
    FileType, LC_LOAD_WEAK_DYLIB, MH_BUNDLE, MH_DYLIB, MH_EXECUTE, MachHeader64, Nlist64,
};
use object::read::macho::{
    LoadCommandVariant, MachHeader as _, Nlist as _, Section as _, Segment as _,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The last version with the old format for addresses that dyld fills in, and one with the new one.
const VERSIONS: [&str; 2] = ["11.0", "13.0"];
/// The content of a section that programs look up by its name, see `lib.c`.
const SETTINGS: &[u8] = b"read by name";

fn run(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}: {}", String::from_utf8_lossy(&out.stderr));
}

struct Files {
    directory: tempfile::TempDir,
    version: &'static str,
}

impl Files {
    fn new(version: &'static str) -> Self {
        let files = Self { directory: tempfile::tempdir().unwrap(), version };
        files.stub("System", "/usr/lib/libSystem.B.dylib", "_from_macos, dyld_stub_binder");
        files.stub("optional", "@rpath/liboptional.dylib", "_optional");
        fs::create_dir(files.path("patches")).unwrap();
        files
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn stub(&self, name: &str, library: &str, symbols: &str) {
        let text = format!(
            "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos ]\ninstall-name: '{library}'\n\
             exports:\n  - targets: [ arm64-macos ]\n    symbols: [ {symbols} ]\n...\n"
        );
        fs::write(self.path(&format!("{name}.tbd")), text).unwrap();
    }

    fn link(&self, source_name: &str, flags: &[&str], linker_flags: &[&str], out: &str) {
        let object = self.path(&format!("{out}.o"));
        let target = format!("arm64-apple-macos{}", self.version);
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/program");
        run(Command::new("clang")
            .args(["-target", &target, "-ffreestanding", "-O2", "-c"])
            .args(flags)
            .arg(sources.join(source_name))
            .arg("-o")
            .arg(&object));
        run(Command::new("ld64.lld")
            .current_dir(&self.directory)
            .args(["-arch", "arm64", "-platform_version", "macos", self.version, "15.2"])
            .args(linker_flags)
            .args([&object, &self.path("System.tbd")])
            .arg("-o")
            .arg(out));
    }

    fn translate(&self, name: &str, options: &[&str]) -> std::process::Output {
        let out = format!("{name}.x86_64");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xpatch"));
        cmd.current_dir(&self.directory)
            .args(["build", name, "patches", &out])
            .args(options)
            .output()
            .unwrap()
    }
}

#[test]
fn keeps_what_a_program_is_linked_with() {
    for version in VERSIONS {
        let files = Files::new(version);
        let library = ["-dylib", "-install_name", "@rpath/lib.dylib"];
        files.link("lib.c", &[], &library, "lib.dylib");
        let program = ["-execute", "-rpath", "@loader_path", "-weak_library", "optional.tbd"];
        files.link("main.c", &[], &[&program[..], &["lib.dylib"]].concat(), "main");
        files.link("lib.c", &[], &["-bundle"], "plugin");
        for (name, kind) in [("lib.dylib", MH_DYLIB), ("main", MH_EXECUTE), ("plugin", MH_BUNDLE)] {
            let result = files.translate(name, &[]);
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
            check(&files.path(&format!("{name}.x86_64")), kind);
        }
    }
}

fn check(path: &Path, kind: FileType) {
    let data = fs::read(path).unwrap();
    let data = data.as_slice();
    let header = MachHeader64::<LittleEndian>::parse(data, 0).unwrap();
    assert_eq!(header.filetype(LittleEndian), kind);
    let (mut libraries, mut symbols) = (Vec::new(), Vec::new());
    let mut settings: &[u8] = &[];
    let mut commands = header.load_commands(LittleEndian, data, 0).unwrap();
    while let Some(command) = commands.next().unwrap() {
        let text = |name| String::from_utf8_lossy(command.string(LittleEndian, name).unwrap());
        match command.variant().unwrap() {
            LoadCommandVariant::Dylib(library) => {
                let is_optional = command.cmd() == LC_LOAD_WEAK_DYLIB;
                libraries.push((text(library.dylib.name).into_owned(), is_optional));
            }
            LoadCommandVariant::Rpath(path) => assert_eq!(text(path.path), "@loader_path"),
            LoadCommandVariant::BuildVersion(version, _) => {
                assert_eq!(version.sdk.get(LittleEndian).0, 0x000f_0200);
            }
            LoadCommandVariant::Segment64(segment, sections) => {
                for section in segment.sections(LittleEndian, sections).unwrap() {
                    if section.name() == b"__settings" {
                        let start = section.offset(LittleEndian) as usize;
                        settings = &data[start..][..SETTINGS.len()];
                    }
                }
            }
            LoadCommandVariant::Symtab(symtab) => {
                let table =
                    symtab.symbols::<MachHeader64<LittleEndian>, _>(LittleEndian, data).unwrap();
                symbols.extend(table.iter().map(|symbol: &Nlist64<_>| {
                    let name = symbol.name(LittleEndian, table.strings()).unwrap();
                    (String::from_utf8_lossy(name).into_owned(), symbol.is_undefined())
                }));
            }
            _ => {}
        }
    }
    assert_eq!(settings == SETTINGS, kind != MH_EXECUTE);
    let mut expected = Vec::new();
    if kind == MH_EXECUTE {
        expected.extend([("@rpath/liboptional.dylib", true), ("@rpath/lib.dylib", false)]);
    }
    expected.push(("/usr/lib/libSystem.B.dylib", false));
    let libraries: Vec<_> = libraries.iter().map(|(name, weak)| (name.as_str(), *weak)).collect();
    assert_eq!(libraries, expected);
    let shared = ("_xpatch$swap".to_owned(), kind == MH_EXECUTE);
    assert!(symbols.contains(&shared), "{symbols:?}");
}

#[test]
fn needs_declarations_of_functions_from_macos() {
    let files = Files::new(VERSIONS[0]);
    files.link("lib.c", &[], &["-dylib", "-install_name", "@rpath/lib.dylib"], "lib.dylib");
    let program = ["-execute", "-weak_library", "optional.tbd", "lib.dylib"];
    files.link("main.c", &["-DUNDECLARED"], &program, "main");
    let result = files.translate("main", &[]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success() && error.contains("from_macos"), "{error}");
    assert!(!error.contains("swap"), "{error}");

    let result = files.translate("main", &["--call-undeclared"]);
    let warning = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success() && warning.contains("from_macos"), "{warning}");
}

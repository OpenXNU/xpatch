#![forbid(unsafe_code)]

#[path = "../support/mod.rs"]
mod support;

use object::LittleEndian as LE;
use object::macho::MachHeader64;
use object::read::macho::{MachHeader as _, Section as _, Segment as _};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use support::{XPATCH, build_arm64, run, source};

#[test]
fn classes_unoptimized() {
    check_metadata("-O0");
}

#[test]
fn classes_optimized_for_size() {
    check_metadata("-Oz");
}

#[test]
fn classes_optimized() {
    check_metadata("-O2");
}

/// The library calls methods with structs that only `host.m` has. The types do not tell that one
/// of them has optional arguments.
#[test]
fn types_from_another_library() {
    let tmp = tempfile::tempdir().unwrap();
    let file = |name: &str| tmp.path().join(name);
    let patches = source("objc/patches");
    let stub = "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos ]\n\
                install-name: '@rpath/Host/libhost.dylib'\n...\n";
    fs::write(file("host.tbd"), stub).unwrap();
    build_arm64(&[source("objc/lib.m"), file("host.tbd")], &patches, "-O2", &file("lib.dylib"));
    let header = fs::read_to_string(patches.join("signatures.h")).unwrap();
    let header: Vec<_> = header.lines().filter(|line| !line.contains("MESSAGE")).collect();
    fs::write(file("types.h"), header.join("\n")).unwrap();
    let build = || {
        let mut command = Command::new(XPATCH);
        command.args(["build", "--verbose", "--header"]).arg(file("types.h"));
        let out = command.args([&file("lib.dylib"), &patches, &file("out")]).output().unwrap();
        let messages = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{messages}");
        messages
    };
    let methods = ["  frameWithScale:", "  numbersFrom:", "  area:scale:"];

    let messages = build();
    assert!(methods.iter().all(|name| messages.contains(name)), "{messages}");
    assert!(messages.contains("`add:` seems to have optional arguments"), "{messages}");
    assert!(!messages.contains("`arrayWithObjects:`"), "{messages}");
    fs::create_dir(file("Host")).unwrap();
    for opt in ["-O0", "-O2"] {
        build_arm64(&[source("objc/host.m")], &patches, opt, &file("Host/libhost.dylib"));
        let messages = build();
        assert!(!methods.iter().any(|name| messages.contains(name)), "{messages}");
        assert!(messages.contains("`sum:` seems to have optional arguments"), "{messages}");
    }
}

/// Only macOS can load the classes, see docs/design.md. This checks that the runtime will find
/// them.
fn check_metadata(opt: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let (library, translated) = (tmp.path().join("libobjc_test.dylib"), tmp.path().join("out"));
    let patches = source("objc/patches");
    build_arm64(&[source("objc/lib.m")], &patches, opt, &library);
    run(Command::new(XPATCH).arg("build").args([&library, &patches, &translated]));
    let sections = objc_sections(&translated);
    assert!(sections.contains_key("__objc_classlist"), "{sections:?}");
    assert_eq!(sections, objc_sections(&library));
}

fn objc_sections(library: &Path) -> BTreeMap<String, (u64, u64)> {
    let data = fs::read(library).unwrap();
    let header = MachHeader64::<LE>::parse(&*data, 0).unwrap();
    let mut commands = header.load_commands(LE, &*data, 0).unwrap();
    let mut out = BTreeMap::new();
    while let Some(command) = commands.next().unwrap() {
        let Some((segment, data)) = command.segment_64().unwrap() else {
            continue;
        };
        let sections = segment.sections(LE, data).unwrap().iter();
        // Nothing looks for sections of the text segment by name.
        let sections = sections.filter(|section| {
            section.name().starts_with(b"__objc_") && section.segment_name() != b"__TEXT"
        });
        let mut first = None;
        for section in sections {
            let addr = section.addr.get(LE);
            let distance = addr - *first.get_or_insert(addr);
            let name = String::from_utf8_lossy(section.name()).into_owned();
            out.insert(name, (section.size.get(LE), distance));
        }
    }
    out
}

#![forbid(unsafe_code)]

mod cases;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SEED: u64 = 0x4142_495f_4252_0011;

#[test]
fn abi_bridge_optimized_library() {
    check_all_directions("-O2");
}

#[test]
fn abi_bridge_unoptimized_library() {
    check_all_directions("-O0");
}

fn check_all_directions(opt: &str) {
    eprintln!("abi_bridge seed = {SEED:#018x}");
    let mut rng = cases::Rng(SEED);
    let cases = cases::build_cases(&mut rng);
    let tmp = make_temp_dir(&format!("abi{opt}"));
    let pdir = tmp.join("patches");
    fs::create_dir_all(&pdir).unwrap();

    let (hdr, arm_c, nat_c, main_c) = cases::generate_sources(&cases, &mut rng);
    fs::write(pdir.join("signatures.h"), &hdr).unwrap();
    let lib_arm = compile_arm64_lib(&tmp, &pdir, &arm_c, opt);
    write_two_patches(&tmp, &pdir, &lib_arm);

    let (ir_path, glue_path) = lift_with_glue(&tmp, &lib_arm);
    compile_and_run(&tmp, &pdir, &ir_path, &glue_path, &nat_c, &main_c);
    verify_refusals(&tmp, &lib_arm, &hdr);
    let _ = fs::remove_dir_all(&tmp);
}

fn write_two_patches(tmp: &Path, pdir: &Path, lib_arm: &Path) {
    write_patch(
        tmp,
        pdir,
        lib_arm,
        "edge_s24_val_ret",
        "big3",
        "big3 a0",
        "big3 r = original_edge_s24_val_ret(a0); r.a += 100; return r;",
    );
    write_patch(
        tmp,
        pdir,
        lib_arm,
        "edge_small_stk",
        "long",
        "long a0, long a1, long a2, long a3, long a4, long a5, long a6, long a7, bool a8, signed char a9, unsigned char a10, short a11, unsigned short a12",
        "return original_edge_small_stk(a0,a1,a2,a3,a4,a5,a6,a7,a8,a9,a10,a11,a12) + 77;",
    );
}

fn lift_with_glue(tmp: &Path, lib_arm: &Path) -> (PathBuf, PathBuf) {
    let ir_path = tmp.join("lifted.ll");
    let glue_path = tmp.join("glue.c");
    let bin = env!("CARGO_BIN_EXE_xpatch");
    let out = Command::new(bin)
        .args(["ir", "--glue", glue_path.to_str().unwrap()])
        .args([lib_arm.to_str().unwrap(), "patches", ir_path.to_str().unwrap()])
        .current_dir(tmp)
        .output()
        .unwrap();
    assert!(out.status.success(), "xpatch ir failed:\n{}", String::from_utf8_lossy(&out.stderr));
    (ir_path, glue_path)
}

fn compile_and_run(
    tmp: &Path,
    pdir: &Path,
    ir_path: &Path,
    glue_path: &Path,
    nat_c: &str,
    main_c: &str,
) {
    let ir_linux = fs::read_to_string(ir_path)
        .unwrap()
        .replace("x86_64-apple-macos13.0.0", "x86_64-unknown-linux-gnu");
    let ll_linux = tmp.join("lifted_linux.ll");
    fs::write(&ll_linux, ir_linux).unwrap();
    fs::write(tmp.join("native_side.c"), nat_c).unwrap();
    fs::write(tmp.join("main.c"), main_c).unwrap();
    let patch_api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../patch/api");
    let exe = tmp.join("abi_runner");
    let st = Command::new("clang")
        .args(["-O2", "-Wno-override-module", "-I"])
        .arg(pdir)
        .arg("-I")
        .arg(&patch_api)
        .args([
            tmp.join("main.c"),
            tmp.join("native_side.c"),
            pdir.join("edge_s24_val_ret.c"),
            pdir.join("edge_small_stk.c"),
            glue_path.to_path_buf(),
            ll_linux,
        ])
        .args(["-o", exe.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(st.success(), "compile abi_runner");
    let st = Command::new(&exe).status().unwrap();
    assert!(st.success(), "abi_runner failed with {st}");
}

fn write_patch(
    tmp: &Path,
    pdir: &Path,
    lib: &Path,
    name: &str,
    ret: &str,
    params: &str,
    body: &str,
) {
    let bin = env!("CARGO_BIN_EXE_xpatch");
    let list = Command::new(bin).args(["list", lib.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&list.stdout);
    let fp = stdout
        .lines()
        .find_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p.len() >= 3 && p[2] == name).then(|| p[1].to_string())
        })
        .unwrap_or_else(|| panic!("missing {name} in {tmp:?}"));
    let code = format!(
        "#include \"xpatch.h\"\n#include \"signatures.h\"\n\
         PATCH(\"libabi.dylib\", \"{name}\", \"{fp}\");\n\
         {ret} original_{name}({params});\n\
         {ret} {name}({params}) {{ {body} }}\n"
    );
    fs::write(pdir.join(format!("{name}.c")), code).unwrap();
}

fn compile_arm64_lib(tmp: &Path, inc: &Path, src_code: &str, opt: &str) -> PathBuf {
    let (src, obj, dylib) = (tmp.join("lib.c"), tmp.join("lib.o"), tmp.join("libabi.dylib"));
    fs::write(&src, src_code).unwrap();
    let st = Command::new("clang")
        .args([
            "-target",
            "arm64-apple-macos13",
            opt,
            "-ffreestanding",
            "-fno-stack-protector",
            "-I",
        ])
        .arg(inc)
        .args(["-c", src.to_str().unwrap(), "-o", obj.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(st.success(), "compile arm64 abi lib");
    let st = Command::new("ld64.lld")
        .args([
            "-dylib",
            "-arch",
            "arm64",
            "-platform_version",
            "macos",
            "13.0",
            "13.0",
            "-x",
            "-undefined",
            "dynamic_lookup",
            "-install_name",
            "libabi.dylib",
            obj.to_str().unwrap(),
            "-o",
            dylib.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success(), "link arm64 abi lib");
    dylib
}

fn verify_refusals(tmp: &Path, lib_arm: &Path, base_hdr: &str) {
    let bin = env!("CARGO_BIN_EXE_xpatch");
    for (tag, decl, expect_msg) in [
        ("variadic", "int edge_9int(int n, ...);", "variadic"),
        ("longdbl", "int edge_9int(long double *x);", "long double"),
    ] {
        let dir = tmp.join(tag);
        fs::create_dir_all(&dir).unwrap();
        let hdr: String = base_hdr
            .lines()
            .map(|l| if l.contains(" edge_9int(") { decl } else { l })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(dir.join("signatures.h"), hdr).unwrap();
        let out = Command::new(bin)
            .args(["ir", lib_arm.to_str().unwrap(), dir.to_str().unwrap()])
            .arg(tmp.join(format!("{tag}.ll")))
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("edge_9int") && err.contains(expect_msg),
            "{tag}: got {err}"
        );
    }
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xpatch-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

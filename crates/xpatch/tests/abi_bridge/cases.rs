use core::fmt::Write as _;

pub const TYPES_H: &str = r#"
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef struct { long a, b; } pair;
typedef struct { long a, b, c; } big3;
typedef struct { float a, b, c, d; } hfa4f;
typedef struct { double a, b, c, d; } hfa4d;
typedef float v4 __attribute__((vector_size(16)));
typedef struct { v4 a, b; } hva2;
typedef int (*fn_cb)(int);
enum color { COL_R = 3, COL_G = 7, COL_B = 11 };
"#;

const MIX_HELPERS: &str = r#"
static inline long mix_f32(float x) {
    uint32_t u; __builtin_memcpy(&u, &x, 4); return (long)u;
}
static inline long mix_f64(double x) {
    uint64_t u; __builtin_memcpy(&u, &x, 8); return (long)u;
}
static inline long mix_v4(v4 x) {
    uint64_t u[2]; __builtin_memcpy(u, &x, 16); return (long)(u[0] ^ (u[1] * 3));
}
static inline float mk_f32(long a) {
    uint32_t u = 0x3f800000u | ((uint32_t)a & 0x007fffffu);
    float f; __builtin_memcpy(&f, &u, 4); return f;
}
static inline double mk_f64(long a) {
    uint64_t u = 0x3ff0000000000000ull | ((uint64_t)a & 0x000fffffffffffffull);
    double d; __builtin_memcpy(&d, &u, 8); return d;
}
static inline v4 mk_v4(long a) {
    uint64_t u[2] = { (uint64_t)a ^ 0x1122334455667788ull,
                      (uint64_t)(a * 7) ^ 0x2233445566778899ull };
    v4 v; __builtin_memcpy(&v, u, 16); return v;
}
"#;

#[derive(Clone, Copy)]
pub enum Ty {
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    I64,
    F32,
    F64,
    V4,
    Pair,
    Big3,
    Hfa4f,
    Hfa4d,
    Hva2,
    FnPtr,
    Color,
}

impl Ty {
    const ALL: &[Self] = &[
        Self::Bool,
        Self::I8,
        Self::U8,
        Self::I16,
        Self::U16,
        Self::I32,
        Self::I64,
        Self::F32,
        Self::F64,
        Self::V4,
        Self::Pair,
        Self::Big3,
        Self::Hfa4f,
        Self::Hfa4d,
        Self::Hva2,
        Self::FnPtr,
        Self::Color,
    ];
    const RETS: &[Self] = &[
        Self::Bool,
        Self::I8,
        Self::I16,
        Self::I32,
        Self::I64,
        Self::F32,
        Self::F64,
        Self::V4,
        Self::Pair,
        Self::Big3,
        Self::Hfa4f,
        Self::Hfa4d,
        Self::FnPtr,
    ];

    pub const fn c_name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::I8 => "signed char",
            Self::U8 => "unsigned char",
            Self::I16 => "short",
            Self::U16 => "unsigned short",
            Self::I32 => "int",
            Self::I64 => "long",
            Self::F32 => "float",
            Self::F64 => "double",
            Self::V4 => "v4",
            Self::Pair => "pair",
            Self::Big3 => "big3",
            Self::Hfa4f => "hfa4f",
            Self::Hfa4d => "hfa4d",
            Self::Hva2 => "hva2",
            Self::FnPtr => "fn_cb",
            Self::Color => "enum color",
        }
    }

    fn mix_expr(self, var: &str) -> String {
        match self {
            Self::Bool => format!("((long)({var} ? 1 : 0))"),
            Self::I8 | Self::U8 | Self::I16 | Self::U16 | Self::I32 | Self::I64 | Self::Color => {
                format!("((long){var})")
            }
            Self::F32 => format!("mix_f32({var})"),
            Self::F64 => format!("mix_f64({var})"),
            Self::V4 => format!("mix_v4({var})"),
            Self::Pair => format!("({var}.a * 3 + {var}.b * 5)"),
            Self::Big3 => format!("({var}.a * 3 + {var}.b * 5 + {var}.c * 7)"),
            Self::Hfa4f => format!(
                "(mix_f32({var}.a) + mix_f32({var}.b)*3 + mix_f32({var}.c)*5 + mix_f32({var}.d)*7)"
            ),
            Self::Hfa4d => format!(
                "(mix_f64({var}.a) + mix_f64({var}.b)*3 + mix_f64({var}.c)*5 + mix_f64({var}.d)*7)"
            ),
            Self::Hva2 => format!("(mix_v4({var}.a) * 3 + mix_v4({var}.b) * 5)"),
            Self::FnPtr => format!("((long)(uintptr_t){var})"),
        }
    }

    fn make_ret(self, acc: &str) -> String {
        match self {
            Self::Bool => format!("(({acc} & 1) != 0)"),
            Self::I8 => format!("((signed char){acc})"),
            Self::U8 => format!("((unsigned char){acc})"),
            Self::I16 => format!("((short){acc})"),
            Self::U16 => format!("((unsigned short){acc})"),
            Self::I32 => format!("((int){acc})"),
            Self::I64 => acc.to_string(),
            Self::F32 => format!("mk_f32({acc})"),
            Self::F64 => format!("mk_f64({acc})"),
            Self::V4 => format!("mk_v4({acc})"),
            Self::Pair => format!("((pair){{ {acc}, {acc} * 3 + 1 }})"),
            Self::Big3 => format!("((big3){{ {acc}, {acc} + 11, {acc} * 2 - 5 }})"),
            Self::Hfa4f => format!(
                "((hfa4f){{ mk_f32({acc}), mk_f32({acc}*3+1), mk_f32({acc}^0x55aau), mk_f32({acc}>>5) }})"
            ),
            Self::Hfa4d => format!(
                "((hfa4d){{ mk_f64({acc}), mk_f64({acc}*3+1), mk_f64({acc}^0x55aau), mk_f64({acc}>>5) }})"
            ),
            Self::Hva2 => format!("((hva2){{ mk_v4({acc}), mk_v4({acc} + 7) }})"),
            Self::FnPtr => format!("((fn_cb)(uintptr_t)(({acc} & 0xfff0) | 0x1000))"),
            Self::Color => "COL_G".to_string(),
        }
    }

    fn literal(self, rng: &mut Rng) -> String {
        let v = (rng.next() & 0xffff) as i64 - 0x4000;
        match self {
            Self::Bool => if (v & 1) != 0 { "true" } else { "false" }.to_string(),
            Self::I8 => format!("((signed char){})", (v % 120) - 60),
            Self::U8 => format!("((unsigned char){})", (v.abs() % 250) + 1),
            Self::I16 => format!("((short){})", (v % 20000) - 10000),
            Self::U16 => format!("((unsigned short){})", (v.abs() % 50000) + 100),
            Self::I32 => format!("{}", v * 17),
            Self::I64 => format!("{}L", v * 1009),
            Self::F32 => format!("{}.25f", v % 50),
            Self::F64 => format!("{}.125", v % 100),
            Self::V4 => format!(
                "((v4){{ {}.0f, {}.5f, {}.0f, {}.5f }})",
                v % 9,
                (v >> 2) % 9,
                (v >> 4) % 9,
                (v >> 6) % 9
            ),
            Self::Pair => format!("((pair){{ {}L, {}L }})", v, v * 2 + 3),
            Self::Big3 => format!("((big3){{ {}L, {}L, {}L }})", v, v + 7, v * 3 - 2),
            Self::Hfa4f => format!(
                "((hfa4f){{ {}.0f, {}.0f, {}.0f, {}.0f }})",
                v % 7,
                (v + 1) % 7,
                (v + 2) % 7,
                (v + 3) % 7
            ),
            Self::Hfa4d => format!(
                "((hfa4d){{ {}.0, {}.0, {}.0, {}.0 }})",
                v % 11,
                (v + 2) % 11,
                (v + 4) % 11,
                (v + 6) % 11
            ),
            Self::Hva2 => format!(
                "((hva2){{ (v4){{{}.0f,2.0f,3.0f,4.0f}}, (v4){{5.0f,{}.0f,7.0f,8.0f}} }})",
                v % 7,
                (v + 3) % 7
            ),
            Self::FnPtr => {
                format!("((fn_cb)(uintptr_t)0x{:x})", 0x1000 + ((v.unsigned_abs() & 0xff) << 4))
            }
            Self::Color => "COL_B".to_string(),
        }
    }
}

pub struct CaseDef {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

pub fn build_cases(rng: &mut Rng) -> Vec<CaseDef> {
    let mut out = edge_cases();
    for idx in 0..12usize {
        let nargs = (rng.next() % 15) as usize;
        let params: Vec<Ty> =
            (0..nargs).map(|_| Ty::ALL[(rng.next() as usize) % Ty::ALL.len()]).collect();
        let ret = Ty::RETS[(rng.next() as usize) % Ty::RETS.len()];
        out.push(CaseDef { name: format!("rnd_{idx}"), params, ret });
    }
    out
}

fn edge_cases() -> Vec<CaseDef> {
    let c = |name: &str, params: Vec<Ty>, ret: Ty| CaseDef { name: name.into(), params, ret };
    vec![
        c("edge_9int", vec![Ty::I64; 9], Ty::I64),
        c("edge_9dbl", vec![Ty::F64; 9], Ty::F64),
        c(
            "edge_mixed_8_8_3",
            [vec![Ty::I64; 8], vec![Ty::F64; 8], vec![Ty::I64, Ty::F64, Ty::I32]].concat(),
            Ty::I64,
        ),
        c(
            "edge_small_stk",
            [vec![Ty::I64; 8], vec![Ty::Bool, Ty::I8, Ty::U8, Ty::I16, Ty::U16]].concat(),
            Ty::I64,
        ),
        c("edge_s16_spill", [vec![Ty::I64; 7], vec![Ty::Pair]].concat(), Ty::Pair),
        c("edge_s24_val_ret", vec![Ty::Big3], Ty::Big3),
        c("edge_hfa4f", vec![Ty::Hfa4f], Ty::Hfa4f),
        c("edge_hfa4d_spill", [vec![Ty::F64; 5], vec![Ty::Hfa4d]].concat(), Ty::Hfa4d),
        c("edge_vec_hva", vec![Ty::V4, Ty::Hva2], Ty::V4),
        c("edge_fnptr_typedef", vec![Ty::FnPtr, Ty::Color, Ty::Pair], Ty::FnPtr),
    ]
}

pub fn generate_sources(cases: &[CaseDef], rng: &mut Rng) -> (String, String, String, String) {
    let mut hdr = String::from(TYPES_H);
    let mut arm = format!(
        "#include \"signatures.h\"\n#define EXP __attribute__((visibility(\"default\"), noinline))\n{MIX_HELPERS}"
    );
    let mut nat = format!("#include \"signatures.h\"\n{MIX_HELPERS}");
    for c in cases {
        emit_case_defs(&mut hdr, &mut arm, &mut nat, c);
    }
    hdr.push_str("big3 via_pat_s24(big3 a0);\n");
    arm.push_str("EXP big3 via_pat_s24(big3 a0) { return edge_s24_val_ret(a0); }\n");
    let main = emit_main_c(cases, rng);
    (hdr, arm, nat, main)
}

fn emit_case_defs(hdr: &mut String, arm: &mut String, nat: &mut String, c: &CaseDef) {
    let plist = format_params(&c.params);
    let args = (0..c.params.len()).map(|i| format!("a{i}")).collect::<Vec<_>>().join(", ");
    let body = format_body(&c.params, c.ret);
    let r = c.ret.c_name();
    let _ = writeln!(hdr, "{r} {}({plist});", c.name);
    let _ = writeln!(hdr, "{r} imp_{}({plist});", c.name);
    let _ = writeln!(hdr, "{r} via_imp_{}({plist});", c.name);
    let _ = writeln!(hdr, "{r} ref_{}({plist});", c.name);
    let _ = writeln!(arm, "EXP {r} {}({plist}) {{ {body} }}", c.name);
    let _ =
        writeln!(arm, "EXP {r} via_imp_{}({plist}) {{ return imp_{}({args}); }}", c.name, c.name);
    let _ = writeln!(nat, "{r} imp_{}({plist}) {{ {body} }}", c.name);
    let _ = writeln!(nat, "{r} ref_{}({plist}) {{ {body} }}", c.name);
}

fn emit_main_c(cases: &[CaseDef], rng: &mut Rng) -> String {
    let mut main = String::from(
        "#include <stdio.h>\n#include <string.h>\n#include \"signatures.h\"\n\
         #define CHK(t, n) if (memcmp(&want, &got, sizeof(want))) { fprintf(stderr, \"FAIL \" t \" \" n \"\\n\"); return 1; }\n\
         int main(void) {\n",
    );
    for c in cases {
        let args = c.params.iter().map(|t| t.literal(rng)).collect::<Vec<_>>().join(", ");
        let (rty, n) = (c.ret.c_name(), c.name.as_str());
        let _ = writeln!(main, "  {{ {rty} want = ref_{n}({args});");
        if n == "edge_s24_val_ret" {
            let _ = writeln!(
                main,
                "    {rty} got = via_pat_s24({args}); want.a += 100; CHK(\"pat\", \"{n}\");"
            );
        } else if n == "edge_small_stk" {
            let _ =
                writeln!(main, "    {rty} got = {n}({args}); want += 77; CHK(\"pat\", \"{n}\");");
        } else {
            let _ = writeln!(main, "    {rty} got = {n}({args}); CHK(\"exp\", \"{n}\");");
            let _ = writeln!(main, "    got = via_imp_{n}({args}); CHK(\"imp\", \"{n}\");");
        }
        main.push_str("  }\n");
    }
    main.push_str("  return 0;\n}\n");
    main
}

fn format_params(params: &[Ty]) -> String {
    if params.is_empty() {
        return "void".to_string();
    }
    params
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{} a{i}", t.c_name()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_body(params: &[Ty], ret: Ty) -> String {
    let mut s = String::from("long acc = 17;");
    for (i, &t) in params.iter().enumerate() {
        let m = t.mix_expr(&format!("a{i}"));
        let _ = write!(s, " acc = acc * 31 + ({m});");
    }
    let _ = write!(s, " return {};", ret.make_ret("acc"));
    s
}

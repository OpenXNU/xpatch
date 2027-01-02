use crate::abi::{NativeAbi, ResolvedAbis, TypeKind, write_includes};
use crate::arm64_layout::{Param, Ret};
use crate::convert::{Converter, Value, arm64_type};
use crate::copy::{Direction, emit_copy, emit_store};
use crate::cpu::{CPU_BYTES, VEC_OFFSET, cpu_offset, native_symbol, translated_symbol};
use crate::declaration::{param_type, return_type};
use crate::function_types::{TYPE_PREFIX, type_name};
use crate::messages::{FORMAT_METHODS_C, STRUCT_SEND, TRANSLATED_SENDS_C};
use crate::runtime::{Entry, emit_runtime};
use crate::variadic::{
    FORMAT_OBJECT, FORMAT_OBJECTS_C, VARIADIC_C, Variadic, emit_direct_args, emit_format,
    emit_words, integer_args,
};
use arm64::PhysReg;
use core::fmt::Write as _;
use macho::{LazyLibrary, Send};
use std::collections::{BTreeMap, BTreeSet};

const CPU_STRUCT: &str = "\
struct xpatch_cpu {
	uint64_t x[31];
	uint64_t sp;
	_Alignas(16) uint8_t v[32][16];
};
";

#[derive(Debug, Clone)]
pub struct Export {
    pub symbol: String,
    pub function: String,
    pub visible: bool,
}

pub struct GlueRequest<'a> {
    pub abis: &'a ResolvedAbis,
    pub exports: &'a [Export],
    pub natives: &'a [String],
    pub entries: &'a [Entry],
    pub initializers: &'a [usize],
    /// Imports that are null if they do not exist.
    pub optional: &'a BTreeSet<String>,
    pub text_bytes: u64,
    pub typed_sends: usize,
    pub has_send_variants: bool,
    /// Messages can go to methods in the translated libraries of macOS.
    pub has_translated_macos: bool,
    pub has_swift: bool,
    pub uses_fenv: bool,
    pub lazy_libraries: &'a [LazyLibrary],
}

#[must_use]
pub fn emit_glue_c(req: &GlueRequest<'_>) -> String {
    let mut out = String::new();
    out.push_str("#pragma clang diagnostic ignored \"-Wformat-security\"\n");
    write_includes(&mut out, req.abis.header.as_deref());
    out.push_str(CPU_STRUCT);
    out.push_str(VARIADIC_C);
    let _ = writeln!(
        out,
        "_Static_assert(offsetof(struct xpatch_cpu, sp) == {} && offsetof(struct xpatch_cpu, v) \
         == {VEC_OFFSET} && sizeof(struct xpatch_cpu) == {CPU_BYTES}, \"register offsets\");",
        cpu_offset(PhysReg::SP)
    );
    emit_runtime(&mut out, req);
    for (name, abi) in &req.abis.funcs {
        abi.declaration.write_type_names(&mut out, name);
        out.push_str(&abi.arm64_structs);
    }
    let is_format_method = |name: &&String| {
        let variadic = &req.abis.funcs[*name].variadic;
        matches!(variadic, Some(Ok(Variadic::VaList(other))) if other.starts_with("xpatch_"))
    };
    let has_format_object = |name: &String| {
        req.abis.funcs[name].declaration.params.iter().any(|param| param == FORMAT_OBJECT)
    };
    let exported = req.exports.iter().map(|export| &export.function);
    if req.natives.iter().chain(exported).any(has_format_object) {
        out.push_str(FORMAT_OBJECTS_C);
    }
    if req.natives.iter().any(|name| is_format_method(&name)) {
        out.push_str(FORMAT_METHODS_C);
    }
    let passes_registers = |name: &String| {
        let abi = &req.abis.funcs[name];
        let is_send = req.has_translated_macos && abi.send.is_some();
        is_send && !abi.is_simple() && !is_format_method(&name)
    };
    if req.natives.iter().any(passes_registers) {
        out.push_str(TRANSLATED_SENDS_C);
    }
    emit_function_types(&mut out, req);
    emit_exports(&mut out, req);
    for name in req.natives {
        let abi = &req.abis.funcs[name];
        if req.optional.contains(name) {
            let _ = writeln!(out, "extern __typeof__({name}) {name} __attribute__((weak_import));");
        }
        let send = abi.send.map(|symbol| {
            let _ = writeln!(out, "extern void xp_{symbol}(void) __asm__(SYMBOL(\"{symbol}\"));");
            format!("((__typeof__(&{name}))xp_{symbol})")
        });
        let bridge = Bridge {
            function: name,
            qualifiers: "",
            name: &native_symbol(name),
            target: send.as_deref().unwrap_or(name),
            abi,
        };
        let symbol = abi.send.filter(|_| passes_registers(name));
        let start = symbol.map(|symbol| {
            let is_super = u8::from(symbol.starts_with(Send::ToSuper.symbol()));
            format!("\tif (xp_send_registers(cpu, {is_super})) return;\n")
        });
        emit_to_native(&mut out, &bridge, "", &start.unwrap_or_default());
    }
    out
}

struct Bridge<'a> {
    function: &'a str,
    qualifiers: &'a str,
    name: &'a str,
    target: &'a str,
    abi: &'a NativeAbi,
}

fn emit_exports(out: &mut String, req: &GlueRequest<'_>) {
    let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
    for export in req.exports {
        *uses.entry(&export.function).or_default() += 1;
    }
    let is_shared =
        |function: &str| uses[function] > 1 && !req.abis.funcs[function].declaration.variadic;
    for &function in uses.keys().filter(|function| is_shared(function)) {
        let bridge = Bridge {
            function,
            qualifiers: "static __attribute__((noinline))",
            name: &shared_bridge(function),
            target: "translated",
            abi: &req.abis.funcs[function],
        };
        emit_to_translated(out, &bridge, Some("void (*translated)(struct xpatch_cpu *)"));
    }
    for Export { symbol, function, visible } in req.exports {
        let translated = translated_symbol(symbol);
        let _ = writeln!(out, "void {translated}(struct xpatch_cpu *cpu);");
        let visibility = if *visible { "default" } else { "hidden" };
        let bridge = Bridge {
            function,
            qualifiers: &format!("__attribute__((visibility(\"{visibility}\")))"),
            name: symbol,
            target: &translated,
            abi: &req.abis.funcs[function],
        };
        if is_shared(function) {
            emit_shared_call(out, &bridge);
        } else {
            emit_to_translated(out, &bridge, None);
        }
    }
}

/// The bridge that all exports with the types of this function use.
fn shared_bridge(function: &str) -> String {
    format!("xp_shared_{function}")
}

fn emit_shared_call(out: &mut String, bridge: &Bridge<'_>) {
    let Bridge { function, qualifiers, name, target, abi } = *bridge;
    let count = abi.layout.params.len();
    let params: Vec<String> =
        (0..count).map(|i| format!("{} a{i}", param_type(function, i))).collect();
    let params = if params.is_empty() { "void".to_string() } else { params.join(", ") };
    let args: String = (0..count).map(|i| format!("a{i}, ")).collect();
    let _ = writeln!(
        out,
        "{qualifiers} {} {name}({params}) {{\n\treturn {}({args}{target});\n}}",
        return_type(function),
        shared_bridge(function)
    );
}

fn emit_function_types(out: &mut String, req: &GlueRequest<'_>) {
    for (&index, abi) in &req.abis.function_types {
        let function = type_name(index);
        abi.declaration.write_type_names(out, &function);
        out.push_str(&abi.arm64_structs);
        let call = Bridge {
            function: &function,
            qualifiers: "static",
            name: &format!("xp_call_type_{index}"),
            target: &format!("((__typeof__(&{function}))function)"),
            abi,
        };
        emit_to_native(out, &call, ", uintptr_t function", "");
        let enter = Bridge {
            name: &format!("xp_enter_type_{index}"),
            target: "__xpatch_cpu_functions[entry]",
            ..call
        };
        emit_to_translated(out, &enter, None);
    }
}

fn emit_to_translated(out: &mut String, bridge: &Bridge<'_>, last_param: Option<&str>) {
    let Bridge { function, qualifiers, name, target, abi } = *bridge;
    let ret = return_type(function);
    let mut params: Vec<String> =
        (0..abi.layout.params.len()).map(|i| format!("{} a{i}", param_type(function, i))).collect();
    params.extend(last_param.map(str::to_string));
    if abi.declaration.variadic {
        params.push("...".to_string());
    }
    let params = if params.is_empty() { "void".to_string() } else { params.join(", ") };
    let _ = writeln!(out, "{qualifiers} {ret} {name}({params}) {{");
    if function.starts_with(TYPE_PREFIX) {
        out.push_str("\tuint64_t entry = xp_entered;\n");
    }
    out.push_str("\tstruct xpatch_cpu regs, *cpu = &regs;\n");
    emit_stack(out, abi);
    let mut converter = Converter::new(abi);
    for (i, param) in abi.layout.params.iter().enumerate() {
        if let (TypeKind::VaList, Some(args)) = (abi.types.params[i], abi.optional_args) {
            let _ = writeln!(out, "\tvoid *p{i} = xp_arm64_list(a{i});");
            emit_words(out, args, &format!("a{i}"), 0, &format!("!p{i}"));
            let _ = writeln!(out, "\tif (!p{i}) p{i} = words;");
            emit_copy(out, param.place, &format!("p{i}"), Direction::ToCpu);
        } else {
            emit_param_to_cpu(out, &mut converter, i, param, &param_type(function, i));
        }
    }
    let ty = arm64_type(&ret, abi.types.ret);
    if abi.layout.ret != Ret::Void {
        let _ = writeln!(out, "\t{ty} ret;");
    }
    if abi.layout.ret == Ret::Memory {
        out.push_str("\tcpu->x[8] = (uintptr_t)&ret;\n");
    }
    let _ = writeln!(out, "\t{target}(cpu);");
    out.push_str(&converter.after);
    if abi.layout.ret == Ret::Void {
        out.push_str("}\n");
        return;
    }
    if let Ret::Regs { place, .. } = abi.layout.ret {
        emit_copy(out, place, "ret", Direction::FromCpu);
    }
    let ret = Value { var: "ret", ty: &ret, kind: abi.types.ret, param: None };
    let value = converter.convert_from_arm64(out, &ret);
    let _ = writeln!(out, "\treturn {value};\n}}");
}

fn emit_stack(out: &mut String, abi: &NativeAbi) {
    if let (Some(offset), Some(args)) = (abi.layout.variadic_offset, abi.optional_args) {
        let last = abi.layout.params.len() - 1;
        let _ = writeln!(out, "\tva_list rest;\n\tva_start(rest, a{last});");
        emit_words(out, args, "rest", offset, "true");
        out.push_str("\tva_end(rest);\n\tcpu->sp = (uintptr_t)words;\n");
    } else {
        let bytes = abi.layout.stack_bytes.max(1);
        let _ =
            writeln!(out, "\t_Alignas(16) uint8_t stack[{bytes}];\n\tcpu->sp = (uintptr_t)stack;");
    }
}

fn emit_param_to_cpu(
    out: &mut String,
    converter: &mut Converter<'_>,
    index: usize,
    param: &Param,
    ty: &str,
) {
    let kind = converter.abi.types.params[index];
    let value = Value { var: &format!("a{index}"), ty, kind, param: Some(index) };
    let var = converter.convert_to_arm64(out, &value);
    if param.by_ref {
        let _ = writeln!(out, "\tuintptr_t p{index} = (uintptr_t)&{var};");
        emit_copy(out, param.place, &format!("p{index}"), Direction::ToCpu);
    } else {
        emit_store(out, param.place, param.extended, &var);
    }
}

fn emit_to_native(out: &mut String, bridge: &Bridge<'_>, more_params: &str, start: &str) {
    let Bridge { function, qualifiers, name, target, abi } = *bridge;
    let _ = writeln!(out, "{qualifiers} void {name}(struct xpatch_cpu *cpu{more_params}) {{");
    out.push_str(start);
    let types: Vec<String> =
        (0..abi.layout.params.len()).map(|i| param_type(function, i)).collect();
    for (i, param) in abi.layout.params.iter().enumerate() {
        emit_param_from_cpu(out, i, param, &types[i], abi.types.params[i]);
    }
    let mut converter = Converter::new(abi);
    let mut args = Vec::new();
    for (i, ty) in types.iter().enumerate() {
        let var = format!("a{i}");
        let value = Value { var: &var, ty, kind: abi.types.params[i], param: Some(i) };
        let converted = converter.convert_from_arm64(out, &value);
        args.push(emit_format(out, abi, i).unwrap_or(converted));
    }
    let mut target = target;
    if let (Some(Ok(variadic)), Some(offset)) = (&abi.variadic, abi.layout.variadic_offset) {
        match variadic {
            Variadic::VaList(other) => {
                target = other;
                if abi.send.is_some_and(|symbol| symbol.starts_with(Send::ToSuper.symbol())) {
                    out.push_str("\t__builtin_trap();\n");
                }
                let _ = writeln!(
                    out,
                    "\tva_list rest;\n\txp_set_va_list(rest, (void *)(cpu->sp + {offset}));"
                );
                args.push("rest".to_string());
            }
            Variadic::Integers => args.extend(integer_args(offset)),
            Variadic::Direct(regs) => {
                args.extend(emit_direct_args(out, abi.optional_args, *regs, offset));
            }
        }
    }
    let call = format!("{target}({})", args.join(", "));
    if abi.layout.ret == Ret::Void {
        let _ = writeln!(out, "\t{call};\n{}}}", converter.after);
        return;
    }
    if abi.layout.ret == Ret::Memory {
        out.push_str("\tvoid *result = (void *)cpu->x[8];\n");
    }
    let ty = return_type(function);
    let call = if abi.declaration.returns_this() {
        format!("({call}, {})", args[0])
    } else {
        check_nil(abi, call, &args, &ty)
    };
    let _ = writeln!(out, "\t{ty} ret = {call};");
    out.push_str(&converter.after);
    let ret = Value { var: "ret", ty: &ty, kind: abi.types.ret, param: None };
    let ret = converter.convert_to_arm64(out, &ret);
    if let Ret::Regs { place, extended } = abi.layout.ret {
        emit_store(out, place, extended, &ret);
    } else {
        let _ = writeln!(out, "\t__builtin_memcpy(result, &{ret}, sizeof({ret}));");
    }
    out.push_str("}\n");
}

/// A message to nil returns zeros on arm64, but `objc_msgSend_stret` leaves the result as it is.
fn check_nil(abi: &NativeAbi, call: String, args: &[String], ty: &str) -> String {
    if abi.send == Some(STRUCT_SEND) { format!("{} ? {call} : ({ty}){{0}}", args[0]) } else { call }
}

fn emit_param_from_cpu(out: &mut String, i: usize, param: &Param, ty: &str, kind: TypeKind) {
    let (var, address) = (format!("a{i}"), format!("p{i}"));
    if kind == TypeKind::VaList {
        let _ = writeln!(out, "\tvoid *{address};");
        emit_copy(out, param.place, &address, Direction::FromCpu);
        let _ = writeln!(out, "\tva_list {var};\n\txp_set_va_list({var}, {address});");
        return;
    }
    let _ = writeln!(out, "\t{} {var};", arm64_type(ty, kind));
    if param.by_ref {
        let _ = writeln!(out, "\tuintptr_t {address};");
        emit_copy(out, param.place, &address, Direction::FromCpu);
        let _ =
            writeln!(out, "\t__builtin_memcpy(&{var}, (const void *){address}, sizeof({var}));");
    } else {
        emit_copy(out, param.place, &var, Direction::FromCpu);
    }
}

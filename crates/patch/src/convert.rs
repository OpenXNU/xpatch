use crate::abi::{ArrayElement, NativeAbi, TypeKind};
use crate::records::arm64_struct;
use core::fmt::Write as _;

pub(crate) struct Converter<'a> {
    pub abi: &'a NativeAbi,
    pub after: String,
}

pub(crate) struct Value<'a> {
    pub var: &'a str,
    pub ty: &'a str,
    pub kind: TypeKind,
    pub param: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    ToArm64,
    FromArm64,
}

impl<'a> Converter<'a> {
    pub fn new(abi: &'a NativeAbi) -> Self {
        Self { abi, after: String::new() }
    }

    pub fn convert_to_arm64(&mut self, out: &mut String, value: &Value<'_>) -> String {
        self.convert(out, value, Direction::ToArm64)
    }

    pub fn convert_from_arm64(&mut self, out: &mut String, value: &Value<'_>) -> String {
        self.convert(out, value, Direction::FromArm64)
    }

    fn convert(&mut self, out: &mut String, value: &Value<'_>, direction: Direction) -> String {
        let Value { var, ty, kind, .. } = *value;
        let to =
            if direction == Direction::ToArm64 { arm64_type(ty, kind) } else { ty.to_string() };
        let copy = copy_element(kind, ty, direction);
        match kind {
            TypeKind::Same | TypeKind::VaList => return var.to_string(),
            TypeKind::Function(index) => {
                let _ = match direction {
                    Direction::ToArm64 => {
                        writeln!(out, "\txp_learn_native((uintptr_t){var}, xp_call_type_{index});")
                    }
                    Direction::FromArm64 => {
                        writeln!(
                            out,
                            "\txp_learn_entry((uintptr_t){var}, (uintptr_t)xp_enter_type_{index});"
                        )
                    }
                };
                return var.to_string();
            }
            TypeKind::Array { element, is_const } => {
                self.convert_array(out, value, direction, element, is_const);
                return format!("{var}_pointer");
            }
            TypeKind::LongDouble(_) | TypeKind::Struct => {
                let _ = writeln!(out, "\t{to} {var}_converted;");
                let _ = writeln!(out, "\t{}", copy(&format!("{var}_converted"), var));
            }
        }
        format!("{var}_converted")
    }

    fn convert_array(
        &mut self,
        out: &mut String,
        value: &Value<'_>,
        direction: Direction,
        element: ArrayElement,
        is_const: bool,
    ) {
        let Value { var, ty, param, .. } = *value;
        let count = param.and_then(|i| self.abi.arrays.get(&i)).map_or("1", String::as_str);
        let (kind, item) = (element.kind(), array_item(ty));
        let (to, back) = match direction {
            Direction::ToArm64 => (arm64_type(&item, kind), Direction::FromArm64),
            Direction::FromArm64 => (item.clone(), Direction::ToArm64),
        };
        let each =
            |body: &str| format!("\tfor (size_t i = 0; {var} && i < {var}_count; i++) {body}\n");
        let (new, old) = (format!("{var}_converted[i]"), format!("{var}[i]"));
        let _ = write!(
            out,
            "\tsize_t {var}_count = {count};\n\t{to} {var}_converted[{var}_count + 1];\n{}\
             \tvoid *{var}_pointer = {var} ? {var}_converted : 0;\n",
            each(&copy_element(kind, &item, direction)(&new, &old))
        );
        if !is_const {
            self.after.push_str(&each(&copy_element(kind, &item, back)(&old, &new)));
        }
    }
}

fn copy_element(
    kind: TypeKind,
    ty: &str,
    direction: Direction,
) -> impl Fn(&str, &str) -> String + use<> {
    let twin = arm64_struct(ty);
    let name = if direction == Direction::ToArm64 { "to" } else { "from" };
    move |to, from| match kind {
        TypeKind::Struct => format!("{name}_{twin}(&{to}, &{from});"),
        _ => format!("{to} = (__typeof__({to})){from};"),
    }
}

pub(crate) fn arm64_type(ty: &str, kind: TypeKind) -> String {
    match kind {
        TypeKind::LongDouble(arm64) => arm64.to_string(),
        TypeKind::Struct => arm64_struct(ty),
        TypeKind::Array { element, .. } => {
            format!("{} *", arm64_type(&array_item(ty), element.kind()))
        }
        TypeKind::Same | TypeKind::VaList | TypeKind::Function(_) => ty.to_string(),
    }
}

pub(crate) fn array_item(ty: &str) -> String {
    format!("{ty}_item")
}

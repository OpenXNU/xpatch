use crate::ast::AstNode;
use core::fmt::Write as _;
use std::collections::BTreeMap;

const ELEMENT_TYPES: [(&str, &str); 2] =
    [("long double", "double"), ("_Complex long double", "_Complex double")];

#[derive(Default)]
pub(crate) struct Records {
    by_id: BTreeMap<String, Record>,
    names: BTreeMap<String, String>,
    incomplete: BTreeMap<String, String>,
}

struct Record {
    is_union: bool,
    fields: Vec<Field>,
}

struct Field {
    name: String,
    types: [String; 2],
    is_bitfield: bool,
}

impl Records {
    pub fn add(&mut self, nodes: &[AstNode]) {
        for node in nodes {
            if node.kind == "RecordDecl" {
                self.add(&node.inner);
                let fields = node.inner.iter().filter(|child| child.kind == "FieldDecl");
                let fields: Vec<Field> = fields
                    .map(|field| Field {
                        name: field.name.clone(),
                        types: [&field.ty.qual_type, &field.ty.desugared_qual_type]
                            .map(|ty| ty.to_string()),
                        is_bitfield: field.is_bitfield,
                    })
                    .collect();
                let name = format!("{} {}", node.tag_used, node.name);
                if fields.is_empty() {
                    self.incomplete.insert(node.id.clone(), name);
                } else {
                    if !node.name.is_empty() {
                        self.names.insert(name, node.id.clone());
                    }
                    let record = Record { is_union: node.tag_used == "union", fields };
                    self.by_id.insert(node.id.clone(), record);
                }
            } else if node.kind == "TypedefDecl"
                && let Some(id) = find_record(node)
            {
                self.names.insert(node.name.clone(), id.to_string());
            }
        }
    }

    fn get(&self, ty: &str) -> Option<&Record> {
        let ty = without_qualifiers(ty);
        let id = self.names.get(ty)?;
        self.by_id.get(id).or_else(|| self.by_id.get(self.names.get(self.incomplete.get(id)?)?))
    }

    fn has_long_double(&self, ty: &str) -> bool {
        let (element, _) = split_array(ty);
        element_type(element).is_some()
            || self.get(element).is_some_and(|record| {
                record.fields.iter().any(|field| self.field_has_long_double(field))
            })
    }

    fn field_has_long_double(&self, field: &Field) -> bool {
        field.types.iter().any(|ty| self.has_long_double(ty) || self.points_to_long_double(ty))
    }

    pub fn points_to_long_double(&self, ty: &str) -> bool {
        without_qualifiers(ty)
            .strip_suffix('*')
            .is_some_and(|target| !target.ends_with('*') && self.has_long_double(target))
    }

    pub fn write_arm64_struct(&self, ty: &str, name: &str) -> Result<String, String> {
        let record = self
            .get(ty)
            .ok_or_else(|| format!("{ty} has another size on x86_64, and is not a named struct"))?;
        if record.is_union {
            return Err(format!("{ty} is a union with a long double"));
        }
        let twin = arm64_struct(name);
        let (mut out, mut fields) = (String::new(), String::new());
        let (mut to, mut from) = (String::new(), String::new());
        for field in &record.fields {
            let f = &field.name;
            if !self.field_has_long_double(field) {
                if field.is_bitfield || f.is_empty() {
                    return Err(format!("{ty} has a long double and a bit-field or unnamed field"));
                }
                let _ = writeln!(fields, "\t__typeof__((({name} *)0)->{f}) {f};");
                let copy =
                    format!("\t__builtin_memcpy((void *)&to->{f}, &from->{f}, sizeof(to->{f}));\n");
                to.push_str(&copy);
                from.push_str(&copy);
                continue;
            }
            let dimensions = split_array(&field.types[0]).1;
            let known = field.types.iter().find_map(|ty| element_type(split_array(ty).0));
            if let Some((x86_64, arm64)) = known {
                let _ = writeln!(fields, "\t{arm64} {f}{dimensions};");
                to.push_str(&each_element(f, arm64, x86_64, "*a = (__typeof__(*a))*b;"));
                from.push_str(&each_element(f, x86_64, arm64, "*a = (__typeof__(*a))*b;"));
            } else {
                let inner = format!("{name}_{f}");
                let zeros = "[0]".repeat(dimensions.matches('[').count());
                let _ = writeln!(out, "typedef __typeof__((({name} *)0)->{f}{zeros}) {inner};");
                let ty = split_array(&field.types[0]).0;
                out.push_str(&self.write_arm64_struct(ty, &inner)?);
                let inner_twin = arm64_struct(&inner);
                let _ = writeln!(fields, "\t{inner_twin} {f}{dimensions};");
                to.push_str(&each_element(
                    f,
                    &inner_twin,
                    &inner,
                    &format!("to_{inner_twin}(a, b);"),
                ));
                from.push_str(&each_element(
                    f,
                    &inner,
                    &inner_twin,
                    &format!("from_{inner_twin}(a, b);"),
                ));
            }
        }
        let _ = write!(
            out,
            "typedef struct {{\n{fields}}} {twin};\n\
             static inline void to_{twin}({twin} *to, const {name} *from) {{\n{to}}}\n\
             static inline void from_{twin}({name} *to, const {twin} *from) {{\n{from}}}\n"
        );
        Ok(out)
    }
}

pub(crate) fn arm64_struct(name: &str) -> String {
    format!("{name}_arm64")
}

fn each_element(field: &str, to: &str, from: &str, action: &str) -> String {
    format!(
        "\tfor (size_t i = 0; i < sizeof(to->{field}) / sizeof({to}); i++) {{\n\
         \t\t{to} *a = ({to} *)&to->{field} + i;\n\
         \t\tconst {from} *b = (const {from} *)&from->{field} + i;\n\
         \t\t{action}\n\t}}\n"
    )
}

/// The struct that a typedef names, but not one behind a pointer or in an array.
fn find_record(node: &AstNode) -> Option<&str> {
    if node.decl.kind == "RecordDecl" {
        return Some(&node.decl.id);
    }
    let named = ["ElaboratedType", "TypedefType", "QualType", "RecordType"];
    node.inner.iter().filter(|child| named.contains(&child.kind.as_str())).find_map(find_record)
}

fn element_type(ty: &str) -> Option<(&'static str, &'static str)> {
    ELEMENT_TYPES.into_iter().find(|&(x86_64, _)| x86_64 == without_qualifiers(ty))
}

/// `long double[2][3]` into `long double` and `[2][3]`.
fn split_array(ty: &str) -> (&str, &str) {
    let ty = without_qualifiers(ty);
    let (element, dimensions) = ty.split_at(ty.find('[').unwrap_or(ty.len()));
    if dimensions.ends_with(']') { (element.trim_end(), dimensions) } else { (ty, "") }
}

fn without_qualifiers(mut ty: &str) -> &str {
    loop {
        let short = ["const", "volatile", "restrict"].iter().fold(ty.trim(), |ty, qualifier| {
            let ty = ty.strip_prefix(qualifier).filter(|t| t.starts_with(' ')).unwrap_or(ty);
            ty.strip_suffix(qualifier).filter(|t| t.ends_with([' ', '*'])).unwrap_or(ty).trim()
        });
        if short == ty {
            return ty;
        }
        ty = short;
    }
}

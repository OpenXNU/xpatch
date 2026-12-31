use std::collections::BTreeMap;
use syn::parse::{ParseStream, Parser};
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, Fields, Item, Lit, LitStr, Meta, Signature, TraitItemFn, Type, Visibility,
};

pub enum Definition {
    /// Another name for a type, or a struct that only contains it.
    Alias(Type),
    Record {
        fields: Vec<(String, Type)>,
        is_union: bool,
        packing: Option<u64>,
    },
}

pub struct Method {
    pub selector: String,
    pub signature: Signature,
}

#[derive(Default)]
pub struct Crate {
    pub definitions: BTreeMap<String, Definition>,
    pub functions: Vec<(String, Signature)>,
    pub methods: Vec<Method>,
}

#[derive(Default)]
pub struct Collector {
    found: Crate,
    error: Option<syn::Error>,
}

impl Collector {
    pub fn read(&mut self, file: &syn::File) -> syn::Result<()> {
        self.visit_file(file);
        self.error.take().map_or(Ok(()), Err)
    }

    pub fn finish(self) -> Crate {
        self.found
    }

    fn define(&mut self, name: &syn::Ident, definition: Definition) {
        self.found.definitions.entry(name.to_string()).or_insert(definition);
    }

    fn add_method(&mut self, method: TraitItemFn) {
        if let Some(selector) = method.attrs.iter().find_map(selector) {
            self.found.methods.push(Method { selector, signature: method.sig });
        }
    }
}

impl<'a> Visit<'a> for Collector {
    fn visit_item(&mut self, item: &'a Item) {
        match item {
            Item::Type(item) if is_used(&item.attrs) => {
                self.define(&item.ident, Definition::Alias((*item.ty).clone()));
            }
            Item::Enum(item) => {
                if let Some(repr) = representation(&item.attrs).into_iter().next()
                    && let Ok(ty) = syn::parse_str(&repr)
                {
                    self.define(&item.ident, Definition::Alias(ty));
                }
            }
            Item::Struct(item) if is_used(&item.attrs) => {
                let repr = representation(&item.attrs);
                match &item.fields {
                    Fields::Unnamed(fields) if repr == ["transparent"] => {
                        self.define(&item.ident, Definition::Alias(fields.unnamed[0].ty.clone()));
                    }
                    Fields::Named(fields) if repr.first().is_some_and(|repr| repr == "C") => {
                        let definition = record(&fields.named, false, packing(&item.attrs));
                        self.define(&item.ident, definition);
                    }
                    _ => {}
                }
            }
            Item::Union(item) if is_used(&item.attrs) => {
                self.define(&item.ident, record(&item.fields.named, true, packing(&item.attrs)));
            }
            _ => visit::visit_item(self, item),
        }
    }

    fn visit_foreign_item_fn(&mut self, item: &'a syn::ForeignItemFn) {
        let link_name = item.attrs.iter().find_map(|attribute| match &attribute.meta {
            Meta::NameValue(meta) if meta.path.is_ident("link_name") => match &meta.value {
                Expr::Lit(value) => match &value.lit {
                    Lit::Str(name) => Some(name.value()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        });
        let name = link_name.unwrap_or_else(|| item.sig.ident.to_string());
        self.found.functions.push((name, item.sig.clone()));
    }

    fn visit_macro(&mut self, item: &'a syn::Macro) {
        let Some(name) = item.path.segments.last() else { return };
        if name.ident == "extern_methods" {
            let parse = |input: ParseStream<'_>| {
                let mut out = Vec::new();
                while !input.is_empty() {
                    let attributes = input.call(Attribute::parse_outer)?;
                    input.parse::<Visibility>()?;
                    let mut method: TraitItemFn = input.parse()?;
                    method.attrs.extend(attributes);
                    out.push(method);
                }
                Ok(out)
            };
            match parse.parse2(item.tokens.clone()) {
                Ok(methods) => methods.into_iter().for_each(|method| self.add_method(method)),
                Err(error) => self.error = Some(error),
            }
        } else if name.ident == "extern_protocol" {
            match syn::parse2::<syn::ItemTrait>(item.tokens.clone()) {
                Ok(protocol) => {
                    for item in protocol.items {
                        if let syn::TraitItem::Fn(method) = item {
                            self.add_method(method);
                        }
                    }
                }
                Err(error) => self.error = Some(error),
            }
        }
    }
}

fn record(
    fields: &syn::punctuated::Punctuated<syn::Field, syn::Token![,]>,
    is_union: bool,
    packing: Option<u64>,
) -> Definition {
    let fields = fields.iter().filter(|field| is_used(&field.attrs));
    let fields = fields.enumerate().map(|(i, field)| (format!("f{i}"), field.ty.clone())).collect();
    Definition::Record { fields, is_union, packing }
}

fn representation(attributes: &[Attribute]) -> Vec<String> {
    read_representation(attributes).into_iter().map(|(name, _)| name).collect()
}

/// The largest alignment of the fields, if it is not the usual one.
fn packing(attributes: &[Attribute]) -> Option<u64> {
    let found = read_representation(attributes);
    found.into_iter().find(|(name, _)| name == "packed").map(|(_, size)| size.unwrap_or(1))
}

fn read_representation(attributes: &[Attribute]) -> Vec<(String, Option<u64>)> {
    let mut out = Vec::new();
    for attribute in attributes.iter().filter(|attribute| attribute.path().is_ident("repr")) {
        let _ = attribute.parse_nested_meta(|meta| {
            let mut size = None;
            if meta.input.peek(syn::token::Paren) {
                let text;
                syn::parenthesized!(text in meta.input);
                size = Some(text.parse::<syn::LitInt>()?.base10_parse()?);
            }
            out.extend(meta.path.get_ident().map(|name| (name.to_string(), size)));
            Ok(())
        });
    }
    out
}

/// Whether the item exists on arm64 with macOS.
fn is_used(attributes: &[Attribute]) -> bool {
    attributes.iter().filter(|attribute| attribute.path().is_ident("cfg")).all(|attribute| {
        attribute.parse_args_with(|input: ParseStream<'_>| condition(input)).unwrap_or(true)
    })
}

fn condition(input: ParseStream<'_>) -> syn::Result<bool> {
    use syn::ext::IdentExt;
    let name = input.call(syn::Ident::parse_any)?.to_string();
    if input.peek(syn::Token![=]) {
        input.parse::<syn::Token![=]>()?;
        let value = input.parse::<LitStr>()?.value();
        return Ok(match name.as_str() {
            "target_os" => value == "macos",
            "target_arch" => value == "aarch64",
            "target_vendor" => value == "apple",
            "target_pointer_width" => value == "64",
            "target_endian" => value == "little",
            "feature" => true,
            _ => false,
        });
    }
    if !input.peek(syn::token::Paren) {
        return Ok(name == "unix");
    }
    let list;
    syn::parenthesized!(list in input);
    let values = list.parse_terminated(condition, syn::Token![,])?;
    let mut values = values.into_iter();
    Ok(match name.as_str() {
        "not" => !values.next().unwrap_or(false),
        "any" => values.any(|value| value),
        _ => values.all(|value| value),
    })
}

/// `#[unsafe(method(setFrame:))]`
fn selector(attribute: &Attribute) -> Option<String> {
    let Meta::List(meta) = &attribute.meta else { return None };
    let text = meta.tokens.to_string();
    let text = if meta.path.is_ident("unsafe") {
        text.trim_start().strip_prefix("method")?
    } else {
        return None;
    };
    let text = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    Some(text.chars().filter(|c| !c.is_whitespace()).collect())
}

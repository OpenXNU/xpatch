#[derive(Debug, Clone, Copy)]
pub struct ClassCoverage {
    pub name: &'static str,
    pub supported: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct FormEntry {
    pub class: &'static str,
    pub name: &'static str,
    pub sample: u32,
    pub availability: &'static str,
}

/// Values of the last column of the table of forms, with a description.
const AVAILABILITY: &[(&str, &str)] =
    &[("m1", "all Macs"), ("m2", "M2 and later"), ("system", "kernel only"), ("-", "not in M1-M4")];

pub const EXCLUDED_GROUPS: &[&str] = &[
    "Privileged / system / exception / unprivileged instructions",
    "SVE / SVE2 scalable vector extensions",
    "SME and Apple private matrix (AMX) extensions",
    "Memory Tagging (MTE), Guarded Control Stack (GCS), RCW, and MOPS",
];

const FORMS_TSV: &str = include_str!("../data/a64_forms.tsv");

const CLASSES: &[&str] =
    &["add_sub", "logic", "mul_div", "cond", "branch", "load_store", "float", "simd", "atomic"];

#[must_use]
pub fn forms() -> Vec<FormEntry> {
    let mut out = Vec::new();
    for line in FORMS_TSV.lines() {
        let mut parts = line.split('\t');
        let (Some(class), Some(name), Some(hex), Some(availability)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Some(raw) = hex.strip_prefix("0x") else {
            continue;
        };
        if let Ok(sample) = u32::from_str_radix(raw, 16) {
            out.push(FormEntry { class, name, sample, availability });
        }
    }
    out
}

#[must_use]
pub fn by_class() -> Vec<ClassCoverage> {
    let all = forms();
    CLASSES.iter().map(|&name| count(name, all.iter().filter(|form| form.class == name))).collect()
}

#[must_use]
pub fn by_availability() -> Vec<ClassCoverage> {
    let all = forms();
    AVAILABILITY
        .iter()
        .map(|&(tag, name)| count(name, all.iter().filter(|form| form.availability == tag)))
        .collect()
}

fn count<'a>(name: &'static str, forms: impl Iterator<Item = &'a FormEntry>) -> ClassCoverage {
    let mut row = ClassCoverage { name, supported: 0, total: 0 };
    for form in forms {
        row.total += 1;
        row.supported += u32::from(crate::decode(0, form.sample).is_ok());
    }
    row
}

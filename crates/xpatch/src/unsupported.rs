use anyhow::{Result, bail};
use arm64::DecodeError;
use macho::Image;
use std::collections::BTreeMap;
use std::path::Path;

const SHOWN: usize = 20;

pub fn check(image: &Image, trap_unsupported: bool) -> Result<()> {
    warn_about_enums(&image.swift.fixed_enums);
    report(&find(image)?, trap_unsupported)
}

fn warn_about_enums(names: &[String]) {
    if !names.is_empty() {
        eprintln!(
            "warning: native code stores these enums in a different way. Libraries that use them have \
             to be translated as well, see `xpatch check-native`:\n  {}",
            names.join("\n  ")
        );
    }
}

fn find(image: &Image) -> Result<Vec<DecodeError>> {
    let mut errors = Vec::new();
    for &start in &image.functions {
        let words = image.function_words(start)?;
        errors.extend(isa::decode_function(&words).into_iter().filter_map(Result::err));
    }
    Ok(errors)
}

fn report(errors: &[DecodeError], allowed: bool) -> Result<()> {
    if errors.is_empty() {
        return Ok(());
    }
    let mut lines: Vec<String> = errors.iter().take(SHOWN).map(|e| format!("  {e}")).collect();
    if errors.len() > SHOWN {
        lines.push(format!("  and {} more, use `xpatch scan` to count them", errors.len() - SHOWN));
    }
    let list = lines.join("\n");
    if !allowed {
        bail!("unsupported instructions, see --trap-unsupported:\n{list}");
    }
    eprintln!("warning: the library will crash if it reaches these instructions:\n{list}");
    Ok(())
}

pub fn cmd_scan(libraries: &[impl AsRef<Path>]) -> Result<()> {
    let mut counts: BTreeMap<(&str, u32), usize> = BTreeMap::new();
    let mut total = 0;
    for library in libraries {
        let (image, _) = crate::match_patch::load_and_fingerprint(library.as_ref())?;
        for &start in &image.functions {
            total += image.function_words(start)?.len();
        }
        for error in find(&image)? {
            *counts.entry((error.reason, error.word)).or_default() += 1;
        }
    }
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    let unsupported: usize = rows.iter().map(|&(_, count)| count).sum();
    println!("{total} instructions, {unsupported} unsupported");
    for ((reason, word), count) in rows {
        println!("{count:>8} {word:#010x} {reason}");
    }
    Ok(())
}

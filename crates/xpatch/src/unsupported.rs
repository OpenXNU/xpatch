use crate::decode::decode;
use crate::libraries::Libraries;
use anyhow::{Result, bail};
use arm64::DecodeError;
use macho::Image;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::Path;

const SHOWN: usize = 20;

pub fn check(image: &Image, trap_unsupported: bool) -> Result<()> {
    warn_about_enums(&image.swift.fixed_enums);
    check_pointers(&image.lost_pointers, trap_unsupported)?;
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
        errors.extend(decode(image, start)?.into_iter().filter_map(|(_, insn)| insn.err()));
    }
    Ok(errors)
}

pub fn check_functions(problems: &[String], allowed: bool) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    let list = first_lines(problems);
    if !allowed {
        bail!("functions that cannot be translated, see --trap-unsupported:\n{list}");
    }
    eprintln!("warning: the library will crash if it reaches these functions:\n{list}");
    Ok(())
}

fn first_lines(problems: &[impl Display]) -> String {
    let mut lines: Vec<String> = problems.iter().take(SHOWN).map(|e| format!("  {e}")).collect();
    if problems.len() > SHOWN {
        lines.push(format!("  and {} more", problems.len() - SHOWN));
    }
    lines.join("\n")
}

fn check_pointers(pointers: &[(u64, u64)], allowed: bool) -> Result<()> {
    let Some((place, target)) = pointers.first() else {
        return Ok(());
    };
    let count = pointers.len();
    let problem =
        format!("{count} pointers lead to nothing that has a name, like {place:#x} to {target:#x}");
    if !allowed {
        bail!("{problem}, see --trap-unsupported");
    }
    eprintln!("warning: the library will crash if it uses these pointers: {problem}");
    Ok(())
}

fn report(errors: &[DecodeError], allowed: bool) -> Result<()> {
    if errors.is_empty() {
        return Ok(());
    }
    let list = first_lines(errors);
    if !allowed {
        bail!("unsupported instructions, see --trap-unsupported:\n{list}");
    }
    eprintln!("warning: the library will crash if it reaches these instructions:\n{list}");
    Ok(())
}

pub fn cmd_scan(libraries: &Libraries, paths: &[impl AsRef<Path>]) -> Result<()> {
    let mut counts: BTreeMap<(&str, u32), usize> = BTreeMap::new();
    let mut total = 0;
    for path in paths {
        let image = libraries.load(path.as_ref())?;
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

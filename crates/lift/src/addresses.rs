use crate::func::segment_symbol;
use crate::ret_shape::direct_symbol;
use abi::{DecodedFn, ProgramPlan};
use ir::LiftError;
use macho::{Fixup, Image, ThreadVar};
use patch::{ENTRY_BYTES, ENTRY_TABLE};
use std::collections::{BTreeMap, BTreeSet};

/// The linker defines it as the header of the new file.
pub const HEADER: &str = "@__dso_handle";

pub struct Addresses<'a> {
    pub image: &'a Image,
    pub functions: Vec<u64>,
    async_functions: BTreeSet<u64>,
    /// Places inside of functions that a jump table leads to.
    labels: BTreeSet<u64>,
    /// Places inside of functions that only data points to. Nobody knows the jumps to them.
    pub lost: BTreeSet<u64>,
}

impl<'a> Addresses<'a> {
    /// Async functions need no entry, because native code can call them directly.
    pub fn new(
        image: &'a Image,
        pointed: &BTreeSet<u64>,
        program: &ProgramPlan,
        decoded: &BTreeMap<u64, DecodedFn>,
    ) -> Self {
        let tables = decoded.values().flat_map(|f| f.jump_tables.values().flatten().copied());
        let is_async = |start: &u64| program.funcs[start].async_abi.is_some();
        let (async_functions, functions): (BTreeSet<_>, BTreeSet<_>) =
            pointed.iter().copied().partition(is_async);
        let functions = functions.into_iter().collect();
        let labels = tables.collect();
        let mut out = Self { image, functions, async_functions, labels, lost: BTreeSet::new() };
        let targets = image.fixups.iter().filter_map(|fixup| match *fixup {
            Fixup::Rebase { target, .. } => Some(target),
            Fixup::Bind { .. } => None,
        });
        out.lost = targets
            .filter(|&target| image.in_text(target) && out.function(target).is_err())
            .collect();
        out
    }

    pub fn data(&self, addr: u64) -> Result<String, LiftError> {
        if let Some(ty) = self.image.shared_types.get(&addr) {
            return Ok(external_symbol(&ty.symbol));
        }
        let segment = self
            .image
            .segment_at(addr)
            .ok_or_else(|| LiftError::new(addr, "address outside the image segments"))?;
        Ok(offset(&format!("@{}", segment_symbol(&segment.name)), addr - segment.vmaddr))
    }

    /// A function, or the header of the file.
    pub fn function(&self, addr: u64) -> Result<String, LiftError> {
        if addr == self.image.start {
            return Ok(HEADER.to_string());
        }
        if let Some(name) = self.image.stubs.get(&addr) {
            return self.symbol(name);
        } else if self.async_functions.contains(&addr) {
            return Ok(format!("@{}", direct_symbol(addr)));
        }
        if self.entry_index(addr).is_none() && self.labels.contains(&addr) {
            return self.data(addr);
        }
        if self.lost.contains(&addr) {
            return Ok("null".to_string());
        }
        let index = self
            .entry_index(addr)
            .ok_or_else(|| LiftError::new(addr, "pointer into the middle of a function"))?;
        Ok(offset(&format!("@{ENTRY_TABLE}"), index as u64 * ENTRY_BYTES))
    }

    pub fn pointer(&self, addr: u64) -> Result<String, LiftError> {
        let is_function = self.image.in_text(addr) || self.image.stubs.contains_key(&addr);
        if is_function || addr == self.image.start { self.function(addr) } else { self.data(addr) }
    }

    pub fn symbol(&self, name: &str) -> Result<String, LiftError> {
        match self.image.exports.get(name) {
            Some(&addr) => self.pointer(addr),
            None => Ok(external_symbol(name)),
        }
    }

    pub fn thread_var(&self, key: u64) -> String {
        if let Some(ThreadVar::Imported { name, .. }) = self.image.thread_vars.vars.get(&key) {
            return external_symbol(name);
        }
        match self.image.exports.iter().find(|&(_, &addr)| addr == key) {
            Some((name, _)) => external_symbol(name),
            None => format!("@thread_var_{key:x}"),
        }
    }

    pub fn entry_indices(&self, functions: &[u64]) -> Vec<usize> {
        functions.iter().filter_map(|&addr| self.entry_index(addr)).collect()
    }

    pub fn entry_index(&self, addr: u64) -> Option<usize> {
        self.functions.binary_search(&addr).ok()
    }
}

pub fn external_symbol(name: &str) -> String {
    format!("@\"{name}\"")
}

pub fn offset(symbol: &str, bytes: u64) -> String {
    if bytes == 0 {
        symbol.to_string()
    } else {
        format!("getelementptr (i8, ptr {symbol}, i64 {})", bytes.cast_signed())
    }
}

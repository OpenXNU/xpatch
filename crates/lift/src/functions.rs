use ir::IrBuilder;
use std::mem;

/// The text of this many functions is in the memory at the same time.
pub const FUNCTIONS_IN_MEMORY: usize = 1024;

/// Collects functions until there are enough of them to store.
pub struct Functions<'a> {
    texts: Vec<String>,
    store: &'a mut dyn FnMut(&[String]),
}

impl<'a> Functions<'a> {
    pub fn new(store: &'a mut dyn FnMut(&[String])) -> Self {
        Self { texts: Vec::new(), store }
    }

    pub fn add(&mut self, emit: impl FnOnce(&mut IrBuilder)) {
        let mut ir = IrBuilder::new();
        emit(&mut ir);
        self.texts.push(ir.finish());
        if self.texts.len() == FUNCTIONS_IN_MEMORY {
            (self.store)(&mem::take(&mut self.texts));
        }
    }

    pub fn finish(self) {
        (self.store)(&self.texts);
    }
}

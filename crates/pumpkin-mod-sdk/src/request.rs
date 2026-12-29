//! Puts together what the server is asked.
use crate::data::write_text;
use crate::{Data, Result, host};
use alloc::vec::Vec;

#[derive(Default)]
pub struct Request(Vec<u8>);

impl Request {
    pub fn text(mut self, text: &str) -> Self {
        write_text(text, &mut self.0);
        self
    }

    pub fn with(mut self, value: &impl Data) -> Self {
        value.write(&mut self.0);
        self
    }

    pub fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self
    }

    pub fn call(&self, operation: u32) -> Result<Vec<u8>> {
        host::call(operation, &self.0)
    }

    pub fn ask<T: Data>(&self, operation: u32) -> Result<T> {
        T::from_bytes(&self.call(operation)?)
    }
}

/// What the server calls something that only this mod can use.
pub fn path(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, path)| path)
}

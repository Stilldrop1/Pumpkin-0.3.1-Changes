//! The calls between a mod and the server.
use crate::{Result, Status};
use alloc::vec::Vec;

const REPLY_BYTES: u32 = 1;
const CALL_BYTES: u32 = 2;

/// Asks the server for something. The other functions of this crate are easier to use.
pub fn call(operation: u32, request: &[u8]) -> Result<Vec<u8>> {
    let length = length(request, CALL_BYTES)?;
    Status::read(raw::begin_call(operation, length))?;
    for chunk in request.chunks(32) {
        let [a, b, c, d] = words(chunk);
        Status::read(raw::push_call_chunk(a, b, c, d))?;
    }
    Status::read(raw::end_call())?;
    Ok(read(raw::call_response_length(), raw::call_response_word))
}

/// What the server gave to the function that runs now.
pub(crate) fn request() -> Vec<u8> {
    read(raw::request_length(), raw::request_word)
}

pub(crate) fn reply(answer: &[u8]) -> Result {
    Status::read(raw::begin_reply(length(answer, REPLY_BYTES)?))?;
    for chunk in answer.chunks(32) {
        let [a, b, c, d] = words(chunk);
        Status::read(raw::push_reply_chunk(a, b, c, d))?;
    }
    Status::read(raw::end_reply())
}

/// Checked here, because the server stops a mod that sends too much.
fn length(data: &[u8], limit: u32) -> Result<u32> {
    let length = u32::try_from(data.len()).map_err(|_| Status::Limit)?;
    if length > raw::get_limit(limit) {
        return Err(Status::Limit);
    }
    Ok(length)
}

fn words(chunk: &[u8]) -> [u64; 4] {
    let mut words = [0; 4];
    for (word, bytes) in words.iter_mut().zip(chunk.chunks(8)) {
        let mut whole = [0; 8];
        for (target, byte) in whole.iter_mut().zip(bytes) {
            *target = *byte;
        }
        *word = u64::from_be_bytes(whole);
    }
    words
}

fn read(length: u32, word: extern "C" fn(u32) -> u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(length.next_multiple_of(8) as usize);
    for index in 0..length.div_ceil(8) {
        data.extend(word(index).to_be_bytes());
    }
    data.truncate(length as usize);
    data
}

#[cfg(target_family = "wasm")]
mod raw {
    #[link(wasm_import_module = "pumpkin:mod/invocation@0.2.0")]
    // SAFETY: These are the names and numbers of `wit/mod.wit`, and none of them uses memory.
    unsafe extern "C" {
        #[link_name = "get-limit"]
        pub safe fn get_limit(id: u32) -> u32;
        #[link_name = "request-length"]
        pub safe fn request_length() -> u32;
        #[link_name = "request-word"]
        pub safe fn request_word(index: u32) -> u64;
        #[link_name = "begin-call"]
        pub safe fn begin_call(operation: u32, length: u32) -> u32;
        #[link_name = "push-call-chunk"]
        pub safe fn push_call_chunk(a: u64, b: u64, c: u64, d: u64) -> u32;
        #[link_name = "end-call"]
        pub safe fn end_call() -> u32;
        #[link_name = "call-response-length"]
        pub safe fn call_response_length() -> u32;
        #[link_name = "call-response-word"]
        pub safe fn call_response_word(index: u32) -> u64;
        #[link_name = "begin-reply"]
        pub safe fn begin_reply(length: u32) -> u32;
        #[link_name = "push-reply-chunk"]
        pub safe fn push_reply_chunk(a: u64, b: u64, c: u64, d: u64) -> u32;
        #[link_name = "end-reply"]
        pub safe fn end_reply() -> u32;
    }
}

/// Outside of a server, such as in the tests of a mod, everything is refused.
#[cfg(not(target_family = "wasm"))]
mod raw {
    use crate::Status;

    const REFUSED: u32 = Status::WrongScope as u32;

    pub const extern "C" fn get_limit(_id: u32) -> u32 {
        u32::MAX
    }
    pub const extern "C" fn request_length() -> u32 {
        0
    }
    pub const extern "C" fn request_word(_index: u32) -> u64 {
        0
    }
    pub const extern "C" fn begin_call(_operation: u32, _length: u32) -> u32 {
        REFUSED
    }
    pub const extern "C" fn push_call_chunk(_a: u64, _b: u64, _c: u64, _d: u64) -> u32 {
        REFUSED
    }
    pub const extern "C" fn end_call() -> u32 {
        REFUSED
    }
    pub const extern "C" fn call_response_length() -> u32 {
        0
    }
    pub const extern "C" fn call_response_word(_index: u32) -> u64 {
        0
    }
    pub const extern "C" fn begin_reply(_length: u32) -> u32 {
        REFUSED
    }
    pub const extern "C" fn push_reply_chunk(_a: u64, _b: u64, _c: u64, _d: u64) -> u32 {
        REFUSED
    }
    pub const extern "C" fn end_reply() -> u32 {
        REFUSED
    }
}

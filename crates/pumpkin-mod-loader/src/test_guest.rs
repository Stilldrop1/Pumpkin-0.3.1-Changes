//! Mods for tests.
use std::fmt::Write;

pub fn text(value: &str) -> Vec<u8> {
    [&(value.len() as u32).to_be_bytes(), value.as_bytes()].concat()
}

/// A mod that declares these things. `on_event` is what it does when it is told or asked
/// something.
pub fn guest(things: &[(u32, Vec<u8>)], on_event: &str) -> Vec<u8> {
    let mut calls = String::new();
    for (operation, data) in things {
        let length = data.len();
        write!(calls, "(if (call $begin (i32.const {operation}) (i32.const {length})) (then (return (i32.const 2))))").unwrap();
        for chunk in data.chunks(32) {
            let mut words = [0; 32];
            words[..chunk.len()].copy_from_slice(chunk);
            calls.push_str("(drop (call $push");
            for word in words.as_chunks::<8>().0 {
                write!(calls, " (i64.const {})", i64::from_be_bytes(*word)).unwrap();
            }
            calls.push_str("))");
        }
        calls.push_str("(if (call $end) (then (return (i32.const 2))))");
    }
    wat::parse_str(format!(
        r#"(component
  (import "pumpkin:mod/invocation@0.2.0" (instance $host
    (export "begin-call" (func (param "operation" u32) (param "length" u32) (result u32)))
    (export "push-call-chunk" (func (param "a" u64) (param "b" u64) (param "c" u64) (param "d" u64) (result u32)))
    (export "end-call" (func (result u32)))
    (export "call-response-word" (func (param "index" u32) (result u64)))
    (export "request-word" (func (param "index" u32) (result u64)))
    (export "begin-reply" (func (param "length" u32) (result u32)))
    (export "push-reply-chunk" (func (param "a" u64) (param "b" u64) (param "c" u64) (param "d" u64) (result u32)))
    (export "end-reply" (func (result u32)))))
  (core func $begin (canon lower (func $host "begin-call")))
  (core func $push (canon lower (func $host "push-call-chunk")))
  (core func $end (canon lower (func $host "end-call")))
  (core func $response (canon lower (func $host "call-response-word")))
  (core func $request (canon lower (func $host "request-word")))
  (core func $begin_reply (canon lower (func $host "begin-reply")))
  (core func $push_reply (canon lower (func $host "push-reply-chunk")))
  (core func $end_reply (canon lower (func $host "end-reply")))
  (core module $code
    (import "host" "begin" (func $begin (param i32 i32) (result i32)))
    (import "host" "push" (func $push (param i64 i64 i64 i64) (result i32)))
    (import "host" "end" (func $end (result i32)))
    (import "host" "response" (func $response (param i32) (result i64)))
    (import "host" "request" (func $request (param i32) (result i64)))
    (import "host" "begin-reply" (func $begin_reply (param i32) (result i32)))
    (import "host" "push-reply" (func $push_reply (param i64 i64 i64 i64) (result i32)))
    (import "host" "end-reply" (func $end_reply (result i32)))
    (func (export "declare") (result i32) {calls} (i32.const 0))
    (func (export "on-event") (result i32) {on_event} (i32.const 0)))
  (core instance $run (instantiate $code (with "host" (instance
    (export "begin" (func $begin)) (export "push" (func $push)) (export "end" (func $end))
    (export "response" (func $response)) (export "request" (func $request)) (export "begin-reply" (func $begin_reply))
    (export "push-reply" (func $push_reply)) (export "end-reply" (func $end_reply))))))
  (func (export "declare") (result u32) (canon lift (core func $run "declare")))
  (func (export "on-event") (result u32) (canon lift (core func $run "on-event")))
  (func (export "on-call") (result u32) (canon lift (core func $run "on-event")))
  (func (export "on-question") (result u32) (canon lift (core func $run "on-event"))))"#
    ))
    .unwrap()
}

//! Runs the code of mods. Every call has limits, and a mod that breaks them is stopped by name.
mod call;

pub use call::{Call, CallLimits, HostOperations, Phase, Status};

use crate::server_plan::PlannedMod;
use std::fmt::Display;
use std::sync::Arc;
use thiserror::Error;
use wasmtime::component::{Component, Instance, Linker};
use wasmtime::{Config, Engine, Store, StoreContextMut, StoreLimits, StoreLimitsBuilder};

/// The interface that mods call the server through.
const INTERFACE: &str = "pumpkin:mod/invocation@0.2.0";

/// What one mod may use.
#[derive(Clone, Copy, Debug)]
pub struct RunLimits {
    /// The amount of work in one call. Wasmtime counts about one for every instruction.
    pub fuel: u64,
    pub memory_bytes: usize,
    pub table_elements: usize,
}

impl Default for RunLimits {
    fn default() -> Self {
        Self {
            fuel: 10_000_000,
            memory_bytes: 64 << 20,
            table_elements: 10_000,
        }
    }
}

#[derive(Debug, Error)]
pub enum RunError {
    #[error("the WebAssembly engine did not start: {0}")]
    Engine(String),
    #[error("{id} did not start: {reason}")]
    Start { id: String, reason: String },
    #[error("{id} was stopped in {export}: {reason}")]
    Stopped {
        id: String,
        export: &'static str,
        reason: String,
    },
    #[error("{id} refused {export}")]
    Denied { id: String, export: &'static str },
    #[error("{id} was stopped earlier and does not run")]
    NotRunning { id: String },
}

struct State {
    limits: StoreLimits,
    call: Option<Call>,
}

/// Starts mods. They share the engine, but no memory.
pub struct Runtime {
    engine: Engine,
    limits: RunLimits,
}

impl Runtime {
    pub fn new(limits: RunLimits) -> Result<Self, RunError> {
        let mut config = Config::new();
        config
            .wasm_component_model(true)
            .consume_fuel(true)
            .wasm_threads(false)
            .shared_memory(false)
            .wasm_gc(false);
        let engine = Engine::new(&config).map_err(|error| RunError::Engine(short(&error)))?;
        Ok(Self { engine, limits })
    }

    pub fn start(&self, planned: &PlannedMod) -> Result<RunningMod, RunError> {
        let id = &planned.manifest().id;
        self.start_component(id, planned.component())
    }

    pub(crate) fn start_component(&self, id: &str, code: &[u8]) -> Result<RunningMod, RunError> {
        let component = Component::new(&self.engine, code).map_err(|error| RunError::Start {
            id: id.to_owned(),
            reason: short(&error),
        })?;
        let (store, instance) = instantiate(id, &component, self.limits)?;
        Ok(RunningMod {
            id: id.to_owned(),
            component,
            limits: self.limits,
            store,
            instance,
            stopped: false,
        })
    }
}

/// A mod with its own memory.
pub struct RunningMod {
    id: String,
    component: Component,
    limits: RunLimits,
    store: Store<State>,
    instance: Instance,
    stopped: bool,
}

impl RunningMod {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether the mod broke a limit or failed, so that it no longer runs.
    #[must_use]
    pub const fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Stops the mod, for example because its answer makes no sense.
    pub const fn stop(&mut self) {
        self.stopped = true;
    }

    /// Starts a stopped mod again. What it kept in its own memory is lost.
    pub fn restart(&mut self) -> Result<(), RunError> {
        self.stopped = true;
        (self.store, self.instance) = instantiate(&self.id, &self.component, self.limits)?;
        self.stopped = false;
        Ok(())
    }

    /// Calls the mod with `request` and returns its answer. The mod can use `host` meanwhile.
    pub fn call(
        &mut self,
        phase: Phase,
        request: Vec<u8>,
        limits: CallLimits,
        host: Arc<dyn HostOperations>,
    ) -> Result<Option<Vec<u8>>, RunError> {
        if self.stopped {
            return Err(RunError::NotRunning {
                id: self.id.clone(),
            });
        }
        match self.run(phase, request, limits, host) {
            Ok(reply) => Ok(reply),
            Err(None) => Err(RunError::Denied {
                id: self.id.clone(),
                export: phase.export,
            }),
            Err(Some(reason)) => {
                self.stopped = true;
                Err(RunError::Stopped {
                    id: self.id.clone(),
                    export: phase.export,
                    reason,
                })
            }
        }
    }

    /// The error is the reason to stop the mod, or nothing if it only refused.
    fn run(
        &mut self,
        phase: Phase,
        request: Vec<u8>,
        limits: CallLimits,
        host: Arc<dyn HostOperations>,
    ) -> Result<Option<Vec<u8>>, Option<String>> {
        let stop = |error: wasmtime::Error| Some(short(&error));
        let call =
            Call::new(phase, request, limits, host).map_err(|status| Some(short(&status)))?;
        let function = self
            .instance
            .get_typed_func::<(), (u32,)>(&mut self.store, phase.export)
            .map_err(stop)?;
        self.store.set_fuel(self.limits.fuel).map_err(stop)?;
        self.store.data_mut().call = Some(call);
        let result = function.call(&mut self.store, ());
        let call = self.store.data_mut().call.take();
        let (status,) = result.map_err(stop)?;
        call.map_or(Ok(None), |call| call.finish(status))
            .map_err(|status| (status != Status::Denied).then(|| short(&status)))
    }
}

fn instantiate(
    id: &str,
    component: &Component,
    limits: RunLimits,
) -> Result<(Store<State>, Instance), RunError> {
    let failed = |error: wasmtime::Error| RunError::Start {
        id: id.to_owned(),
        reason: short(&error),
    };
    let engine = component.engine();
    let state = State {
        limits: StoreLimitsBuilder::new()
            .memory_size(limits.memory_bytes)
            .table_elements(limits.table_elements)
            .instances(32)
            .tables(1)
            .memories(1)
            .trap_on_grow_failure(true)
            .build(),
        call: None,
    };
    let mut store = Store::new(engine, state);
    store.limiter(|state| &mut state.limits);
    store.set_fuel(limits.fuel).map_err(failed)?;
    let mut linker = Linker::new(engine);
    link(&mut linker).map_err(failed)?;
    let instance = linker.instantiate(&mut store, component).map_err(failed)?;
    Ok((store, instance))
}

/// The first line of an error, for a log that a mod can not fill.
fn short(error: &impl Display) -> String {
    format!("{error:#}")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(512)
        .collect()
}

fn active<'a>(context: &'a mut StoreContextMut<'_, State>) -> wasmtime::Result<&'a mut Call> {
    let call = context.data_mut().call.as_mut();
    call.filter(|call| call.calls_left() > 0)
        .ok_or_else(|| wasmtime::Error::msg("the mod called the server too often or too late"))
}

/// Lets mods read the request, call the server and write an answer.
fn link(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    type Context<'a> = StoreContextMut<'a, State>;
    type Words = (u64, u64, u64, u64);
    fn refused(status: Status) -> wasmtime::Error {
        wasmtime::Error::msg(status)
    }
    let mut host = linker.instance(INTERFACE)?;
    host.func_wrap("get-limit", |mut c: Context<'_>, (id,): (u32,)| {
        Ok((active(&mut c)?.limit(id).map_err(refused)?,))
    })?;
    host.func_wrap("request-length", |mut c: Context<'_>, (): ()| {
        Ok((active(&mut c)?.request_length().map_err(refused)?,))
    })?;
    host.func_wrap("request-word", |mut c: Context<'_>, (index,): (u32,)| {
        Ok((active(&mut c)?.request_word(index).map_err(refused)?,))
    })?;
    host.func_wrap("call-response-length", |mut c: Context<'_>, (): ()| {
        Ok((active(&mut c)?.response_length().map_err(refused)?,))
    })?;
    host.func_wrap(
        "call-response-word",
        |mut c: Context<'_>, (index,): (u32,)| {
            Ok((active(&mut c)?.response_word(index).map_err(refused)?,))
        },
    )?;
    host.func_wrap(
        "begin-call",
        |mut c: Context<'_>, (operation, length): (u32, u32)| {
            Ok((active(&mut c)?.begin_call(operation, length) as u32,))
        },
    )?;
    host.func_wrap("push-call-chunk", |mut c: Context<'_>, words: Words| {
        Ok((active(&mut c)?.push_call(words.into()) as u32,))
    })?;
    host.func_wrap("end-call", |mut c: Context<'_>, (): ()| {
        Ok((active(&mut c)?.end_call() as u32,))
    })?;
    host.func_wrap("begin-reply", |mut c: Context<'_>, (length,): (u32,)| {
        Ok((active(&mut c)?.begin_reply(length) as u32,))
    })?;
    host.func_wrap("push-reply-chunk", |mut c: Context<'_>, words: Words| {
        Ok((active(&mut c)?.push_reply(words.into()) as u32,))
    })?;
    host.func_wrap("end-reply", |mut c: Context<'_>, (): ()| {
        Ok((active(&mut c)?.end_reply() as u32,))
    })
}

#[cfg(test)]
mod tests {
    use super::{CallLimits, HostOperations, Phase, RunLimits, Runtime, Status};
    use std::sync::Arc;

    /// `echo` answers with what operation 1 makes of the request, and `hang` never ends.
    const GUEST: &str = r#"(component
  (import "pumpkin:mod/invocation@0.2.0" (instance $host
    (export "request-word" (func (param "index" u32) (result u64)))
    (export "begin-call" (func (param "operation" u32) (param "length" u32) (result u32)))
    (export "push-call-chunk" (func (param "a" u64) (param "b" u64) (param "c" u64) (param "d" u64) (result u32)))
    (export "end-call" (func (result u32)))
    (export "call-response-word" (func (param "index" u32) (result u64)))
    (export "begin-reply" (func (param "length" u32) (result u32)))
    (export "push-reply-chunk" (func (param "a" u64) (param "b" u64) (param "c" u64) (param "d" u64) (result u32)))
    (export "end-reply" (func (result u32)))))
  (core func $request (canon lower (func $host "request-word")))
  (core func $begin (canon lower (func $host "begin-call")))
  (core func $push (canon lower (func $host "push-call-chunk")))
  (core func $end (canon lower (func $host "end-call")))
  (core func $response (canon lower (func $host "call-response-word")))
  (core func $begin_reply (canon lower (func $host "begin-reply")))
  (core func $push_reply (canon lower (func $host "push-reply-chunk")))
  (core func $end_reply (canon lower (func $host "end-reply")))
  (core module $code
    (import "host" "request" (func $request (param i32) (result i64)))
    (import "host" "begin" (func $begin (param i32 i32) (result i32)))
    (import "host" "push" (func $push (param i64 i64 i64 i64) (result i32)))
    (import "host" "end" (func $end (result i32)))
    (import "host" "response" (func $response (param i32) (result i64)))
    (import "host" "begin-reply" (func $begin_reply (param i32) (result i32)))
    (import "host" "push-reply" (func $push_reply (param i64 i64 i64 i64) (result i32)))
    (import "host" "end-reply" (func $end_reply (result i32)))
    (func (export "echo") (result i32)
      (if (call $begin (i32.const 1) (i32.const 8)) (then (return (i32.const 1))))
      (drop (call $push (call $request (i32.const 0)) (i64.const 0) (i64.const 0) (i64.const 0)))
      (drop (call $end))
      (drop (call $begin_reply (i32.const 8)))
      (drop (call $push_reply (call $response (i32.const 0)) (i64.const 0) (i64.const 0) (i64.const 0)))
      (call $end_reply))
    (func (export "hang") (result i32) (loop $again (br $again)) (unreachable)))
  (core instance $run (instantiate $code (with "host" (instance
    (export "request" (func $request))
    (export "begin" (func $begin))
    (export "push" (func $push))
    (export "end" (func $end))
    (export "response" (func $response))
    (export "begin-reply" (func $begin_reply))
    (export "push-reply" (func $push_reply))
    (export "end-reply" (func $end_reply))))))
  (func (export "echo") (result u32) (canon lift (core func $run "echo")))
  (func (export "hang") (result u32) (canon lift (core func $run "hang"))))"#;

    struct Upper;
    impl HostOperations for Upper {
        fn call(&self, _: u32, request: &[u8], _: usize) -> Result<Vec<u8>, Status> {
            Ok(request.to_ascii_uppercase())
        }
    }

    #[test]
    fn a_mod_that_never_ends_is_stopped_by_name_and_others_go_on() {
        let echo = Phase {
            export: "echo",
            operations: &[1..=1, 4..=5],
            replies: true,
        };
        let hang = Phase {
            export: "hang",
            ..echo
        };
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        let code = wat::parse_str(GUEST).unwrap();
        let mut lamps = runtime.start_component("lamps", &code).unwrap();
        let mut wires = runtime.start_component("wires", &code).unwrap();
        let limits = CallLimits::default();
        let request = || b"redstone".to_vec();

        let error = lamps
            .call(hang, request(), limits, Arc::new(Upper))
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("lamps was stopped in hang"), "{error}");
        assert!(lamps.is_stopped());
        assert!(
            lamps
                .call(echo, request(), limits, Arc::new(Upper))
                .is_err()
        );

        let answer = Some(b"REDSTONE".to_vec());
        let reply = wires.call(echo, request(), limits, Arc::new(Upper));
        assert_eq!(reply.unwrap(), answer);
        lamps.restart().unwrap();
        let reply = lamps.call(echo, request(), limits, Arc::new(Upper));
        assert_eq!(reply.unwrap(), answer);

        let closed = Phase {
            operations: &[],
            ..echo
        };
        let refused = wires.call(closed, request(), limits, Arc::new(Upper));
        assert_eq!(refused.unwrap_err().to_string(), "wires refused echo");
        assert!(!wires.is_stopped());
    }
}

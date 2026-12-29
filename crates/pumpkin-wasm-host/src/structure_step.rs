//! Runs the code of mods for the blocks of structures.
//!
//! The code is a plain module that uses nothing of the server and has the function
//! `process(config: i32, x: i32, y: i32, z: i32, block: i32, place: i32, random: i64) -> i32`.
use crossbeam::queue::SegQueue;
use pumpkin_world::generation::structure::template::own_step::{OwnProcessor, OwnStep};
use std::sync::atomic::{AtomicBool, Ordering};
use wasmtime::{
    Config, Engine, Error, Linker, Module, Result, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

/// How much the code can do for one block. A structure has up to about a hundred thousand.
const FUEL: u64 = 100_000;
/// How much memory the code can have.
const MEMORY: usize = 1024 * 1024;

type Process = TypedFunc<(i32, i32, i32, i32, i32, i32, i64), i32>;

struct Copy {
    store: Store<StoreLimits>,
    process: Process,
}

pub struct StructureStep {
    name: String,
    engine: Engine,
    module: Module,
    /// The copies that no thread uses now.
    idle: SegQueue<Copy>,
    failed: AtomicBool,
}

impl std::fmt::Debug for StructureStep {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("StructureStep").field(&self.name).finish()
    }
}

impl StructureStep {
    /// Fails if the code can not be used.
    pub fn new(name: String, code: &[u8]) -> Result<Self> {
        let mut config = Config::new();
        config.consume_fuel(true).wasm_threads(false);
        let engine = Engine::new(&config)?;
        let step = Self {
            name,
            module: Module::new(&engine, code)?,
            engine,
            idle: SegQueue::new(),
            failed: AtomicBool::new(false),
        };
        step.idle.push(step.copy()?);
        Ok(step)
    }

    fn copy(&self) -> Result<Copy> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY)
            .table_elements(10_000)
            .build();
        let mut store = Store::new(&self.engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL)?;
        let made = Linker::new(&self.engine).instantiate(&mut store, &self.module)?;
        let process = made.get_typed_func(&mut store, "process")?;
        Ok(Copy { store, process })
    }

    fn run(&self, step: OwnStep) -> Result<i32> {
        let mut copy = self.idle.pop().map_or_else(|| self.copy(), Ok)?;
        copy.store.set_fuel(FUEL)?;
        let place = step.position;
        let data = (
            step.config,
            place.x,
            place.y,
            place.z,
            step.block,
            step.place,
            step.random,
        );
        let choice = copy.process.call(&mut copy.store, data)?;
        self.idle.push(copy);
        Ok(choice)
    }

    fn give_up(&self, error: &Error) {
        if !self.failed.swap(true, Ordering::Relaxed) {
            tracing::error!(
                "The structure step {} failed and is left out from now on: {error:#}",
                self.name
            );
        }
    }
}

impl OwnProcessor for StructureStep {
    fn choose(&self, step: OwnStep) -> i32 {
        if self.failed.load(Ordering::Relaxed) {
            return -1;
        }
        self.run(step).unwrap_or_else(|error| {
            self.give_up(&error);
            -1
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_util::math::vector3::Vector3;

    #[test]
    fn code_that_takes_too_long_is_left_out() -> Result<()> {
        // It answers with the config, and never ends for block 7.
        let code = r#"(module (func (export "process")
            (param i32 i32 i32 i32 i32 i32 i64) (result i32)
            (if (i32.eq (local.get 4) (i32.const 7)) (then (loop $spin (br $spin))))
            (local.get 0)))"#;
        let code = StructureStep::new("lamps:slow".to_owned(), code.as_bytes())?;
        let choose = |block| {
            code.choose(OwnStep {
                config: 5,
                position: Vector3::new(1, 2, 3),
                block,
                place: -1,
                random: 0,
            })
        };
        assert_eq!(choose(0), 5);
        assert_eq!(choose(7), -1);
        assert_eq!(choose(0), -1);
        assert!(StructureStep::new("lamps:none".to_owned(), b"(module)").is_err());
        Ok(())
    }
}

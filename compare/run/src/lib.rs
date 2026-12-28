//! Runs translated functions and the interpreter side by side. See ../../README.md.

use conquest_cpu::{Cpu, GuestFn};

/// One line of functions.tsv.
pub struct Function {
    pub va: u32,
    pub run: GuestFn,
    pub module: u8,
    pub into: u32,
    pub writes: u32,
    pub wanted: u32,
    pub flags_in: u32,
    pub flags_out: u32,
    /// None if unknown.
    pub pops: Option<u32>,
    pub traits: String,
    pub name: String,
    /// Start and end of each basic block.
    pub blocks: Vec<(u32, u32)>,
    /// Jumps that count as a call and a return: from, to (None: through a pointer).
    pub tails: Vec<(u32, Option<u32>)>,
    pub tables: Vec<(u32, u32)>,
}

/// What translated code does that the engine has to answer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    /// Direct call or tail call; the return address is at [c.esp].
    Call { to: u32, run: GuestFn },
    /// Call or jump through a pointer.
    Indirect { to: u32, from: Option<u32> },
}
pub enum Answer {
    /// The stand-in has changed `Cpu`; go on.
    Done,
    /// Really run it.
    Enter,
}
/// How a run of translated code ended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ending {
    Returned,
    /// Memory access outside what is mapped, or to read-only memory.
    Fault { at: u32, write: bool },
    Divide,
    /// Translated code called `stop`, `bad_switch`, `unsupported` or `returned_from_noreturn` with this address.
    Stop(u32),
    BadSwitch(u32),
    Unsupported(u32),
    ReturnedFromNoreturn(u32),
    /// The engine ended the run from inside an event.
    Quit,
    /// Ran longer than allowed.
    Hang,
    /// Any other exception, with its code.
    Other(u32),
}
pub trait Engine {
    /// Called on the host's stack in the middle of a run.
    fn event(&mut self, c: &mut Cpu, e: Event) -> Answer;
}

pub mod engine;
pub mod native;

/// Entry point of the generated program.
pub fn main(functions: &'static [(u32, GuestFn)]) {
    native::start(functions, engine::shard)
}

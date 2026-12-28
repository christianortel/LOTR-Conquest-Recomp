# Whole-function comparison

Runs every translated function and, from the same starting state, the original
machine code in an interpreter that shares nothing with the translator. Any
difference in memory, registers, calls or ending is a mistake in the
translator, in the Rust compiler's output, or in the interpreter.

`conformance` (../check.sh) already proves single instructions. This proves what
lies between them: blocks and loops, jump tables, which registers a function
gets, changes and returns (`../crates/recompiler/src/regs.rs`), flags, stack.

## Parts (each its own crate, so they build independently)

| Crate | Content |
|---|---|
| `base` | state, memory, origins (finished; ask before changing it) |
| `int` | `pub fn step(m: &mut Machine, i: &Instruction) -> Run<Flow>`: everything but x87, MMX and SSE |
| `x87` | `pub fn step(m: &mut Machine, i: &Instruction) -> Run<()>` |
| `simd` | `pub fn step(m: &mut Machine, i: &Instruction) -> Run<()>`: MMX, SSE, SSE2 (and SSE3 if the game has any) |
| `run` | `native.rs`: the process and the translated side; `engine.rs`: inputs, both runs, comparison, report |

No part may use `conquest-cpu` for the meaning of an instruction. Only `run`
links it, because translated code needs its `Cpu`.

## One level at a time

A function is tested alone. Calls do not enter the callee; a stand-in plays it,
the same way on both sides, according to what the translator believes about the
callee ("contract"). As every function is also tested for keeping to its own
contract, all of them together are covered. Exceptions: callees marked `D`
(run-time helpers such as `_chkstk` or `__EH_prolog3`, which change the caller's
stack or frame) really run on both sides.

Bits of register sets: 0-7 eax ecx edx ebx esp ebp esi edi, 8-15 xmm0-7, 16-23 mm0-7.
For a function f: `into` = what it may take from its caller, `writes` = what may
differ afterwards, `wanted` = what callers may look at afterwards.

- At f's start registers outside `into` hold different garbage on the two sides.
- At a call to g: registers in g's `into`, esp, the return address and the
  words at [esp+4..] that g pops must be equal on both sides. Then the stand-in sets registers in
  `writes & wanted` to the same new values on both sides, those in `writes` but not `wanted` to
  *different* garbage, leaves all others alone (ebx, ebp, esi and edi mostly come back unchanged), may write words through pointer arguments, may push
  st0, sets the flags in `flags_out` equally, and adds 4 + pops to esp.
- Calls through pointers: `into` 0x0707ff, `writes` everything, but ebx ebp esi edi keep their values;
  eax ecx edx xmm0 mm0 get equal new values, the rest different garbage. The number of argument bytes popped
  is unknown: it is chosen by the input, equally on both sides (0, 4, 8, 12 ...).
- At f's return: esp, return address, registers in `writes & wanted`, flags in `flags_out`, x87 stack
  (top, the live slots), control word, direction flag and all memory outside the dead part of the stack must be
  equal; registers outside `writes` must have kept their starting values in the interpreter.

Memory is compared not only at returns but also where a case ends early: at a fault (the fault's address must
be the same), a trap, a division error and a call that does not return.

Two NaNs count as equal (the compiler may swap the operands of an addition), but only in words that the
original stored with a float instruction, and only with evidence: the difference goes away when the case is
repeated with a single NaN, or both words are NaNs. Jump tables are read from the patched image, as in the port.

A line `NOTE va kind ...` is a difference that was judged harmless and does not change the exit code: a read
the translation leaves out and nobody uses (`read`), rubbish that a function called through a pointer leaves
in a register (`register`), two NaNs (`NaN`), an operand that is not aligned where the original would crash
(`not aligned`). Read the `not aligned` ones: there the tool does not check that the translation's value is a
NaN too.

A line `TABLE va name how-often case detail` says that the original took other bytes off the stack than the
tables say, or did not give back ebx, ebp, esi or edi. It concerns the tables, not the translation.

Limits: in a full run about 10 % of the edges between blocks are never reached, and of planted mistakes the
tool finds about 84 % (most of the rest change nothing). OK for a function means that no compared case
differed, not that every path is proved.

## Files from the recompiler: `conquest-recompiler compare <out> <parts> <exe> <ghidra> [<dll> <ghidra>]`

`<out>/codeNNN/`: the crates `lift` writes, but each direct call `f_XXXXXXXX(c)` / `o_XXXXXXXX(c)` reads
`via(c, 0xXXXXXXXX, f_XXXXXXXX)`, and each function that can be left by an exception runs without `resumable`.
`<out>/compare/`: `main.rs` with `static FUNCTIONS: &[(u32, GuestFn)]` (for wrapped functions the original, `o_...`)
and `fn main() { run::main(FUNCTIONS) }`. `<out>/Cargo.toml` as in `lift`, `/BASE:0x43000000` etc. but a console program.
`<out>/image-0.bin`, `image-1.bin`: each module's mapped image *with* the patches from `crates/mods/*.txt`; code is
fetched from it, data accesses go to the unpatched image, as in the port.
`<out>/compare/calls.tsv`: address of a call, bytes it takes off the stack in decimal, `known` or `guess`.
`<out>/functions.tsv`, one line per function, tab-separated, hex without prefix unless noted:

    va module into writes wanted flags_in flags_out pops traits name blocks tails tables

- flags: bits 1 CF, 4 PF, 40 ZF, 80 SF, 800 OF (positions in EFLAGS)
- pops: decimal number of argument bytes removed by its `ret`, resolved through tail calls; `?` if unknown or not always the same
- traits, letters or `-`: `R` real (not data mistaken for code, as `lift` reports), `P` its address is stored somewhere, `N` never returns,
  `X` leaves flags or registers to an exception handler (was `resumable`), `W` wrapped or patched, `D` must really run (see above)
- blocks: comma-separated starts of its basic blocks with their end `start-end`
- tails: comma-separated `from>to` for each jump that the translator treats as a call to another function followed by a return
  (`to` is `?` for a jump through a pointer)
- tables: comma-separated `at:count` for each jump table, with the address of the jump and the number of accepted indexes

## Where things are in the process

The game's modules at their own addresses (Conquest.exe 0x400000, binkw32.dll where `lift` places it), mapped like
`../crates/runtime/src/start.rs` does it, including the parent process that reserves the range. Arena for pointers: 1 MiB,
guest stack: 256 KiB with unmapped pages around it.

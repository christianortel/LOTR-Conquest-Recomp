//! The handful of Win32 declarations the runtime itself needs.
#![allow(non_snake_case, non_camel_case_types)]
use core::ffi::c_void;

pub type P = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryInfo { pub base: u32, pub alloc_base: u32, pub alloc_protect: u32, pub size: u32, pub state: u32, pub protect: u32, pub kind: u32 }

#[repr(C)]
pub struct ExceptionRecord { pub code: u32, pub flags: u32, pub next: *mut ExceptionRecord, pub address: u32, pub count: u32, pub info: [u32; 15] }
#[repr(C)]
pub struct ExceptionPointers { pub record: *mut ExceptionRecord, pub context: *mut u32 }

/// Indexes into the x86 CONTEXT structure, in 32-bit words.
pub mod ctx {
    pub const EAX: usize = 0xb0 / 4;
    pub const EIP: usize = 0xb8 / 4;
}

#[repr(C)]
pub struct StartupInfo { pub cb: u32, pub rest: [u32; 16] }
#[repr(C)]
pub struct ProcessInfo { pub process: P, pub thread: P, pub pid: u32, pub tid: u32 }

pub const COMMIT_RESERVE: u32 = 0x3000;
pub const PAGE_READONLY: u32 = 2;
pub const PAGE_READWRITE: u32 = 4;
pub const PAGE_NOACCESS: u32 = 1;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn QueryPerformanceCounter(n: *mut u64) -> i32;
    pub fn QueryPerformanceFrequency(n: *mut u64) -> i32;
    pub fn VirtualAlloc(a: u32, n: u32, t: u32, p: u32) -> u32;
    pub fn VirtualFree(a: u32, n: u32, t: u32) -> i32;
    pub fn VirtualAllocEx(h: P, a: u32, n: u32, t: u32, p: u32) -> u32;
    pub fn VirtualQueryEx(h: P, a: u32, i: *mut MemoryInfo, n: u32) -> u32;
    pub fn VirtualProtect(a: u32, n: u32, p: u32, old: *mut u32) -> i32;
    pub fn VirtualQuery(a: u32, i: *mut MemoryInfo, n: u32) -> u32;
    pub fn GetCommandLineW() -> *mut u16;
    pub fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: P, ta: P, inherit: i32, flags: u32, env: P, dir: *const u16, si: *const StartupInfo, pi: *mut ProcessInfo) -> i32;
    pub fn ResumeThread(h: P) -> u32;
    pub fn TerminateProcess(h: P, code: u32) -> i32;
    pub fn WaitForSingleObject(h: P, ms: u32) -> u32;
    pub fn GetExitCodeProcess(h: P, code: *mut u32) -> i32;
    pub fn GetCurrentProcess() -> P;
    pub fn GetCurrentThreadId() -> u32;
    pub fn OpenThread(access: u32, inherit: i32, id: u32) -> u32;
    pub fn CloseHandle(h: u32) -> i32;
    pub fn GetLastError() -> u32;
    pub fn SetThreadExecutionState(flags: u32) -> u32;
    pub fn SetLastError(e: u32);
    pub fn CreateJobObjectW(a: P, n: *const u16) -> P;
    pub fn SetInformationJobObject(j: P, class: u32, info: *const c_void, n: u32) -> i32;
    pub fn AssignProcessToJobObject(j: P, p: P) -> i32;
    pub fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*mut ExceptionPointers) -> i32) -> P;
    pub fn SetUnhandledExceptionFilter(f: Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>) -> P;
    pub fn LoadLibraryA(n: *const u8) -> u32;
    pub fn GetProcAddress(m: u32, n: *const u8) -> u32;
    pub fn GetModuleHandleA(n: *const u8) -> u32;
    pub fn GetModuleHandleExA(flags: u32, a: u32, m: *mut u32) -> i32;
    pub fn GetModuleFileNameA(m: u32, b: *mut u8, n: u32) -> u32;
    pub fn GetModuleFileNameW(m: u32, b: *mut u16, n: u32) -> u32;
    pub fn CreateFileA(n: *const u8, access: u32, share: u32, sa: P, disp: u32, flags: u32, t: P) -> u32;
    pub fn DeleteFileA(n: *const u8) -> i32;
    pub fn MoveFileA(a: *const u8, b: *const u8) -> i32;
    pub fn CreateDirectoryA(n: *const u8, sa: P) -> i32;
    pub fn GetFileAttributesA(n: *const u8) -> u32;
    pub fn FindFirstFileA(n: *const u8, d: P) -> u32;
    pub fn FindResourceA(m: u32, n: u32, t: u32) -> u32;
    pub fn FindResourceExA(m: u32, t: u32, n: u32, l: u16) -> u32;
    pub fn LoadResource(m: u32, r: u32) -> u32;
    pub fn ExitProcess(code: u32) -> !;
}

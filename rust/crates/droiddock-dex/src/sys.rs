//! Host system layer: the "Bionic shim" surface.
//!
//! Android code expects a handful of kernel-backed services. This module is the
//! single place where those are answered by the host, so the rest of the runtime
//! never calls an OS API directly. Linux and Windows implementations sit behind
//! the same trait, which is what makes the loader and the interpreter portable.

use std::io::Write;

pub trait Sys {
    /// Reserve anonymous read/write memory, executable permission added later.
    fn alloc_rw(&self, len: usize) -> Result<*mut u8, String>;
    /// Change protection of a previously allocated region.
    fn protect(&self, ptr: *mut u8, len: usize, exec: bool, write: bool) -> Result<(), String>;
    /// Release a region obtained from alloc_rw.
    fn free(&self, ptr: *mut u8, len: usize);
    /// Monotonic clock in nanoseconds, the source for clock_gettime.
    fn monotonic_ns(&self) -> u64;
    /// Write to the runtime's stdout, the source for write(1, ...).
    fn write_out(&self, bytes: &[u8]);
    fn name(&self) -> &'static str;
}

pub struct HostSys;

#[cfg(unix)]
mod imp {
    use super::Sys;
    use std::ffi::c_void;
    use std::io::Write;

    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64)
            -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
        fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
    }

    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    const PROT_NONE: i32 = 0;
    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const PROT_EXEC: i32 = 4;
    const MAP_PRIVATE: i32 = 0x02;
    const MAP_ANONYMOUS: i32 = 0x20;
    const CLOCK_MONOTONIC: i32 = 1;

    impl Sys for super::HostSys {
        fn alloc_rw(&self, len: usize) -> Result<*mut u8, String> {
            let p = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    len,
                    PROT_READ | PROT_WRITE,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if p as isize == -1 {
                Err("mmap failed".into())
            } else {
                Ok(p as *mut u8)
            }
        }

        fn protect(&self, ptr: *mut u8, len: usize, exec: bool, write: bool) -> Result<(), String> {
            let mut prot = PROT_READ;
            if write {
                prot |= PROT_WRITE;
            }
            if exec {
                prot |= PROT_EXEC;
            }
            let rc = unsafe { mprotect(ptr as *mut c_void, len, prot) };
            if rc != 0 {
                Err("mprotect failed".into())
            } else {
                Ok(())
            }
        }

        fn free(&self, ptr: *mut u8, len: usize) {
            unsafe {
                munmap(ptr as *mut c_void, len);
            }
        }

        fn monotonic_ns(&self) -> u64 {
            let mut ts = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            unsafe {
                clock_gettime(CLOCK_MONOTONIC, &mut ts);
            }
            (ts.tv_sec as u64) * 1_000_000_000 + ts.tv_nsec as u64
        }

        fn write_out(&self, bytes: &[u8]) {
            let _ = std::io::stdout().write_all(bytes);
        }

        fn name(&self) -> &'static str {
            "linux"
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Sys;
    use std::ffi::c_void;
    use std::io::Write;

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(addr: *mut c_void, size: usize, ty: u32) -> i32;
        fn VirtualProtect(addr: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
        fn QueryPerformanceCounter(count: *mut i64) -> i32;
        fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
    }

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 0x04;
    const PAGE_EXECUTE_READ: u32 = 0x20;

    impl Sys for super::HostSys {
        fn alloc_rw(&self, len: usize) -> Result<*mut u8, String> {
            let p = unsafe {
                VirtualAlloc(
                    std::ptr::null_mut(),
                    len,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if p.is_null() {
                Err("VirtualAlloc failed".into())
            } else {
                Ok(p as *mut u8)
            }
        }

        fn protect(&self, ptr: *mut u8, len: usize, exec: bool, _write: bool) -> Result<(), String> {
            let prot = if exec { PAGE_EXECUTE_READ } else { PAGE_READWRITE };
            let mut old: u32 = 0;
            let rc = unsafe { VirtualProtect(ptr as *mut c_void, len, prot, &mut old) };
            if rc == 0 {
                Err("VirtualProtect failed".into())
            } else {
                Ok(())
            }
        }

        fn free(&self, ptr: *mut u8, _len: usize) {
            unsafe {
                VirtualFree(ptr as *mut c_void, 0, MEM_RELEASE);
            }
        }

        fn monotonic_ns(&self) -> u64 {
            let mut c: i64 = 0;
            let mut f: i64 = 0;
            unsafe {
                QueryPerformanceCounter(&mut c);
                QueryPerformanceFrequency(&mut f);
            }
            if f == 0 {
                0
            } else {
                ((c as u128 * 1_000_000_000u128) / f as u128) as u64
            }
        }

        fn write_out(&self, bytes: &[u8]) {
            let _ = std::io::stdout().write_all(bytes);
        }

        fn name(&self) -> &'static str {
            "windows"
        }
    }
}

impl HostSys {
    pub fn new() -> Self {
        HostSys
    }
}

impl Default for HostSys {
    fn default() -> Self {
        HostSys::new()
    }
}

//! The C runtime functions that a WASI host or the libc's own malloc would otherwise supply, for
//! Skia compiled by the WASI SDK and linked into a `wasm32-unknown-unknown` module.
//!
//! `build.rs` links the WASI SDK's libc (wasi-libc) and libc++. wasi-libc imports the functions of
//! WASI preview 1 from the module `wasi_snapshot_preview1`, which a browser does not have. It
//! declares each of them as `__imported_wasi_snapshot_preview1_<name>`, and the linker binds such a
//! declaration to a definition of the same name, so the functions below replace the imports.
//! An application that supplies them itself sets `SKIA_WASM_NO_LIBC`.

use std::alloc::{Layout, alloc, alloc_zeroed, dealloc};
use std::ffi::{c_int, c_void};
use std::ptr::null_mut;

/// Every block starts with a header: its layout size and the offset of the user pointer.
const HEADER: usize = 16;

unsafe fn allocate(size: usize, align: usize, zeroed: bool) -> *mut c_void {
    let offset = align.max(HEADER);
    let Ok(layout) = Layout::from_size_align(size + offset, offset) else {
        return null_mut();
    };
    let base = unsafe {
        if zeroed {
            alloc_zeroed(layout)
        } else {
            alloc(layout)
        }
    };
    if base.is_null() {
        return null_mut();
    }
    unsafe {
        let user = base.add(offset);
        let header = user.sub(HEADER) as *mut usize;
        header.write(layout.size());
        header.add(1).write(offset);
        user.cast()
    }
}

/// The layout and base pointer of the block whose user pointer is `ptr`.
unsafe fn block(ptr: *mut c_void) -> (*mut u8, Layout) {
    unsafe {
        let header = (ptr as *mut u8).sub(HEADER) as *const usize;
        let (size, offset) = (header.read(), header.add(1).read());
        (
            (ptr as *mut u8).sub(offset),
            Layout::from_size_align_unchecked(size, offset),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    unsafe { allocate(size, HEADER, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn calloc(count: usize, size: usize) -> *mut c_void {
    match count.checked_mul(size) {
        Some(total) => unsafe { allocate(total, HEADER, true) },
        None => null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe {
            let (base, layout) = block(ptr);
            dealloc(base, layout);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    if ptr.is_null() {
        return unsafe { malloc(size) };
    }
    unsafe {
        let (_, layout) = block(ptr);
        let old_size = layout.size() - layout.align();
        let new = allocate(size, layout.align(), false);
        if !new.is_null() {
            std::ptr::copy_nonoverlapping(ptr as *const u8, new as *mut u8, old_size.min(size));
            free(ptr);
        }
        new
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aligned_alloc(align: usize, size: usize) -> *mut c_void {
    unsafe { allocate(size, align, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> c_int {
    let ptr = unsafe { allocate(size, align, false) };
    if ptr.is_null() {
        return 48; // ENOMEM in wasi-libc.
    }
    unsafe { out.write(ptr) };
    0
}

// wasi-libc's locale and `atexit` functions call the allocator under these names. Without them,
// the linker would add wasi-libc's own allocator, whose `malloc` clashes with the one above.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __libc_malloc(size: usize) -> *mut c_void {
    unsafe { malloc(size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __libc_calloc(count: usize, size: usize) -> *mut c_void {
    unsafe { calloc(count, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __libc_free(ptr: *mut c_void) {
    unsafe { free(ptr) }
}

// POSIX semaphores, which wasi-libc lacks without threads, for `SkSemaphore`. The module has one
// thread, so a semaphore is a counter in the first word of `sem_t`. A wait that finds the counter
// at zero would block forever, because no other thread can post.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sem_init(sem: *mut c_int, _shared: c_int, value: u32) -> c_int {
    unsafe { sem.write(value as c_int) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sem_destroy(_sem: *mut c_int) -> c_int {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sem_post(sem: *mut c_int) -> c_int {
    unsafe { sem.write(sem.read() + 1) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sem_wait(sem: *mut c_int) -> c_int {
    unsafe {
        let count = sem.read();
        if count == 0 {
            panic!("sem_wait would block forever: the module has a single thread");
        }
        sem.write(count - 1);
    }
    0
}

// WASI preview 1. Skia only writes diagnostics, so there are no files, the environment is empty,
// and both output streams go to the console. Every function returns a WASI error number.

const SUCCESS: i32 = 0;
const EBADF: i32 = 8;
const ENOTCAPABLE: i32 = 76;
const ENOSYS: i32 = 52;
const ESPIPE: i32 = 70;

#[repr(C)]
pub struct CioVec {
    buf: *const u8,
    len: usize,
}

/// The file type of the standard streams, a character device, which makes stdout line buffered.
const FILETYPE_CHARACTER_DEVICE: u8 = 2;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_write(
    fd: i32,
    iovs: *const CioVec,
    iovs_len: usize,
    nwritten: *mut usize,
) -> i32 {
    if fd != 1 && fd != 2 {
        return EBADF;
    }
    let mut text = Vec::new();
    unsafe {
        for iov in std::slice::from_raw_parts(iovs, iovs_len) {
            // musl passes an empty buffer as a null pointer, which `from_raw_parts` rejects.
            if iov.len != 0 {
                text.extend_from_slice(std::slice::from_raw_parts(iov.buf, iov.len));
            }
        }
        nwritten.write(text.len());
    }
    let text = String::from_utf8_lossy(&text);
    let text = text.trim_end();
    if !text.is_empty() {
        web_sys::console::log_1(&format!("[skia fd {fd}] {text}").into());
    }
    SUCCESS
}

/// Describes the standard streams as character devices. The layout is WASI's `fdstat`: the file
/// type in the first byte, then flags and rights, 24 bytes in all.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_fdstat_get(
    fd: i32,
    stat: *mut u8,
) -> i32 {
    if !(0..=2).contains(&fd) {
        return EBADF;
    }
    unsafe {
        stat.write_bytes(0, 24);
        stat.write(FILETYPE_CHARACTER_DEVICE);
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_close(_fd: i32) -> i32 {
    SUCCESS
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_seek(
    _fd: i32,
    _offset: i64,
    _whence: i32,
    _new_offset: *mut u64,
) -> i32 {
    ESPIPE
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_read(
    _fd: i32,
    _iovs: *const CioVec,
    _iovs_len: usize,
    _nread: *mut usize,
) -> i32 {
    EBADF
}

/// Reports no preopened directories, so wasi-libc resolves no path, and `fopen` fails.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_prestat_get(
    _fd: i32,
    _prestat: *mut c_void,
) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_prestat_dir_name(
    _fd: i32,
    _path: *mut u8,
    _path_len: usize,
) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_path_open(
    _dirfd: i32,
    _dirflags: i32,
    _path: *const u8,
    _path_len: usize,
    _oflags: i32,
    _rights_base: i64,
    _rights_inheriting: i64,
    _fdflags: i32,
    _fd: *mut i32,
) -> i32 {
    ENOTCAPABLE
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_environ_sizes_get(
    count: *mut usize,
    buf_size: *mut usize,
) -> i32 {
    unsafe {
        count.write(0);
        buf_size.write(0);
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_environ_get(
    _environ: *mut *mut u8,
    _buf: *mut u8,
) -> i32 {
    SUCCESS
}

/// WASI's ID of the wall clock. Every other ID is a monotonic or a CPU time clock.
const CLOCKID_REALTIME: i32 = 0;

thread_local! {
    /// The `performance` object of the global scope. A window and a worker both have one, so the
    /// lookup does not go through `window`. A scope without one aborts the module on the first
    /// read of a monotonic clock, because a clock that stands still would break animations and
    /// caches without an error.
    static PERFORMANCE: web_sys::Performance = {
        use web_sys::wasm_bindgen::JsCast;
        let global = web_sys::js_sys::global();
        web_sys::js_sys::Reflect::get(&global, &"performance".into())
            .ok()
            .and_then(|performance| performance.dyn_into().ok())
            .expect("the global scope has no `performance` object")
    };
}

/// Nanoseconds since 1970 for the wall clock, and nanoseconds of the monotonic clock of the page
/// or worker for every other clock ID.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_clock_time_get(
    id: i32,
    _precision: i64,
    time: *mut u64,
) -> i32 {
    let milliseconds = if id == CLOCKID_REALTIME {
        web_sys::js_sys::Date::now()
    } else {
        PERFORMANCE.with(web_sys::Performance::now)
    };
    unsafe { time.write((milliseconds * 1_000_000.0) as u64) };
    SUCCESS
}

/// Runs C's `atexit` handlers and the destructors of C++ statics in wasi-libc. Here it does
/// nothing, because the module never exits.
///
/// Unless an object file calls `__wasm_call_ctors`, wasm-ld links the module as a WASI command,
/// which lives for one call. It wraps every exported function, so that the wrapper runs the
/// constructors of C++ statics, the function, and then `__wasm_call_dtors` if that function
/// exists. wasi-libc's definition would destroy the statics after the first call. A definition in
/// an object file wins over an archive member, so wasi-libc's is never linked.
///
/// The constructors still run before every call from the page. Skia's assign constants, except
/// the one for text layout's default font families, which the Skia fork makes allocate only on the
/// first run.
#[unsafe(no_mangle)]
pub extern "C" fn __wasm_call_dtors() {}

/// libjpeg's default error handler calls `exit`, which Skia replaces with its own.
///
/// wasi-libc defines `exit` in the same object file as `__wasm_call_dtors`, so this definition
/// keeps that file out of the link as well.
#[unsafe(no_mangle)]
pub extern "C" fn exit(status: c_int) -> ! {
    panic!("exit({status}) called");
}

/// `_Exit` ends here.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_proc_exit(code: i32) -> ! {
    panic!("_Exit({code}) called");
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_fdstat_set_flags(
    _fd: i32,
    _flags: i32,
) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_filestat_get(
    _fd: i32,
    _filestat: *mut c_void,
) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_pread(
    _fd: i32,
    _iovs: *const CioVec,
    _iovs_len: usize,
    _offset: i64,
    _nread: *mut usize,
) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_readdir(
    _fd: i32,
    _buf: *mut u8,
    _buf_len: usize,
    _cookie: i64,
    _bufused: *mut usize,
) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_path_filestat_get(
    _dirfd: i32,
    _flags: i32,
    _path: *const u8,
    _path_len: usize,
    _filestat: *mut c_void,
) -> i32 {
    ENOTCAPABLE
}

/// `nanosleep` and `poll` end here. A page cannot block, so they fail.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_poll_oneoff(
    _subscriptions: *const c_void,
    _events: *mut c_void,
    _count: usize,
    _nevents: *mut usize,
) -> i32 {
    ENOSYS
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_sched_yield() -> i32 {
    SUCCESS
}

// Skia's file streams and its directory functions reach the functions below. No path resolves
// (see `fd_prestat_get`), so they never run. They exist so that the module imports nothing.

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_sync(_fd: i32) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_tell(_fd: i32, _offset: *mut u64) -> i32 {
    EBADF
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_path_create_directory(
    _dirfd: i32,
    _path: *const u8,
    _path_len: usize,
) -> i32 {
    ENOTCAPABLE
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_path_remove_directory(
    _dirfd: i32,
    _path: *const u8,
    _path_len: usize,
) -> i32 {
    ENOTCAPABLE
}

#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_path_unlink_file(
    _dirfd: i32,
    _path: *const u8,
    _path_len: usize,
) -> i32 {
    ENOTCAPABLE
}

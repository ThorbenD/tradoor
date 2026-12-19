//! Lighter's signer in the browser, behind the plain interface the order
//! signer has: the trade worker writes a request (JSON) and 80 random bytes
//! into this module's memory, calls `lt_call`, and reads the reply (JSON) from
//! `lt_out`. It imports nothing, so it cannot reach the page, the network or
//! storage. The request carries a private key: it is overwritten with zeros as
//! soon as it has been read, and so are the random bytes.
//!
//! - `lt_alloc(len)` / `lt_free(ptr, len)`: memory for the request.
//! - `lt_call(req, len, random, now)`: signs; the reply's length out.
//! - `lt_out()`: where the reply is.

use std::cell::UnsafeCell;

struct Out(UnsafeCell<Vec<u8>>);
// One thread in a browser module: nothing else reads or writes it.
unsafe impl Sync for Out {}
static OUT: Out = Out(UnsafeCell::new(Vec::new()));

#[unsafe(no_mangle)]
pub extern "C" fn lt_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr` and `len` from one `lt_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lt_free(ptr: *mut u8, len: usize) {
    // SAFETY: as allocated by `lt_alloc`, with nothing in it to drop.
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) }
}

#[unsafe(no_mangle)]
pub extern "C" fn lt_out() -> *const u8 {
    // SAFETY: one thread, and no reference to OUT is held across calls.
    unsafe { (*OUT.0.get()).as_ptr() }
}

/// # Safety
/// `len` bytes at `req` and 80 at `random`, both from `lt_alloc`; both are wiped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lt_call(req: *mut u8, len: usize, random: *mut u8, now: f64) -> usize {
    // SAFETY: as the caller says.
    let (r, rnd) = unsafe { (std::slice::from_raw_parts_mut(req, len), &mut *(random as *mut [u8; 80])) };
    let reply = tradoor_trade::lighter::call(r, now as i64, rnd);
    r.fill(0);
    rnd.fill(0);
    // SAFETY: one thread, and no reference to OUT is held across calls.
    let out = unsafe { &mut *OUT.0.get() };
    *out = reply.into_bytes();
    out.len()
}

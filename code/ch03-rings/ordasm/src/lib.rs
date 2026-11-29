//! Tiny functions whose machine code we read for x86-64 and AArch64.
#![no_std]
use core::sync::atomic::{AtomicU32, Ordering::*};

#[no_mangle]
pub fn tail_store_release(tail: &AtomicU32, v: u32) {
    tail.store(v, Release)
}

#[no_mangle]
pub fn tail_store_relaxed(tail: &AtomicU32, v: u32) {
    tail.store(v, Relaxed)
}

#[no_mangle]
pub fn tail_load_acquire(tail: &AtomicU32) -> u32 {
    tail.load(Acquire)
}

#[no_mangle]
pub fn tail_load_relaxed(tail: &AtomicU32) -> u32 {
    tail.load(Relaxed)
}

/// # Safety
/// tail must be valid for reads.
#[no_mangle]
pub unsafe fn spin_plain(tail: *const u32, seen: u32) {
    while *tail == seen {}
}

#[no_mangle]
pub fn spin_atomic(tail: &AtomicU32, seen: u32) {
    while tail.load(Acquire) == seen {}
}

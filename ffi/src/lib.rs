// SPDX-License-Identifier: Apache-2.0
#![doc = include_str!("../README.md")]
#![deny(unsafe_op_in_unsafe_fn)]

use moments::{Error, ExactSum, MAX_COUNT, Moments};
use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{ptr, slice};

// Never pass a Rust enum across the boundary. Even unknown incoming codes
// must be valid Rust values, independently of the caller's enum width.
type Code = i32;
type Outcome = Result<(), Code>;
const OK: Code = 0;
const NULL_ARGUMENT: Code = 1;
const OCCUPIED: Code = 2;
const INVALID_LENGTH: Code = 3;
const NON_FINITE: Code = 4;
const CAPACITY: Code = 5;
const INVALID_REMOVAL: Code = 6;
const INSUFFICIENT_DATA: Code = 7;
const PANIC: Code = 8;
const INTERNAL: Code = 9;

#[unsafe(no_mangle)]
extern "C" fn moments_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
extern "C" fn moments_status_message(code: Code) -> *const c_char {
    match code {
        OK => c"success",
        NULL_ARGUMENT => c"required pointer is null",
        OCCUPIED => c"owner slot must be initialized to NULL",
        INVALID_LENGTH => c"batch exceeds the addressable slice length",
        NON_FINITE => c"expected a finite observation",
        CAPACITY => c"observation or term count would exceed the limit",
        INVALID_REMOVAL => c"inconsistent population removal",
        INSUFFICIENT_DATA => c"too few observations for this statistic",
        PANIC => c"Rust panic caught at the C boundary",
        INTERNAL => c"unexpected accumulator error",
        _ => c"unknown moments status",
    }
    .as_ptr()
}

fn status(err: Error) -> Code {
    match err {
        Error::NonFinite => NON_FINITE,
        Error::Capacity => CAPACITY,
        Error::InvalidRemoval => INVALID_REMOVAL,
        // Arithmetic transform errors cannot arise from these accumulators.
        _ => INTERNAL,
    }
}

// Staging keeps mutations private until success. All commit steps below
// consist of a single write or swap. The two owned types have no panicking
// destructors. Abort-on-panic builds and allocator aborts cannot unwind.
fn guard(f: impl FnOnce() -> Outcome) -> Code {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(payload) => {
            // Dropping an arbitrary panic_any payload can itself panic.
            if let Err(nested) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(nested);
            }
            PANIC
        }
    }
}

// SAFETY for the pointer helpers: except for nulls checked here, the C
// caller supplies live, correctly typed and aligned objects as specified
// in the header. Slots are initialized and exclusive. Results may point to
// uninitialized storage, so never form references to their prior values.
unsafe fn create<T>(owner: *mut *mut T, make: impl FnOnce() -> Result<T, Code>) -> Outcome {
    // SAFETY: owner is either null or the caller's unique initialized slot.
    let slot = unsafe { owner.as_mut() }.ok_or(NULL_ARGUMENT)?;
    if !slot.is_null() {
        return Err(OCCUPIED);
    }
    *slot = Box::into_raw(Box::new(make()?));
    Ok(())
}

unsafe fn destroy<T>(owner: *mut *mut T) -> Outcome {
    // SAFETY: as for create. Taking the pointer empties the owner's slot.
    if let Some(slot) = unsafe { owner.as_mut() } {
        let handle = std::mem::replace(slot, ptr::null_mut());
        if !handle.is_null() {
            // SAFETY: only this owner may reclaim the Box made by create.
            drop(unsafe { Box::from_raw(handle) });
        }
    }
    Ok(())
}

unsafe fn query<T, R>(src: *const T, out: *mut R, read: impl FnOnce(&T) -> Option<R>) -> Outcome {
    if out.is_null() {
        return Err(NULL_ARGUMENT);
    }
    // SAFETY: src is shared during the call, out is a separate writable slot.
    let state = unsafe { src.as_ref() }.ok_or(NULL_ARGUMENT)?;
    let value = read(state).ok_or(INSUFFICIENT_DATA)?;
    // SAFETY: write only a completed value, even if the slot was uninitialized.
    unsafe { out.write(value) };
    Ok(())
}

unsafe fn edit<T: Clone>(dst: *mut T, apply: impl FnOnce(&mut T) -> Outcome) -> Outcome {
    // SAFETY: only shared reads of the original occur during staging. A
    // self-merge or self-subtraction may thus borrow it again as its source.
    let mut next = unsafe { dst.as_ref() }.ok_or(NULL_ARGUMENT)?.clone();
    apply(&mut next)?;
    // SAFETY: every borrow of the original ended before this exclusive write.
    // The address returned to C stays stable. Drop the old Rust value locally.
    drop(unsafe { dst.replace(next) });
    Ok(())
}

// Length and capacity checks precede any slice construction. In particular,
// Rust requires a non-null aligned address even for a zero-length slice.
unsafe fn ingest<T: Clone>(
    dst: *mut T,
    data: *const f64,
    n: usize,
    error_index: *mut usize,
    count: fn(&T) -> usize,
    push: fn(&mut T, f64) -> Result<(), Error>,
) -> Outcome {
    // SAFETY: the live handle is read only until the final commit.
    let state = unsafe { dst.as_ref() }.ok_or(NULL_ARGUMENT)?;
    if n == 0 {
        return Ok(());
    }
    if data.is_null() {
        return Err(NULL_ARGUMENT);
    }
    if n > isize::MAX as usize / size_of::<f64>() {
        return Err(INVALID_LENGTH);
    }

    let report = |i| {
        if !error_index.is_null() {
            // SAFETY: optional diagnostic is separate writable storage.
            unsafe { error_index.write(i) };
        }
    };
    let room = MAX_COUNT - count(state);
    if n > room {
        report(room);
        return Err(CAPACITY);
    }

    // SAFETY: nonempty data is a single readable, immutable C array. The
    // length fits isize in bytes and the slice never escapes this call.
    let values = unsafe { slice::from_raw_parts(data, n) };
    let append = |next: &mut T| {
        for (i, &x) in values.iter().enumerate() {
            if let Err(e) = push(next, x) {
                if matches!(e, Error::NonFinite | Error::Capacity) {
                    report(i);
                }
                return Err(status(e));
            }
        }
        Ok(())
    };
    // SAFETY: state is no longer borrowed, and data cannot overlap dst.
    unsafe { edit(dst, append) }
}

// Each handle type has its own set of exported C symbols. They share the
// ownership and commit rules above, with no dynamic dispatch or type tag.
macro_rules! accumulator {
    ($ty:ty, $new:ident, $clone:ident, $free:ident, $clear:ident, $push:ident,
     $bulk:ident, $merge:ident, $subtract:ident, $count:ident, $value:ident) => {
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $new(owner: *mut *mut $ty) -> Code {
            // SAFETY: initialized owner slot as required by the header.
            guard(|| unsafe { create(owner, || Ok(<$ty>::new())) })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $clone(src: *const $ty, owner: *mut *mut $ty) -> Code {
            // SAFETY: live source and an independent initialized slot.
            guard(|| unsafe { create(owner, || Ok(src.as_ref().ok_or(NULL_ARGUMENT)?.clone())) })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $free(owner: *mut *mut $ty) -> Code {
            // SAFETY: only the unique owning slot can destroy a live handle.
            guard(|| unsafe { destroy(owner) })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $clear(dst: *mut $ty) -> Code {
            guard(|| {
                // SAFETY: the destination is exclusively borrowed for this call.
                *unsafe { dst.as_mut() }.ok_or(NULL_ARGUMENT)? = <$ty>::new();
                Ok(())
            })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $push(dst: *mut $ty, x: f64) -> Code {
            // SAFETY: x lives for the call. Share the batch validation order.
            unsafe { $bulk(dst, &x, 1, ptr::null_mut()) }
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $bulk(
            dst: *mut $ty,
            data: *const f64,
            n: usize,
            error_index: *mut usize,
        ) -> Code {
            // SAFETY: input and optional diagnostic follow the array contract.
            guard(|| unsafe { ingest(dst, data, n, error_index, <$ty>::count, <$ty>::push) })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $merge(dst: *mut $ty, src: *const $ty) -> Code {
            // SAFETY: src may equal dst. Only the private copy is mutated.
            guard(|| unsafe {
                edit(dst, |next| {
                    let source = src.as_ref().ok_or(NULL_ARGUMENT)?;
                    next.merge(source).map_err(status)
                })
            })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $subtract(dst: *mut $ty, src: *const $ty) -> Code {
            // SAFETY: identical alias contract to merge.
            guard(|| unsafe {
                edit(dst, |next| {
                    let source = src.as_ref().ok_or(NULL_ARGUMENT)?;
                    next.subtract(source).map_err(status)
                })
            })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $count(src: *const $ty, out: *mut usize) -> Code {
            // SAFETY: read-only handle and independent output.
            guard(|| unsafe { query(src, out, |s| Some(s.count())) })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $value(src: *const $ty, out: *mut f64) -> Code {
            // SAFETY: read-only handle and independent output.
            guard(|| unsafe { query(src, out, |s| Some(s.sum())) })
        }
    };
}

accumulator!(
    Moments,
    moments_create,
    moments_clone,
    moments_destroy,
    moments_clear,
    moments_push,
    moments_push_many,
    moments_merge,
    moments_subtract,
    moments_count,
    moments_sum
);
accumulator!(
    ExactSum,
    moments_exact_sum_create,
    moments_exact_sum_clone,
    moments_exact_sum_destroy,
    moments_exact_sum_clear,
    moments_exact_sum_push,
    moments_exact_sum_push_many,
    moments_exact_sum_merge,
    moments_exact_sum_subtract,
    moments_exact_sum_count,
    moments_exact_sum_value
);

#[unsafe(no_mangle)]
unsafe extern "C" fn moments_remove(dst: *mut Moments, x: f64) -> Code {
    // SAFETY: edit has exclusive access at commit.
    guard(|| unsafe { edit(dst, |next| next.remove(x).map_err(status)) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn moments_mean(src: *const Moments, out: *mut f64) -> Code {
    // SAFETY: read-only handle and independent output.
    guard(|| unsafe { query(src, out, Moments::mean) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn moments_population_variance(src: *const Moments, out: *mut f64) -> Code {
    // SAFETY: read-only handle and independent output.
    guard(|| unsafe { query(src, out, Moments::population_variance) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn moments_sample_variance(src: *const Moments, out: *mut f64) -> Code {
    // SAFETY: read-only handle and independent output.
    guard(|| unsafe { query(src, out, Moments::sample_variance) })
}

#[cfg(test)]
mod tests;

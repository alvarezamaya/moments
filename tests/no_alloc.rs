// SPDX-License-Identifier: Apache-2.0
//! Test-only allocator. Count calls on this thread so parallel tests and
//! the test runner cannot affect the measurement.
use moments::{Error, Moments};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn record() {
    let _ = CALLS.try_with(|n| n.set(n.get().wrapping_add(1)));
}

#[global_allocator]
static HEAP: Counting = Counting;
struct Counting;

// SAFETY: Each request is forwarded unchanged to System. The counter
// uses const-initialized, destructor-free TLS and cannot allocate or panic.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record();
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[track_caller]
fn no_heap<T>(run: impl FnOnce() -> T) -> T {
    let before = CALLS.get();
    let result = black_box(run());
    let after = CALLS.get();
    assert_eq!(after.wrapping_sub(before), 0, "unexpected heap calls");
    result
}

fn population(values: &[f64]) -> Moments {
    let mut m = Moments::new();
    for &x in values {
        m += x;
    }
    m
}

#[test]
fn full_span_and_scalar_removal() {
    let tiny = f64::from_bits(1);
    let mut a = population(&[tiny, f64::MAX, -f64::MAX, -tiny, 1.]);
    let b = population(&[tiny, f64::MAX]);
    assert_eq!(no_heap(|| a.subtract(&b)), Ok(()));
    assert_eq!(no_heap(|| a.remove(-f64::MAX)), Ok(()));
    no_heap(|| a -= 1.);
    assert_eq!(a.sum(), -tiny);
    let last = population(&[-tiny]);
    no_heap(|| a -= &last);
    assert!(a.is_empty());
}

#[test]
fn zero_and_stale_bands() {
    let tiny = f64::from_bits(1);
    let mut b = population(&[tiny, f64::MAX, 1., 0.]);
    b.remove(tiny).unwrap();
    b.remove(f64::MAX).unwrap();
    // b still has a much wider backing range than a.
    let mut a = population(&[1., 2., 0.]);
    assert_eq!(no_heap(|| a.subtract(&b)), Ok(()));
    assert_eq!(a.mean(), Some(2.));
    b.remove(1.).unwrap();
    let mut zeros = population(&[0., -0.]);
    assert_eq!(no_heap(|| zeros.subtract(&b)), Ok(()));
    assert_eq!(no_heap(|| zeros.remove(-0.)), Ok(()));
    assert!(zeros.is_empty());
    let empty = Moments::new();
    assert_eq!(no_heap(|| zeros.subtract(&empty)), Ok(()));
}

#[test]
fn rejected_removals() {
    let mut a = population(&[1., 3.]);
    for part in [
        population(&[2.]),
        population(&[1., 2., 3.]),
        population(&[f64::MAX]),
    ] {
        assert_eq!(no_heap(|| a.subtract(&part)), Err(Error::InvalidRemoval));
    }
    assert_eq!(no_heap(|| a.remove(2.)), Err(Error::InvalidRemoval));
    assert_eq!(no_heap(|| a.remove(f64::NAN)), Err(Error::NonFinite));
    assert_eq!(
        (a.count(), a.sum(), a.population_variance()),
        (2, 4., Some(1.))
    );
}

#[test]
fn variance_queries_on_each_layout() {
    for values in [
        &[0., 1., 1.][..],
        &[0.1, 0.4, 0.7],
        &[1., 1f64.next_up()],
        &[f64::MAX, f64::from_bits(1), -f64::MAX],
    ] {
        let data = population(values);
        assert!(no_heap(|| data.population_variance()).is_some());
        assert!(no_heap(|| data.sample_variance()).is_some());
    }
}

#[test]
fn subtract_with_three_sum_digits_and_six_square_digits() {
    // All three values share the same sum offset. Squaring the smallest
    // starts one digit lower, so the square band spans six positions.
    let small = 2.0_f64.powi(-16);
    let mut data = population(&[small, 0.5, 1.0]);
    let part = population(&[small]);

    assert_eq!(no_heap(|| data.remove(2.0)), Err(Error::InvalidRemoval));
    assert_eq!(no_heap(|| data.subtract(&part)), Ok(()));
    assert_eq!(data.count(), 2);
    assert_eq!(data.sum(), 1.5);
    assert_eq!(data.population_variance(), Some(0.0625));
}

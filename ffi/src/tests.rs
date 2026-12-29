// SPDX-License-Identifier: Apache-2.0
//! Fault injection uses the real staging and panic boundary. No test hooks
//! or special sentinel values are present in the exported functions.
use super::*;

#[test]
fn unwind_after_last_update_preserves_exact_state_and_index() {
    fn inject(state: &mut Moments, x: f64) -> Result<(), Error> {
        state.push(x)?;
        assert_ne!(x, 7.0, "fault after a successful push");
        Ok(())
    }

    let mut m = Moments::new();
    m += 1e100;
    m += 1.;
    m += 3.;
    let xs = [f64::MAX, f64::from_bits(1), 7.];
    let mut index = usize::MAX;
    // SAFETY: live disjoint stack objects, with n taken from the input slice.
    let result = guard(|| unsafe {
        ingest(
            &mut m,
            xs.as_ptr(),
            xs.len(),
            &mut index,
            Moments::count,
            inject,
        )
    });
    assert_eq!(result, PANIC);
    assert_eq!(index, usize::MAX);
    assert_eq!(m.count(), 3);
    m.remove(1e100).unwrap();
    assert_eq!(m.sum(), 4.);
    assert_eq!(m.sample_variance(), Some(2.));
}

#[test]
fn unwind_after_removal_preserves_hidden_digits() {
    let mut m = Moments::new() + 1e100 + 1.0 + 3.0;
    // SAFETY: m is live and exclusively borrowed for the edit.
    let result = guard(|| unsafe {
        edit(&mut m, |next| {
            next.remove(3.0).map_err(status)?;
            panic!("fault after a successful removal");
        })
    });
    assert_eq!(result, PANIC);
    assert_eq!(m.count(), 3);
    m.remove(1e100).unwrap();
    assert_eq!(m.sum(), 4.);
    assert_eq!(m.population_variance(), Some(1.));
}

#[test]
fn unwind_before_output_write_keeps_sentinel() {
    let m = Moments::new();
    let mut out = -1.;
    // SAFETY: independent live objects of the declared types.
    let result = guard(|| unsafe { query(&m, &mut out, |_| panic!("injected query fault")) });
    assert_eq!(result, PANIC);
    assert_eq!(out, -1.);

    let mut slot: *mut Moments = ptr::null_mut();
    // SAFETY: unique initialized null slot.
    let result = guard(|| unsafe { create(&mut slot, || panic!("injected construction fault")) });
    assert_eq!(result, PANIC);
    assert!(slot.is_null());
}

#[test]
fn error_after_a_long_prefix_does_not_change_the_sum() {
    let mut total = ExactSum::new();
    total += f64::MAX;
    total += 1.;
    let mut data = vec![3.; 65537];
    data[65536] = f64::INFINITY;
    let mut index = usize::MAX;
    // SAFETY: total is borrowed exclusively. The input and output are disjoint.
    let code =
        unsafe { moments_exact_sum_push_many(&mut total, data.as_ptr(), data.len(), &mut index) };
    assert_eq!((code, index), (NON_FINITE, 65536));
    assert_eq!(total.count(), 2);
    total -= f64::MAX;
    assert_eq!(total.sum(), 1.);
}

#[test]
fn unexpected_core_errors_fall_back_to_a_stable_status() {
    assert_eq!(status(Error::Overflow), INTERNAL);
    assert_eq!(status(Error::ResidualUnderflow), INTERNAL);
}

// SPDX-License-Identifier: Apache-2.0
use moments::{Error, ExactSum, MAX_COUNT, Moments, arithmetic::Expansion};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn population(xs: &[f64]) -> Moments {
    let mut m = Moments::new();
    for &x in xs {
        m += x;
    }
    m
}
#[test]
fn arithmetic_preserves_borrowed_operands() {
    let a = population(&[1., 2., 3.]);
    let b = population(&[1e100]);
    let mut c = &a + &b;
    assert_eq!(c.count(), 4);
    c -= &b;
    assert_eq!(c.sample_variance(), Some(1.));
    let mut d = (&a + b.clone()) - b.clone();
    d += b.clone();
    d -= b;
    d -= 1.;
    assert_eq!(d.mean(), Some(2.5));
    assert_eq!(a.count(), 3);
    assert_eq!((&a - &c).count(), 0);
}
#[test]
fn error_does_not_change_left_operand() {
    let mut a = population(&[1., 3.]);
    for part in [
        population(&[1., 2., 3.]),
        population(&[2.]),
        population(&[1., 4.]),
    ] {
        assert_eq!(a.subtract(&part), Err(Error::InvalidRemoval));
        let panic = catch_unwind(AssertUnwindSafe(|| a -= &part)).unwrap_err();
        assert!(
            panic
                .downcast_ref::<String>()
                .unwrap()
                .contains("Moments::sub_assign failed")
        );
        assert_eq!(
            (a.count(), a.sum(), a.population_variance()),
            (2, 4., Some(1.))
        );
    }
    a -= 3.;
    assert_eq!(a.mean(), Some(1.));
}
#[test]
fn scalar_failures() {
    let mut m = population(&[3.]);
    assert!(catch_unwind(AssertUnwindSafe(|| m += f64::NAN)).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| m -= 4.)).is_err());
    assert_eq!(m.mean(), Some(3.));
    for _ in 0..30 {
        m += m.clone();
    }
    assert!(catch_unwind(AssertUnwindSafe(|| m += 1.)).is_err());
    assert_eq!(m.count(), MAX_COUNT);
    assert_eq!(m.mean(), Some(3.));
}
#[test]
fn sums_and_expansions_subtract_values() {
    let mut a = ExactSum::new();
    a += 1e30;
    a += 1.;
    let mut b = ExactSum::new();
    b += 1e30;
    let c = &a - &b;
    assert_eq!(c.sum(), 1.);
    assert_eq!(c.count(), 3);
    a -= b;
    a -= 1.;
    assert_eq!(a.sum(), 0.);
    assert_eq!(a.count(), 4);
    assert!(!a.is_empty());
    let mut e = Expansion::new();
    e += 1e30;
    e += 1.;
    let mut f = Expansion::new();
    f += 1e30;
    assert_eq!((&e - &f).components(), &[1.]);
    e -= f;
    e -= 1.;
    assert!(e.is_empty());
}

#[test]
fn clear_discards_all_terms_and_components() {
    let mut total = ExactSum::new();
    let mut expansion = Expansion::new();
    assert!(total.is_empty() && expansion.is_empty());
    total += 0.0;
    expansion += 0.0;
    assert!(!total.is_empty() && expansion.is_empty());

    // Five separated powers of two exceed the inline expansion capacity.
    for i in 0..5 {
        let x = 2.0_f64.powi(i * 60);
        total += x;
        expansion += x;
    }
    assert_eq!(expansion.components().len(), 5);
    assert!(!expansion.is_empty());
    total.clear();
    expansion.clear();
    assert!(total.is_empty() && expansion.is_empty());
    assert_eq!((total.count(), total.sum()), (0, 0.0));
    assert!(expansion.components().is_empty());
    total += 3.0;
    expansion += 3.0;
    assert_eq!((total.count(), total.sum()), (1, 3.0));
    assert_eq!(expansion.components(), &[3.0]);
}

#[test]
fn subtraction_cannot_prove_membership() {
    // Both triples have sum 30 and sum of squares 306. Removing 8
    // is valid only for the first, yet leaves identical moment constraints.
    let mut a = population(&[8., 11., 11.]);
    let mut b = population(&[9., 9., 12.]);
    let part = population(&[8.]);
    a.subtract(&part).unwrap();
    b.subtract(&part).unwrap();
    assert_eq!(a.mean(), b.mean());
    assert_eq!(b.mean(), Some(11.));
    assert_eq!(b.population_variance(), Some(0.));
}

#[test]
fn exact_sum_subtraction_at_capacity_is_atomic() {
    let mut total = ExactSum::new();
    total += 1.0;
    while total.count() < MAX_COUNT {
        total += total.clone();
    }
    let mut term = ExactSum::new();
    term += 1.0;
    assert_eq!(total.subtract(&term), Err(Error::Capacity));
    assert!(catch_unwind(AssertUnwindSafe(|| total -= &term)).is_err());
    assert_eq!((total.count(), total.sum()), (MAX_COUNT, MAX_COUNT as f64));
}

#[test]
fn expansion_subtraction_rolls_back_after_a_partial_update() {
    let mut left = Expansion::new();
    left += f64::MAX;
    let mut right = Expansion::new();
    right += -f64::MAX;
    right += 1.0;
    // The low component fits. Subtracting the high component then overflows.
    assert_eq!(right.components(), &[1.0, -f64::MAX]);
    assert_eq!(left.subtract(&right), Err(Error::Overflow));
    assert!(catch_unwind(AssertUnwindSafe(|| left -= &right)).is_err());
    assert_eq!(left.components(), &[f64::MAX]);
}

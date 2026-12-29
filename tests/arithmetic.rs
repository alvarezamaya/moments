// SPDX-License-Identifier: Apache-2.0
use moments::Error;
use moments::arithmetic::{Expansion, fast_two_sum, two_product, two_sum};
use num_bigint::BigInt;
// Each finite double in units of the smallest positive subnormal.
fn units(x: f64) -> BigInt {
    let b = x.to_bits();
    let e = (b >> 52) & 2047;
    let m = (b & ((1 << 52) - 1)) | (((e > 0) as u64) << 52);
    let v = BigInt::from(m) << e.saturating_sub(1) as usize;
    if x < 0. { -v } else { v }
}
#[test]
fn exact_transforms() {
    let mut seed = 123u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        f64::from_bits(seed & 0xffef_ffff_ffff_ffff)
    };
    for _ in 0..10000 {
        let (a, b) = (next(), next());
        for r in [two_sum(a, b), fast_two_sum(a, b)] {
            if (a + b).is_infinite() {
                assert_eq!(r, Err(Error::Overflow));
                continue;
            }
            let p = r.unwrap();
            assert_eq!(p.hi, a + b);
            assert_eq!(units(p.hi) + units(p.lo), units(a) + units(b));
        }
        let prod = units(a) * units(b);
        let p = two_product(a, b);
        if (a * b).is_infinite() {
            assert_eq!(p, Err(Error::Overflow))
        } else if (&prod >> 1074usize) << 1074usize != prod {
            assert_eq!(p, Err(Error::ResidualUnderflow))
        } else {
            let p = p.unwrap();
            assert_eq!(p.hi, a * b);
            assert_eq!((units(p.hi) + units(p.lo)) << 1074usize, prod);
        }
    }
}

#[test]
fn finite_sum_with_overflowing_reconstruction() {
    // At MAX the spacing is 2^971. Subtracting three half-steps
    // rounds to the even neighbor one step below MAX. Reconstructing
    // the larger input then lands exactly on the overflow threshold.
    let half_step = 2.0_f64.powi(970);
    for sign in [1.0, -1.0] {
        let large = sign * f64::MAX;
        let small = -sign * 3.0 * half_step;
        for (a, b) in [(small, large), (large, small)] {
            let pair = two_sum(a, b).unwrap();
            assert_eq!(pair.hi, sign * f64::MAX.next_down());
            assert_eq!(pair.lo, -sign * half_step);
            assert_eq!(units(pair.hi) + units(pair.lo), units(a) + units(b));

            let mut expansion = Expansion::new();
            expansion.push(b).unwrap();
            expansion.push(a).unwrap();
            assert_eq!(expansion.components(), &[pair.lo, pair.hi]);
        }
    }
}

#[test]
fn edges() {
    let tiny = f64::from_bits(1);
    assert_eq!(two_product(tiny, 0.5), Err(Error::ResidualUnderflow));
    assert_eq!(two_product(tiny, 2.).unwrap().hi, tiny * 2.);
    assert_eq!(
        two_product(
            f64::from_bits(f64::MIN_POSITIVE.to_bits() + 1),
            1. + f64::EPSILON
        ),
        Err(Error::ResidualUnderflow)
    );
    assert_eq!(two_sum(f64::MAX, f64::MAX), Err(Error::Overflow));
    assert_eq!(fast_two_sum(1., f64::INFINITY), Err(Error::NonFinite));
    assert_eq!(two_product(0., f64::NAN), Err(Error::NonFinite));
}
#[test]
fn growth_and_rollback() {
    let mut e = Expansion::new();
    for x in [1e30, 1., -1e30] {
        e.push(x).unwrap()
    }
    assert_eq!(e.components(), &[1.]);
    e.add_product(1. + f64::EPSILON, 1. - f64::EPSILON).unwrap();
    assert_eq!(e.components(), &[-f64::EPSILON.powi(2), 2.]);
    let mut a = Expansion::new();
    a.push(f64::MAX).unwrap();
    let mut b = a.clone();
    b.push(1.).unwrap();
    assert_eq!(a.merge(&b), Err(Error::Overflow));
    assert_eq!(a.components(), &[f64::MAX]);
}

#[test]
fn add_product_rolls_back_when_the_high_term_overflows() {
    let mut total = Expansion::new();
    total.push(f64::MAX).unwrap();
    let (a, b) = (1.0 + f64::EPSILON, f64::MAX / 2.0);
    let product = two_product(a, b).unwrap();

    // The correction fits but would be invisible in the rounded sum.
    let mut probe = total.clone();
    probe.push(product.lo).unwrap();
    assert_ne!(probe.components(), total.components());
    assert_eq!(probe.estimate(), f64::MAX);
    assert_eq!(probe.push(product.hi), Err(Error::Overflow));

    assert_eq!(total.add_product(a, b), Err(Error::Overflow));
    assert_eq!(total.components(), &[f64::MAX]);
}

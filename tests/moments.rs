// SPDX-License-Identifier: Apache-2.0
use moments::{Error, MAX_COUNT, Moments};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::ToPrimitive;

#[test]
fn debug_shows_only_public_statistics() {
    let data = Moments::new() + 1.0 + 2.0;
    let total = moments::ExactSum::new() + 1.0 + 2.0;
    assert_eq!(
        format!("{data:?}"),
        "Moments { count: 2, sum: 3.0, mean: Some(1.5) }"
    );
    assert_eq!(format!("{total:?}"), "ExactSum { count: 2, sum: 3.0 }");
}

#[test]
fn exact_zero_and_negative_underflow_have_distinct_signs() -> Result<(), Error> {
    let mut m = Moments::new();
    m.push(-0.0)?;
    assert_eq!(m.sum().to_bits(), 0);
    assert_eq!(m.mean().unwrap().to_bits(), 0);
    let tiny = f64::from_bits(1);
    m.push(-tiny)?;
    // The exact mean is negative and halfway between zero and -tiny.
    assert_eq!(m.mean().unwrap().to_bits(), (-0.0_f64).to_bits());
    m.push(tiny)?;
    assert_eq!(m.mean().unwrap().to_bits(), 0);
    assert_eq!(m.population_variance().unwrap().to_bits(), 0);
    Ok(())
}

#[test]
fn errors_are_atomic() {
    let mut a = Moments::new();
    assert!(a.is_empty());
    assert_eq!(a.sum(), 0.);
    assert_eq!(a.mean(), None);
    assert_eq!(a.population_variance(), None);
    assert_eq!(a.remove(0.), Err(Error::InvalidRemoval));
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(a.push(x), Err(Error::NonFinite));
    }
    a.push(2.).unwrap();
    assert_eq!(a.sample_variance(), None);
    assert_eq!(a.remove(-2.), Err(Error::InvalidRemoval));
    assert_eq!(a.mean(), Some(2.));
    for _ in 0..30 {
        a.merge(&a.clone()).unwrap()
    }
    assert_eq!(a.count(), MAX_COUNT);
    assert_eq!(a.push(0.), Err(Error::Capacity));
    assert_eq!(a.merge(&a.clone()), Err(Error::Capacity));
    assert_eq!(a.population_variance(), Some(0.));
    a.clear();
    assert!(a.is_empty());
}
#[test]
fn extremes() {
    let mut a = Moments::new();
    for x in [f64::MAX, f64::MAX] {
        a.push(x).unwrap()
    }
    assert_eq!(a.sum(), f64::INFINITY);
    assert_eq!(a.mean(), Some(f64::MAX));
    assert_eq!(a.sample_variance(), Some(0.));
    a.clear();
    for x in [f64::MAX, -f64::from_bits(3), -f64::MAX] {
        a.push(x).unwrap()
    }
    assert_eq!(a.mean(), Some(-f64::from_bits(1)));
    assert_eq!(a.population_variance(), Some(f64::INFINITY));
    a.remove(f64::MAX).unwrap();
    a.remove(-f64::MAX).unwrap();
    assert_eq!(a.sum(), -f64::from_bits(3));
}
#[test]
fn exact_ratios_and_population_roundtrips() {
    let mut seed = 125u64;
    for base in [0, 1, 480, 950, 1020, 1500, 2040] {
        let mut a = Moments::new();
        let mut b = Moments::new();
        let mut sum = BigInt::from(0);
        let mut sq = BigInt::from(0);
        for n in 1usize..=256 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let e = base + seed % 7;
            let x = f64::from_bits((seed & 0x800f_ffff_ffff_ffff) | (e << 52));
            let mut z = BigInt::from((seed & ((1 << 52) - 1)) | (((e != 0) as u64) << 52))
                << e.saturating_sub(1) as usize;
            if x < 0. {
                z = -z
            }
            sum += &z;
            sq += &z * &z;
            if n % 3 == 0 {
                b.push(x).unwrap()
            } else {
                a.push(x).unwrap()
            }
            let mut c = a.clone();
            c.merge(&b).unwrap();
            let ratio = |v: BigInt, k: usize, p: usize| {
                BigRational::new_raw(v, BigInt::from(k) << p)
                    .to_f64()
                    .unwrap()
            };
            assert_eq!(c.sum().to_bits(), ratio(sum.clone(), 1, 1074).to_bits());
            assert_eq!(
                c.mean().unwrap().to_bits(),
                ratio(sum.clone(), n, 1074).to_bits()
            );
            let num = &sq * n - &sum * &sum;
            assert_eq!(
                c.population_variance(),
                Some(ratio(num.clone(), n * n, 2148))
            );
            if n > 1 {
                assert_eq!(c.sample_variance(), Some(ratio(num, n * (n - 1), 2148)))
            }
            c.subtract(&b).unwrap();
            assert_eq!(c.mean(), a.mean());
            assert_eq!(c.population_variance(), a.population_variance());
        }
    }
}

#[test]
fn merge_unrounded_sums() {
    use moments::ExactSum;
    let mut a = ExactSum::new();
    let mut b = ExactSum::new();
    a.push(f64::MAX).unwrap();
    a.push(f64::MAX).unwrap();
    assert!(a.sum().is_infinite());
    b.push(-f64::MAX).unwrap();
    b.push(-f64::MAX).unwrap();
    b.push(-f64::from_bits(1)).unwrap();
    a.merge(&b).unwrap();
    assert_eq!(a.push(f64::NAN), Err(Error::NonFinite));
    assert_eq!(a.count(), 5);
    assert_eq!(a.sum().to_bits(), (-f64::from_bits(1)).to_bits());
}

#[test]
fn mixed_removals_match_fresh_reverse_order_replay() -> Result<(), Error> {
    fn snapshot(m: &Moments) -> (usize, u64, Option<u64>, Option<u64>, Option<u64>) {
        (
            m.count(),
            m.sum().to_bits(),
            m.mean().map(f64::to_bits),
            m.population_variance().map(f64::to_bits),
            m.sample_variance().map(f64::to_bits),
        )
    }

    // Repeatedly switch between a narrow binary population and the full
    // exponent range. Removed extremes leave padding in the live accumulator.
    let mut live = Moments::new();
    let mut retained = std::collections::VecDeque::new();
    let mut extremes = Moments::new();
    extremes.push(f64::from_bits(1))?;
    extremes.push(f64::MAX)?;
    for i in 0..64 {
        let x = if i % 3 == 0 { 0.0 } else { 1.0 };
        retained.push_back(x);
        live.push(x)?;
        live.merge(&extremes)?;
        if retained.len() > 9 {
            live.remove(retained.pop_front().unwrap())?;
        }
        live.subtract(&extremes)?;
        let mut replay = Moments::new();
        for &v in retained.iter().rev() {
            replay.push(v)?;
        }
        assert_eq!(snapshot(&live), snapshot(&replay));
    }
    Ok(())
}

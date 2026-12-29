// SPDX-License-Identifier: Apache-2.0
//! Differential checks using pairwise distances, independent of both raw moments.
use moments::{MAX_COUNT, Moments};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::ToPrimitive;

// Represent each finite input exactly as an integer multiple of 2^-1074.
fn units(x: f64) -> BigInt {
    assert!(x.is_finite());
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as usize;
    let fraction = bits & ((1 << 52) - 1);
    let significand = if exponent == 0 {
        fraction
    } else {
        fraction | (1 << 52)
    };
    let value = BigInt::from(significand) << exponent.saturating_sub(1);
    if x.is_sign_negative() { -value } else { value }
}

// Sum of squared pairwise distances equals n times the sum of squared deviations.
// Multiplicities let us test very large counts with only a few distinct inputs.
fn verify(m: &Moments, groups: &[(f64, usize)]) {
    let n: usize = groups.iter().map(|&(_, count)| count).sum();
    assert_eq!(m.count(), n);
    let mut distances = BigInt::from(0);
    let points: Vec<_> = groups.iter().map(|&(x, k)| (units(x), k)).collect();
    for (i, &(ref x, k)) in points.iter().enumerate() {
        for &(ref y, l) in &points[..i] {
            let d = x - y;
            distances += (&d * &d) * k * l;
        }
    }
    for (correction, actual) in [(0, m.population_variance()), (1, m.sample_variance())] {
        let expected = (n > correction).then(|| {
            let divisor = (BigInt::from(n) * (n - correction)) << 2148usize;
            BigRational::new_raw(distances.clone(), divisor)
                .to_f64()
                .unwrap()
        });
        assert_eq!(
            actual.map(f64::to_bits),
            expected.map(f64::to_bits),
            "correction={correction}, groups={groups:?}"
        );
    }
}

fn check(xs: &[f64]) -> Moments {
    let mut m = Moments::new();
    for &x in xs {
        m.push(x).unwrap();
    }
    verify(&m, &xs.iter().map(|&x| (x, 1)).collect::<Vec<_>>());
    m
}

#[test]
fn normal_midpoints_and_both_sides() {
    // At scale 1, the symmetric pairs give variance 1 + (1 or 3) * 2^-53.
    // Probe the same half-ulp ties at the smallest normal and near overflow.
    for scale in [2f64.powi(-511), 1., 2f64.powi(511)] {
        let h = scale * 2f64.powi(-26);
        for (other, lower) in [(0., 0u64), (2. * h, 1)] {
            let base = (scale * scale).to_bits() + lower;
            for (v, bits) in [
                (h.next_down(), base),
                (h, base + lower),
                (h.next_up(), base + 1),
            ] {
                let m = check(&[2. * scale, -2. * scale, v, -h, h, -h, other, -other]);
                assert_eq!(m.population_variance().unwrap().to_bits(), bits);
            }
        }
    }
}

#[test]
fn underflow_and_overflow_edges() {
    let h = 2f64.powi(-537); // h² is one subnormal unit.
    for (v, bits) in [(h.next_down(), 0), (h, 0), (h.next_up(), 1)] {
        assert_eq!(check(&[0., v]).sample_variance().unwrap().to_bits(), bits);
    }
    // Both exact variances below equal 1.5 subnormal units, rounding up to two.
    let m = check(&[h, -h, h, -h, 2. * h, -2. * h, 0., 0.]);
    assert_eq!(m.population_variance().unwrap().to_bits(), 2);
    assert_eq!(
        check(&[h, h, -2. * h, 0., 0.])
            .sample_variance()
            .unwrap()
            .to_bits(),
        2
    );

    let t = 2f64.powi(512);
    for x in [t.next_down(), t] {
        let m = check(&[-x, x]);
        assert_eq!(m.population_variance().unwrap().is_infinite(), x == t);
        assert_eq!(m.sample_variance(), Some(f64::INFINITY));
    }
}

#[test]
fn midpoint_at_normal_and_infinite_transitions() {
    // Four signed pairs ±a_i h have variance (sum a_i²) h² / 4.
    // These integer decompositions place the result exactly halfway
    // between adjacent formats. Perturbing the smallest input by one
    // ulp must switch the answer on the lower side of each tie.
    for (a, gap, h, upper) in [
        (
            [134217727u64, 16382, 252, 45],
            2,
            2f64.powi(-537),
            f64::MIN_POSITIVE,
        ),
        (
            [134217727u64, 16383, 181, 2],
            1,
            2f64.powi(486),
            f64::INFINITY,
        ),
    ] {
        assert_eq!(a.iter().map(|x| x * x).sum::<u64>(), (1u64 << 54) - gap);
        let [x, y, z, t] = a.map(|v| v as f64 * h);
        for (u, expected) in [
            (t.next_down(), upper.next_down()),
            (t, upper),
            (t.next_up(), upper),
        ] {
            let m = check(&[x, -x, y, -y, z, -z, u, -t]);
            assert_eq!(m.population_variance(), Some(expected));
        }
    }
}

#[test]
fn cancellation_after_merge_and_expiration() {
    check(&[]);
    let tiny = f64::from_bits(1);
    check(&[-tiny]);
    check(&[-0., 0., -tiny, tiny, -tiny]);
    let wide = check(&[tiny, -f64::MAX, f64::MAX]);
    let x = 2f64.powi(400);
    let mut m = check(&[x, x.next_up(), x.next_down()]);
    m.merge(&wide).unwrap();
    m.subtract(&wide).unwrap();
    // The bands can retain padding from both ends of the exponent range.
    verify(&m, &[(x, 1), (x.next_up(), 1), (x.next_down(), 1)]);
    m.remove(x).unwrap();
    verify(&m, &[(x.next_down(), 1), (x.next_up(), 1)]);
    m.remove(x.next_up()).unwrap();
    verify(&m, &[(x.next_down(), 1)]);
    m.remove(x.next_down()).unwrap();
    verify(&m, &[]);
}

#[test]
fn largest_divisors_and_one_outlier() {
    for x in [1., 0.75, 2f64.powi(400), f64::MAX] {
        let mut m = check(&[x]);
        while m.count() < MAX_COUNT {
            m.merge(&m.clone()).unwrap();
        }
        verify(&m, &[(x, MAX_COUNT)]);
        m.remove(x).unwrap();
        verify(&m, &[(x, MAX_COUNT - 1)]);
        m.push(x.next_down()).unwrap();
        verify(&m, &[(x, MAX_COUNT - 1), (x.next_down(), 1)]);
        m.remove(x.next_down()).unwrap();
        m.push(0.).unwrap();
        verify(&m, &[(x, MAX_COUNT - 1), (0., 1)]);
    }
}

#[test]
fn deterministic_mixed_scales_and_compact_bands() {
    let mut seed = 0x1af7b01e6e9d54a3u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed
    };
    for trial in 0..768 {
        let n = 2 + (random() % 8) as usize;
        let mut xs = [0.; 9];
        for v in &mut xs[..n] {
            let bits = random();
            let u = (bits >> 11) as f64 * 2f64.powi(-53);
            *v = match trial % 6 {
                0 => u,
                1 => 2. * u - 1.,
                2 => 0.75 + u * 2f64.powi(-40),
                3 => (2. * u - 1.) * 2f64.powi(-510),
                4 => (2. * u - 1.) * 2f64.powi(512),
                _ => f64::from_bits((bits & 0x800f_ffff_ffff_ffff) | ((random() % 2047) << 52)),
            };
        }
        check(&xs[..n]);
    }
}

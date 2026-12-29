// SPDX-License-Identifier: Apache-2.0
//! Differential checks using an independent integer residual and cloned storage.
use crate::{
    Error, MAX_COUNT, Moments, combine,
    raw::{Band, Dense},
};

pub(crate) fn integer(b: &Band) -> num_bigint::BigInt {
    let mut v = num_bigint::BigInt::from(0);
    for &w in b.words.iter().rev() {
        v <<= 32usize;
        v += w;
    }
    v << (32 * b.lo)
}

pub(crate) fn valid_big(next: &Dense) -> bool {
    let s = integer(&next.s);
    let q = integer(&next.q);
    let residual = q * next.n - &s * &s;
    match residual.sign() {
        num_bigint::Sign::Minus => false,
        num_bigint::Sign::NoSign => true,
        num_bigint::Sign::Plus => next.n > 1,
    }
}

fn expected_difference(a: &Dense, b: &Dense) -> Result<Dense, Error> {
    if b.n > a.n {
        return Err(Error::InvalidRemoval);
    }
    let mut next = a.clone();
    combine(&mut next, b, -1);
    let limit = i64::from(next.n) * i64::from(u32::MAX);
    if next.s.words.iter().any(|v| v.abs() > limit)
        || next.q.words.iter().any(|v| !(0..=limit).contains(v))
        || !valid_big(&next)
    {
        return Err(Error::InvalidRemoval);
    }
    Ok(next)
}

fn population(xs: &[f64]) -> Moments {
    let mut m = Moments::new();
    for &x in xs {
        m.push(x).unwrap();
    }
    m
}

// Compare unrounded digits at their absolute positions. Only padding may differ.
fn nonzero(b: &Band) -> impl Iterator<Item = (usize, i64)> + '_ {
    b.words
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, v)| v != 0)
        .map(|(i, v)| (b.lo + i, v))
}

fn check(
    a: &Moments,
    b: &Moments,
    op: impl FnOnce(&mut Moments) -> Result<(), Error>,
) -> Result<(), Error> {
    let expected = expected_difference(&a.0, &b.0);
    let result = expected.as_ref().map(|_| ()).map_err(|&e| e);
    let expected = expected.as_ref().unwrap_or(&a.0);
    let mut got = a.clone();
    let storage =
        |m: &Moments| [&m.0.s, &m.0.q].map(|b| (b.lo, b.words.as_ptr(), b.words.capacity()));
    let before = storage(&got);
    assert_eq!(op(&mut got), result);
    assert_eq!(got.0.n, expected.n);
    if result.is_err() {
        assert_eq!(storage(&got), before);
        assert_eq!(got.0.s.words, a.0.s.words);
        assert_eq!(got.0.q.words, a.0.q.words);
    } else {
        assert!(nonzero(&got.0.s).eq(nonzero(&expected.s)));
        assert!(nonzero(&got.0.q).eq(nonzero(&expected.q)));
    }
    result
}

fn compare(xs: &[f64], ys: &[f64]) -> Result<(), Error> {
    let a = population(xs);
    let b = population(ys);
    let result = check(&a, &b, |m| m.subtract(&b));
    if let &[x] = ys {
        assert_eq!(check(&a, &b, |m| m.remove(x)), result);
    }
    result
}

#[test]
fn rejected_removals_preserve_digits_and_storage() {
    let tiny = f64::from_bits(1);
    let x = f64::from_bits(u32::MAX as u64);
    let y = f64::from_bits(1 << 32);
    let z = f64::from_bits(65535);
    let v = f64::from_bits(0.75f64.to_bits() + 8);
    let cases: &[(&[f64], &[f64])] = &[
        // nQ and S² round to the same binary64 value, but nQ − S² = −3 ulp(v)².
        (&[v, v, v], &[v.next_up()]),
        (&[], &[0.]),                 // count
        (&[0., 0.], &[tiny]),         // negative Q, no allocated words
        (&[1., -1.], &[f64::MAX]),    // disjoint ranges
        (&[x, x, -y], &[-x]),         // excessive S digit despite positive residual
        (&[z, -z, z], &[0.]),         // excessive Q digit despite positive residual
        (&[1., 1., 1.], &[0.]),       // negative residual
        (&[1., 3.], &[2.]),           // positive residual after reaching n = 1
        (&[tiny, -tiny], &[0.]),      // positive residual below f64 range
        (&[tiny, tiny, tiny], &[0.]), // negative residual below f64 range
    ];
    for &(xs, ys) in cases {
        assert_eq!(compare(xs, ys), Err(Error::InvalidRemoval));
    }
}

#[test]
fn full_count_and_zero_padding() {
    let tiny = f64::from_bits(1);
    let mut stale = population(&[-0.75, tiny, f64::MAX]);
    for v in [tiny, f64::MAX] {
        stale.remove(v).unwrap();
    }
    let a = population(&[-0.75, 0.1, -0.1]);
    check(&a, &stale, |m| m.subtract(&stale)).unwrap();

    let repeat = |v| {
        let mut m = population(&[v]);
        while m.count() < MAX_COUNT {
            m.merge(&m.clone()).unwrap();
        }
        m
    };
    let a = repeat(f64::MAX);
    let b = repeat(-f64::MAX);
    assert_eq!(
        check(&a, &b, |m| m.subtract(&b)),
        Err(Error::InvalidRemoval)
    );
    check(&a, &a, |m| m.subtract(&a)).unwrap();
    check(&a, &population(&[f64::MAX]), |m| m.remove(f64::MAX)).unwrap();
}

#[test]
fn exact_subsets_and_perturbed_inputs() {
    let mut seed = 0x2142u64;
    for i in 0..512 {
        let mut xs = vec![];
        for j in 0..1 + i % 23 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let x = match i % 5 {
                0 => f64::from_bits(seed & 0xffef_ffff_ffff_ffff),
                1 => f64::from_bits(seed & 0x800f_ffff_ffff_ffff),
                2 => f64::from_bits(0.75f64.to_bits() + seed % 256),
                3 => [f64::MAX, -f64::MAX, f64::from_bits(1), -0.][j % 4],
                _ => (seed % 33) as f64 - 16.,
            };
            xs.push(x);
        }
        let mut ys: Vec<_> = xs.iter().copied().step_by(3).collect();
        compare(&xs, &ys).unwrap();
        compare(&xs, &xs[..1]).unwrap();
        ys[0] = -ys[0];
        // Non-members can still be consistent with all moment constraints.
        let _ = compare(&xs, &ys);
    }
}

// SPDX-License-Identifier: Apache-2.0
mod compact;
use crate::raw::Dense;
pub(crate) use compact::compact_numerator;

// A view works for both persistent bands and tentative differences on the stack.
pub(crate) struct Digits<'a> {
    pub n: i32,
    pub s_lo: usize,
    pub s: &'a [i64],
    pub q_lo: usize,
    pub q: &'a [i64],
}
impl<'a> From<&'a Dense> for Digits<'a> {
    fn from(d: &'a Dense) -> Self {
        Self {
            n: d.n,
            s_lo: d.s.lo,
            s: &d.s.words,
            q_lo: d.q.lo,
            q: &d.q.words,
        }
    }
}

// The input bands use signed, redundant radix-2^32 digits. Normalize the sum
// before squaring to bound each diagonal by 67 products of 32-bit digits.
fn dimensions(d: &Digits<'_>) -> (usize, usize, usize) {
    let base = d.s_lo.min(d.q_lo / 2);
    let s = d.s_lo - base + d.s.len() + 1;
    let q = d.q_lo - 2 * base + d.q.len() + 2;
    (base, s, q.max(2 * s))
}
// Emit the low words of nQ - S², least significant first. The remaining
// signed carry is -1 for a negative result and 0 otherwise. dimensions()
// reserves two extra words for nQ (n² <= 2^60) and twice the length of
// the normalized sum for S², so each term fits even before cancellation.
fn numerator(
    d: &Digits<'_>,
    base: usize,
    s: &mut [i64],
    nq: usize,
    mut emit: impl FnMut(usize, u32),
) -> i128 {
    let off = d.s_lo - base;
    s[..off].fill(0);
    let mut carry = 0i64;
    for (out, &v) in s[off..].iter_mut().zip(d.s) {
        let t = v + carry;
        carry = t / (1i64 << 32);
        *out = t % (1i64 << 32);
    }
    *s.last_mut().unwrap() = carry;
    let qoff = d.q_lo - 2 * base;
    let mut acc = 0i128;
    for k in 0..nq {
        if let Some(&q) = d.q.get(k.wrapping_sub(qoff)) {
            acc += q as i128 * d.n as i128;
        }
        let first = (k + 1).saturating_sub(s.len());
        let mut cross = 0i128;
        for i in first..k.div_ceil(2) {
            cross += s[i] as i128 * s[k - i] as i128
        }
        acc -= 2 * cross;
        if k % 2 == 0 && k / 2 < s.len() {
            acc -= (s[k / 2] as i128).pow(2);
        }
        emit(k, acc as u32);
        acc >>= 32;
    }
    acc
}

pub(crate) fn trim(lo: usize, w: &[i64]) -> (usize, &[i64]) {
    let Some(i) = w.iter().position(|&v| v != 0) else {
        return (lo, &[]);
    };
    let j = w.iter().rposition(|&v| v != 0).unwrap();
    (lo + i, &w[i..=j])
}

pub(crate) fn exact_residual(d: &Digits<'_>) -> bool {
    let (base, ns, nq) = dimensions(d);
    let mut any = 0;
    let carry = numerator(d, base, &mut [0i64; 67][..ns], nq, |_, v| any |= v);
    carry == 0 && (d.n > 1 || any == 0)
}

fn compute(d: &Digits<'_>, base: usize, s: &mut [i64], num: &mut [u32], correction: u64) -> f64 {
    let acc = numerator(d, base, s, num.len(), |k, v| num[k] = v);
    assert_eq!(acc, 0);
    rounded(
        num,
        d.n as u64 * (d.n as u64 - correction),
        64 * base as i32 - 2148,
    )
}

// Round (a / den) * 2^scale once, ties to even. den <= 2^60.
// Keep 54 or 55 quotient bits (fewer for subnormals). Because the
// integer denominator is positive, low discarded numerator bits cannot
// change the truncated quotient. They do affect the sticky bit.
fn rounded(a: &[u32], den: u64, scale: i32) -> f64 {
    let Some(last) = a.iter().rposition(|&x| x != 0) else {
        return 0.;
    };
    let high = 32 * last as i32 + a[last].ilog2() as i32;
    let shift = (high - den.ilog2() as i32 - 54).max(-1075 - scale);
    if shift > high {
        return 0.;
    }
    let drop = shift.max(0) as usize;
    let start = drop / 32;
    let bit = drop % 32;
    let mut top = (a[start] >> bit) as u128;
    for (i, &word) in a[start..=last].iter().enumerate().skip(1) {
        top |= u128::from(word) << (i * 32 - bit);
    }
    if shift < 0 {
        top <<= -shift;
    }
    let q = (top / den as u128) as u64;
    let guard = if q >= 1 << 54 { 2 } else { 1 };
    let mut significand = q >> guard;
    if q & (1 << (guard - 1)) != 0 {
        let sticky = significand & 1 != 0
            || (guard == 2 && q & 1 != 0)
            || top != q as u128 * den as u128
            || (a[start] & ((1u32 << bit) - 1)) != 0
            || a[..start].iter().any(|&v| v != 0);
        significand += sticky as u64;
    }
    let exponent = scale + shift + guard + 1074;
    if exponent >= 2046 {
        return f64::INFINITY;
    }
    debug_assert!(exponent >= 0);
    f64::from_bits(((exponent as u64) << 52) + significand)
}
impl Dense {
    /// Correctly rounded population variance for a nonempty live window.
    #[inline]
    pub(crate) fn population_variance(&self) -> Option<f64> {
        (self.n > 0).then(|| variance(self, false))
    }

    /// Correctly rounded mean using the exact first moment.
    #[inline]
    pub(crate) fn mean(&self) -> Option<f64> {
        (self.n > 0).then(|| sum_over(&self.s.words, self.s.lo, self.n as u64))
    }
}

#[inline]
pub(crate) fn variance(d: &Dense, sample: bool) -> f64 {
    debug_assert!(d.n > i32::from(sample));
    if !sample {
        if let Some(value) = d.try_sparse_variance() {
            return value;
        }
    }
    compact::evaluate(d, sample).unwrap_or_else(|| stack_variance(&Digits::from(d), sample))
}

// Keep the full-width scratch off the compact path.
#[inline(never)]
pub(crate) fn stack_variance(d: &Digits<'_>, sample: bool) -> f64 {
    let (base, ns, nq) = dimensions(d);
    compute(
        d,
        base,
        &mut [0i64; 67][..ns],
        &mut [0u32; 134][..nq],
        sample as u64,
    )
}

// Normalize into two's complement with a spare sign word. The magnitude
// fits in 67 words even for 2^30 copies of f64::MAX.
pub(crate) fn sum_over(words: &[i64], lo: usize, den: u64) -> f64 {
    let mut buf = [0u32; 67];
    let a = &mut buf[..words.len() + 1];
    let mut carry = 0i64;
    for (word, &v) in a.iter_mut().zip(words) {
        carry += v;
        *word = carry as u32;
        carry >>= 32;
    }
    *a.last_mut().unwrap() = carry as u32;
    if carry < 0 {
        let mut inc = true;
        for w in a.iter_mut() {
            (*w, inc) = (!*w).overflowing_add(inc as u32);
        }
    }
    let x = rounded(a, den, 32 * lo as i32 - 1074);
    if carry < 0 { -x } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::subtraction_tests::{integer, valid_big};
    use num_bigint::BigInt;
    use num_rational::BigRational;
    use num_traits::ToPrimitive;

    fn check_residual(d: &Dense) -> bool {
        let expected = valid_big(d);
        assert_eq!(exact_residual(&Digits::from(d)), expected);
        expected
    }

    fn reference(d: &Dense) -> f64 {
        let s = integer(&d.s);
        let q = integer(&d.q);
        let num = q * d.n - &s * &s;
        let den = BigInt::from(i64::from(d.n).pow(2)) << 2148usize;
        BigRational::new_raw(num, den).to_f64().unwrap()
    }

    fn remove(d: &mut Dense, x: f64) {
        let mut part = Dense::default();
        part.push(x);
        crate::combine(d, &part, -1);
    }

    #[test]
    fn residual_after_removal() {
        let tiny = f64::from_bits(1);
        let mut d = Dense::default();
        assert!(check_residual(&d));
        d.push(tiny);
        assert!(check_residual(&d));
        d.push(-tiny);
        assert!(check_residual(&d));
        remove(&mut d, 0.); // Positive residual for a purported singleton.
        assert!(!check_residual(&d));
        d.push(tiny);
        remove(&mut d, -tiny); // S = 2, Q = 2 and n = 1 in subnormal units.
        assert!(!check_residual(&d));
        d.push(tiny); // n = 2, still negative.
        assert!(!check_residual(&d));

        // Full-width, maximum population. A perturbation in the least
        // significant square digit must remain detectable after cancellation.
        let mut d = Dense::default();
        d.push(tiny);
        remove(&mut d, tiny);
        d.push(-f64::MAX);
        while d.n < crate::MAX_COUNT as i32 {
            d.n *= 2;
            for v in d.s.words.iter_mut().chain(&mut d.q.words) {
                *v *= 2;
            }
        }
        assert!(check_residual(&d));
        d.q.words[0] += 1;
        assert!(check_residual(&d));
        d.s.words[0] -= 1;
        assert!(!check_residual(&d));
    }

    #[test]
    fn residual_across_exponents() {
        let mut seed = 91u64;
        for i in 0..1024 {
            let mut d = Dense::default();
            for _ in 0..1 + i % 9 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                d.push(f64::from_bits(seed & 0xffef_ffff_ffff_ffff));
            }
            assert!(check_residual(&d));
            d.q.words.fill(0);
            assert!(!check_residual(&d));
        }
    }

    #[test]
    fn mixed_scales_against_rational() {
        let mut d = Dense::default();
        let mut seed = 123u64;
        for i in 0..12000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            if i % 41 == 0 {
                d = Dense::default()
            }
            let x = match i / 41 % 5 {
                0 => f64::from_bits(seed & 0xffef_ffff_ffff_ffff),
                1 => f64::from_bits((seed & ((1 << 52) - 1)) | ((480 + (i % 13) as u64) << 52)),
                2 => 0.75 + (seed % 512) as f64 * 2f64.powi(-53),
                3 => (seed >> 11) as f64 * 2f64.powi(-53),
                _ => {
                    if i % 3 == 0 {
                        -0.1
                    } else {
                        0.1
                    }
                }
            };
            d.push(x);
            assert_eq!(
                variance(&d, false).to_bits(),
                reference(&d).to_bits(),
                "{i}"
            );
        }
    }
    #[test]
    fn rounding_edges() {
        for (a, den, scale, want) in [
            (1, 1, -1075, 0.),
            (3, 1, -1075, f64::from_bits(2)),
            (5, 1, -1075, f64::from_bits(2)),
            (1, 3, -1073, f64::from_bits(1)),
            ((1u64 << 53) - 1, 1, -1075, f64::MIN_POSITIVE),
            ((1u64 << 53) + 1, 1, -53, 1.),
            ((1u64 << 53) + 3, 1, -53, f64::from_bits(1f64.to_bits() + 2)),
            ((1u64 << 54) - 1, 1, 970, f64::INFINITY),
            ((1u64 << 53) - 1, 1, 971, f64::MAX),
        ] {
            assert_eq!(rounded(&[a as u32, (a >> 32) as u32], den, scale), want)
        }
        let mut d = Dense::default();
        for x in [0., f64::from_bits(1), f64::MAX, -f64::MAX] {
            d.push(x);
            assert_eq!(variance(&d, false), reference(&d));
        }
        for x in [0.1, -0.5, 1., f64::MAX, f64::from_bits(1)] {
            let mut d = Dense::default();
            d.push(x);
            d.push(0.);
            for _ in 1..=30 {
                assert_eq!(variance(&d, false), reference(&d));
                if d.n < 1 << 30 {
                    d.n *= 2;
                    for w in d.s.words.iter_mut().chain(d.q.words.iter_mut()) {
                        *w *= 2;
                    }
                }
            }
        }
    }
}

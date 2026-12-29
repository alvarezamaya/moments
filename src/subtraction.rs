// SPDX-License-Identifier: Apache-2.0
//! Transactional subtraction of a scalar or a dense population.
//!
//! Each observation contributes to a fixed set of radix positions. Neither
//! insertion nor merging carries into adjacent positions. A genuine subset
//! therefore fits in the receiver's bands, even after cancellation. Padding
//! left behind by earlier removals is harmless as long as it is zero.
//!
//! After checking containment, stage the difference, prove its digit and
//! residual bounds, then copy equal-length slices into the existing buffers.
//! Only the final step mutates the receiver. This gives failure atomicity
//! without a heap allocation on either path. See [`crate::accumulation`]
//! for the derivations and the distinction between validity and membership.
use crate::{
    Error,
    evaluation::{Digits, compact_numerator, exact_residual},
    raw::{Dense, Term},
};

// A part that has itself had values removed can have wider zero padding.
// Nonzero digits outside the retained range cannot belong to this window.
#[inline]
fn subtract_band(dst: &mut [i64], lo: usize, part_lo: usize, mut p: &[i64]) -> Result<(), Error> {
    let mut offset = part_lo.saturating_sub(lo);
    if part_lo < lo || offset + p.len() > dst.len() {
        let skip = lo.saturating_sub(part_lo).min(p.len());
        let end = skip + (p.len() - skip).min(dst.len().saturating_sub(offset));
        if p[..skip].iter().chain(&p[end..]).any(|&v| v != 0) {
            return Err(Error::InvalidRemoval);
        }
        p = &p[skip..end];
        offset = offset.min(dst.len());
    }
    for (a, &b) in dst[offset..].iter_mut().zip(p) {
        *a -= b;
    }
    Ok(())
}

pub(crate) fn scalar(dst: &mut Dense, x: f64) -> Result<(), Error> {
    let term = Term::new(x);
    let (s_lo, s) = term.sum();
    let (q_lo, q) = term.square();
    subtract(
        dst,
        &Digits {
            n: 1,
            s_lo,
            s: &s,
            q_lo,
            q: &q,
        },
    )
}

/// Check the count before staging even one digit.
///
/// Each input digit has magnitude at most 2³⁰(2³² − 1). The tentative
/// difference therefore has magnitude at most 2⁶³ − 2³¹. Both subtraction
/// and signed absolute value are safe even for an inconsistent request.
/// A nonempty all-zero part still lowers the remaining count and tightens
/// every bound, so only a zero *count* justifies returning early.
#[inline]
pub(crate) fn subtract(dst: &mut Dense, part: &Digits<'_>) -> Result<(), Error> {
    let count = part.n;
    if !(0..=dst.n).contains(&count) {
        return Err(Error::InvalidRemoval);
    }
    if count == 0 {
        return Ok(());
    }
    let n = dst.n - count;
    // If inputs occupy one exponent block, fixed copy lengths let
    // LLVM keep the common case in registers.
    match (dst.s.words.len(), dst.q.words.len()) {
        (3, 5) => stage::<3, 5>(dst, n, part),
        (3, 6) => stage::<3, 6>(dst, n, part),
        // Bias-adjusted exponent e <= 2045, giving max lengths
        // floor(e/32)+3 and floor(2e/32)+5.
        _ => stage::<66, 132>(dst, n, part),
    }
}

#[inline(always)]
fn stage<const S: usize, const Q: usize>(
    dst: &mut Dense,
    n: i32,
    part: &Digits<'_>,
) -> Result<(), Error> {
    let s = &mut [0i64; S][..dst.s.words.len()];
    let q = &mut [0i64; Q][..dst.q.words.len()];
    s.copy_from_slice(&dst.s.words);
    q.copy_from_slice(&dst.q.words);
    subtract_band(s, dst.s.lo, part.s_lo, part.s)?;
    subtract_band(q, dst.q.lo, part.q_lo, part.q)?;
    let limit = i64::from(n) * i64::from(u32::MAX);
    if s.iter().any(|v| v.abs() > limit) || q.iter().any(|v| !(0..=limit).contains(v)) {
        return Err(Error::InvalidRemoval);
    }
    let digits = Digits {
        n,
        s_lo: dst.s.lo,
        s,
        q_lo: dst.q.lo,
        q,
    };
    if !certified(&digits) && !full_check(&digits) {
        return Err(Error::InvalidRemoval);
    }
    // Both lengths are unchanged since the initial copy. No fallible
    // work remains after this point.
    dst.s.words.copy_from_slice(s);
    dst.q.words.copy_from_slice(q);
    dst.n = n;
    Ok(())
}

/// A one-sided certificate for `nQ ≥ S²`. A false result means the
/// caller must evaluate the full integer residual.
///
/// The caller has checked *all* digit bounds at count `n`. For `n = 0`
/// those checks force both bands to zero. A singleton requires equality,
/// so it always uses the full check. For larger populations a zero sum
/// alone suffices because every square digit is nonnegative.
#[inline]
fn certified(d: &Digits<'_>) -> bool {
    if d.n <= 1 {
        return d.n == 0;
    }
    let Some(i) = d.s.iter().rposition(|&w| w != 0) else {
        return true;
    };
    bound_at(d, i)
}
/// Let `k` be the absolute position of the highest nonzero sum digit.
/// At radix `B = 2³²`, the omitted terms in `S / Bᵏ` have magnitude at most
/// `n(B − 1) × (B⁻¹ + … + B⁻ᵏ) ≤ n`. The two nonnegative square digits at
/// positions `2k` and `2k + 1` contribute a lower bound for `Q / B²ᵏ`.
/// The products compared below are at most `(nB)² ≤ 2¹²⁴`.
#[inline]
fn bound_at(d: &Digits<'_>, i: usize) -> bool {
    let n = d.n as u128;
    let upper = d.s[i].unsigned_abs() as u128 + n;
    let k = d.s_lo + i;
    let digit = |i: usize| d.q.get(i.wrapping_sub(d.q_lo)).copied().unwrap_or(0) as u128;
    let lower = digit(2 * k) + (digit(2 * k + 1) << 32);
    n * lower >= upper * upper
}

/// Compute the sign and zero status of `nQ − S²` without rounding.
///
/// A three-digit sum permits direct squaring of its redundant digits.
/// Each diagonal contains at most three products of magnitude below
/// 2¹²⁴. Adding a square digit times the count (below 2⁹²) and a carry
/// of magnitude at most 2⁹⁴ gives magnitude below 2¹²⁶. The arithmetic
/// shift by 32 restores the carry bound, including for negative values.
///
/// After six steps the residual is the nonnegative six-digit remainder
/// plus the final signed carry times `B⁶`. The carry determines the sign.
/// Equality also requires every emitted digit to vanish. A longer sum
/// uses normalized convolution to bound its larger diagonals.
#[inline]
fn full_check(d: &Digits<'_>) -> bool {
    let mut any = 0;
    match compact_numerator(d, |_, word| any |= word) {
        Some(carry) => carry >= 0 && (d.n > 1 || (carry == 0 && any == 0)),
        None => wide_check(d),
    }
}

// Long-lived windows often contain many zero digits from expired
// extremes. Do not square the inactive range on an inconclusive bound.
fn wide_check(d: &Digits<'_>) -> bool {
    use crate::evaluation::trim;
    let (s_lo, s) = trim(d.s_lo, d.s);
    let (q_lo, q) = trim(d.q_lo, d.q);
    exact_residual(&Digits {
        n: d.n,
        s_lo,
        s,
        q_lo,
        q,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_COUNT, raw::Band, subtraction_tests::valid_big};

    // Include impossible populations with valid digit bounds. In particular,
    // a loose bound may defer a negative residual but must never accept it.
    #[test]
    fn integer_bounds_and_exact_fallback_agree_with_bigint() {
        let mut seed = 49u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        let (mut accepted, mut rejected, mut fallback) = (0, 0, 0);
        for n in [1, 2, 17, MAX_COUNT as i32] {
            let limit = n as u64 * u32::MAX as u64;
            for (len, offset, qlen) in [(3, 0, 5), (3, 1, 5), (3, 0, 6), (4, 1, 6), (66, 0, 132)] {
                let mut d = Dense {
                    n,
                    s: Band {
                        lo: 0,
                        words: vec![0; len],
                    },
                    q: Band {
                        lo: offset,
                        words: vec![0; qlen],
                    },
                };
                for i in 0..96 {
                    for s in &mut d.s.words {
                        let magnitude = match i % 4 {
                            0 => limit,
                            1 => next() % (n as u64 + 1),
                            _ => next() % (limit + 1),
                        };
                        *s = if next() >> 63 != 0 {
                            magnitude as i64
                        } else {
                            -(magnitude as i64)
                        };
                    }
                    for q in &mut d.q.words {
                        *q = match i % 5 {
                            0 => 0,
                            1 => limit as i64,
                            _ => (next() % (limit + 1)) as i64,
                        };
                    }
                    if i % 7 == 0 {
                        d.s.words[len - 1] = 0;
                    }
                    let view = Digits::from(&d);
                    let want = valid_big(&d);
                    assert_eq!(full_check(&view), want);
                    if certified(&view) {
                        assert!(want);
                        accepted += 1;
                    } else if want {
                        fallback += 1;
                    } else {
                        rejected += 1;
                    }
                }
            }
        }
        assert!(accepted > 0 && rejected > 0 && fallback > 0);
    }
}

// SPDX-License-Identifier: Apache-2.0
//! Evaluate nQ − S² without normalizing the three signed digits of S.
//! The proof and rounding contract live in [crate::variance].
use super::{Dense, Digits, rounded};

impl Dense {
    /// A sparse ratio at the offsets occupied by 1.0, when both inputs
    /// to the floating-point division are exactly representable.
    #[inline]
    pub(super) fn try_sparse_variance(&self) -> Option<f64> {
        if self.n <= 0 {
            return None;
        }
        if self.s.words.is_empty() && self.q.words.is_empty() {
            return Some(0.0);
        }
        if self.s.lo != 31
            || self.q.lo != 63
            || self.s.words.len() != 3
            || self.q.words.len() != 5
            || self.s.words[..2] != [0; 2]
            || self.q.words[..4] != [0; 4]
        {
            return None;
        }
        // S = s / 2^18 and Q = q / 2^4. Both products fit in 124 bits.
        let n = self.n as u128;
        let s = i128::from(self.s.words[2]);
        let q = u128::try_from(self.q.words[4]).ok()?;
        let residual = ((n * q) << 32).checked_sub((s * s) as u128)?;
        let cancel = residual.trailing_zeros().min(36);
        let num = residual >> cancel;
        let den = (n * n) << (36 - cancel);
        if num > 1 << 53 || den > 1 << 53 {
            return None;
        }
        Some((num as u64 as f64) / (den as u64 as f64))
    }
}

// Permit stale zero padding only when the whole stored range fits.
// A missing low or high square digit contributes zero.
#[inline]
fn bands(d: &Digits<'_>) -> Option<([i64; 3], [i64; 6])> {
    let sum = d.s.try_into().ok()?;
    let q = match (d.q_lo.wrapping_sub(2 * d.s_lo), d.q) {
        (0, &[a, b, c, e, f, g]) => [a, b, c, e, f, g],
        (0, &[a, b, c, e, f]) => [a, b, c, e, f, 0],
        (1, &[a, b, c, e, f]) => [0, a, b, c, e, f],
        _ => return None,
    };
    Some((sum, q))
}

/// Emit the six low words of nQ − S² and return its signed high carry.
/// A subtraction needs just the sign and zero test. A variance query needs
/// every word. One kernel keeps their placement and carry rules identical.
#[inline(always)]
pub(crate) fn compact_numerator(d: &Digits<'_>, mut emit: impl FnMut(usize, u32)) -> Option<i128> {
    let (sum, q) = bands(d)?;
    let [a, b, c] = sum.map(i128::from);
    let n = i128::from(d.n);
    let square = [a * a, 2 * a * b, 2 * a * c + b * b, 2 * b * c, c * c, 0];
    let mut carry = 0i128;
    for i in 0..6 {
        carry += n * i128::from(q[i]) - square[i];
        // Nonnegative remainder even for a negative partial result.
        emit(i, carry as u32);
        carry >>= 32;
    }
    Some(carry)
}

#[inline]
pub(super) fn evaluate(d: &Dense, sample: bool) -> Option<f64> {
    let mut words = [0u32; 8];
    let carry = compact_numerator(&Digits::from(d), |i, x| words[i] = x)?;
    // nQ < 2^252 in these units, and the variance numerator is nonnegative.
    debug_assert!((0..1i128 << 60).contains(&carry));
    words[6] = carry as u32;
    words[7] = (carry >> 32) as u32;
    let n = d.n as u64;
    Some(rounded(
        &words,
        n * (n - u64::from(sample)),
        64 * d.s.lo as i32 - 2148,
    ))
}

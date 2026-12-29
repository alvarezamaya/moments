// SPDX-License-Identifier: Apache-2.0
//! Error-free transforms and floating-point expansions.
//!
//! At 2<sup>53</sup>, the next larger `f64` is two units away. Adding
//! one lands exactly halfway between them, so the sum rounds back to
//! 2<sup>53</sup>. Where did the unit go?
//!
//! [`two_sum`] returns both the rounded sum (`hi`) and the missing unit
//! (`lo`). The identity `hi + lo = exact result` holds in real arithmetic.
//! Adding the parts back together in `f64` would simply repeat the rounding.
//! An [`Expansion`] keeps the two parts separate [\[1\]](crate#ref-1),
//! so the unit survives when you subtract the large term.
//!
//! ```rust
//! use moments::arithmetic::{two_sum, Expansion};
//!
//! let large = 2.0_f64.powi(53);
//! let pair = two_sum(large, 1.0)?;
//! assert_eq!((pair.hi, pair.lo), (large, 1.0));
//!
//! let mut expansion = Expansion::new();
//! for x in [large, 1.0, -large] {
//!     expansion.push(x)?;
//! }
//! assert_eq!(expansion.components(), &[1.0]);
//! # Ok::<(), moments::Error>(())
//! ```
//!
//! [`fast_two_sum`] computes the same pair by first ordering the operands
//! by magnitude. For multiplication, [`two_product`] recovers the rounding
//! error with a fused multiply-add when the correction fits in an `f64`.
//!
//! # Arithmetic assumptions
//!
//! The guarantees below rely on IEEE binary64 with round-to-nearest,
//! ties-to-even and gradual underflow [\[2\]](crate#ref-2).
//! Each addition and subtraction must round as written. Reassociation,
//! extended-precision intermediates, or flushing subnormals to zero
//! can invalidate a transform. The multiply-add in [`two_product`]
//! specifically requires *one* rounding of the combined expression.
//!
//! Every finite `f64` is an integer multiple of 2<sup>−1074</sup>.
//! An exact sum is still a multiple of that unit, but a product can
//! contain smaller bits. This is why [`two_product`] can report
//! [`Error::ResidualUnderflow`]. [`Moments`](crate::Moments) uses
//! 2<sup>−2148</sup> as the unit for its integer sum of squares, so it
//! can accumulate even the square of the smallest subnormal exactly.
use crate::Error;

/// The rounded result of a transform and its exact correction.
///
/// The two components sum to the exact answer in real arithmetic. Keep
/// them separate if you need the correction in a later calculation.
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub struct Pair {
    /// The result rounded to the nearest `f64`, with ties to even.
    pub hi: f64,
    /// The exact result minus [`hi`](Self::hi), including the sign of the correction.
    pub lo: f64,
}
fn checked(a: f64, b: f64, hi: f64) -> Result<(), Error> {
    if !a.is_finite() || !b.is_finite() {
        Err(Error::NonFinite)
    } else if !hi.is_finite() {
        Err(Error::Overflow)
    } else {
        Ok(())
    }
}
/// Returns the rounded sum and its exact correction using Knuth's TwoSum.
///
/// You can pass the operands in either order. TwoSum [\[2\]](crate#ref-2)
/// reconstructs how much each operand contributed to the rounded sum.
///
/// Let `hi` be the rounded sum and `v = hi - a`, rounded again. If
/// reconstructing `v` overflows, retry with the larger magnitude first
/// using [`fast_two_sum`]. Otherwise `hi - v` and `v` sum to `hi` exactly.
/// Subtracting them from the original operands recovers the discarded
/// parts. The final addition combines those parts into one exact error.
///
/// # Errors
///
/// Returns [`Error::NonFinite`] for a nonfinite input or [`Error::Overflow`]
/// when the rounded sum is infinite.
pub fn two_sum(a: f64, b: f64) -> Result<Pair, Error> {
    let hi = a + b;
    checked(a, b, hi)?;
    let v = hi - a;
    // Rounding near f64::MAX can push this intermediate over the
    // overflow threshold even when the exact correction fits.
    if !v.is_finite() {
        return fast_two_sum(a, b);
    }
    Ok(Pair {
        hi,
        lo: (a - (hi - v)) + (b - v),
    })
}
/// Returns the same sum and correction as [`two_sum`] using FastTwoSum.
///
/// The function puts the larger magnitude first, so you can pass the
/// operands in either order. The comparison can cost more than the
/// arithmetic it saves.
///
/// After ordering, `|a| ≥ |b|`. For like signs, `hi` lies between
/// `a` and `2a` in magnitude, so Sterbenz's lemma [\[2\]](crate#ref-2)
/// makes `hi - a` exact. For unlike signs with `|b| ≥ |a| / 2` the same
/// lemma gives an exact sum and hence `hi - a = b`. Otherwise `hi` has
/// the sign of `a` and magnitude at least `|a| / 2`, so `hi - a` is
/// again exact. The low term therefore reduces to `b - (hi - a)`.
///
/// # Errors
///
/// Returns [`Error::NonFinite`] for a nonfinite input or [`Error::Overflow`]
/// when the rounded sum is infinite.
pub fn fast_two_sum(a: f64, b: f64) -> Result<Pair, Error> {
    let (a, b) = if a.abs() < b.abs() { (b, a) } else { (a, b) };
    let hi = a + b;
    checked(a, b, hi)?;
    Ok(Pair {
        hi,
        lo: b - (hi - a),
    })
}
// Exponent of the least significant set bit of a finite nonzero number.
fn quantum(x: f64) -> i32 {
    let bits = x.to_bits();
    let e = ((bits >> 52) & 2047) as i32;
    let m = (bits & ((1 << 52) - 1)) | (((e != 0) as u64) << 52);
    e.max(1) - 1075 + m.trailing_zeros() as i32
}
/// Returns the rounded product and its exact correction using TwoProduct.
///
/// A finite, normal result for `a * b` can still leave a correction too
/// small for a single `f64`. The underflow test checks the position of
/// the lowest bit of the exact product before computing that correction.
///
/// Write each nonzero operand as an odd integer times a power of two.
/// The product of two odd integers is odd, so the exponents add to give
/// the exact position of the lowest product bit. If it lies below
/// 2<sup>−1074</sup>, no finite sum of binary64 values can express the
/// product, even when its rounded high part is normal.
///
/// Otherwise the exact product has at most 106 significant bits. Rounding
/// to the nearest 53-bit significand leaves a correction with at most
/// 53 significant bits on the binary64 grid. A fused multiply-add forms
/// that correction without rounding the multiplication a second time
/// [\[2\]](crate#ref-2).
///
/// ```rust
/// use moments::{arithmetic::two_product, Error};
///
/// let a = f64::MIN_POSITIVE.next_up();
/// let b = 1.0 + f64::EPSILON;
/// assert!((a * b).is_normal());
/// assert_eq!(two_product(a, b), Err(Error::ResidualUnderflow));
/// ```
///
/// # Errors
///
/// Returns [`Error::NonFinite`] for nonfinite input, [`Error::Overflow`]
/// for an infinite rounded product, or [`Error::ResidualUnderflow`] when
/// the exact low bits fall below the binary64 grid.
pub fn two_product(a: f64, b: f64) -> Result<Pair, Error> {
    let hi = a * b;
    checked(a, b, hi)?;
    if a != 0. && b != 0. && quantum(a) + quantum(b) < -1074 {
        return Err(Error::ResidualUnderflow);
    }
    Ok(Pair {
        hi,
        lo: a.mul_add(b, -hi),
    })
}

/// Represents a number as a sum of nonoverlapping `f64` components.
///
/// The components are ordered by increasing magnitude. Use
/// [`components`](Self::components) to inspect the exact representation
/// or [`estimate`](Self::estimate) for a floating-point approximation.
///
/// Shewchuk's Grow-Expansion algorithm [\[1\]](crate#ref-1) visits the
/// components from smallest to largest. At each step, [`two_sum`] splits
/// the sum into a high part carried forward and a low part appended to
/// the result. The sum of the emitted terms plus the running value always
/// equals the input scalar plus all components consumed so far. Zeros can
/// be discarded, so an empty expansion represents zero.
///
/// With `k` retained components, inserting a nonzero scalar visits up to
/// `k` components and produces at most `k + 1`. Each nonzero residual is
/// retained without a separate compression pass. Up to four components
/// fit inline. Longer expansions can allocate.
///
/// Intermediate overflow can occur even if a later term would cancel
/// it. For exact summation across the full binary64 range use
/// [`ExactSum`](crate::ExactSum).
#[derive(Clone, Default, Debug)]
pub struct Expansion(smallvec::SmallVec<[f64; 4]>);
impl Expansion {
    /// Creates an empty expansion representing zero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// Returns `true` when no components remain.
    ///
    /// Exact cancellation can empty an expansion even after many updates.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Discards all components and releases any heap storage.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    /// Returns the components from least to most significant.
    #[must_use]
    pub fn components(&self) -> &[f64] {
        &self.0
    }
    /// Adds a scalar while retaining the rounding corrections.
    ///
    /// The new components are collected separately, so any error from
    /// [`two_sum`] leaves the original expansion unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NonFinite`] for nonfinite input or [`Error::Overflow`]
    /// if a partial sum overflows.
    pub fn push(&mut self, mut x: f64) -> Result<(), Error> {
        if !x.is_finite() {
            return Err(Error::NonFinite);
        }
        if x == 0. {
            return Ok(());
        }
        let mut next = smallvec::SmallVec::new();
        for &v in &self.0 {
            let Pair { hi, lo } = two_sum(x, v)?;
            if lo != 0. {
                next.push(lo)
            }
            x = hi;
        }
        if x != 0. {
            next.push(x)
        }
        self.0 = next;
        Ok(())
    }
    /// Adds the exact product of `a` and `b`.
    ///
    /// This keeps the correction that `push(a * b)` would lose. The
    /// expansion changes only after both parts of the product have
    /// been added successfully.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NonFinite`] for nonfinite input, [`Error::ResidualUnderflow`]
    /// if the product is off the binary64 grid, or [`Error::Overflow`] when
    /// the rounded product or an intermediate sum overflows.
    pub fn add_product(&mut self, a: f64, b: f64) -> Result<(), Error> {
        let Pair { hi, lo } = two_product(a, b)?;
        let mut tmp = self.clone();
        tmp.push(lo)?;
        tmp.push(hi)?;
        *self = tmp;
        Ok(())
    }
    /// Adds each component of the other expansion to the exact total.
    ///
    /// # Errors
    ///
    /// Intermediate overflow returns [`Error::Overflow`] and leaves
    /// the expansion unchanged.
    pub fn merge(&mut self, other: &Self) -> Result<(), Error> {
        self.combine(other, 1.)
    }
    /// Subtracts another expansion by adding each of its negated components.
    ///
    /// # Errors
    ///
    /// Intermediate overflow returns [`Error::Overflow`] and leaves
    /// the expansion unchanged.
    pub fn subtract(&mut self, other: &Self) -> Result<(), Error> {
        self.combine(other, -1.)
    }
    fn combine(&mut self, other: &Self, sign: f64) -> Result<(), Error> {
        let mut tmp = self.clone();
        for &v in &other.0 {
            tmp.push(sign * v)?;
        }
        *self = tmp;
        Ok(())
    }
    /// Estimates the value by adding the components from smallest to largest.
    ///
    /// Each addition rounds to `f64`, so the estimate can differ from
    /// the correctly rounded value of the exact sum.
    #[must_use]
    pub fn estimate(&self) -> f64 {
        self.0.iter().sum()
    }
}

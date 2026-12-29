// SPDX-License-Identifier: Apache-2.0
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]
//!
//! ## How the calculations work
//!
//! - [Why does merging in any order give the same result?](crate::accumulation)
//! - [How can a correctly rounded mean lead to the wrong variance?](crate::variance)
//! - [How do you recover the rounding error of a sum or product?](crate::arithmetic)

mod evaluation;
mod operators;
#[doc = include_str!("accumulation.md")]
pub mod accumulation {}
#[doc = include_str!("variance.md")]
pub mod variance {}
pub mod arithmetic;
mod raw;
mod subtraction;
use raw::Dense;

/// The maximum number of observations in [`Moments`] or terms in [`ExactSum`].
///
/// Removing observations from a population frees room for new ones.
/// Subtracting from an exact sum adds negated terms, which count toward
/// the same limit.
pub const MAX_COUNT: usize = 1 << 30;

/// An error from a checked update or an arithmetic transform.
///
/// If an update returns `Err`, you can keep using the accumulator in its
/// original state. Include a wildcard arm when matching on this enum so
/// your code can handle new variants in future releases.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// An input was infinite or NaN.
    NonFinite,
    /// The rounded result of an arithmetic transform was infinite.
    Overflow,
    /// The exact product has bits below the smallest positive `f64`.
    ///
    /// Even a normal rounded product can have a correction this small.
    /// See [`arithmetic::two_product`] for an example.
    ResidualUnderflow,
    /// The resulting observation or term count would exceed [`MAX_COUNT`].
    Capacity,
    /// The proposed removal failed a [consistency check](crate::accumulation).
    ///
    /// Some invalid removals pass these checks. You still need to track
    /// which observations belong to the population.
    InvalidRemoval,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Overflow => "floating-point transform overflowed",
            Self::ResidualUnderflow => "product residual below the binary64 range",
            Self::NonFinite => "expected a finite observation",
            Self::Capacity => "population limit exceeded",
            Self::InvalidRemoval => "inconsistent population subtraction",
        })
    }
}
impl std::error::Error for Error {}

/// Maintains the mean and variance of a stream of finite `f64` observations.
///
/// Use [`push`](Self::push) as observations arrive, or accumulate batches
/// separately and [`merge`](Self::merge) them in any order. A population
/// can contain up to [`MAX_COUNT`] observations at a time.
///
/// The accumulator stores the exact count, sum and sum of squares. Each
/// query rounds once to the nearest `f64`, with ties to even. Reading the
/// mean never introduces a rounding error into a later variance calculation.
///
/// To maintain a sliding window, keep a summary of each batch until it
/// expires. Only [`subtract`](Self::subtract) a batch whose observations
/// are still in the window. The [consistency checks](crate::accumulation)
/// cannot establish membership.
///
/// ```rust
/// use moments::Moments;
///
/// let mut window = Moments::new();
/// let mut oldest = Moments::new();
/// for latency in [12.0, 18.0] {
///     oldest.push(latency)?;
/// }
/// window.merge(&oldest)?;
/// window.push(30.0)?;
/// assert_eq!(window.mean(), Some(20.0));
///
/// window.subtract(&oldest)?;
/// assert_eq!(window.mean(), Some(30.0));
/// assert_eq!(window.sample_variance(), None);
/// # Ok::<(), moments::Error>(())
/// ```
#[derive(Default, Clone)]
pub struct Moments(Dense);

impl std::fmt::Debug for Moments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Moments")
            .field("count", &self.count())
            .field("sum", &self.sum())
            .field("mean", &self.mean())
            .finish()
    }
}

impl Moments {
    /// Creates an empty population.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// Returns the number of observations currently in the population.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.count()
    }
    /// Returns `true` if the population contains no observations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.n == 0
    }
    /// Discards all observations and releases the accumulator's storage.
    ///
    /// Removing the last observation also empties the population, but
    /// retains the storage for reuse.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    /// Adds one observation. Zeros and repeated values each count as
    /// one observation.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NonFinite`] for NaN or infinity, or [`Error::Capacity`]
    /// when the population already contains [`MAX_COUNT`] observations.
    pub fn push(&mut self, x: f64) -> Result<(), Error> {
        if !x.is_finite() {
            return Err(Error::NonFinite);
        }
        if self.count() == MAX_COUNT {
            return Err(Error::Capacity);
        }
        self.0.push(x);
        Ok(())
    }
    /// Adds every observation in `other` to this population.
    ///
    /// Merging the same batch twice counts each of its observations twice.
    /// The operation combines the exact totals, so you get the same results
    /// as if you had added the observations individually.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Capacity`] if the combined count exceeds [`MAX_COUNT`].
    pub fn merge(&mut self, other: &Self) -> Result<(), Error> {
        if self.count() + other.count() > MAX_COUNT {
            return Err(Error::Capacity);
        }
        combine(&mut self.0, &other.0, 1);
        Ok(())
    }
    /// Removes one occurrence of `x` without allocating.
    ///
    /// Call this only when you know that `x` is present. As with
    /// [`subtract`](Self::subtract), a successful check alone cannot
    /// establish that the observation belonged to the population.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NonFinite`] for NaN or infinity, or [`Error::InvalidRemoval`]
    /// if the population is empty or the remaining moments fail validation.
    pub fn remove(&mut self, x: f64) -> Result<(), Error> {
        if !x.is_finite() {
            return Err(Error::NonFinite);
        }
        subtraction::scalar(&mut self.0, x)
    }
    /// Removes the observations in `part` without allocating.
    ///
    /// Each value must occur at least as often in `self` as it does in
    /// `part`. For example, if the batch contains two copies of `3.0`,
    /// the population must still contain at least two copies. You need
    /// to track this yourself because different populations can have
    /// identical totals. Removing an empty batch has no effect.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidRemoval`] if the part is larger than the population
    /// or the remaining moments fail the [consistency checks](crate::accumulation).
    /// On error the entire population is unchanged.
    pub fn subtract(&mut self, part: &Self) -> Result<(), Error> {
        subtraction::subtract(&mut self.0, &evaluation::Digits::from(&part.0))
    }
    /// Returns the sum of the observations, or `0.0` for an empty population.
    ///
    /// Only the returned value is rounded to `f64`. Even if it overflows
    /// to signed infinity, [`mean`](Self::mean) and subsequent updates
    /// still use the exact sum.
    #[must_use]
    pub fn sum(&self) -> f64 {
        evaluation::sum_over(&self.0.s.words, self.0.s.lo, 1)
    }
    /// Returns the arithmetic mean, or `None` for an empty population.
    ///
    /// The division uses the exact sum. This keeps the mean finite even
    /// when the reported [`sum`](Self::sum) overflows.
    #[must_use]
    pub fn mean(&self) -> Option<f64> {
        self.0.mean()
    }
    /// Returns the population variance, or `None` for an empty population.
    ///
    /// This is the mean squared deviation from the exact mean, with
    /// divisor *n*. A single observation has variance zero. The
    /// [integer calculation](crate::variance) rounds once and never allocates.
    #[must_use]
    pub fn population_variance(&self) -> Option<f64> {
        self.0.population_variance()
    }
    /// Returns the sample variance, or `None` for fewer than two observations.
    ///
    /// The sum of squared deviations is divided by *n* − 1. Both variance
    /// queries use the same [exact numerator](crate::variance), so neither
    /// depends on a rounded intermediate result.
    #[must_use]
    pub fn sample_variance(&self) -> Option<f64> {
        (self.count() > 1).then(|| evaluation::variance(&self.0, true))
    }
}

fn combine(a: &mut Dense, b: &Dense, sign: i32) {
    for (x, y) in [(&mut a.s, &b.s), (&mut a.q, &b.q)] {
        combine_band(x, y, sign);
    }
    a.n += sign * b.n;
}
fn combine_band(x: &mut raw::Band, y: &raw::Band, sign: i32) {
    if y.words.is_empty() {
        return;
    }
    let end = y.lo + y.words.len();
    if y.lo < x.lo || end > x.lo + x.words.len() {
        x.grow(y.lo, end);
    }
    for (u, v) in x.words[y.lo - x.lo..].iter_mut().zip(&y.words) {
        *u += i64::from(sign) * v;
    }
}

/// Maintains the exact sum of up to [`MAX_COUNT`] finite `f64` terms.
///
/// Use this smaller accumulator when you only need a total. It omits
/// the sum of squares that [`Moments`] needs for variance calculations.
///
/// Subtracting another sum adds its negated terms. Even if two sums
/// cancel exactly, both sets of terms count toward the limit. Use
/// [`Moments`] if you need to remove observations from a population.
///
/// ```rust
/// use moments::ExactSum;
///
/// let mut total = ExactSum::new();
/// total += 5.0;
/// total -= 5.0;
/// assert_eq!(total.sum(), 0.0);
/// assert_eq!(total.count(), 2);
/// assert!(!total.is_empty());
/// ```
#[derive(Clone, Default)]
pub struct ExactSum {
    band: raw::Band,
    count: usize,
}

impl std::fmt::Debug for ExactSum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExactSum")
            .field("count", &self.count())
            .field("sum", &self.sum())
            .finish()
    }
}

impl ExactSum {
    /// Creates an empty sum.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// Returns the number of terms accumulated, including zeros and negated terms.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }
    /// Returns `true` if there are no terms. Terms that cancel still count.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    /// Discards all terms, resets the count and releases the storage.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
    /// Adds one finite term to the exact total.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NonFinite`] for NaN or infinity, or [`Error::Capacity`]
    /// when the sum already contains [`MAX_COUNT`] terms.
    pub fn push(&mut self, x: f64) -> Result<(), Error> {
        if !x.is_finite() {
            return Err(Error::NonFinite);
        }
        if self.count == MAX_COUNT {
            return Err(Error::Capacity);
        }
        self.band.push(x);
        self.count += 1;
        Ok(())
    }
    /// Adds the exact total and term count of `other` to this accumulator.
    ///
    /// This preserves contributions that would be lost if you called
    /// [`sum`](Self::sum) on `other` and added the rounded value.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Capacity`] if the combined term count exceeds [`MAX_COUNT`].
    pub fn merge(&mut self, other: &Self) -> Result<(), Error> {
        if self.count + other.count > MAX_COUNT {
            return Err(Error::Capacity);
        }
        combine_band(&mut self.band, &other.band, 1);
        self.count += other.count;
        Ok(())
    }
    /// Returns the total rounded once to `f64`, or `0.0` for an empty sum.
    ///
    /// If the result overflows to signed infinity, the exact total is
    /// still available for later updates.
    #[must_use]
    pub fn sum(&self) -> f64 {
        evaluation::sum_over(&self.band.words, self.band.lo, 1)
    }
    /// Subtracts the exact total of `other` by adding its negated terms.
    ///
    /// The term count increases by `other.count()`, even when the totals
    /// cancel exactly.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Capacity`] if the combined term count exceeds [`MAX_COUNT`].
    pub fn subtract(&mut self, other: &Self) -> Result<(), Error> {
        if self.count + other.count > MAX_COUNT {
            return Err(Error::Capacity);
        }
        combine_band(&mut self.band, &other.band, -1);
        self.count += other.count;
        Ok(())
    }
}

#[cfg(test)]
mod subtraction_tests;

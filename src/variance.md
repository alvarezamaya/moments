How [`Moments`] computes variance without first rounding the mean.

Take two consecutive `f64` values, 1 and 1 + 2<sup>−52</sup>. Their
exact mean lies halfway between them, at 1 + 2<sup>−53</sup>. The
nearest-even rounding rule [\[2\]](crate#ref-2) gives 1. What happens
if we use that rounded mean to compute the variance?

Each observation is 2<sup>−53</sup> from the exact mean, so the population
variance is 2<sup>−106</sup>. Measured from the rounded mean, the two
distances become 0 and 2<sup>−52</sup>. Averaging their squares would
give 2<sup>−105</sup>, **twice the correct value**.

```rust
use moments::Moments;

let a = 1.0_f64;
let b = a.next_up();
let mut m = Moments::new();
m.push(a)?;
m.push(b)?;

let rounded_mean = m.mean().unwrap();
assert_eq!(rounded_mean, a);
let naive = ((a - rounded_mean).powi(2) + (b - rounded_mean).powi(2)) / 2.0;
assert_eq!(naive, 2.0_f64.powi(-105));
assert_eq!(m.population_variance(), Some(2.0_f64.powi(-106)));
assert_eq!(m.sample_variance(), Some(2.0_f64.powi(-105)));
# Ok::<(), moments::Error>(())
```

The reported mean is correctly rounded. The error comes from using it
as an intermediate result. Both variance queries avoid this by starting
from the [exact totals](crate::accumulation) stored in the accumulator.

## Subtract first, divide last

Write each observation as *xᵢ* = *Xᵢ* · 2<sup>−1074</sup>, and let
*S* = Σ *Xᵢ* and *Q* = Σ *Xᵢ*². Expanding the squared deviations from
the exact mean and multiplying their sum by *n* in these integer units
gives the same residual used to check a removal:

> *R* = *nQ* − *S*² = Σ<sub>i&lt;j</sub> (*Xᵢ* − *Xⱼ*)².

In particular *R* is a nonnegative integer. The variance equals
(*R* / *d*) · 2<sup>−2148</sup>. For
[population variance](crate::Moments::population_variance) use *d* = *n*²,
and for [sample variance](crate::Moments::sample_variance) use
*d* = *n*(*n* − 1). Both queries return `None` if their divisor would be zero.
Keeping the subtraction in integer arithmetic is essential when the two terms
agree to hundreds of leading bits.

## Three ways to form the same value

The representation of the totals determines how much work is needed.
Population variance first tries a shortcut that often applies to streams
of zeros and ones. Sample variance starts with the three-digit case.
Both queries can fall back to the general calculation, which handles
the entire exponent range.

### A shortcut for population variance

Consider the [digit positions occupied by 1.0](crate::accumulation).
For radix *B* = 2³², suppose the only possible nonzero digits are *s*
at index 33 of the sum and *q* at index 67 of the sum of squares. In
the original units the two totals are *s* · 2<sup>−18</sup> and
*q* · 2<sup>−4</sup>. Substituting these totals into the formula for
population variance gives a ratio of integers:

> *V* = (*nq* · 2³² − *s*²) / (*n*² · 2³⁶).

The two terms in the numerator fit in 124 bits. Cancel up to 36 common
factors of two from the numerator and denominator. When both reduced
integers are at most 2⁵³, they convert exactly to binary64.
One division under round-to-nearest, ties-to-even,
gives the desired value, including when the numerator is zero. If either
reduced integer exceeds 2⁵³, the calculation continues with the integer
methods below.

The shortcut checks the stored bands directly, so it makes no assumption
about the original distribution. Two empty bands give zero immediately.
Otherwise the shortcut requires the same band layout as a single
observation of 1.0. If earlier observations widened those bands, the
shortcut can be skipped even after only zeros and ones remain.

### Three adjacent sum digits

Let *k* be the first stored sum position. Divide *S* by *B*<sup>k</sup>
and *Q* by *B*<sup>2k</sup>, accepting this layout only if the resulting
bands fit three and six positions respectively. A missing low or high
square digit contributes zero. The remaining scale is
2<sup>64k&nbsp;−&nbsp;2148</sup>. Squaring *a* + *bB* + *cB*² gives five
coefficients in ascending powers of *B*: *a*², 2*ab*, 2*ac* + *b*²,
2*bc*, and *c*².

The digits may be negative and are **not** normalized. Each has magnitude
below 2⁶². Even the central coefficient has magnitude below 3 · 2¹²⁴.
The contribution from *nQ* is below 2⁹² in each column. Inductively, if
the incoming carry has magnitude at most 2⁹⁴, the column lies strictly
between −2¹²⁶ and 2¹²⁶. Floor division by *B* restores the carry bound.
Thus signed 128-bit arithmetic suffices.

Store each column's low 32 bits and propagate the arithmetic right shift.
For example, −1 has low digit *B* − 1 and carry −1. Truncating division
towards zero here would break the identity. After six columns the residual
is nonnegative and at most *nQ* &lt; *n*² · *B*⁶ ≤ 2²⁵² in these units.
Two more words hold the carry. The eight-word result is exact, even when
the sum and square terms almost cancel.

### Arbitrary exponent span

A wider sum can put enough products in one column to exceed the bound
above. To keep the products small, first propagate carries through the
sum, using signed remainders of magnitude below *B*. An extra digit
suffices for the final carry. At most 67 products contribute to a column,
so their combined magnitude is below 67 · 2⁶⁴. Adding the scaled square
digit and incoming carry still fits in an `i128`.

This path reserves up to 67 `i64` and 134 `u32` scratch words on the
stack. It covers the full range from the least subnormal through the
largest finite value. Storage does not depend on the stream length.

## Rounding the integer ratio

Both integer methods now have a value of the form
(*A* / *d*) · 2<sup>*e*</sup>, where *A* is a nonnegative integer and
*d* is a positive integer at most 2⁶⁰. If *A* is zero, the variance is
zero. Otherwise, the goal is to keep enough bits for a single correctly
rounded division, even when *A* spans many words.

Let *h* and *l* be the indices of the top bits of *A* and *d*, counting
from zero. The following shift keeps enough bits for rounding while
accounting for the smallest subnormal:

> *t* = max(*h* − *l* − 54, −1075 − *e*).

For positive *t*, keep *T* = floor(*A* / 2<sup>t</sup>) and remember
whether any discarded bit was set. For negative *t*, shift left exactly.
When *t* is zero, *T* is simply *A*. If the shift discards every bit of
*A*, the variance lies below half the smallest subnormal and rounds to
zero.

Otherwise the top bit of *T* is at most *l* + 54 ≤ 114. Integer division
*q* = floor(*T* / *d*) therefore needs at most 115 numerator bits.
Discarding low numerator bits before division cannot change *q*. The
discarded fraction is smaller than one, and the integer remainder is at
most *d* − 1. Together they are still less than *d*. The discarded bits
**can** break a tie, which is why the calculation remembers whether any
of them were set.

Normally *q* has 54 or 55 bits. Leave one or two low bits as guards to
retain 53 significant bits. The second term in the maximum prevents the
guard position from falling below half the smallest subnormal. This also
covers a quotient shorter than 54 bits.

For round-to-nearest, ties-to-even [\[2\]](crate#ref-2), round up exactly
when the highest discarded bit is one and at least one of the following
conditions holds:

- A lower quotient bit, the division remainder, or a discarded numerator bit is nonzero.
- The retained significand is odd, so rounding up makes a tie even.

Adding the rounded significand to the shifted exponent field lets a carry
cross a power of two, including the boundary between subnormal and normal
numbers. An overflow rounds to positive infinity. No intermediate
floating-point subtraction or rescaling is needed.

## Cost and scope

The sparse and three-digit cases take constant work. For a normalized sum
of length *s* and a square band of length *q*, the general diagonal pass
takes O(*s*² + *q*) operations. None of the three query paths allocates.
Correct rounding applies to the reported moments. A downstream algorithm
that uses floating-point split sums, logarithms or square roots still has
its own rounding behavior.

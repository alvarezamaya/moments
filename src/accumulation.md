How [`Moments`] preserves small contributions across merges and checks
the result of removing a batch.

Suppose the oldest batch in a window contains `f64::MAX` and the next
observation is `1.0`. The unit is too small to affect the reported sum.
Once the oldest batch expires, however, that unit is the entire sum.

```rust
use moments::Moments;

let mut window = Moments::new();
let mut oldest = Moments::new();
oldest.push(f64::MAX)?;
window.merge(&oldest)?;
window.push(1.0)?;
assert_eq!(window.sum(), f64::MAX);  // The returned value rounds.
window.subtract(&oldest)?;
assert_eq!(window.sum(), 1.0);      // The update retained the unit.
# Ok::<(), moments::Error>(())
```

A *superaccumulator* stores an exact sum as a fixed-point integer
[\[3\]](crate#ref-3). [`Moments`] keeps a count and two such integers,
one for the sum and one for the sum of squares. A query rounds its
answer without changing either integer. To see how that is possible
for every finite `f64`, start with a single observation.

## From one observation to two integers

Let *u* = 2<sup>−1074</sup>, the smallest positive subnormal, and
*B* = 2<sup>32</sup>. Every finite binary64 value is an integer multiple
of *u* [\[2\]](crate#ref-2). To recover that multiple, read the sign
σ ∈ {−1, +1} and use the biased exponent field *E* and 52-bit fraction
field *F* to compute two integers, *m* and *e*.

- *m* = *F* for subnormals and zeros, or 2<sup>52</sup> + *F* for normal values.
- *e* = max(*E* − 1, 0). The largest finite *E* is 2046, so *e* ≤ 2045.

For a normal value, the usual factor 2<sup>E−1023−52</sup> equals
*u* · 2<sup>E−1</sup>. For a subnormal the factor is *u* directly. Thus
each observation contributes *X* = σ *m* · 2<sup>e</sup> to the first
integer and *X*² to the second. We will write *S* = Σ *X* and
*Q* = Σ *X*². The sum of the observations is *uS*, and the sum of
their squares is *u*²*Q*.

Squaring the integer significand gives at most 106 bits. This lets *Q*
represent the square of the smallest subnormal exactly and avoids a
floating-point overflow when squaring the largest finite observation.

The accumulator splits each contribution into base-*B* digits. Each
digit covers 32 bits, and a contribution can begin partway through a
digit. The table shows how much room each contribution needs, including
that initial offset.

| Quantity | First radix position | Alignment within that position | Maximum bits after alignment | Reserved positions per observation |
| --- | --- | --- | --- | --- |
| *X* | ⌊*e* / 32⌋ | *e* mod 32 | 53 + 31 = 84 | 3 |
| *X*² | ⌊2*e* / 32⌋ | 2*e* mod 32 | 106 + 30 = 136 | 5 |

The offset for a square, *r* = 2*e* mod 32, is always even. A shifted
square can therefore need as many as 136 bits.
The first four digits come from the low 128 bits. The fifth is
⌊*m*² / 2<sup>128−r</sup>⌋. Two successive shifts by `127 - r` and
`1` also work at *r* = 0, where a single shift by 128 would be invalid.

The largest starting positions are 63 and 127. Including the reserved
digits, the bands span at most **66 sum slots and 132 square slots**.
These bounds concern stored contributions. Carry propagation on a query
may require additional temporary slots.

## Why merges need no carries

Write *S* = Σ *s*<sub>j</sub>*B*<sup>j</sup> and
*Q* = Σ *q*<sub>j</sub>*B*<sup>j</sup>. Each observation adds at most
*B* − 1 in magnitude to each digit. The sum digits have signs, while the
square digits are nonnegative. For *n* observations, the two sets of
digits satisfy the following bounds:

> |*s*<sub>j</sub>| ≤ *n*(*B* − 1) and 0 ≤ *q*<sub>j</sub> ≤ *n*(*B* − 1).

At [`MAX_COUNT`] = 2<sup>30</sup> the common bound is
2<sup>62</sup> − 2<sup>30</sup>. Even the difference between two digits
of opposite signs fits in an `i64`. This matters when a caller requests
an invalid removal. Once the counts have been checked, the accumulator
can safely form the tentative difference **before** checking its digits
against the tighter bounds for the remaining population.

A merge adds corresponding digits. Since each partial count is bounded,
the stored digits equal the sum of the same contributions in any merge
order. Deferring carries also makes it possible to subtract a member at
its original digit positions, even if other contributions have since
cancelled its digits.

### Dense bands

Each integer occupies a *band*, a contiguous range of digits stored
with its starting index. [`Moments`] keeps a band for *S* and another
for *Q*. [`ExactSum`] needs only the band for *S* and counts negated
terms as new terms.

A band grows when a new contribution falls outside its range. Removing
observations leaves that range in place for reuse. If a batch once
contained an extreme value, its band might still extend beyond the
window's band. Extra zeros there are harmless. A **nonzero** digit
outside the window's band rules out a valid subset.

For example, the observation 1.0 has *X* = 2<sup>1074</sup> and
*X*² = 2<sup>2148</sup>. Dividing those exponents by 32 gives position
33 with remainder 18 and position 67 with remainder 4. In a population
of zeros and *c* ones, the only possible nonzero digits are therefore
*c* · 2<sup>18</sup> and *c* · 2<sup>4</sup>. This is the
[sparse case in variance evaluation](crate::variance).

## What subtraction can prove

[`Moments::subtract`](crate::Moments::subtract) requires the caller to know
that the part belongs to the population, with multiplicity. For instance,
the populations `[8, 11, 11]` and `[9, 9, 12]` both have count 3, sum 30
and sum of squares 306. The observation 8 belongs to just one of them.
For a sliding window, a queue of disjoint batches identifies exactly which
batch to subtract next.

Even though a check cannot prove membership, it can rule out a result
that no population could have produced. Let *n*, *S* and *Q* denote the
**remaining** count and totals after the proposed subtraction. Expanding
the squared differences between pairs of remaining observations yields
the following identity:

> *nQ* − *S*² = Σ<sub>i&lt;j</sub> (*X*<sub>i</sub> − *X*<sub>j</sub>)² ≥ 0.

Each square occurs *n* − 1 times in the sum on the right, and the cross
terms supply the rest of the identity. For a singleton the pair sum is
empty, so equality is mandatory. For *n* = 0 the digit bounds already
force both bands to zero. This argument uses the sign of the exact
integer. Rounding first could hide an inconsistent state, as it would
in the following example with the smallest positive subnormal.

```rust
use moments::{Error, Moments};

let tiny = f64::from_bits(1);
let mut m = Moments::new();
for x in [tiny, tiny, 0.0] { m.push(x)?; }
assert_eq!(m.population_variance(), Some(0.0)); // Underflows on output.

// This invalid request would leave n = 2, S = 3, Q = 1 in integer units.
// The digit bounds pass, but the residual is 2 × 1 − 3² = −7.
assert_eq!(m.remove(-tiny), Err(Error::InvalidRemoval));
assert_eq!(m.count(), 3);
assert_eq!(m.sum().to_bits(), 2);
# Ok::<(), moments::Error>(())
```

### A sufficient test using three digits

Computing *S*² can be the most expensive part of the check. Often a
bound using one digit of *S* and two digits of *Q* is enough to prove
the inequality.

First check all digit bounds at the reduced count, including unchanged
positions. Even removing a zero tightens these bounds. Suppose *n* > 1.
If every sum digit is zero, *Q* ≥ 0 suffices.
Otherwise let *k* be the highest nonzero sum position. After dividing
*S* by *B*<sup>k</sup>, keep only the leading digit. The sum of the
magnitudes of the omitted terms is bounded by the geometric series:

> *n*(*B* − 1) Σ<sub>j=1…k</sub> *B*<sup>−j</sup>
> = *n*(1 − *B*<sup>−k</sup>) ≤ *n*.

Thus *U* = |*s*<sub>k</sub>| + *n* bounds the scaled magnitude from
above, even when the omitted digits have mixed signs. Since every square
digit is nonnegative, any subset of them gives a lower bound. Take
*L* = *q*<sub>2k</sub> + *Bq*<sub>2k+1</sub>, treating absent positions
as zero. Now |*S*| / *B*<sup>k</sup> ≤ *U* and
*Q* / *B*<sup>2k</sup> ≥ *L*. Squaring the first bound puts both
quantities on the same scale, so *nL* ≥ *U*² implies *nQ* ≥ *S*².

Both sides of the test *nL* ≥ *U*² fit in `u128` since *U* ≤ *nB* and
*nL* ≤ *n*²(*B*² − 1), with (*nB*)² ≤ 2<sup>124</sup>.
If the inequality between the bounds fails, the result is still
undecided. For example, a constant nonzero population has exact residual
zero, but adding *n* to the leading digit can make the upper bound too
large. In that case the full integer calculation settles the question.

### Full check and commit

The full check squares a three-digit sum directly when the square positions
line up. Squaring *a* + *bB* + *cB*² gives five coefficients in ascending
powers of *B*: *a*², 2*ab*, 2*ac* + *b*², 2*bc*, and *c*².
Each diagonal has at most three products of magnitude below
2<sup>124</sup>. A term *nq* is below 2<sup>92</sup>. Adding a carry of
magnitude at most 2<sup>94</sup> keeps the total below 2<sup>126</sup>,
and shifting by 32 restores the carry bound. This proves inductively
that signed `i128` arithmetic suffices.
A wider sum is normalized to bounded digits before convolution.

All these checks run on a tentative result in fixed-size storage. If a
check fails, [`Moments::subtract`] returns [`Error::InvalidRemoval`] and
the original count, digits and allocations remain untouched. Once all
checks pass, the operation copies equal-length slices into the existing
buffers and updates the count. No fallible work remains at that point.
This gives failure atomicity for a mutable borrow. Concurrent access
would require separate synchronization.

See [variance evaluation](crate::variance) for how the residual becomes
a correctly rounded binary64 value and [arithmetic primitives](crate::arithmetic)
for the underflow requirements of floating-point expansions.

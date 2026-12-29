# moments

Given a stream of observations, `moments` maintains their running mean
and variance. You can add observations one at a time, merge batches in
any order, and remove a known batch without replaying the stream.

Suppose you want to track request latencies over the last hour. You can
collect each minute's measurements in a separate `Moments` accumulator.
To advance the window by one minute, subtract the oldest batch from the
hourly summary and merge the newest one.

`Moments` keeps the count, sum and sum of squares exact for up to 2³⁰
finite `f64` observations. When you ask for the sum, mean or either
variance, it rounds the result **once**, to the nearest `f64` with ties
to even. Neither the order of the observations nor the way you group
them into batches affects the result.

You can also use the Rust accumulators from [C, C++ and Python](#language-bindings).

## Installation

From your Rust project directory, add `moments` from crates.io.

```sh
cargo add moments
```

The crate requires Rust 1.86 or later and the standard library. Its only
runtime dependency is `smallvec`. The license is Apache-2.0.

On macOS, we test on Apple silicon. Support for Intel Macs is best effort.

## Merge and remove a batch

The observations `1.0`, `2.0` and `3.0` sum to 6. What happens when
you merge a batch containing a single, much larger observation, `1e100`?

Near `1e100`, consecutive `f64` values are about 1.94 × 10<sup>84</sup>
apart. Adding 6 is far too small to change the rounded sum. The
accumulator still holds the exact sum of the `f64` inputs, so removing
the batch recovers the original statistics without any loss of precision.

```rust
use moments::{Error, Moments};

fn main() -> Result<(), Error> {
    let mut data = Moments::new();
    for x in [1.0, 2.0, 3.0] {
        data.push(x)?;
    }
    assert_eq!(data.sum(), 6.0);

    let mut batch = Moments::new();
    batch.push(1e100)?;
    data.merge(&batch)?;
    assert_eq!(data.sum(), 1e100);

    data.subtract(&batch)?;
    assert_eq!(data.sum(), 6.0);
    assert_eq!(data.mean(), Some(2.0));
    assert_eq!(data.population_variance(), Some(2.0 / 3.0));
    assert_eq!(data.sample_variance(), Some(1.0));

    data.remove(1.0)?;
    assert_eq!(data.sum(), 5.0);
    Ok(())
}
```

### Which observations can you remove?

**Only remove observations you know are present.** If a batch contains
the same value twice, the population must still contain at least two
copies of that value. In the sliding window above, keeping the minute
batches in a queue tells you exactly which batch to subtract next.

The three quantities that `Moments` stores are enough to compute the
mean and variance, but they cannot tell you whether a particular value
was observed. For example, `[8, 11, 11]` and `[9, 9, 12]` both have
count 3, sum 30 and sum of squares 306. Removing 8 can pass the consistency
checks for either population, even though only the first contains it.
If a check fails, the accumulator remains unchanged.

## Results and limits

Use `population_variance()` to describe the observations you have.
If you are using them as a sample to estimate the variance of a larger
population, `sample_variance()` divides by *n* − 1 and requires at least
two observations.

| Query | Empty population | One observation `x` | Two or more observations |
| --- | --- | --- | --- |
| `sum()` | `0.0` | `x` | Sum |
| `mean()` | `None` | `Some(x)` | Arithmetic mean |
| `population_variance()` | `None` | `Some(0.0)` | Variance with divisor *n* |
| `sample_variance()` | `None` | `None` | Variance with divisor *n* − 1 |

Each query starts from the exact totals. For example, two copies of
`f64::MAX` have a sum that rounds to infinity, yet their mean is still
`f64::MAX` and their variance is zero. Overflow in a reported sum or
variance leaves the stored totals intact.

Both signs of zero represent the same observation. An exact zero rounds
to positive zero. The arithmetic assumes round-to-nearest, ties-to-even
and gradual underflow [\[2\]](#ref-2).

### Storage and allocation

The storage used by `Moments` depends on the range of exponents it has
encountered. A new observation or batch can extend that range, so `push`
and `merge` may allocate. Even across the full `f64` range, the sum
needs at most 66 `i64` slots and the sum of squares at most 132.

When a batch expires, `subtract` leaves the storage available for the
next batch. Use `clear` to discard the whole population and release
its storage.

Queries, `subtract` and `remove` use bounded stack space and make no
allocator calls, even when an update fails.

## Summation

If you only need a running total, `ExactSum` saves space by omitting the
sum of squares. It uses a *superaccumulator* to keep the sum exact until
you ask for a rounded result [\[3\]](#ref-3). Small contributions survive
even when much larger terms cancel. In this example, ordinary left-to-right
`f64` addition would lose the middle term and return zero.

```rust
use moments::ExactSum;

let mut total = ExactSum::new();
for x in [1e30, 1.0, -1e30] {
    total += x;
}
assert_eq!(total.sum(), 1.0);
assert_eq!(total.count(), 3);
```

`ExactSum` counts every term you add, including zeros. Subtracting a
second sum adds its negated terms, so they also count toward the limit
of 2³⁰ terms. If you need to retire observations as a window advances,
use `Moments`.

## Arithmetic primitives

Sometimes you need to know how much a single addition or multiplication
lost to rounding. The `moments::arithmetic` module exposes that correction
directly. On success, `two_sum`, `fast_two_sum` and `two_product` return a
`Pair` whose `hi` field holds the rounded result and whose `lo` field holds
the exact correction. In real arithmetic, their sum is the exact result.

For example, the product of 1 + ε and 1 − ε is 1 − ε². With ε equal to
`f64::EPSILON`, the product rounds to 1. A floating-point expansion
[\[1\]](#ref-1) keeps the correction as a separate term, so subtracting
1 leaves exactly −ε².

```rust
use moments::arithmetic::{two_product, two_sum, Expansion};
use moments::Error;

fn main() -> Result<(), Error> {
    let sum = two_sum(1e30, 1.0)?;
    assert_eq!(sum.lo, 1.0);

    let eps = f64::EPSILON;
    let product = two_product(1.0 + eps, 1.0 - eps)?;
    assert_eq!(product.hi, 1.0);
    assert_eq!(product.lo, -eps.powi(2));

    let mut expansion = Expansion::new();
    expansion.add_product(1.0 + eps, 1.0 - eps)?;
    expansion -= 1.0;
    assert_eq!(expansion.components(), &[product.lo]);
    Ok(())
}
```

All three transforms return `Result<Pair, Error>`. `fast_two_sum` orders
its operands by magnitude internally. `two_product` uses a fused
multiply-add and checks whether the low bits fit in binary64, even when
the rounded product is normal.

An intermediate result can overflow before a later term cancels it, and
`Expansion::estimate()` is an approximation. For a correctly rounded sum
across the full `f64` range, use `ExactSum`.

## Operators and errors

All three accumulators support `+`, `-`, `+=` and `-=`. The meaning of
subtraction depends on what the accumulator keeps track of.

| Type | Effect of subtraction |
| --- | --- |
| `Moments` | Removes observations and decreases the population count |
| `ExactSum` | Adds negated terms and increases the term count |
| `Expansion` | Subtracts the numerical value |

The right operand can be an `f64` or an owned or borrowed accumulator of
the same type. If you borrow the left operand in a binary expression
such as `&window + &batch`, the operator clones it so you can keep using
the original.

When you want to handle a failed update, use `push`, `merge`, `subtract`
or, on `Moments`, `remove`. They return a `Result` and leave the
accumulator unchanged on error. To subtract a scalar from an `ExactSum`
or an `Expansion`, use `push(-x)`.

In the following example, removing the batch would leave an empty
window with a nonzero sum. The consistency checks reject the request.
Once the batch has been merged, it is safe to remove it again.

```rust
use moments::{Error, Moments};

let mut window = Moments::new();
window += 1.0;
let mut batch = Moments::new();
batch += 3.0;

assert_eq!(window.subtract(&batch), Err(Error::InvalidRemoval));
assert_eq!(window.mean(), Some(1.0));

window += &batch;
window -= &batch;
assert_eq!(window.count(), 1);
```

Operators panic on a detected error in both debug and release builds.
A failed `+=` or `-=` leaves the receiver unchanged, although reporting
the panic can allocate. When matching on `Error`, include a wildcard arm
because the enum is non-exhaustive.

## Using a local checkout

If you checked out `moments` next to your project, you can use the local
source by running the following command from your project directory.

```sh
cargo add --path ../moments
```

From the `moments` directory, you can run the tests and open the
documentation in your browser.

```sh
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo doc --locked --no-deps -p moments --open
```

## Language bindings

All three bindings use the same Rust implementations of `Moments` and
`ExactSum`. The guides and headers below are part of the source checkout.

| Language | Interface | Guide |
| --- | --- | --- |
| C11 | Opaque handles and status codes in `ffi/include/moments.h` | `ffi/README.md` |
| C++17 | Value types and checked operators in `ffi/include/moments.hpp` | `ffi/CPP.md` |
| Python 3.11+ | `Moments` and `ExactSum` in the `moments_py` module | `python/README.md` |

The C++ wrapper calls the C ABI. Build the library for both from the
repository root with `cargo build --locked --release -p moments-ffi`.

Install the Python package with `python -m pip install moments-py` and
import `moments_py`. The extension calls Rust directly through PyO3.
NumPy is optional.

## References

<a id="ref-1"></a>**\[1\]** Jonathan Richard Shewchuk.
[*Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric Predicates*](https://www.cs.cmu.edu/~quake/robust.html).
Discrete & Computational Geometry 18, 305–363 (1997).

<a id="ref-2"></a>**\[2\]** Jean-Michel Muller et al.
[*Handbook of Floating-Point Arithmetic*](https://doi.org/10.1007/978-3-319-76526-6).
2nd edition, Birkhäuser (2018).

<a id="ref-3"></a>**\[3\]** Radford M. Neal.
[*Fast Exact Summation Using Small and Large Superaccumulators*](https://arxiv.org/abs/1505.05571).
arXiv:1505.05571 (2015).

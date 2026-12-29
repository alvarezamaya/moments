# moments-py

Compute sums, means and variances over a stream, merge partial results, and
remove known observations without replaying the data. The Rust core stores
the exact count, sum and sum of squares. Each query rounds once to binary64.
The Python module has no runtime dependencies.

## Installation

In a virtual environment with GIL-enabled CPython 3.11 or later, install
`moments-py` from PyPI.

```sh
python -m pip install moments-py
```

The macOS `universal2` wheel includes native code for both Apple silicon
and Intel Macs. We run the macOS tests on Apple silicon only.

## Merge and remove a batch

Import `moments_py` with an underscore. In this example, the large value
in `block` hides the original sum of 6 when the result is rounded. Removing
the block recovers the original sum and both variances.

```python
from moments_py import Moments, ExactSum

window = Moments([1, 2, 3])
block = Moments([1e100])
window += block
assert window.sum == 1e100
window -= block
assert (len(window), window.sum, window.mean) == (3, 6, 2)
assert window.variance == 2 / 3
assert window.sample_variance == 1

assert ExactSum([1e100, 1, -1e100]).sum == 1
```

## Recovering from a rejected batch

```python
from array import array
from moments_py import Moments, NonFiniteError

window = Moments([1, 3])
data = array("d", [5, 7, float("nan")])
try:
    window.extend(data)
except NonFiniteError as error:
    assert error.index == 2
    assert (len(window), window.mean) == (2, 2)
    data[error.index] = 9
    window.extend(data)
assert window.mean == 5
```

Each call to `extend` clones the accumulator once, updates the candidate,
then commits only if the entire input succeeds. Iteration and conversion
errors propagate with the original Python exception. Rejection preserves
the exact digits, including those hidden by rounding. An iterator can
already have advanced and external side effects cannot be undone. Rebuild
the iterator before retrying. During `extend`, the accumulator is exclusively
borrowed. Reentrant reads and writes from the iterator or a conversion
callback raise `RuntimeError`. Read any needed values before calling `extend`.

- `NonFiniteError` and `InvalidRemovalError` derive from `ValueError`.
  `CapacityError` derives from `OverflowError`.
- For nonfinite inputs and capacity errors, `error.index` is the zero-based
  offset in the batch, or `None` outside a batch. Processing stops at the
  first error encountered in iteration order. Each item is checked for
  finiteness before capacity, even in a full accumulator.
- Use `extend` for a single all-or-nothing batch. Consecutive calls to
  `push` or `+=` commit independently.

## API and ownership

Both classes take an optional iterable, expose `count`, `sum` and `len(x)`,
and implement `push`, `extend`, `merge`, `subtract`, `clear` and `copy`.
The operators `+`, `-`, `+=` and `-=` accept a scalar or an accumulator
of the same type on the right. Binary operators produce independent values.
Compound assignments mutate the receiver, so `alias = x` observes updates.
Use `snapshot = x.copy()` for an independent copy. Both `copy.copy` and
`copy.deepcopy` preserve the unrounded state. Unsupported right operands
can provide `__radd__` or `__rsub__`. If an operand supports `__float__`
or `__index__`, errors from that conversion propagate to the caller.

- **Moments** also supports `remove(x)`. Subtraction removes a known
  observation or subpopulation. Track membership and multiplicities
  yourself. Consistency checks cannot prove membership. Subtracting a
  population from itself empties it.
- **ExactSum** stores only a count and a sum. Subtraction appends negated
  terms. Subtracting a sum from itself gives zero and doubles its term count
  if that fits.
- `Moments.mean` and `Moments.variance` (population divisor n) return
  `None` for an empty population. `Moments.sample_variance` (divisor n−1)
  returns `None` below two observations. Empty sums are zero.

The count limit is `MAX_COUNT` (2³⁰). Exactness applies to finite values
after conversion to Python floats. Large integers can lose precision at
conversion. A rounded sum or variance can be infinite even though the
stored state remains exact. Use round-to-nearest with ties to even and
gradual underflow.

## Arrays and streams

One-dimensional contiguous double buffers go directly into the Rust loop
without copying the input or creating a Python float per element. Examples
include `array("d")`, compatible `memoryview` objects and NumPy `float64`
arrays. The reader handles unaligned storage and both byte orders. A live
buffer export keeps the storage available and is released on return.
No input pointer is retained. The GIL stays held. Do not write to or resize
the storage concurrently from another thread or native extension.

Other one-dimensional layouts use Python iteration when available, including
strided NumPy views. Iterating over `bytes` or `bytearray` supplies integer
values from 0 to 255. Multidimensional buffers raise `ValueError`. Lists and
generators are consumed in one pass without materializing a second list.
NumPy is optional.

## Building from a checkout

To build from a checkout, install Rust 1.86 or newer. From the repository
root, run the following in a virtual environment.

```sh
python -m pip install .
python -m unittest discover -s python/tests -v
```

Install NumPy in the same environment to enable the additional array tests.
You can also use maturin to build a wheel and a source distribution locally.

```sh
python -m pip install "maturin>=1.12,<2"
maturin build --locked --release --sdist --out dist
```

The Python crate has its own Cargo manifest and lockfile. It links directly
to the Rust crate. PyO3 targets the CPython 3.11 stable ABI, so one wheel
per platform covers the supported GIL-enabled CPython versions. CI builds
and tests wheels for Linux x86-64 and ARM64 (glibc 2.17+), macOS universal2
and Windows x64.

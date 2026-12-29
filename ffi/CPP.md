# Using moments from C++17

[The wrapper](include/moments.hpp) gives the two Rust accumulators value
semantics. Include `<moments.hpp>` and link to the same `moments_ffi` library
as a [C caller](README.md). C++ exceptions must be enabled.

```cpp
#include <moments.hpp>
#include <cassert>

int main() {
    moments::Moments window;
    window += 1.0;
    window += 3.0;

    auto snapshot = window;
    window += 5.0;
    auto recent = window - snapshot;

    assert(snapshot.mean() == 2.0);
    assert(window.mean() == 3.0);
    assert(recent.mean() == 5.0);
}
```

## Choosing how to handle an error

A compound assignment conventionally returns a reference to the receiver.
It cannot also return a status without changing how expressions compose.
Here `a -= b` calls `a.subtract(b)`, which calls
`a.try_subtract(b).throw_if_error()`. All three reach the same checked
operation in Rust. Only the last step decides whether to throw.

```cpp
// Use a status when failure is part of normal control flow.
auto result = window.try_subtract(part);
if (!result.ok()) {
    // The entire window is unchanged. Inspect result.code().
}
```

```cpp
// Or use the operator and catch a detected inconsistency.
try {
    window -= part;
} catch (const moments::error& e) {
    if (e.code() != MOMENTS_INVALID_REMOVAL) throw;
    // The entire window is unchanged here, too.
}
```

- `try_push`, `try_push_many`, `try_merge`, `try_subtract` and the
  population's `try_remove` are `noexcept`. Their `[[nodiscard]]` result
  provides `ok()`, the original C `code()` and an optional `index()`.
- The same names without `try_` throw `moments::error` on failure.
  It derives from `std::exception` and preserves `code()` and `index()`.
  `what()` returns static text. Log `index()` separately for batch errors.
  A Rust panic caught by the C ABI becomes `MOMENTS_PANIC`. The C++
  throw happens after the C function returns.
- Both types expose `count()`, `empty()`, `sum()` and `clear()`.
  `empty()` means `count() == 0`. Cancelling terms in an `ExactSum`
  can produce zero while the accumulator still has terms. On `Moments`,
  `mean()`, `population_variance()` and `sample_variance()` return
  `std::optional<double>`. An undefined statistic gives `std::nullopt`.
  Unexpected query errors throw. A correctly rounded infinity is a value.

## What subtraction means

Both types accept a scalar or a matching accumulator on the right of
`+`, `-`, `+=` and `-=`. Addition includes each occurrence in the count.

| Operation | `Moments` | `ExactSum` |
| --- | --- | --- |
| `a -= x` | Remove one known occurrence | Append the term −x |
| `a -= b` | Remove the known subpopulation | Add the negation of each term |
| `a -= a` | Empty the population | Sum becomes zero and the count doubles if it fits |

**Track membership yourself.** Two different populations can have identical
counts, sums and sums of squares. A successful consistency check cannot
prove that the removal was legitimate. Both types have the same count
limit, `moments::max_count` (2³⁰).

## One batch, one commit

```cpp
double data[] = {5.0, 7.0, std::numeric_limits<double>::quiet_NaN()};
auto result = window.try_push_many(data, 3);
if (result.code() == MOMENTS_NON_FINITE) {
    data[*result.index()] = 9.0;
    window.push_many(data, 3);  // Retry all three, including the valid prefix.
} else {
    result.throw_if_error();
}
```

The [complete example](examples/batch.cpp) includes the required headers.
The batch call borrows an immutable array of contiguous doubles for the
duration of the call. A null pointer is valid at length zero. The C ABI
clones the exact state once, ingests into that candidate, then commits on
success. The C++ wrapper neither copies the input nor clones the state
again. Batch errors for nonfinite input or insufficient capacity carry the
zero-based index of the first invalid value or the first element beyond
capacity. An index never denotes a committed prefix. All other errors
lack an index.

Capacity is checked before reading values. This also applies to scalar
pushes, so adding NaN to a full accumulator reports `MOMENTS_CAPACITY`.

Each operation commits independently. In `(window += x) += y`, a failure
while adding y leaves x in the window. Use a single `push_many` when the
whole batch must succeed or fail together.

## Ownership and cost

Each value owns at most one opaque Rust handle through a `std::unique_ptr`
with a C ABI deleter. No raw owner escapes. A null owner represents an
empty value. Default construction allocates nothing. An update that needs
a new handle retains it only on success. A population can keep its handle
after the last observation is removed. Use `clear()` to release it.

- Copying clones the exact digits. Copy assignment constructs the copy
  before replacing the destination, so a failed clone preserves both objects.
- Moves and `swap` transfer ownership without cloning or throwing.
  A moved-from source is empty and reusable. Self-assignment is safe.
  `clear()` releases the handle. Destruction is nonthrowing. A failure to
  destroy a valid handle would violate an ABI invariant and terminates the
  process.
- Compound assignments use the C ABI's staging directly. The binary
  operators take both operands by reference and update an independent
  copy of the left operand. Even `std::move(a) - a` reads the original
  value twice. This costs an extra copy compared with `-=`.
- The [C ownership and numerical requirements](README.md) apply. Keep
  writes exclusive, use valid buffers, round to nearest with ties to even
  and preserve subnormals. Process aborts, including allocation failure
  that aborts Rust, are outside the recoverable error model.

## Build and test

From the repository root with Rust 1.86 or newer and CMake 3.21 or newer,
run the following commands. The C++ option keeps the C-only build available.

```sh
cargo build --locked --release -p moments-ffi
cmake -S ffi -B target/consumers -DMOMENTS_BUILD_CPP=ON -DCMAKE_BUILD_TYPE=Release
cmake --build target/consumers --config Release
ctest --test-dir target/consumers -C Release --output-on-failure
```

For a parent project with the checkout in `vendor/moments`, build the
Rust library first, then link the C++17 interface target. Adding the
subdirectory skips the standalone examples and tests.

```cmake
set(MOMENTS_BUILD_CPP ON)
add_subdirectory(vendor/moments/ffi)
target_link_libraries(my_app PRIVATE moments::cpp)
```

Set `MOMENTS_LIB_DIR` to the absolute Cargo output directory if it differs
from the default `target/release`. The `moments::cpp` target links the
shared library. Make it available to the loader at runtime. On Windows,
place the DLL beside the application.

On Linux, use `moments::cpp_static` in the same `target_link_libraries`
call to link the Rust archive. Both targets request C++17 and provide
the header search path.

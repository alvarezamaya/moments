# The moments C ABI

For C++17 value types, operators and checked updates, see the
[C++ guide](CPP.md) and [wrapper header](include/moments.hpp).

Use `moments_t` for incremental statistics or `moments_exact_sum_t` for
summation alone. The interface in `ffi/include/moments.h` works from C11
and C++ and declares ABI version 1. The underlying Rust types remain opaque.
Both types accept finite IEEE binary64 values and have a limit of 2³⁰ terms.
Use round-to-nearest with ties to even and gradual underflow.

## Build and run

From the repository root, build the libraries with Cargo (Rust 1.86 or
later). CMake 3.21 or later builds the example and C contract tests against
the resulting binaries.

```sh
cargo build --locked --release -p moments-ffi
cmake -S ffi -B target/c-consumers -DCMAKE_BUILD_TYPE=Release
cmake --build target/c-consumers --config Release
ctest --test-dir target/c-consumers -C Release --output-on-failure
```

With a custom Cargo target directory or an explicit target triple, pass
`-DMOMENTS_LIB_DIR=/absolute/path/to/release` when configuring CMake.
To build the example directly on Linux, run

```sh
cc -std=c11 -Iffi/include ffi/examples/batch.c -Ltarget/release \
   -Wl,-rpath,"$PWD/target/release" -lmoments_ffi -o target/batch
./target/batch
```

The example starts with 1 and 3. Inserting 5, 7 and NaN reports index 2
and leaves the mean at 2. Replacing NaN with 9 and retrying **all three**
values gives a mean of 5.

## Use from a parent CMake project

After the Cargo build, point the parent project at the `ffi` directory.
The subdirectory provides imported targets without building its examples.

```cmake
add_subdirectory(path/to/moments/ffi moments)
target_link_libraries(my_app PRIVATE moments::shared)
```

The Linux shared library has SONAME `libmoments_ffi.so`. The macOS install
name is `@rpath/libmoments_ffi.dylib`. If you deploy the library next to
the executable, set the application's `INSTALL_RPATH` to `$ORIGIN` on
Linux or `@loader_path` on macOS. On Windows place the DLL beside the
executable. Keep the filename when moving a library.

On Linux, use `moments::static` in place of `moments::shared` to link
the Rust archive. The target requests threads, the dynamic loader and
the math library. Use a compiler driver that provides the system runtime
and unwinder. For a custom toolchain, check the native libraries reported by
`cargo rustc --release -p moments-ffi -- --print native-static-libs`
against the driver's link line.

## Ownership

```c
moments_t *owner = NULL;
moments_t *snapshot = NULL;
moments_status_t rc = moments_create(&owner);
if (rc == MOMENTS_OK) rc = moments_clone(owner, &snapshot);
/* Handle rc before using either object. Each successful call has one owner. */
moments_destroy(&snapshot);
moments_destroy(&owner);
```

- Rust allocates and frees the accumulator. The caller owns the obligation to
  destroy it once, using the same library instance. Both constructors require
  an initialized null slot to prevent losing an existing allocation.
- Copying a pointer creates a borrow. A clone is independent and can outlive
  its source. Destruction clears the owning slot. Repeating destruction on
  that slot is harmless. It cannot clear other pointers to the old object.
- The library retains no pointers into input buffers or result slots.
  Non-null handles must be live and correctly typed. Use valid aligned
  pointers and separate output storage. Multiple readers can share a handle.
  For a mutation or destruction the caller must exclude all other access to it.
- A source passed to merge or subtraction stays valid. Passing the destination
  itself reads its original state. Self-merge doubles it if capacity allows.

## One batch, one commit

```c
size_t index = SIZE_MAX;
moments_status_t rc = moments_push_many(owner, data, n, &index);
if (rc == MOMENTS_NON_FINITE || rc == MOMENTS_CAPACITY) {
    fprintf(stderr, "Batch rejected at %zu (%s)\n", index, moments_status_message(rc));
}
```

1. Check the destination. An empty batch succeeds even with null data. For
   nonempty batches, reject null data, invalid byte lengths and insufficient
   capacity, in that order. Length and capacity failures read no elements.
2. Clone the **exact accumulator once**. Borrow the original array as a slice
   and push each value into this private candidate. There is no input copy,
   second pass or per-sample undo log.
3. On success, replace the state inside the original handle and drop the
   previous state. On error, discard the candidate. A caller never needs to
   guess how many values to remove or reconstruct a sum from rounded results.

A batch of *n* values takes O(*n*) work plus the cost of copying the occupied
digit bands. The candidate holds at most 66 signed 64-bit digits for the sum
and 132 for squares, independent of *n*. This bounds the digit payload at
1,584 bytes for a population or 528 for a sum, excluding metadata and
allocator overhead. The same staging rule applies to scalar ingestion,
merge and subtraction. These C updates can allocate even for operations
that are allocation-free in the Rust core. Prefer batches for long streams.

This is failure atomicity within one call. It does not synchronize threads
or make several calls into one transaction.

## Testing rollback

Run `cargo test --locked --workspace` for the core and boundary tests.
The Rust tests inject an unwind after the last sample has updated the
candidate. The C contract starts from `[1e100, 1, 3]` and rejects a batch
ending in NaN. Checking the rounded sum alone would miss small stray
updates. Removing `1e100` must still reveal sum 4, mean 2 and population
variance 1. This checks both unrounded moments through the public ABI.

## Status and result rules

All fallible functions return a fixed-width `int32_t` status. The message
function returns borrowed static text valid while the library is loaded.
Branch on the code. No thread-local error or global last-error state is needed.

| Status | Meaning | Optional batch index |
| --- | --- | --- |
| `MOMENTS_OK` | Complete success | Unchanged |
| `MOMENTS_NULL_ARGUMENT` | Missing required pointer | Unchanged |
| `MOMENTS_OCCUPIED` | Constructor received an occupied owner slot | Unchanged |
| `MOMENTS_INVALID_LENGTH` | Byte length exceeds `PTRDIFF_MAX` | Unchanged |
| `MOMENTS_CAPACITY` | Count would exceed `MOMENTS_MAX_COUNT` | First index beyond remaining capacity |
| `MOMENTS_NON_FINITE` | NaN or infinity | First offending index |
| `MOMENTS_INVALID_REMOVAL` | Remaining population fails a consistency check | Unchanged |
| `MOMENTS_INSUFFICIENT_DATA` | Statistic undefined at this count | Unchanged |
| `MOMENTS_PANIC` | Caught an unwinding Rust panic | Unchanged |
| `MOMENTS_INTERNAL` | Unexpected Rust error | Unchanged |

The index is zero-based. Capacity takes precedence over an earlier NaN
because it is checked before reading values. A scalar push uses the same
rule as a one-element batch. A full accumulator receiving NaN returns
`MOMENTS_CAPACITY`. Pass `NULL` to omit the index.
On any returned error every ordinary output and the entire accumulator
remain unchanged. The owner slot is set to `NULL` on successful
destruction. A panic hook can still emit diagnostics. A process abort
(including allocator exhaustion or a build with `panic=abort`), data race,
or invalid non-null pointer is outside the error model.

A sum over no observations is zero. Mean and population variance require
one observation and sample variance requires two. A rounded sum or variance
can overflow to infinity with `MOMENTS_OK` while the stored state stays exact.

Removing data from a population requires known membership, including
multiplicity. Consistency checks cannot prove membership. Subtracting a
population from itself empties it. Subtracting an exact sum from itself adds
the negated terms, doubling the term count if it fits and giving a sum of zero.

/* SPDX-License-Identifier: Apache-2.0 */
#ifndef MOMENTS_H_INCLUDED
#define MOMENTS_H_INCLUDED

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define MOMENTS_ABI_VERSION UINT32_C(1)
#ifdef __cplusplus
#define MOMENTS_MAX_COUNT (static_cast<size_t>(1073741824))
#else
#define MOMENTS_MAX_COUNT ((size_t)1073741824)
#endif

/* Fixed-width return type even if a compiler uses short enums. */
typedef int32_t moments_status_t;
enum {
    MOMENTS_OK = 0,
    MOMENTS_NULL_ARGUMENT = 1,
    MOMENTS_OCCUPIED = 2,
    MOMENTS_INVALID_LENGTH = 3,
    MOMENTS_NON_FINITE = 4,
    MOMENTS_CAPACITY = 5,
    MOMENTS_INVALID_REMOVAL = 6,
    MOMENTS_INSUFFICIENT_DATA = 7,
    MOMENTS_PANIC = 8,
    MOMENTS_INTERNAL = 9
};

uint32_t moments_abi_version(void);
/* Static UTF-8 text. Never free it. Unknown codes also have a message. */
const char *moments_status_message(moments_status_t code);

typedef struct moments_handle moments_t;
typedef struct moments_exact_sum_handle moments_exact_sum_t;

/*
 * Use IEEE binary64 double, round to nearest with ties to even, and
 * gradual underflow. Avoid compiler modes that assume finite inputs.
 *
 * Ownership applies to both types. Initialize the owning pointer to NULL.
 * create and clone require its address and reject an occupied slot.
 * clone makes an independent copy. destroy releases the object and sets the
 * owner's pointer to NULL. Passing NULL or an empty slot to destroy is OK.
 * A copied pointer is a borrow. Never free a handle in C or use a borrow
 * after destruction. Keep handles with the library instance that made them.
 *
 * Arguments other than the owning slot are borrowed for the call only.
 * All non-null handles must be live and of the indicated type. Pointers
 * must be aligned, valid for their declared access and lifetime, with
 * writable outputs disjoint from all other data. Concurrent reads are OK.
 * Mutations and destruction require exclusive access to that handle.
 *
 * A returned error preserves the entire accumulator and leaves results
 * untouched except for the optional batch diagnostic described below.
 * This assumes valid C arguments. Process aborts (including allocator
 * exhaustion) cannot be reported as a status.
 */
moments_status_t moments_create(moments_t **owner);
moments_status_t moments_clone(const moments_t *source, moments_t **owner);
moments_status_t moments_destroy(moments_t **owner);
moments_status_t moments_clear(moments_t *dst);
moments_status_t moments_push(moments_t *dst, double value);

/*
 * Both push_many functions append all n elements or none. For n == 0,
 * data may be NULL. For n > 0, checks occur in the following order.
 *   1. data must be non-null.
 *   2. n must fit in PTRDIFF_MAX / sizeof(double).
 *   3. n must fit in the remaining capacity, even for scalar push.
 * Only after these checks is data read. At that point it must address n
 * consecutive, immutable binary64 values in a single allocation.
 *
 * error_index may be NULL. On MOMENTS_NON_FINITE it receives the first bad
 * zero-based index. On MOMENTS_CAPACITY it receives the first index that
 * would exceed capacity. Otherwise it is untouched. It never counts commits.
 */
moments_status_t moments_push_many(moments_t *dst, const double *data, size_t n,
                                   size_t *error_index);

/* The source is borrowed. Self-merge doubles the count and multiplicities.
 * Self-subtraction empties a population. For remove and subtract, the caller
 * must know that the data belongs to dst. Some invalid removals are undetectable. */
moments_status_t moments_merge(moments_t *dst, const moments_t *source);
moments_status_t moments_remove(moments_t *dst, double value);
moments_status_t moments_subtract(moments_t *dst, const moments_t *source);

/* Empty sums are zero. Mean and population variance require one observation,
 * sample variance two. Otherwise they return MOMENTS_INSUFFICIENT_DATA.
 * A correctly rounded infinite result is still MOMENTS_OK. */
moments_status_t moments_count(const moments_t *src, size_t *out);
moments_status_t moments_sum(const moments_t *src, double *out);
moments_status_t moments_mean(const moments_t *src, double *out);
moments_status_t moments_population_variance(const moments_t *src, double *out);
moments_status_t moments_sample_variance(const moments_t *src, double *out);

/* Exact summation. Subtraction adds negated terms, so counts ADD even
 * when subtracting a sum from itself. The same term limit applies. */
moments_status_t moments_exact_sum_create(moments_exact_sum_t **owner);
moments_status_t moments_exact_sum_clone(const moments_exact_sum_t *source,
                                         moments_exact_sum_t **owner);
moments_status_t moments_exact_sum_destroy(moments_exact_sum_t **owner);
moments_status_t moments_exact_sum_clear(moments_exact_sum_t *dst);
moments_status_t moments_exact_sum_push(moments_exact_sum_t *dst, double value);
moments_status_t moments_exact_sum_push_many(moments_exact_sum_t *dst, const double *data, size_t n,
                                             size_t *error_index);
moments_status_t moments_exact_sum_merge(moments_exact_sum_t *dst,
                                         const moments_exact_sum_t *source);
moments_status_t moments_exact_sum_subtract(moments_exact_sum_t *dst,
                                            const moments_exact_sum_t *source);
moments_status_t moments_exact_sum_count(const moments_exact_sum_t *src, size_t *out);
moments_status_t moments_exact_sum_value(const moments_exact_sum_t *src, double *out);

#ifdef __cplusplus
}
#endif
#endif /* MOMENTS_H_INCLUDED */

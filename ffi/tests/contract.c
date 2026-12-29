/* SPDX-License-Identifier: Apache-2.0 */
/* Exercise the C interface, including in builds with NDEBUG. */
#include <float.h>
#include <math.h>
#include <moments.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

_Static_assert(sizeof(moments_status_t) == sizeof(int32_t),
               "moments_status_t must be 32 bits wide");

#define CHECK(expr)                                                           \
    do {                                                                      \
        if (!(expr)) {                                                        \
            fprintf(stderr, "%s:%d: %s failed\n", __FILE__, __LINE__, #expr); \
            exit(EXIT_FAILURE);                                               \
        }                                                                     \
    } while (0)
#define OK(call) CHECK((call) == MOMENTS_OK)

static void ownership(void) {
    moments_t *p = NULL, *copy = NULL;
    size_t count = 42;
    double value = -7;
    CHECK(moments_create(NULL) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_count(NULL, &count) == MOMENTS_NULL_ARGUMENT && count == 42);
    OK(moments_create(&p));
    CHECK(p != NULL);
    CHECK(moments_count(p, NULL) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_mean(p, &value) == MOMENTS_INSUFFICIENT_DATA && value == -7);
    CHECK(moments_population_variance(p, &value) == MOMENTS_INSUFFICIENT_DATA && value == -7);
    OK(moments_sum(p, &value));
    CHECK(value == 0);
    OK(moments_push(p, 3));
    CHECK(moments_sample_variance(p, &value) == MOMENTS_INSUFFICIENT_DATA && value == 0);
    CHECK(moments_create(&p) == MOMENTS_OCCUPIED);
    OK(moments_clone(p, &copy));
    CHECK(copy != NULL && copy != p);
    OK(moments_push(p, 5));
    CHECK(moments_clone(p, &copy) == MOMENTS_OCCUPIED);
    OK(moments_destroy(&p));
    CHECK(p == NULL);
    OK(moments_destroy(&p));
    OK(moments_destroy(NULL));
    OK(moments_mean(copy, &value));
    CHECK(value == 3);
    OK(moments_clear(copy));
    OK(moments_count(copy, &count));
    CHECK(count == 0);
    OK(moments_push(copy, DBL_MAX));
    OK(moments_merge(copy, copy));
    OK(moments_sum(copy, &value));
    CHECK(value == INFINITY);
    OK(moments_mean(copy, &value));
    CHECK(value == DBL_MAX);
    OK(moments_destroy(&copy));
}

static void atomic_ingestion(void) {
    moments_t *p = NULL, *before = NULL;
    const double initial[] = {1e100, 1, 3};
    const double bad[] = {8, 9, 10, NAN};
    const double multiple[] = {4, -INFINITY, NAN};
    size_t count = 0, index = 77;
    double x = 0;
    OK(moments_create(&p));
    OK(moments_push_many(p, NULL, 0, &index));
    CHECK(moments_push_many(NULL, initial, 3, &index) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_push_many(p, NULL, 1, &index) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_push_many(p, initial, SIZE_MAX, &index) == MOMENTS_INVALID_LENGTH);
    CHECK(index == 77);
    OK(moments_push_many(p, initial, 3, &index));
    CHECK(index == 77);
    OK(moments_clone(p, &before));
    CHECK(moments_push_many(p, bad, 4, &index) == MOMENTS_NON_FINITE && index == 3);
    CHECK(moments_push_many(p, multiple, 3, &index) == MOMENTS_NON_FINITE && index == 1);
    CHECK(moments_push_many(p, bad + 3, 1, NULL) == MOMENTS_NON_FINITE);
    CHECK(moments_push(p, INFINITY) == MOMENTS_NON_FINITE);
    CHECK(moments_remove(p, NAN) == MOMENTS_NON_FINITE);
    OK(moments_count(p, &count));
    CHECK(count == 3);
    OK(moments_sum(p, &x));
    CHECK(x == 1e100);
    /* A rounded sum hides any stray prefix of bad[]. Expose both low moments. */
    OK(moments_remove(p, 1e100));
    CHECK(moments_remove(p, 2) == MOMENTS_INVALID_REMOVAL);
    CHECK(moments_subtract(p, before) == MOMENTS_INVALID_REMOVAL);
    OK(moments_sum(p, &x));
    CHECK(x == 4);
    OK(moments_mean(p, &x));
    CHECK(x == 2);
    OK(moments_population_variance(p, &x));
    CHECK(x == 1);
    OK(moments_sample_variance(p, &x));
    CHECK(x == 2);
    OK(moments_merge(p, before));
    OK(moments_subtract(p, before));
    OK(moments_destroy(&before));
    OK(moments_sum(p, &x));
    CHECK(x == 4);
    OK(moments_destroy(&p));
}

static void capacity(void) {
    moments_t *p = NULL;
    const double batch[] = {NAN, 1};
    size_t count, index = 77;
    OK(moments_create(&p));
    OK(moments_push(p, 1));
    for (size_t n = 1; n < MOMENTS_MAX_COUNT; n *= 2) {
        OK(moments_merge(p, p));
    }
    OK(moments_remove(p, 1));
    /* Capacity wins even though the first observation is nonfinite. */
    CHECK(moments_push_many(p, batch, 2, &index) == MOMENTS_CAPACITY && index == 1);
    OK(moments_push_many(p, batch + 1, 1, NULL));
    OK(moments_push_many(p, NULL, 0, NULL));
    CHECK(moments_merge(p, p) == MOMENTS_CAPACITY);
    CHECK(moments_push(p, 1) == MOMENTS_CAPACITY);
    CHECK(moments_push(p, NAN) == MOMENTS_CAPACITY);
    CHECK(moments_push_many(p, batch, 1, &index) == MOMENTS_CAPACITY && index == 0);
    OK(moments_count(p, &count));
    CHECK(count == MOMENTS_MAX_COUNT);
    OK(moments_subtract(p, p));
    OK(moments_count(p, &count));
    CHECK(count == 0);
    OK(moments_destroy(&p));
}

static void exact_sum(void) {
    moments_exact_sum_t *p = NULL, *large = NULL;
    const double pair[] = {1e100, 1};
    const double bad[] = {3, NAN};
    size_t count, index = 77;
    double x;
    CHECK(moments_exact_sum_create(NULL) == MOMENTS_NULL_ARGUMENT);
    OK(moments_exact_sum_create(&p));
    CHECK(moments_exact_sum_create(&p) == MOMENTS_OCCUPIED);
    CHECK(moments_exact_sum_clone(NULL, &large) == MOMENTS_NULL_ARGUMENT && !large);
    CHECK(moments_exact_sum_clone(p, NULL) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_exact_sum_count(p, NULL) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_exact_sum_value(p, NULL) == MOMENTS_NULL_ARGUMENT);
    OK(moments_exact_sum_push_many(p, NULL, 0, &index));
    CHECK(moments_exact_sum_push_many(NULL, pair, 2, &index) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_exact_sum_push_many(p, NULL, 1, &index) == MOMENTS_NULL_ARGUMENT);
    CHECK(moments_exact_sum_push_many(p, pair, SIZE_MAX, &index) == MOMENTS_INVALID_LENGTH);
    CHECK(index == 77);
    OK(moments_exact_sum_push(p, 1e100));
    OK(moments_exact_sum_clone(p, &large));
    CHECK(moments_exact_sum_clone(p, &large) == MOMENTS_OCCUPIED);
    OK(moments_exact_sum_clear(p));
    OK(moments_exact_sum_push_many(p, pair, 2, NULL));
    CHECK(moments_exact_sum_push_many(p, bad, 2, &index) == MOMENTS_NON_FINITE && index == 1);
    OK(moments_exact_sum_subtract(p, large));
    OK(moments_exact_sum_value(p, &x));
    OK(moments_exact_sum_count(p, &count));
    CHECK(x == 1 && count == 3);
    OK(moments_exact_sum_merge(p, p));
    OK(moments_exact_sum_value(p, &x));
    CHECK(x == 2);
    OK(moments_exact_sum_subtract(p, p));
    OK(moments_exact_sum_count(p, &count));
    OK(moments_exact_sum_value(p, &x));
    CHECK(x == 0 && count == 12);

    /* Doubling a one-term sum reaches the limit in 30 calls. */
    OK(moments_exact_sum_clear(p));
    OK(moments_exact_sum_push(p, 1));
    for (size_t n = 1; n < MOMENTS_MAX_COUNT; n *= 2) {
        OK(moments_exact_sum_merge(p, p));
    }
    CHECK(moments_exact_sum_push_many(p, bad, 2, &index) == MOMENTS_CAPACITY && index == 0);
    CHECK(moments_exact_sum_push(p, NAN) == MOMENTS_CAPACITY);
    CHECK(moments_exact_sum_subtract(p, large) == MOMENTS_CAPACITY);
    OK(moments_exact_sum_count(p, &count));
    OK(moments_exact_sum_value(p, &x));
    CHECK(count == MOMENTS_MAX_COUNT && x == (double)MOMENTS_MAX_COUNT);
    OK(moments_exact_sum_destroy(&large));
    OK(moments_exact_sum_destroy(&p));
    CHECK(!p && !large);
}

int main(void) {
    const char *message = moments_status_message(MOMENTS_NON_FINITE);
    const char *unknown = moments_status_message(INT32_MIN);
    CHECK(moments_abi_version() == MOMENTS_ABI_VERSION);
    CHECK(message && message[0]);
    CHECK(unknown && unknown[0]);
    ownership();
    atomic_ingestion();
    capacity();
    exact_sum();
    return EXIT_SUCCESS;
}

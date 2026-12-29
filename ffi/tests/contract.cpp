// SPDX-License-Identifier: Apache-2.0
#include <cstdio>
#include <cstdlib>
#include <exception>
#include <limits>
#include <moments.hpp>
#include <optional>
#include <type_traits>
#include <utility>

using moments::ExactSum;
using moments::Moments;
constexpr double bad = std::numeric_limits<double>::quiet_NaN();

// Keep checks and their side effects in release builds.
#define CHECK(expr)                                                                \
    do {                                                                           \
        if (!(expr)) {                                                             \
            std::fprintf(stderr, "%s:%d: %s failed\n", __FILE__, __LINE__, #expr); \
            std::abort();                                                          \
        }                                                                          \
    } while (false)

template <class F>
void expect_error(F call, moments_status_t code, std::optional<std::size_t> index = {}) {
    try {
        call();
    } catch (const moments::error& e) {
        CHECK(e.code() == code && e.index() == index);
        const std::exception& base = e;
        CHECK(base.what() && *base.what());
        return;
    }
    std::fprintf(stderr, "Expected moments::error (%s), but the call succeeded.\n",
                 moments_status_message(code));
    std::abort();
}

template <class T>
void ownership() {
    static_assert(std::is_nothrow_move_constructible_v<T>);
    static_assert(std::is_nothrow_move_assignable_v<T>);
    static_assert(std::is_nothrow_destructible_v<T>);
    static_assert(std::is_nothrow_swappable_v<T>);
    static_assert(!std::is_nothrow_copy_assignable_v<T>);
    T source;
    CHECK(source.empty());
    CHECK(&(source += 3.) == &source);
    CHECK(!source.empty());
    T copy(source);
    T assigned;
    assigned += 11.;
    assigned = source;
    source.clear();
    copy += 7.;
    CHECK(source.empty() && copy.sum() == 10. && assigned.sum() == 3.);

    T moved(std::move(copy));
    CHECK(copy.empty() && copy.sum() == 0.);
    copy.push(5.);
    assigned = std::move(moved);
    CHECK(moved.count() == 0 && assigned.count() == 2 && assigned.sum() == 10.);
    moved.merge(copy);
    T& alias = assigned;
    assigned = alias;
    assigned = std::move(alias);
    using std::swap;
    swap(assigned, moved);
    CHECK(assigned.sum() == 5. && moved.sum() == 10.);

    // Both operands must see the same value even if the left is an xvalue.
    const auto twice = std::move(assigned) + assigned;
    CHECK(twice.count() == 2 && twice.sum() == 10. && assigned.sum() == 5.);
    expect_error([&] { (void)(std::move(assigned) + bad); }, MOMENTS_NON_FINITE);
    CHECK(assigned.sum() == 5.);

    // Each compound assignment is its own commit. A failed second call
    // cannot undo the first. Use push_many for all-or-nothing ingestion.
    expect_error([&] { (assigned += 7.) += bad; }, MOMENTS_NON_FINITE);
    CHECK(assigned.count() == 2 && assigned.sum() == 12.);
}

template <class T>
void batch() {
    T x;
    static_assert(noexcept(x.try_push_many(nullptr, 0)));
    static_assert(noexcept(x.try_push(0.)));
    CHECK(x.try_push_many(nullptr, 0).ok());
    expect_error([&] { x.push_many(nullptr, 1); }, MOMENTS_NULL_ARGUMENT);
    const double seed[] = {1e100, 1., 3.};
    x.push_many(seed, 3);
    const auto overflow = x.try_push_many(seed, std::numeric_limits<std::size_t>::max());
    CHECK(!overflow.ok() && overflow.code() == MOMENTS_INVALID_LENGTH && !overflow.index());

    double values[] = {5., 7., bad};
    const auto failure = x.try_push_many(values, 3);
    CHECK(!failure.ok() && failure.code() == MOMENTS_NON_FINITE && failure.index() == 2);
    expect_error([&] { x.push_many(values, 3); }, MOMENTS_NON_FINITE, 2);
    CHECK(x.count() == 3 && x.sum() == 1e100);
    // Reveal the low digits hidden by rounding in the original and a copy.
    const auto small = x - 1e100;
    CHECK(small.sum() == 4.);
    if constexpr (std::is_same_v<T, Moments>) {
        CHECK(small.count() == 2 && small.population_variance() == 1.);
    }
    values[2] = 9.;
    const auto retry = x.try_push_many(values, 3);
    CHECK(retry.ok() && retry.code() == MOMENTS_OK && !retry.index());
    CHECK(x.count() == 6);
    CHECK(&(x -= 1e100) == &x && x.sum() == 25.);
}

void population() {
    Moments a, part;
    CHECK(!a.mean() && !a.population_variance() && !a.sample_variance());
    CHECK(a.try_remove(1.).code() == MOMENTS_INVALID_REMOVAL);
    CHECK(a.try_remove(bad).code() == MOMENTS_NON_FINITE);
    CHECK(a.empty());
    CHECK(a.try_push(1.).ok());
    CHECK(a.mean() == 1. && a.population_variance() == 0. && !a.sample_variance());
    a += 3.;
    part += 2.;
    static_assert(noexcept(a.try_subtract(part)));
    CHECK(a.try_subtract(part).code() == MOMENTS_INVALID_REMOVAL);
    CHECK(a.try_remove(2.).code() == MOMENTS_INVALID_REMOVAL);
    expect_error([&] { a -= part; }, MOMENTS_INVALID_REMOVAL);
    expect_error([&] { a -= 2.; }, MOMENTS_INVALID_REMOVAL);
    expect_error([&] { (void)(a - part); }, MOMENTS_INVALID_REMOVAL);
    expect_error([&] { a += bad; }, MOMENTS_NON_FINITE);
    CHECK(a.count() == 2 && a.sum() == 4. && a.sample_variance() == 2.);
    CHECK(part.count() == 1 && part.sum() == 2.);
    auto b = (a + part) + 7.;
    b.remove(7.);
    b.subtract(part);
    CHECK(b.mean() == 2. && b.count() == 2 && a.count() == 2);
    CHECK(a.try_merge(a).ok() && a.count() == 4);
    a -= a;
    CHECK(a.empty() && a.count() == 0 && !a.mean());
    Moments fresh;
    fresh -= a;
    CHECK(fresh.empty());
}

void terms() {
    ExactSum a;
    (a += 1e100) += 1.;
    const auto b = a - 1e100;
    CHECK(b.sum() == 1. && b.count() == 3);
    const auto c = (a + b) - a;
    CHECK(c.sum() == 1. && c.count() == 7);
    a -= a;
    CHECK(!a.empty() && a.sum() == 0. && a.count() == 4);
}

template <class T>
void capacity() {
    T x;
    x += 1.;
    static_assert(moments::max_count == MOMENTS_MAX_COUNT);
    for (std::size_t i = 1; i < moments::max_count; i *= 2) x += x;
    expect_error([&] { x += x; }, MOMENTS_CAPACITY);
    expect_error([&] { x += 1.; }, MOMENTS_CAPACITY);
    expect_error([&] { x += bad; }, MOMENTS_CAPACITY);
    expect_error([&] { x.push_many(&bad, 1); }, MOMENTS_CAPACITY, 0);
    if constexpr (std::is_same_v<T, ExactSum>) {
        expect_error([&] { x -= x; }, MOMENTS_CAPACITY);
    }
    CHECK(x.count() == moments::max_count && x.sum() == static_cast<double>(moments::max_count));
}

int main() {
    ownership<Moments>();
    ownership<ExactSum>();
    batch<Moments>();
    batch<ExactSum>();
    population();
    terms();
    capacity<Moments>();
    capacity<ExactSum>();
    return 0;
}

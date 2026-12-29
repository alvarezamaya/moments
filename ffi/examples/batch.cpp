// SPDX-License-Identifier: Apache-2.0
#include <cstdio>
#include <iterator>
#include <limits>
#include <moments.hpp>

int main() {
    moments::Moments window;
    window += 1.0;
    window += 3.0;
    const auto original = window;

    double batch[] = {5.0, 7.0, std::numeric_limits<double>::quiet_NaN()};
    const auto result = window.try_push_many(batch, std::size(batch));
    if (result.code() != MOMENTS_NON_FINITE || result.index() != 2) return 1;
    std::printf("Rejected index %zu. Mean still %.1f.\n", *result.index(), window.mean().value());

    // Retrying the whole batch is safe. No prefix was committed.
    batch[*result.index()] = 9.0;
    window.push_many(batch, std::size(batch));
    const auto recent = window - original;
    std::printf("Whole mean %.1f. Batch mean %.1f.\n", window.mean().value(),
                recent.mean().value());

    // Removing a larger population must fail. The receiver survives intact.
    auto test = original;
    try {
        test -= window;
        return 1;
    } catch (const moments::error& e) {
        if (e.code() != MOMENTS_INVALID_REMOVAL) throw;
        std::printf("Subtraction rejected (%s).\n", e.what());
    }
    return test.count() == 2 && test.mean() == 2.0 && window.mean() == 5.0 && recent.mean() == 7.0
               ? 0
               : 1;
}

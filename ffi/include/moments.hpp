// SPDX-License-Identifier: Apache-2.0
#ifndef MOMENTS_HPP_INCLUDED
#define MOMENTS_HPP_INCLUDED

#include <cstddef>
#include <exception>
#include <memory>
#include <optional>
#include <utility>

#include "moments.h"

namespace moments {

/// Maximum population size or number of terms in one accumulator.
inline constexpr std::size_t max_count = MOMENTS_MAX_COUNT;

/// Result of a checked update. Only a rejected batch can carry an index.
class [[nodiscard]] status {
    moments_status_t code_;
    std::optional<std::size_t> index_;

   public:
    explicit status(moments_status_t code = MOMENTS_OK,
                    std::optional<std::size_t> index = {}) noexcept
        : code_(code), index_(index) {}

    bool ok() const noexcept { return code_ == MOMENTS_OK; }
    moments_status_t code() const noexcept { return code_; }
    std::optional<std::size_t> index() const noexcept { return index_; }
    void throw_if_error() const;
};

/// The C call has already returned before this exception is constructed.
class error final : public std::exception {
    status result_;

   public:
    explicit error(status result) noexcept : result_(result) {}
    moments_status_t code() const noexcept { return result_.code(); }
    std::optional<std::size_t> index() const noexcept { return result_.index(); }
    const char* what() const noexcept override { return moments_status_message(code()); }
};

inline void status::throw_if_error() const {
    if (!ok()) throw error(*this);
}

namespace detail {

// A null owner represents an empty value. This makes construction and moves
// allocation-free and leaves a moved-from object usable, even for mutation.
template <class H, auto Create, auto Clone, auto Destroy>
class owner {
    struct deleter {
        void operator()(H* p) const noexcept {
            // Destroying a live, exclusively owned handle cannot fail in ABI v1.
            if (Destroy(&p) != MOMENTS_OK) std::terminate();
        }
    };
    std::unique_ptr<H, deleter> ptr_;

   public:
    owner() noexcept = default;
    owner(owner&&) noexcept = default;
    owner& operator=(owner&&) noexcept = default;

    owner(const owner& other) {
        if (other.ptr_) {
            H* copy = nullptr;
            status(Clone(other.ptr_.get(), &copy)).throw_if_error();
            ptr_.reset(copy);
        }
    }

    owner& operator=(const owner& other) {
        if (this != &other) {
            owner copy(other);
            ptr_.swap(copy.ptr_);
        }
        return *this;
    }

    void clear() noexcept { ptr_.reset(); }
    void swap(owner& other) noexcept { ptr_.swap(other.ptr_); }

    // Keep a newly allocated handle only on success. The C ABI stages
    // the exact digits internally, including for self-operations.
    template <class F, class... Args>
    status update(F f, Args... args) noexcept {
        if (ptr_) return status(f(ptr_.get(), args...));
        H* raw = nullptr;
        status created(Create(&raw));
        if (!created.ok()) return created;
        std::unique_ptr<H, deleter> fresh(raw);
        status result(f(raw, args...));
        if (result.ok()) ptr_ = std::move(fresh);
        return result;
    }

    template <class F>
    status combine(F f, const owner& rhs) noexcept {
        if (!rhs.ptr_) return status{};
        return update(f, rhs.ptr_.get());
    }

    template <class F>
    status batch(F f, const double* data, std::size_t n) noexcept {
        if (n == 0) return status{};
        std::size_t index = 0;
        auto result = update(f, data, n, &index);
        if (result.code() == MOMENTS_NON_FINITE || result.code() == MOMENTS_CAPACITY)
            return status(result.code(), index);
        return result;
    }

    template <class R>
    R read(moments_status_t (*f)(const H*, R*)) const {
        R value{};
        if (ptr_) status(f(ptr_.get(), &value)).throw_if_error();
        return value;
    }

    template <class F>
    std::optional<double> statistic(F f) const {
        if (!ptr_) return std::nullopt;
        double value;
        status result(f(ptr_.get(), &value));
        if (result.code() == MOMENTS_INSUFFICIENT_DATA) return std::nullopt;
        result.throw_if_error();
        return value;
    }
};

// Read both operands by reference, even in std::move(x) - x. Taking the
// left operand by value could empty it before reading the right operand.
template <class T>
struct expressions {
    [[nodiscard]] friend T operator+(const T& lhs, const T& rhs) {
        T result(lhs);
        result += rhs;
        return result;
    }
    [[nodiscard]] friend T operator-(const T& lhs, const T& rhs) {
        T result(lhs);
        result -= rhs;
        return result;
    }
    [[nodiscard]] friend T operator+(const T& lhs, double rhs) {
        T result(lhs);
        result += rhs;
        return result;
    }
    [[nodiscard]] friend T operator-(const T& lhs, double rhs) {
        T result(lhs);
        result -= rhs;
        return result;
    }
};

}  // namespace detail

/// Exact population moments. Only subtract observations known to be present.
/// A consistency check cannot establish membership or multiplicity.
class Moments final : private detail::expressions<Moments> {
    detail::owner<moments_t, moments_create, moments_clone, moments_destroy> state_;

   public:
    friend void swap(Moments& a, Moments& b) noexcept { a.state_.swap(b.state_); }
    void clear() noexcept { state_.clear(); }
    [[nodiscard]] std::size_t count() const { return state_.read(moments_count); }
    [[nodiscard]] bool empty() const { return count() == 0; }
    [[nodiscard]] double sum() const { return state_.read(moments_sum); }
    [[nodiscard]] std::optional<double> mean() const { return state_.statistic(moments_mean); }
    [[nodiscard]] std::optional<double> population_variance() const {
        return state_.statistic(moments_population_variance);
    }
    [[nodiscard]] std::optional<double> sample_variance() const {
        return state_.statistic(moments_sample_variance);
    }

    status try_push(double x) noexcept { return state_.update(moments_push, x); }
    status try_push_many(const double* data, std::size_t n) noexcept {
        return state_.batch(moments_push_many, data, n);
    }
    status try_merge(const Moments& rhs) noexcept {
        return state_.combine(moments_merge, rhs.state_);
    }
    status try_remove(double x) noexcept { return state_.update(moments_remove, x); }
    status try_subtract(const Moments& rhs) noexcept {
        return state_.combine(moments_subtract, rhs.state_);
    }

    void push(double x) { try_push(x).throw_if_error(); }
    void push_many(const double* data, std::size_t n) { try_push_many(data, n).throw_if_error(); }
    void merge(const Moments& rhs) { try_merge(rhs).throw_if_error(); }
    void remove(double x) { try_remove(x).throw_if_error(); }
    void subtract(const Moments& rhs) { try_subtract(rhs).throw_if_error(); }

    Moments& operator+=(double x) {
        push(x);
        return *this;
    }
    Moments& operator-=(double x) {
        remove(x);
        return *this;
    }
    Moments& operator+=(const Moments& rhs) {
        merge(rhs);
        return *this;
    }
    Moments& operator-=(const Moments& rhs) {
        subtract(rhs);
        return *this;
    }
};

/// Exact sum. Subtraction adds negated terms and increases the term count.
class ExactSum final : private detail::expressions<ExactSum> {
    detail::owner<moments_exact_sum_t, moments_exact_sum_create, moments_exact_sum_clone,
                  moments_exact_sum_destroy>
        state_;

   public:
    friend void swap(ExactSum& a, ExactSum& b) noexcept { a.state_.swap(b.state_); }
    void clear() noexcept { state_.clear(); }
    [[nodiscard]] std::size_t count() const { return state_.read(moments_exact_sum_count); }
    /// True only when there are no terms. Cancelling terms still count.
    [[nodiscard]] bool empty() const { return count() == 0; }
    [[nodiscard]] double sum() const { return state_.read(moments_exact_sum_value); }

    status try_push(double x) noexcept { return state_.update(moments_exact_sum_push, x); }
    status try_push_many(const double* data, std::size_t n) noexcept {
        return state_.batch(moments_exact_sum_push_many, data, n);
    }
    status try_merge(const ExactSum& rhs) noexcept {
        return state_.combine(moments_exact_sum_merge, rhs.state_);
    }
    status try_subtract(const ExactSum& rhs) noexcept {
        return state_.combine(moments_exact_sum_subtract, rhs.state_);
    }

    void push(double x) { try_push(x).throw_if_error(); }
    void push_many(const double* data, std::size_t n) { try_push_many(data, n).throw_if_error(); }
    void merge(const ExactSum& rhs) { try_merge(rhs).throw_if_error(); }
    void subtract(const ExactSum& rhs) { try_subtract(rhs).throw_if_error(); }

    ExactSum& operator+=(double x) {
        push(x);
        return *this;
    }
    ExactSum& operator-=(double x) {
        push(-x);
        return *this;
    }
    ExactSum& operator+=(const ExactSum& rhs) {
        merge(rhs);
        return *this;
    }
    ExactSum& operator-=(const ExactSum& rhs) {
        subtract(rhs);
        return *this;
    }
};

}  // namespace moments

#endif  // MOMENTS_HPP_INCLUDED

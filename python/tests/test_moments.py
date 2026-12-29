# SPDX-License-Identifier: Apache-2.0
"""Public Python contract. Run against the installed wheel."""

import copy
import math
import operator
import sys
import unittest

from moments_py import (
    CapacityError,
    ExactSum,
    InvalidRemovalError,
    Moments,
    NonFiniteError,
)


class AccumulatorTests(unittest.TestCase):
    def test_interactive_summaries_and_exception_defaults(self):
        self.assertEqual(repr(Moments()), "Moments(count=0, sum=0.0, mean=None)")
        self.assertEqual(repr(Moments([1, 2])), "Moments(count=2, sum=3.0, mean=1.5)")
        self.assertEqual(repr(ExactSum([1, -1])), "ExactSum(count=2, sum=0.0)")
        for error in (NonFiniteError, CapacityError):
            self.assertIsNone(error("direct construction").index)

    def test_population_queries(self):
        x = Moments()
        self.assertEqual((len(x), x.count, x.sum), (0, 0, 0.0))
        self.assertEqual((x.mean, x.variance, x.sample_variance), (None, None, None))
        x.push(1.0)
        self.assertEqual((x.mean, x.variance, x.sample_variance), (1.0, 0.0, None))
        x.extend(v for v in [2.0, 3.0])
        self.assertEqual((x.mean, x.variance, x.sample_variance), (2.0, 2 / 3, 1.0))
        x.remove(2.0)
        self.assertEqual((x.count, x.variance), (2, 1.0))

    def test_copies_preserve_hidden_digits(self):
        for cls in (Moments, ExactSum):
            with self.subTest(cls=cls):
                x = cls([1e100, 1.0])
                copies = x.copy(), copy.copy(x), copy.deepcopy(x)
                x.clear()
                for y in copies:
                    y -= 1e100
                    self.assertEqual(y.sum, 1.0)
                self.assertEqual((len(x), x.sum), (0, 0.0))

    def test_aliases_and_self_operations(self):
        for cls in (Moments, ExactSum):
            with self.subTest(cls=cls):
                x = alias = cls([1.0, 3.0])
                x += x
                self.assertIs(x, alias)
                self.assertEqual((x.count, x.sum), (4, 8.0))
                x -= alias
                self.assertIs(x, alias)
                self.assertEqual((x.count, x.sum), (0 if cls is Moments else 8, 0.0))

    def test_binary_operators_and_named_updates(self):
        for cls in (Moments, ExactSum):
            with self.subTest(cls=cls):
                x, part = cls([1.0, 3.0]), cls([1e100])
                y = (x + part) - part
                self.assertEqual((y.count, y.sum), (2 if cls is Moments else 4, 4.0))
                self.assertEqual(((x + 5.0) - 5.0).sum, 4.0)
                self.assertEqual((x.count, x.sum, part.sum), (2, 4.0, 1e100))
                x.merge(part)
                x.subtract(part)
                self.assertEqual((x.count, x.sum), (y.count, y.sum))

    def test_invalid_removal_and_unsupported_operands(self):
        self.assertTrue(issubclass(InvalidRemovalError, ValueError))
        x = Moments([1.0, 3.0])
        with self.assertRaises(InvalidRemovalError):
            x -= Moments([2.0])
        with self.assertRaises(InvalidRemovalError):
            x.remove(2.0)
        with self.assertRaises(TypeError):
            x += ExactSum([1.0])
        with self.assertRaises(TypeError):
            x - object()
        self.assertEqual((x.count, x.sum, x.variance), (2, 4.0, 1.0))

    def test_reflected_operators_and_conversion_errors(self):
        class Right:
            def __radd__(self, left):
                return ("added", left)

            def __rsub__(self, left):
                return ("subtracted", left)

        class BrokenFloat(Right):
            def __float__(self):
                raise TypeError("conversion failed")

        class BrokenIndex(Right):
            def __index__(self):
                raise LookupError("index failed")

        for cls in (Moments, ExactSum):
            x = cls([1e100, 1])
            for op in (operator.add, operator.sub, operator.iadd, operator.isub):
                with self.subTest(cls=cls, op=op):
                    tag = (
                        "added" if op in (operator.add, operator.iadd) else "subtracted"
                    )
                    self.assertEqual(op(x, Right()), (tag, x))
                    with self.assertRaises(TypeError):
                        op(x, object())
                    with self.assertRaisesRegex(TypeError, "conversion failed"):
                        op(x, BrokenFloat())
                    with self.assertRaisesRegex(LookupError, "index failed"):
                        op(x, BrokenIndex())
                    with self.assertRaises(OverflowError):
                        op(x, 10**400)
                    self.assertEqual((x.count, (x - 1e100).sum), (2, 1))

    def test_batch_rollback_and_retry(self):
        self.assertTrue(issubclass(NonFiniteError, ValueError))
        for cls in (Moments, ExactSum):
            with self.subTest(cls=cls):
                x = cls([1e100, 1.0, 3.0])
                with self.assertRaises(NonFiniteError) as error:
                    x += math.inf
                self.assertIsNone(error.exception.index)
                with self.assertRaises(NonFiniteError) as error:
                    x.extend(iter([5.0, 7.0, math.nan, -math.inf]))
                self.assertEqual(error.exception.index, 2)
                self.assertEqual(x.count, 3)
                # The rounded sum alone would hide a partially committed batch.
                x -= 1e100
                self.assertEqual(x.sum, 4.0)
                if cls is Moments:
                    self.assertEqual(x.variance, 1.0)
                x.extend([5.0, 7.0, 9.0])
                self.assertEqual(x.sum, 25.0)

    def test_python_failures_discard_the_candidate(self):
        failure = LookupError("stream interrupted")

        def broken():
            yield 5.0
            raise failure

        for cls in (Moments, ExactSum):
            with self.subTest(cls=cls):
                x = cls([1.0, 3.0])
                with self.assertRaises(LookupError) as error:
                    x.extend(broken())
                self.assertIs(error.exception, failure)
                with self.assertRaises(TypeError):
                    x.extend([7.0, object()])
                self.assertEqual((x.count, x.sum), (2, 4.0))

    def test_capacity_without_a_large_allocation(self):
        self.assertTrue(issubclass(CapacityError, OverflowError))
        for cls in (Moments, ExactSum):
            with self.subTest(cls=cls):
                x = cls([1.0])
                for _ in range(29):  # n -> 2n + 1, ending at 2**30 - 1
                    x += x
                    x += 1.0
                with self.assertRaises(CapacityError) as error:
                    x.extend([1.0, 1.0])
                self.assertEqual(error.exception.index, 1)
                x.push(1.0)
                with self.assertRaises(CapacityError) as error:
                    x.merge(x)
                self.assertIsNone(error.exception.index)
                with self.assertRaises(NonFiniteError) as error:
                    x.extend([math.nan])
                self.assertEqual(error.exception.index, 0)
                self.assertEqual((len(x), x.sum), (2**30, float(2**30)))

    def test_extreme_inputs(self):
        largest, tiny = sys.float_info.max, math.ulp(0.0)
        x = Moments([largest, largest])
        self.assertEqual((x.sum, x.mean, x.variance), (math.inf, largest, 0.0))
        y = Moments([largest, -3 * tiny, -largest])
        self.assertEqual((y.sum, y.mean, y.variance), (-3 * tiny, -tiny, math.inf))
        self.assertEqual(ExactSum([largest, tiny, -largest]).sum, tiny)

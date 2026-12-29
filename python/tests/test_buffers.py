# SPDX-License-Identifier: Apache-2.0
"""Buffer protocol and fallback behavior. No NumPy dependency for core tests."""

import math
import random
import unittest
from array import array
from fractions import Fraction

from moments_py import ExactSum, Moments, NonFiniteError

try:
    import numpy as np
except ImportError:
    np = None


class DirectDoubles(array):
    def __iter__(self):
        raise AssertionError("contiguous doubles should bypass Python iteration")


class Buffers(unittest.TestCase):
    def test_direct_and_read_only(self):
        values = DirectDoubles("d", [1e100, 1, 3, -1e100])
        for cls in (Moments, ExactSum):
            x = cls(values)
            x.extend(memoryview(values).toreadonly())
            x.extend(array("d"))
            self.assertEqual((len(x), x.sum), (8, 8))
        # A borrowed buffer must be released before return.
        values.append(5)

    def test_rollback_and_release(self):
        values = DirectDoubles("d", [5, 7, math.inf, math.nan])
        x = Moments([1, 3])
        with self.assertRaises(NonFiniteError) as err:
            x.extend(values)
        self.assertEqual(err.exception.index, 2)
        self.assertEqual((x.mean, x.variance), (2, 1))
        values.pop()
        values[2] = 9
        x.extend(values)
        self.assertEqual((x.mean, len(x)), (5, 5))

    def test_strides_and_format_fallback(self):
        view = memoryview(array("d", [1, 2, 3, 4]))[::-2]
        self.assertEqual(Moments(view).mean, 3)
        self.assertEqual(ExactSum(array("i", [10, 20])).sum, 30)
        self.assertEqual(Moments(array("f", [1.5, 2.5])).sum, 4)
        for data in (b"abc", bytearray(b"abc")):
            self.assertEqual(Moments(data).sum, sum(data))
        matrix = memoryview(bytearray(32)).cast("d", (2, 2))
        with self.assertRaises(ValueError):
            Moments(matrix)

    def test_no_reentrant_access(self):
        x = Moments([1, 3])

        def recursive():
            yield 5
            x.clear()

        with self.assertRaises(RuntimeError):
            x.extend(recursive())
        with self.assertRaises(RuntimeError):
            x.extend(x.count for _ in range(1))
        self.assertEqual((len(x), x.mean), (2, 2))


@unittest.skipIf(np is None, "optional NumPy coverage")
class NumPyBuffers(unittest.TestCase):
    def test_layouts_against_exact_rationals(self):
        rng = random.Random(352)
        for size in (3, 16, 51, 257):
            xs = [
                math.ldexp(rng.uniform(-1, 1), rng.randrange(-600, 500))
                for _ in range(size)
            ]
            exact = list(map(Fraction.from_float, xs))
            total = sum(exact)
            mean = total / size
            var = sum(x * x for x in exact) / size - mean**2
            for dtype in ("<f8", ">f8"):
                # Give the first double an intentionally unaligned address.
                values = np.ndarray(
                    size, dtype=dtype, buffer=bytearray(8 * size + 1), offset=1
                )
                values[:] = xs
                x = Moments(values)
                self.assertEqual(x.sum, float(total))
                self.assertEqual(x.mean, float(mean))
                self.assertEqual(x.variance, float(var))
                self.assertEqual(x.sample_variance, float(var * size / (size - 1)))
                self.assertEqual(ExactSum(values[::-1]).sum, float(total))
                self.assertEqual(Moments(values[::2]).sum, float(sum(exact[::2])))

    def test_strided_error_uses_logical_index(self):
        values = np.array([3, 4, np.nan, 6, 7, 8, 9.0])[::-2]
        x = Moments([1e100, 1, 3])
        with self.assertRaises(NonFiniteError) as err:
            x.extend(values)
        self.assertEqual(err.exception.index, 2)
        x -= 1e100
        self.assertEqual((x.sum, x.variance), (4, 1))

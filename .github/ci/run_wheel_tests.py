# SPDX-License-Identifier: Apache-2.0
"""Run the installed wheel's tests and check the requested NumPy configuration."""

import argparse
import unittest
from importlib import import_module
from importlib.util import find_spec

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--numpy", action="store_true", help="require the NumPy tests")
args = parser.parse_args()

if args.numpy:
    # Local discovery skips array tests on any NumPy import failure.
    import_module("numpy")
elif find_spec("numpy") is not None:
    raise SystemExit("Use a clean Python environment for the wheel test without NumPy")

suite = unittest.defaultTestLoader.discover("python/tests")
result = unittest.TextTestRunner().run(suite)
if result.testsRun == len(result.skipped):
    raise SystemExit("No Python tests ran")
if args.numpy and result.skipped:
    raise SystemExit("The NumPy job must run the full suite")
if not result.wasSuccessful():
    raise SystemExit(1)

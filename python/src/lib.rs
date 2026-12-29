// SPDX-License-Identifier: Apache-2.0
//! Python value types backed by the exact Rust accumulators.
#![deny(unsafe_op_in_unsafe_fn)]

mod batch;

use moments::Error;
use pyo3::{
    create_exception,
    exceptions::{PyOverflowError, PyRuntimeError, PyTypeError, PyValueError},
    ffi,
    prelude::*,
};

create_exception!(
    moments_py,
    NonFiniteError,
    PyValueError,
    "A nonfinite input. index is the batch offset, or None for a scalar."
);
create_exception!(
    moments_py,
    CapacityError,
    PyOverflowError,
    "Term limit exceeded. index is the batch offset, or None outside a batch."
);
create_exception!(
    moments_py,
    InvalidRemovalError,
    PyValueError,
    "The remaining population would be inconsistent."
);

fn checked(py: Python<'_>, result: Result<(), Error>, index: Option<usize>) -> PyResult<()> {
    let Err(e) = result else { return Ok(()) };
    let err = match e {
        Error::NonFinite => NonFiniteError::new_err(e.to_string()),
        Error::Capacity => CapacityError::new_err(e.to_string()),
        Error::InvalidRemoval => return Err(InvalidRemovalError::new_err(e.to_string())),
        _ => return Err(PyRuntimeError::new_err(e.to_string())),
    };
    err.value(py).setattr("index", index)?;
    Err(err)
}

#[derive(Clone, Copy)]
enum Op {
    Add,
    Subtract,
}

// PyO3 translates failed operator argument extraction to NotImplemented,
// including for += and -=. Check only for a supported type here. Convert
// inside the method so a real __float__ or __index__ error reaches Python.
fn operand<'a, 'py, T: pyo3::PyTypeCheck>(
    rhs: &'a Bound<'py, PyAny>,
) -> PyResult<&'a Bound<'py, PyAny>> {
    let ty = rhs.get_type_ptr();
    // SAFETY: rhs keeps its type alive under the GIL. Both stable ABI slots
    // are valid on our CPython versions. We only test for a non-null slot.
    let numeric = unsafe {
        !ffi::PyType_GetSlot(ty, ffi::Py_nb_float).is_null()
            || !ffi::PyType_GetSlot(ty, ffi::Py_nb_index).is_null()
    };
    if numeric || rhs.cast::<T>().is_ok() {
        Ok(rhs)
    } else {
        Err(PyTypeError::new_err("unsupported operand"))
    }
}

// The wrapper owns the Rust state. All fallible writes use a private copy,
// including while arbitrary Python iterator and conversion callbacks run.
// Only one clone is needed even for aliased expressions such as x += x.
macro_rules! accumulator {
    ($name:ident, $doc:literal, $remove:expr, $($extra:item),* $(,)?) => {
        #[doc = $doc]
        #[pyclass(module = "moments_py")]
        #[derive(Clone, Default)]
        struct $name(moments::$name);

        impl $name {
            fn updated(&self, rhs: &Bound<'_, PyAny>, op: Op, same: bool) -> PyResult<Self> {
                let mut next = self.clone();
                let result = if let Ok(other) = rhs.cast::<Self>() {
                    // A second PyO3 borrow of a mutably borrowed self would fail.
                    let borrowed;
                    let src = if same {
                        self
                    } else {
                        borrowed = other.try_borrow()?;
                        &*borrowed
                    };
                    match op {
                        Op::Add => next.0.merge(&src.0),
                        Op::Subtract => next.0.subtract(&src.0),
                    }
                } else {
                    let x = rhs.extract::<f64>()?;
                    match op {
                        Op::Add => next.0.push(x),
                        Op::Subtract => ($remove)(&mut next.0, x),
                    }
                };
                checked(rhs.py(), result, None)?;
                Ok(next)
            }
        }

        #[pymethods]
        impl $name {
            #[new]
            #[pyo3(signature = (values=None))]
            fn new(values: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
                let mut data = Self::default();
                if let Some(values) = values {
                    data.extend(values)?;
                }
                Ok(data)
            }

            /// Number of observations or terms, including zeros.
            #[getter]
            fn count(&self) -> usize { self.0.count() }

            fn __len__(&self) -> usize { self.count() }

            /// Sum rounded once to binary64. An empty sum is zero.
            #[getter]
            fn sum(&self) -> f64 { self.0.sum() }

            /// Independent copy including all unrounded digits.
            fn copy(&self) -> Self { self.clone() }

            fn __copy__(&self) -> Self { self.clone() }

            fn __deepcopy__(&self, _memo: &Bound<'_, PyAny>) -> Self { self.clone() }

            /// Release the stored digits and reset the count to zero.
            fn clear(&mut self) { self.0 = Default::default(); }

            /// Append a finite number.
            fn push(&mut self, py: Python<'_>, value: f64) -> PyResult<()> {
                let mut next = self.clone();
                checked(py, next.0.push(value), None)?;
                *self = next;
                Ok(())
            }

            /// Commit all values or none. Iterators can be consumed on failure.
            fn extend(&mut self, values: &Bound<'_, PyAny>) -> PyResult<()> {
                let mut next = self.clone();
                batch::ingest(values, |x| next.0.push(x))?;
                *self = next;
                Ok(())
            }

            /// Merge an accumulator of the same type.
            fn merge(slf: PyRefMut<'_, Self>, other: &Bound<'_, Self>) -> PyResult<()> {
                Self::__iadd__(slf, other.as_any())
            }

            /// Remove a known subpopulation, or add negated terms for ExactSum.
            fn subtract(slf: PyRefMut<'_, Self>, other: &Bound<'_, Self>) -> PyResult<()> {
                Self::__isub__(slf, other.as_any())
            }

            fn __iadd__(
                mut slf: PyRefMut<'_, Self>,
                #[pyo3(from_py_with = operand::<$name>)] other: &Bound<'_, PyAny>,
            ) -> PyResult<()> {
                *slf = slf.updated(other, Op::Add, slf.as_ptr() == other.as_ptr())?;
                Ok(())
            }

            fn __isub__(
                mut slf: PyRefMut<'_, Self>,
                #[pyo3(from_py_with = operand::<$name>)] other: &Bound<'_, PyAny>,
            ) -> PyResult<()> {
                *slf = slf.updated(other, Op::Subtract, slf.as_ptr() == other.as_ptr())?;
                Ok(())
            }

            fn __add__(
                &self,
                #[pyo3(from_py_with = operand::<$name>)] other: &Bound<'_, PyAny>,
            ) -> PyResult<Self> {
                self.updated(other, Op::Add, false)
            }

            fn __sub__(
                &self,
                #[pyo3(from_py_with = operand::<$name>)] other: &Bound<'_, PyAny>,
            ) -> PyResult<Self> {
                self.updated(other, Op::Subtract, false)
            }

            $($extra)*
        }
    };
}

accumulator!(
    Moments,
    "Exact running population moments. Only remove known members.",
    moments::Moments::remove,
    fn __repr__(&self) -> String {
        let mean = self
            .mean()
            .map_or_else(|| "None".to_owned(), |x| format!("{x:?}"));
        format!(
            "Moments(count={}, sum={:?}, mean={mean})",
            self.count(),
            self.sum()
        )
    },
    /// Remove one known occurrence. Consistency does not prove membership.
    fn remove(&mut self, py: Python<'_>, value: f64) -> PyResult<()> {
        let mut next = self.clone();
        checked(py, next.0.remove(value), None)?;
        *self = next;
        Ok(())
    },
    /// Arithmetic mean, or None if empty.
    #[getter]
    fn mean(&self) -> Option<f64> {
        self.0.mean()
    },
    /// Population variance (divisor n), or None if empty.
    #[getter]
    fn variance(&self) -> Option<f64> {
        self.0.population_variance()
    },
    /// Sample variance (divisor n - 1), or None with fewer than two observations.
    #[getter]
    fn sample_variance(&self) -> Option<f64> {
        self.0.sample_variance()
    }
);

accumulator!(
    ExactSum,
    "Exact running sum. Subtraction appends negated terms.",
    |total: &mut moments::ExactSum, x: f64| total.push(-x),
    fn __repr__(&self) -> String {
        format!("ExactSum(count={}, sum={:?})", self.count(), self.sum())
    }
);

/// Incremental moments and exact sums for finite binary64 inputs.
#[pymodule(gil_used = true)]
fn moments_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Moments>()?;
    m.add_class::<ExactSum>()?;
    let py = m.py();
    let nonfinite = py.get_type::<NonFiniteError>();
    let capacity = py.get_type::<CapacityError>();
    nonfinite.setattr("index", py.None())?;
    capacity.setattr("index", py.None())?;
    m.add("NonFiniteError", nonfinite)?;
    m.add("CapacityError", capacity)?;
    m.add(
        "InvalidRemovalError",
        m.py().get_type::<InvalidRemovalError>(),
    )?;
    m.add("MAX_COUNT", moments::MAX_COUNT)?;
    Ok(())
}

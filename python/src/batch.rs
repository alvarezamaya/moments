// SPDX-License-Identifier: Apache-2.0
//! Prefer the Python buffer protocol for contiguous doubles. Iteration is
//! also supported, without collecting unknown-length generators into a Vec.
use super::checked;
use moments::Error;
use pyo3::{buffer::PyUntypedBuffer, exceptions::PyValueError, ffi, prelude::*};

pub(super) fn ingest(
    values: &Bound<'_, PyAny>,
    mut push: impl FnMut(f64) -> Result<(), Error>,
) -> PyResult<()> {
    let py = values.py();
    // SAFETY: values is a live object bound to the current interpreter.
    if unsafe { ffi::PyObject_CheckBuffer(values.as_ptr()) } != 0 {
        let buffer = PyUntypedBuffer::get(values)?;
        if buffer.dimensions() != 1 {
            return Err(PyValueError::new_err("expected a one-dimensional buffer"));
        }
        if let Some(result) = doubles(&buffer, &mut push) {
            drop(buffer);
            return match result {
                Ok(()) => Ok(()),
                Err((i, e)) => checked(py, Err(e), Some(i)),
            };
        }
    }
    for (i, element) in values.try_iter()?.enumerate() {
        let x = element?.extract::<f64>()?;
        checked(py, push(x), Some(i))?;
    }
    Ok(())
}

// None selects the ordinary iterable path. Accept explicit byte order and
// unaligned arrays without treating arbitrary storage as a Rust &[f64].
fn doubles(
    buf: &PyUntypedBuffer,
    push: &mut impl FnMut(f64) -> Result<(), Error>,
) -> Option<Result<(), (usize, Error)>> {
    if !buf.is_c_contiguous() || buf.item_size() != 8 || buf.suboffsets().is_some() {
        return None;
    }
    let swap = match buf.format().to_bytes() {
        b"d" | b"@d" | b"=d" => false,
        b"<d" => cfg!(target_endian = "big"),
        b">d" | b"!d" => cfg!(target_endian = "little"),
        _ => return None,
    };
    let base = buf.buf_ptr().cast::<u64>();
    for i in 0..buf.item_count() {
        // SAFETY: a live, direct, contiguous buffer contains item_count
        // eight-byte values. Use raw unaligned reads, with no Rust reference
        // to Python memory. The GIL stays held, push invokes only Rust, and
        // callers must exclude concurrent native writes during this call.
        let bits = unsafe { base.add(i).read_unaligned() };
        let x = f64::from_bits(if swap { bits.swap_bytes() } else { bits });
        if let Err(e) = push(x) {
            return Some(Err((i, e)));
        }
    }
    Some(Ok(()))
}

// SPDX-License-Identifier: Apache-2.0
//! Integer contributions and storage for the two exact raw moments.

/// A finite binary64 value is sign × m × 2^(e − 1074).
/// Insertion and removal use the same digit contributions.
pub(crate) struct Term {
    m: u64,
    e: usize,
    sign: i64,
}

impl Term {
    #[inline]
    pub(crate) fn new(x: f64) -> Self {
        assert!(x.is_finite());
        let bits = x.to_bits();
        let exp = ((bits >> 52) & 2047) as usize;
        Self {
            m: (bits & ((1 << 52) - 1)) | (u64::from(exp != 0) << 52),
            e: exp.saturating_sub(1),
            sign: if x.is_sign_negative() { -1 } else { 1 },
        }
    }

    #[inline]
    pub(crate) fn sum(&self) -> (usize, [i64; 3]) {
        let z = u128::from(self.m) << (self.e % 32);
        (
            self.e / 32,
            std::array::from_fn(|i| self.sign * i64::from((z >> (32 * i)) as u32)),
        )
    }

    #[inline]
    pub(crate) fn square(&self) -> (usize, [i64; 5]) {
        let square = u128::from(self.m).pow(2);
        let shift = 2 * self.e % 32;
        let low = square << shift;
        let mut words = [0; 5];
        for (i, digit) in words[..4].iter_mut().enumerate() {
            *digit = i64::from((low >> (32 * i)) as u32);
        }
        // Split the shift so that the zero-offset case never shifts by 128.
        words[4] = (square >> (127 - shift) >> 1) as i64;
        (2 * self.e / 32, words)
    }
}

#[derive(Default, Clone)]
pub(crate) struct Band {
    pub lo: usize,
    pub words: Vec<i64>,
}

impl Band {
    #[inline]
    pub(crate) fn add<const N: usize>(&mut self, (pos, digits): (usize, [i64; N])) {
        if pos < self.lo || pos + N > self.lo + self.words.len() {
            self.grow(pos, pos + N);
        }
        for (a, v) in self.words[pos - self.lo..].iter_mut().zip(digits) {
            *a += v;
        }
    }

    #[cold]
    pub(crate) fn grow(&mut self, pos: usize, end: usize) {
        if self.words.is_empty() {
            self.lo = pos;
        }
        let new_lo = self.lo.min(pos);
        let len = end.max(self.lo + self.words.len()) - new_lo;
        let old = self.words.len();
        self.words.reserve_exact(len - old);
        self.words.resize(len, 0);
        if new_lo < self.lo {
            let shift = self.lo - new_lo;
            self.words.copy_within(..old, shift);
            self.words[..shift].fill(0);
            self.lo = new_lo;
        }
    }

    pub(crate) fn push(&mut self, x: f64) {
        let term = Term::new(x);
        if term.m != 0 {
            self.add(term.sum());
        }
    }
}

/// A population with one contiguous band each for the sum and sum of squares.
#[derive(Default, Clone)]
pub(crate) struct Dense {
    pub(crate) s: Band,
    pub(crate) q: Band,
    pub(crate) n: i32,
}
impl Dense {
    pub(crate) fn count(&self) -> usize {
        self.n as usize
    }

    pub(crate) fn push(&mut self, x: f64) {
        assert!(self.count() < crate::MAX_COUNT);
        let term = Term::new(x);
        if term.m != 0 {
            self.s.add(term.sum());
            self.q.add(term.square());
        }
        self.n += 1;
    }
}

// SPDX-License-Identifier: Apache-2.0
//! Assignment delegates to transactional methods. Expressions use the
//! same path, cloning only when their left operand is borrowed.
use crate::{ExactSum, Moments, arithmetic::Expansion};
use std::ops::{Add, AddAssign, Sub, SubAssign};

macro_rules! op {
    ($ty:ty,$rhs:ty,$trait:ident,$method:ident,$assign:ident,$update:ident,$action:expr) => {
        impl $assign<$rhs> for $ty {
            #[track_caller]
            fn $update(&mut self, rhs: $rhs) {
                if let Err(error) = ($action)(self, rhs) {
                    panic!(
                        "{}::{} failed: {}",
                        stringify!($ty),
                        stringify!($update),
                        error
                    );
                }
            }
        }
        impl $trait<$rhs> for $ty {
            type Output = Self;
            #[track_caller]
            fn $method(mut self, rhs: $rhs) -> Self {
                self.$update(rhs);
                self
            }
        }
        impl $trait<$rhs> for &$ty {
            type Output = $ty;
            #[track_caller]
            fn $method(self, rhs: $rhs) -> $ty {
                self.clone().$method(rhs)
            }
        }
    };
}
macro_rules! arithmetic {
    ($ty:ty,$remove:expr) => {
        op!($ty, f64, Add, add, AddAssign, add_assign, <$ty>::push);
        op!($ty, f64, Sub, sub, SubAssign, sub_assign, $remove);
        op!($ty, &$ty, Add, add, AddAssign, add_assign, <$ty>::merge);
        op!($ty, &$ty, Sub, sub, SubAssign, sub_assign, <$ty>::subtract);
        op!(
            $ty,
            $ty,
            Add,
            add,
            AddAssign,
            add_assign,
            |a: &mut $ty, b: $ty| a.merge(&b)
        );
        op!(
            $ty,
            $ty,
            Sub,
            sub,
            SubAssign,
            sub_assign,
            |a: &mut $ty, b: $ty| a.subtract(&b)
        );
    };
}
arithmetic!(Moments, Moments::remove);
arithmetic!(ExactSum, |a: &mut ExactSum, b: f64| a.push(-b));
arithmetic!(Expansion, |a: &mut Expansion, b: f64| a.push(-b));

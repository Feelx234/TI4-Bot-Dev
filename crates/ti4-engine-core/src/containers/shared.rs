//! `Shared<T>`: a table the clones of a state share until one of them writes to it (docs/MCTS_CORE_SPEED.md).
//!
//! The state is cloned several times per engine call (the rollback snapshots of the drivers, the position a nested question is
//! remembered in, the play facts' position) and most clones are dropped without a write. A table of `Cow` cells (the board's chunk
//! tables, the seat table, the suffix of a text table) cost one reference count per cell on every clone and again on every drop; behind
//! a `Shared` it costs one, and the first write after a clone copies the table (the counts a clone paid before) and then the cell.
//!
//! `Debug`, `==` and the read access are those of the value, so nothing that prints or compares a state can tell the difference.
//!
//! The browser build keeps the value inline (a clone copies it, as it did): its size budget has no room for the copy-on-write code,
//! and the browser runs no search (the same split as `Interner::intern_hinted`, docs/MCTS_SPEED_A.md).

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
pub struct Shared<T: Clone>(Arc<T>);

#[cfg(target_arch = "wasm32")]
pub struct Shared<T: Clone>(T);

#[cfg(not(target_arch = "wasm32"))]
impl<T: Clone> Shared<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(Arc::new(value))
    }

    /// The value for writing: copied first when a clone shares it.
    #[inline]
    pub fn edit(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }

    /// The value, taken out (copied when a clone shares it).
    #[must_use]
    pub fn into_inner(self) -> T {
        Arc::unwrap_or_clone(self.0)
    }

    /// Whether the two are one allocation (a clone nobody wrote to). Always `false` in the browser build.
    #[must_use]
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        Arc::ptr_eq(&a.0, &b.0)
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: Clone> Shared<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(value)
    }

    #[inline]
    pub fn edit(&mut self) -> &mut T {
        &mut self.0
    }

    #[must_use]
    pub fn into_inner(self) -> T {
        self.0
    }

    #[must_use]
    pub fn ptr_eq(_: &Self, _: &Self) -> bool {
        false
    }
}

impl<T: Clone> Clone for Shared<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Clone> std::ops::Deref for Shared<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone + Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Clone + std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: Clone + PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Self::ptr_eq(self, other) || **self == **other
    }
}

impl<T: Clone + Eq> Eq for Shared<T> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_shares_the_value_until_one_side_writes() {
        let mut a = Shared::new(vec![1, 2, 3]);
        let b = a.clone();
        assert!(Shared::ptr_eq(&a, &b));
        assert_eq!(a, b);
        a.edit().push(4);
        assert!(!Shared::ptr_eq(&a, &b));
        assert_eq!((a.len(), b.len()), (4, 3));
        assert_ne!(a, b);
        // A write to a value nobody shares copies nothing; equal values of two allocations are equal.
        let c = Shared::new(vec![1, 2, 3]);
        assert_eq!(b, c);
        assert_eq!(format!("{a:?}"), "[1, 2, 3, 4]");
        assert_eq!(a.into_inner(), vec![1, 2, 3, 4]);
        assert_eq!(*Shared::<Vec<u8>>::default(), Vec::<u8>::new());
    }
}

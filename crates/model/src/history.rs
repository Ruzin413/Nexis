//! Operation log: every edit, human or AI, is an operation.

/// A document that changes only through operations.
pub trait Document {
    type Op: Clone + std::fmt::Debug;
    type Error: std::error::Error;
    /// Apply `op` and return the operation that undoes it. On error the
    /// document is unchanged.
    fn apply(&mut self, op: &Self::Op) -> Result<Self::Op, Self::Error>;
}

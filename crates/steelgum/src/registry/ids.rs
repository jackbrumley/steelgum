//! The typed UUIDs of registry items.
//!
//! Each registry has its own ID type, so an operation ID cannot be passed
//! where a command ID belongs. Every ID is a version 7 UUID written as a
//! constant and checked when the build evaluates it.

use std::fmt;

use crate::identity::Uuid;

/// The identity of an [`Operation`](super::Operation).
///
/// ```compile_fail
/// const BROKEN: steelgum::registry::OperationId =
///     steelgum::registry::OperationId::new("00000000-0000-0000-0000-000000000000");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OperationId(Uuid);

/// The identity of an editor command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(Uuid);

impl OperationId {
    /// Wrap a minted UUID (`cargo dev mint-uuid`). In a `const` or
    /// `static` item a malformed, nil or non-version-7 UUID fails the
    /// build.
    pub const fn new(text: &'static str) -> Self {
        Self(Uuid::parse_const(text))
    }

    pub const fn uuid(self) -> Uuid {
        self.0
    }
}

impl CommandId {
    /// Wrap a minted UUID (`cargo dev mint-uuid`). In a `const` or
    /// `static` item a malformed, nil or non-version-7 UUID fails the
    /// build.
    pub const fn new(text: &'static str) -> Self {
        Self(Uuid::parse_const(text))
    }

    pub const fn uuid(self) -> Uuid {
        self.0
    }
}

impl fmt::Display for OperationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

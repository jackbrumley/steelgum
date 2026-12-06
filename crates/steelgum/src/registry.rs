//! The registry types: the shapes every operation, editor command and
//! retired ID is declared with, beside the code that owns it.
//!
//! An operation is one thing Steelgum does that a person or an agent can
//! ask for, such as reading a scene or renaming an ID. Each one is a
//! `static` [`Operation`] in its owning module, and surfaces (MCP tools,
//! editor commands and command lines) name the operations they run. The
//! tables and documentation that list them are generated from these
//! definitions. See `docs/registries.md` for the plan and the steps that
//! fill the registries.
//!
//! Every ID is checked when the build evaluates its constant: a UUID by
//! [`crate::identity::Uuid::parse_const`], a kind ID by
//! [`crate::kinds::KindId::new`], a date by [`Date::new`] and a docs anchor
//! by [`DocsAnchor::new`]. Rust names a registry UUID only through a typed
//! constant, such as an [`OperationId`] or a [`CommandId`].

use crate::kinds::KindId;

mod date;
mod docs_anchor;
mod ids;

pub use date::Date;
pub use docs_anchor::DocsAnchor;
pub use ids::{CommandId, OperationId};

/// One thing Steelgum does that a person or an agent can ask for.
#[derive(Debug)]
pub struct Operation {
    pub id: OperationId,
    /// Readable name, `area.verb`, such as `scene.edit`. It may change with
    /// a recorded rename in [`Operation::renamed_from`]; the ID may not.
    pub name: &'static str,
    /// One or two sentences for agents and the generated tables.
    pub description: &'static str,
    /// The code that owns it, from [`here!`](crate::here).
    pub owner: Owner,
    pub reads: &'static [Data],
    pub writes: &'static [Data],
    pub access: Access,
    pub needs: &'static [Need],
    pub idempotent: bool,
    /// Whether the operation can check a request and report the change
    /// without writing.
    pub dry_run: bool,
    /// Which kinds of surface must reach it.
    pub reach: Reach,
    pub docs: DocsAnchor,
    /// Earlier readable names, for the stable-ID check.
    pub renamed_from: &'static [&'static str],
}

/// The package and module of a definition.
///
/// [`here!`](crate::here) fills it in at the definition, so it cannot drift
/// when code moves. It holds the module path rather than `file!()`,
/// because `file!()` is relative to whichever workspace compiled the crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    /// The Cargo package, from `CARGO_PKG_NAME`.
    pub package: &'static str,
    /// The module, from `module_path!()`.
    pub module: &'static str,
}

/// The [`registry::Owner`](crate::registry::Owner) of the definition this
/// macro is written in: the calling crate's package and module.
#[macro_export]
macro_rules! here {
    () => {
        $crate::registry::Owner {
            package: env!("CARGO_PKG_NAME"),
            module: module_path!(),
        }
    };
}

/// What an operation may change. Exactly one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    /// Project files, with the stale check (`file_edit`).
    AuthoredWrite,
    /// Per-user state: history, flags, settings, captures.
    PerUserWrite,
}

/// What an operation needs to run. An operation lists any number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// An open editor window.
    Window,
    /// Builds the game or starts another process.
    BuildOrProcess,
    /// Reaches the network.
    Network,
}

/// Data an operation reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Data {
    Kind(KindId),
    /// Any registered kind the caller names, as `steelgum_documents` does.
    AnyKind,
    /// Files and state that are not Steelgum kinds.
    Foreign(Foreign),
}

/// Files and state an operation touches that are not Steelgum kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreign {
    Gltf,
    Wav,
    Image,
    GameSource,
    GitStatus,
    WindowState,
    ReleaseSite,
}

/// Which kinds of surface must reach an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// MCP and a human surface (an editor command or a command line).
    Everywhere,
    /// A person only, with the reason. A decision, not a gap.
    PeopleOnly(&'static str),
}

/// A removed registry item, kept so its ID is never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retired<Id> {
    pub id: Id,
    /// The readable name it had last.
    pub name: &'static str,
    pub on: Date,
    pub reason: &'static str,
}

#[cfg(test)]
mod tests;

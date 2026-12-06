//! The typed ID of an engine document kind.
//!
//! Kinds keep namespaced string IDs, such as `steelgum.scene`, because every
//! file stores them in its `"kind"` field. Rust names an engine kind only
//! through a [`KindId`] constant, which checks the ID when the build
//! evaluates it.

use std::fmt;

use super::ENGINE_NAMESPACE;

/// The ID of a kind the engine defines from a Rust type: `steelgum.NAME`,
/// where NAME is a record label (lowercase letters, digits, `-` and `_`).
///
/// A game's own kinds are declared in `steelgum.json` in the game's
/// namespace and have no Rust type, so they are plain strings.
///
/// ```compile_fail
/// const BROKEN: steelgum::kinds::KindId = steelgum::kinds::KindId::new("game.scene");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KindId(&'static str);

impl KindId {
    /// Check `id` and wrap it. In a `const` item a malformed ID fails the
    /// build.
    pub const fn new(id: &'static str) -> Self {
        if !is_engine_kind_id(id) {
            panic!(
                "an engine kind ID must be `steelgum.NAME`, where NAME uses lowercase letters, digits, `-` and `_`"
            );
        }
        Self(id)
    }

    /// The ID as files store it.
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for KindId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// Whether `id` is the engine namespace, a `.` and a valid label.
const fn is_engine_kind_id(id: &str) -> bool {
    let namespace = ENGINE_NAMESPACE.as_bytes();
    let bytes = id.as_bytes();
    if bytes.len() <= namespace.len() + 1 {
        return false;
    }
    let mut at = 0;
    while at < namespace.len() {
        if bytes[at] != namespace[at] {
            return false;
        }
        at += 1;
    }
    if bytes[namespace.len()] != b'.' {
        return false;
    }
    let (_, name) = id.split_at(namespace.len() + 1);
    crate::identity::valid_label(name)
}

//! Upgrades of older rig maps.

use serde_json::Value;

use crate::kinds::MigrationContext;

/// Version 2 adds the hand, forearm and finger drivers. A version 1 map
/// drives none of them, so it upgrades unchanged: its hands stay rigid
/// with their forearms and its fingers keep their rest pose.
pub(super) fn hand_drivers(
    _document: &mut Value,
    _context: &MigrationContext<'_>,
) -> Result<(), String> {
    Ok(())
}

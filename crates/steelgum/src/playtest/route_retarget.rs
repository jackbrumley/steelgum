//! Retarget a playtest route from one scene onto a copy of it, such as a
//! scene made with `SceneSeed::Duplicate`.
//!
//! A copy has its own scene UUID and a new UUID for every object and group,
//! but keeps their labels. [`retarget`] rewrites every reference field the
//! route stores ([`RouteInfo::references`]): the source scene's UUID becomes
//! the copy's, and each object or group of the source scene becomes the
//! copy's record with the same label. References to other scenes and their
//! objects stay as they are. The route's game-owned fields are kept.

use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::{PlaytestError, RouteInfo, RouteTarget};
use crate::Scene;
use crate::identity::Uuid;

/// One reference [`retarget`] rewrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RetargetedReference {
    /// Where the route stores it.
    pub pointer: String,
    pub before: Uuid,
    pub after: Uuid,
}

/// Point the route `value`, read from the route file `route`, at `to`
/// wherever it names `from` or one of `from`'s objects or groups. Returns
/// the references rewritten, in the route's reference order.
///
/// An object or group of `from` whose label `to` does not define is an
/// error naming it, and `value` is left unchanged. A route without a
/// `scene` starts in the scene its file name gives, which this does not
/// change; give the route a `scene` to start it in the copy.
pub fn retarget(
    route: &Path,
    value: &mut Value,
    from: &Scene,
    to: &Scene,
) -> Result<Vec<RetargetedReference>, PlaytestError> {
    let info = RouteInfo::read(route, value.clone())?;
    let mut changes = Vec::new();
    for reference in info.references() {
        let after = match reference.target {
            RouteTarget::Scene if reference.uuid == from.uuid() => to.uuid(),
            RouteTarget::Scene => continue,
            RouteTarget::Object { .. } => {
                let Some(label) = from.label_of(reference.uuid) else {
                    continue;
                };
                to.uuid_of(label).ok_or_else(|| PlaytestError::Unmatched {
                    route: route.to_owned(),
                    pointer: reference.pointer.clone(),
                    label: label.to_owned(),
                    scene: to.uuid(),
                })?
            }
        };
        changes.push(RetargetedReference {
            pointer: reference.pointer,
            before: reference.uuid,
            after,
        });
    }
    for change in &changes {
        let field = value.pointer_mut(&change.pointer).ok_or_else(|| {
            PlaytestError::Invalid(format!(
                "{}: {} vanished while it was retargeted",
                route.display(),
                change.pointer
            ))
        })?;
        *field = serde_json::to_value(change.after)
            .map_err(PlaytestError::json("Could not store a retargeted UUID"))?;
    }
    Ok(changes)
}

#[cfg(test)]
#[path = "route_retarget_tests.rs"]
mod tests;

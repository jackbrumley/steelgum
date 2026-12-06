//! Destructible structures: groups whose objects are glued pieces.
//!
//! A group with a `structure` block turns its objects, nested groups
//! included, into pieces that a physics backend simulates. Pieces whose faces
//! touch are glued together. A piece that touches an object outside every
//! structure that blocks movement, such as the floor, is glued to it as an
//! anchor. Glue is inferred from the authored boxes, so moving a piece in
//! the editor keeps the bonds consistent with what the author sees.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::identity::Uuid;
use crate::{Scene, SceneError, SceneGroup, SceneObject};

/// Boxes closer than this, in metres, count as touching.
pub const TOUCH_GAP: f32 = 0.005;

/// The authored `structure` block of a group.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Structure {
    /// Density of every piece in kg/m³, unless `densities` overrides it.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub density: f32,
    /// The force in newtons that breaks a bond, unless `bonds` overrides it.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub glue: f32,
    /// Per-piece densities in kg/m³, keyed by the piece's object UUID.
    #[schemars(extend("propertyNames" = {"type": "string", "format": "uuid", "minLength": 36, "maxLength": 36, "x-steelgum-ref": "object"}))]
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "crate::json_text::stored_f32::map"
    )]
    pub densities: BTreeMap<Uuid, f32>,
    /// Per-bond glue strengths for pairs that touch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bonds: Vec<BondStrength>,
}

/// A glue strength for one touching pair: two pieces, or a piece and an anchor.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BondStrength {
    /// The object UUIDs of the two ends: two pieces, or a piece and an anchor.
    #[schemars(extend("items" = {"type": "string", "format": "uuid", "minLength": 36, "maxLength": 36, "x-steelgum-ref": "object"}))]
    pub between: [Uuid; 2],
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub glue: f32,
}

/// A structure resolved against the scene: its pieces and inferred bonds.
#[derive(Clone, Debug, PartialEq)]
pub struct StructureLayout<'a> {
    pub group: &'a str,
    pub pieces: Vec<StructurePiece<'a>>,
    pub bonds: Vec<Bond>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructurePiece<'a> {
    pub object: &'a SceneObject,
    /// Density in kg/m³.
    pub density: f32,
}

/// Glue between a piece and another piece or a static anchor.
#[derive(Clone, Debug, PartialEq)]
pub struct Bond {
    pub piece: String,
    pub other: BondEnd,
    /// The force in newtons that breaks this bond.
    pub glue: f32,
    /// The centre of the contact patch, in world space.
    pub point: [f32; 3],
    /// The shorter side of the contact patch, in metres.
    pub span: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BondEnd {
    /// Another piece of the same structure.
    Piece(String),
    /// An object outside every structure that blocks movement, such as the floor.
    Anchor(String),
}

impl BondEnd {
    pub fn id(&self) -> &str {
        match self {
            Self::Piece(id) | Self::Anchor(id) => id,
        }
    }
}

impl Scene {
    /// Every destructible structure, in group order, with pieces in authored
    /// object order and bonds in a stable order.
    pub fn structures(&self) -> Vec<StructureLayout<'_>> {
        self.groups()
            .iter()
            .filter_map(|group| {
                let structure = group.structure.as_ref()?;
                Some(layout(self, group, structure).expect("structures are validated at load"))
            })
            .collect()
    }
}

/// Check every structure in a freshly loaded scene.
pub(crate) fn validate(scene: &Scene) -> Result<(), SceneError> {
    for group in scene.groups() {
        if let Some(structure) = &group.structure {
            layout(scene, group, structure).map_err(|reason| SceneError::InvalidStructure {
                group: group.id.clone(),
                reason,
            })?;
        }
    }
    Ok(())
}

fn layout<'a>(
    scene: &'a Scene,
    group: &'a SceneGroup,
    structure: &Structure,
) -> Result<StructureLayout<'a>, String> {
    if !positive(structure.density) {
        return Err("density must be a finite number of kg/m³ above zero".into());
    }
    if !positive(structure.glue) {
        return Err("glue must be a finite force in newtons above zero".into());
    }
    if let Some(nested) = nested_structure(scene, group) {
        return Err(format!(
            "it contains structure group {nested:?}; structures cannot nest"
        ));
    }
    let objects = in_order(scene, group);
    let ids: HashSet<&str> = objects.iter().map(|object| object.id.as_str()).collect();
    for (uuid, density) in &structure.densities {
        let id = scene
            .label_of(*uuid)
            .ok_or_else(|| format!("densities names {uuid}, which is no object in the scene"))?;
        if !ids.contains(id) {
            return Err(format!(
                "densities names {id:?}, which is not one of its pieces"
            ));
        }
        if !positive(*density) {
            return Err(format!("piece {id:?} needs a finite density above zero"));
        }
    }
    let mut pieces = Vec::with_capacity(objects.len());
    for object in &objects {
        if !object.blocks.contains(crate::CollisionLayer::Movement) {
            return Err(format!(
                "piece {:?} must block movement to be simulated",
                object.id
            ));
        }
        // Glue is found between axis-aligned box faces, so a turned piece would
        // bond in the wrong places.
        if object.is_rotated() {
            return Err(format!(
                "piece {:?} is rotated; structure pieces must be unrotated",
                object.id
            ));
        }
        let density = structure
            .densities
            .get(&object.uuid)
            .copied()
            .unwrap_or(structure.density);
        pieces.push(StructurePiece { object, density });
    }
    let bonds = bonds(scene, &objects, &ids, structure)?;
    Ok(StructureLayout {
        group: &group.id,
        pieces,
        bonds,
    })
}

/// The group's objects in authored scene order, so bodies and bonds are
/// created in the same order on every load.
fn in_order<'a>(scene: &'a Scene, group: &SceneGroup) -> Vec<&'a SceneObject> {
    let members: HashSet<&str> = scene
        .group_objects(&group.id)
        .into_iter()
        .map(|object| object.id.as_str())
        .collect();
    scene
        .objects()
        .iter()
        .filter(|object| members.contains(object.id.as_str()))
        .collect()
}

fn nested_structure<'a>(scene: &'a Scene, group: &SceneGroup) -> Option<&'a str> {
    scene
        .groups()
        .iter()
        .find(|other| {
            other.id != group.id
                && other.structure.is_some()
                && scene.is_within(&other.id, &group.id)
        })
        .map(|other| other.id.as_str())
}

fn bonds(
    scene: &Scene,
    objects: &[&SceneObject],
    ids: &HashSet<&str>,
    structure: &Structure,
) -> Result<Vec<Bond>, String> {
    let in_structure = structure_members(scene);
    let anchors: Vec<&SceneObject> = scene
        .objects()
        .iter()
        // Contact is measured between unrotated boxes, so a rotated object
        // does not anchor a structure.
        .filter(|object| {
            object.blocks.contains(crate::CollisionLayer::Movement)
                && !object.is_rotated()
                && !in_structure.contains(object.id.as_str())
        })
        .collect();
    let mut bonds = Vec::new();
    for (index, piece) in objects.iter().enumerate() {
        for other in &objects[index + 1..] {
            if let Some((point, span)) = contact(piece, other) {
                bonds.push(Bond {
                    piece: piece.id.clone(),
                    other: BondEnd::Piece(other.id.clone()),
                    glue: structure.glue,
                    point,
                    span,
                });
            }
        }
        for anchor in &anchors {
            if let Some((point, span)) = contact(piece, anchor) {
                bonds.push(Bond {
                    piece: piece.id.clone(),
                    other: BondEnd::Anchor(anchor.id.clone()),
                    glue: structure.glue,
                    point,
                    span,
                });
            }
        }
    }
    let mut overridden = HashSet::new();
    for strength in &structure.bonds {
        let label = |end: Uuid| {
            scene
                .label_of(end)
                .ok_or_else(|| format!("a bond names {end}, which is no object in the scene"))
        };
        let [first, second] = [label(strength.between[0])?, label(strength.between[1])?];
        let pair = format!("{first:?} and {second:?}");
        if !positive(strength.glue) {
            return Err(format!(
                "the bond between {pair} needs a finite glue above zero"
            ));
        }
        if !ids.contains(first) && !ids.contains(second) {
            return Err(format!(
                "the bond between {pair} must name at least one of its pieces"
            ));
        }
        let key = if first <= second {
            (first, second)
        } else {
            (second, first)
        };
        if !overridden.insert(key) {
            return Err(format!("the bond between {pair} is listed twice"));
        }
        let bond = bonds
            .iter_mut()
            .find(|bond| {
                let other = bond.other.id();
                (bond.piece == first && other == second) || (bond.piece == second && other == first)
            })
            .ok_or_else(|| {
                format!(
                    "the bond between {pair} has no glue to set: they must be a piece and another piece or an object outside every structure that blocks movement, with faces touching"
                )
            })?;
        bond.glue = strength.glue;
    }
    Ok(bonds)
}

/// The structure with piece UUIDs remapped, for a duplicated group. Glue
/// set on an anchor is left out, because the copy sits beside the original
/// and may no longer touch that anchor. `None` when a piece with its own
/// density has no new UUID.
pub(crate) fn rename_pieces(
    structure: &Structure,
    rename: impl Fn(Uuid) -> Option<Uuid>,
) -> Option<Structure> {
    let densities = structure
        .densities
        .iter()
        .map(|(uuid, density)| Some((rename(*uuid)?, *density)))
        .collect::<Option<_>>()?;
    // A bond to an object outside the group is glue on an anchor.
    let bonds = structure
        .bonds
        .iter()
        .filter_map(|bond| {
            let [a, b] = bond.between;
            Some(BondStrength {
                between: [rename(a)?, rename(b)?],
                glue: bond.glue,
            })
        })
        .collect();
    Some(Structure {
        densities,
        bonds,
        ..structure.clone()
    })
}

/// Drop the glue settings that name a deleted object.
pub(crate) fn forget_object(groups: &mut [SceneGroup], uuid: Uuid) {
    for structure in groups
        .iter_mut()
        .filter_map(|group| group.structure.as_mut())
    {
        structure.densities.remove(&uuid);
        structure.bonds.retain(|bond| !bond.between.contains(&uuid));
    }
}

fn structure_members(scene: &Scene) -> HashSet<&str> {
    scene
        .groups()
        .iter()
        .filter(|group| group.structure.is_some())
        .flat_map(|group| scene.group_objects(&group.id))
        .map(|object| object.id.as_str())
        .collect()
}

/// Where two boxes touch face to face: the contact patch centre and its
/// shorter side. Edges and corners that only meet along a line do not glue.
pub fn contact(a: &SceneObject, b: &SceneObject) -> Option<([f32; 3], f32)> {
    let mut low = [0.; 3];
    let mut high = [0.; 3];
    let mut overlap = [0.; 3];
    for axis in 0..3 {
        low[axis] = (a.center[axis] - a.size[axis] / 2.).max(b.center[axis] - b.size[axis] / 2.);
        high[axis] = (a.center[axis] + a.size[axis] / 2.).min(b.center[axis] + b.size[axis] / 2.);
        overlap[axis] = high[axis] - low[axis];
        if overlap[axis] < -TOUCH_GAP {
            return None;
        }
    }
    let mut sorted = overlap;
    sorted.sort_by(f32::total_cmp);
    // The smallest overlap is the contact normal; the other two span the patch.
    let span = sorted[1];
    (span > TOUCH_GAP).then(|| {
        (
            std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.),
            span,
        )
    })
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.
}

#[cfg(test)]
#[path = "scene_structures_tests.rs"]
mod tests;

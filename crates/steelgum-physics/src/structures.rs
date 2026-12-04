//! Destructible structures: glued pieces that break apart and fall.
//!
//! A supported piece reaches an anchor, such as the floor, through intact
//! glue. It is a fixed body, so a standing structure never sags or jitters.
//! An impulse on a supported piece loads its glue instead of moving it. The
//! piece spreads the impulse evenly over its intact bonds, and each bond
//! carries the shares from both of its sides; an anchor adds nothing. Spread
//! over one step, that load is a force, and a bond breaks when the force
//! exceeds its glue. Glue therefore fails first where the pushes are
//! largest, such as around a blast, and a piece that loses every bond falls
//! out. This ignores the piece's own weight and the torque of an off-centre
//! push.
//!
//! Pieces that lose support become dynamic bodies, take the impulses that
//! broke them free and stay glued to each other by Rapier fixed joints. A
//! joint breaks when the force it carries, plus its torque over its lever,
//! exceeds its glue, such as when a falling chunk hits the floor. A loose
//! piece that strikes a supported piece loads that piece's glue on the next
//! step, so debris can break what it lands on.
//!
//! Every step works through pieces and bonds in authored order, so the same
//! scene and the same calls give the same result.

use std::collections::{HashMap, HashSet};

use rapier3d::prelude::{
    ColliderBuilder, ColliderHandle, FixedJointBuilder, ImpulseJointHandle, RigidBodyBuilder,
    RigidBodyHandle, RigidBodyType, Vector,
};
use steelgum::scene_structures::BondEnd;
use steelgum::{Scene, SceneObject};

use super::{SceneColliders, UnknownObject, support};

/// The fixed length of one [`SceneColliders::step`], in seconds.
pub const STEP_SECONDS: f32 = 1. / 60.;

/// The shortest lever a joint's torque is divided by, in metres, so a
/// sliver of contact does not turn a small twist into a huge force.
const MIN_LEVER: f32 = 0.05;

/// A radial push from an explosion. Each piece within `radius` of `center`
/// receives `impulse` newton-seconds at its nearest point, falling off
/// linearly to zero at the radius, directed away from the centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub center: [f32; 3],
    pub impulse: f32,
    pub radius: f32,
}

/// Where a piece is and how it moves, for a renderer or game rules.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceState<'a> {
    pub id: &'a str,
    pub center: [f32; 3],
    /// The rotation from the authored orientation, as a quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Whether the piece has lost support and moves freely.
    pub loose: bool,
    /// Whether a loose piece has come to rest and stopped simulating.
    pub sleeping: bool,
    /// Metres per second.
    pub linear_velocity: [f32; 3],
    /// Radians per second about each world axis.
    pub angular_velocity: [f32; 3],
}

/// Glue that broke during the last step.
#[derive(Clone, Debug, PartialEq)]
pub struct BrokenBond {
    /// The piece, then the other piece or the anchor it was glued to.
    pub between: [String; 2],
    /// Where the glue was, in world space.
    pub point: [f32; 3],
}

/// An impulse or blast that cannot be applied.
#[derive(Debug, PartialEq, Eq)]
pub enum ImpulseError {
    UnknownObject(String),
    /// A point, direction, strength or radius was not a finite number, or a
    /// strength or radius was not positive.
    Invalid,
}

impl std::fmt::Display for ImpulseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownObject(id) => UnknownObject(id.clone()).fmt(formatter),
            Self::Invalid => formatter
                .write_str("impulses and blasts need finite values and a positive strength"),
        }
    }
}

impl std::error::Error for ImpulseError {}

/// The simulated pieces of every structure in a collider set.
#[derive(Default)]
pub(crate) struct Structures {
    pieces: Vec<Piece>,
    by_id: HashMap<String, usize>,
    by_collider: HashMap<ColliderHandle, usize>,
    bonds: Vec<Glue>,
    /// Game impulses waiting for the next step.
    pushes: Vec<Push>,
    /// Impulses loose pieces put on supported pieces during the last step.
    impacts: Vec<(usize, Vector)>,
    broken: Vec<BrokenBond>,
    released: Vec<String>,
}

struct Piece {
    id: String,
    body: RigidBodyHandle,
    loose: bool,
    /// Indices of the bonds that touch this piece.
    bonds: Vec<usize>,
}

struct Glue {
    piece: usize,
    /// The other piece, or `None` for an anchor.
    other: Option<usize>,
    other_id: String,
    glue: f32,
    lever: f32,
    point: Vector,
    intact: bool,
    /// The Rapier joint that holds two loose pieces together.
    joint: Option<ImpulseJointHandle>,
}

struct Push {
    piece: usize,
    point: Vector,
    impulse: Vector,
}

impl SceneColliders {
    /// Colliders for the objects `statics` chooses, plus every destructible
    /// structure in the scene as simulated pieces. Pieces are never static,
    /// whatever `statics` says. Anchors hold their pieces even when
    /// `statics` leaves them out. Pieces with no support fall from the first
    /// step.
    pub fn with_structures(scene: &Scene, statics: impl Fn(&SceneObject) -> bool) -> Self {
        let layouts = scene.structures();
        let pieces: HashSet<&str> = layouts
            .iter()
            .flat_map(|layout| layout.pieces.iter().map(|piece| piece.object.id.as_str()))
            .collect();
        let mut colliders = Self::from_objects(
            scene
                .objects()
                .iter()
                .filter(|object| statics(object) && !pieces.contains(object.id.as_str())),
        );
        for layout in &layouts {
            for piece in &layout.pieces {
                colliders.insert_piece(piece.object, piece.density);
            }
        }
        for layout in &layouts {
            for bond in &layout.bonds {
                colliders.insert_bond(bond);
            }
        }
        colliders.release_unsupported();
        colliders
    }

    fn insert_piece(&mut self, object: &SceneObject, density: f32) {
        let [x, y, z] = object.size.map(|size| size / 2.);
        let body = RigidBodyBuilder::fixed().translation(Vector::from_array(object.center));
        let (body, collider) = self
            .world
            .insert(body, ColliderBuilder::cuboid(x, y, z).density(density));
        self.index(collider, &object.id);
        let structures = &mut self.structures;
        let index = structures.pieces.len();
        structures.by_id.insert(object.id.clone(), index);
        structures.by_collider.insert(collider, index);
        structures.pieces.push(Piece {
            id: object.id.clone(),
            body,
            loose: false,
            bonds: Vec::new(),
        });
    }

    fn insert_bond(&mut self, bond: &steelgum::scene_structures::Bond) {
        let structures = &mut self.structures;
        let piece = structures.by_id[&bond.piece];
        let other = match &bond.other {
            BondEnd::Piece(id) => Some(structures.by_id[id]),
            BondEnd::Anchor(_) => None,
        };
        let index = structures.bonds.len();
        structures.pieces[piece].bonds.push(index);
        if let Some(other) = other {
            structures.pieces[other].bonds.push(index);
        }
        structures.bonds.push(Glue {
            piece,
            other,
            other_id: bond.other.id().to_owned(),
            glue: bond.glue,
            lever: (bond.span / 2.).max(MIN_LEVER),
            point: Vector::from_array(bond.point),
            intact: true,
            joint: None,
        });
    }

    /// Queue an impulse in newton-seconds at a world point on one object. It
    /// takes effect on the next [`Self::step`]. A static object absorbs it.
    pub fn apply_impulse(
        &mut self,
        id: &str,
        point: [f32; 3],
        impulse: [f32; 3],
    ) -> Result<(), ImpulseError> {
        if !point.iter().chain(&impulse).all(|value| value.is_finite()) {
            return Err(ImpulseError::Invalid);
        }
        match self.structures.by_id.get(id) {
            Some(&piece) => {
                self.structures.pushes.push(Push {
                    piece,
                    point: Vector::from_array(point),
                    impulse: Vector::from_array(impulse),
                });
                Ok(())
            }
            None if self.handles.contains_key(id) => Ok(()),
            None => Err(ImpulseError::UnknownObject(id.to_owned())),
        }
    }

    /// Queue a radial push on every piece in range, nearest point first.
    pub fn blast(&mut self, blast: Blast) -> Result<(), ImpulseError> {
        let Blast {
            center,
            impulse,
            radius,
        } = blast;
        let valid = center.iter().all(|value| value.is_finite())
            && impulse.is_finite()
            && impulse > 0.
            && radius.is_finite()
            && radius > 0.;
        if !valid {
            return Err(ImpulseError::Invalid);
        }
        let center = Vector::from_array(center);
        for (index, piece) in self.structures.pieces.iter().enumerate() {
            let body = &self.world.bodies[piece.body];
            let collider = &self.world.colliders[body.colliders()[0]];
            let nearest = collider
                .shape()
                .project_point(collider.position(), center, true)
                .point;
            let distance = (nearest - center).length();
            if distance >= radius {
                continue;
            }
            let away = (body.translation() - center).normalize_or(Vector::Y);
            self.structures.pushes.push(Push {
                piece: index,
                point: nearest,
                impulse: away * impulse * (1. - distance / radius),
            });
        }
        Ok(())
    }

    /// Advance the simulation by [`STEP_SECONDS`]: break overloaded glue,
    /// release pieces that lost support, then move every loose piece.
    pub fn step(&mut self) {
        self.structures.broken.clear();
        self.structures.released.clear();
        let pushes = std::mem::take(&mut self.structures.pushes);
        self.break_supported_glue(&pushes);
        self.release_unsupported();
        for push in pushes {
            let piece = &self.structures.pieces[push.piece];
            if piece.loose {
                self.world.bodies[piece.body].apply_impulse_at_point(
                    push.impulse,
                    push.point,
                    true,
                );
            }
        }
        self.world.step();
        self.break_overloaded_joints();
        self.record_impacts();
    }

    fn break_supported_glue(&mut self, pushes: &[Push]) {
        let structures = &mut self.structures;
        let mut totals = vec![Vector::ZERO; structures.pieces.len()];
        for push in pushes {
            totals[push.piece] += push.impulse;
        }
        for &(piece, impulse) in &structures.impacts {
            totals[piece] += impulse;
        }
        structures.impacts.clear();
        // Every bond is judged against the same shares, so the order of the
        // bonds cannot change which ones break.
        let shares: Vec<f32> = structures
            .pieces
            .iter()
            .zip(totals)
            .map(|(piece, total)| {
                let intact = piece
                    .bonds
                    .iter()
                    .filter(|&&bond| structures.bonds[bond].intact)
                    .count();
                if piece.loose || intact == 0 {
                    0.
                } else {
                    total.length() / intact as f32
                }
            })
            .collect();
        for index in 0..structures.bonds.len() {
            let bond = &structures.bonds[index];
            if !bond.intact || bond.joint.is_some() {
                continue;
            }
            let other = bond.other.map_or(0., |other| shares[other]);
            let force = (shares[bond.piece] + other) / STEP_SECONDS;
            if force > bond.glue {
                structures.break_bond(index);
            }
        }
    }

    /// Make every piece that lost support dynamic, and glue loose
    /// neighbours together with joints.
    fn release_unsupported(&mut self) {
        let structures = &mut self.structures;
        let links = structures
            .bonds
            .iter()
            .filter(|bond| bond.intact)
            .map(|bond| (bond.piece, bond.other));
        let supported = support::supported(structures.pieces.len(), links);
        for (piece, supported) in structures.pieces.iter_mut().zip(supported) {
            if !supported && !piece.loose {
                piece.loose = true;
                self.world.bodies[piece.body].set_body_type(RigidBodyType::Dynamic, true);
                structures.released.push(piece.id.clone());
            }
        }
        for bond in &mut structures.bonds {
            let Some(other) = bond.other else { continue };
            if !bond.intact || bond.joint.is_some() || !structures.pieces[bond.piece].loose {
                continue;
            }
            let [first, second] = [bond.piece, other].map(|piece| structures.pieces[piece].body);
            let anchor = |body: RigidBodyHandle| {
                self.world.bodies[body]
                    .position()
                    .inverse_transform_point(bond.point)
            };
            let joint = FixedJointBuilder::new()
                .local_anchor1(anchor(first))
                .local_anchor2(anchor(second))
                .contacts_enabled(false);
            bond.joint = Some(self.world.insert_impulse_joint(first, second, joint));
        }
    }

    fn break_overloaded_joints(&mut self) {
        // Rapier reports the impulse of the last solver substep.
        let substep = STEP_SECONDS / self.world.integration_parameters.num_solver_iterations as f32;
        for index in 0..self.structures.bonds.len() {
            let bond = &self.structures.bonds[index];
            let Some(handle) = bond.joint.filter(|_| bond.intact) else {
                continue;
            };
            // Only this loop removes a bond's joint, and it breaks the bond
            // as it does, so an intact bond's joint is live. A joint Rapier no
            // longer holds has let go all the same: record the bond as broken.
            let Some(joint) = self.world.impulse_joints.get(handle) else {
                self.structures.break_bond(index);
                continue;
            };
            let impulses = joint.impulses;
            let linear = Vector::from_slice(&impulses[..3]).length();
            let angular = Vector::from_slice(&impulses[3..]).length();
            let load = (linear + angular / bond.lever) / substep;
            if load > bond.glue {
                self.world.remove_impulse_joint(handle);
                self.structures.break_bond(index);
            }
        }
    }

    /// Turn contacts between moving loose pieces and supported pieces into
    /// loads for the next step.
    fn record_impacts(&mut self) {
        let structures = &mut self.structures;
        let piece_of = |handle| structures.by_collider.get(&handle).copied();
        let mut impacts = Vec::new();
        for pair in self.world.contact_pairs() {
            let (Some(first), Some(second)) = (piece_of(pair.collider1), piece_of(pair.collider2))
            else {
                continue;
            };
            // The contact pushes the second collider along its normal and
            // the first the opposite way.
            let impulse = pair.total_impulse();
            for (supported, moving, impulse) in
                [(first, second, -impulse), (second, first, impulse)]
            {
                let moving_body = &self.world.bodies[structures.pieces[moving].body];
                if !structures.pieces[supported].loose
                    && structures.pieces[moving].loose
                    && !moving_body.is_sleeping()
                {
                    impacts.push((supported, moving, impulse));
                }
            }
        }
        impacts.sort_by_key(|&(supported, moving, _)| (supported, moving));
        structures.impacts = impacts
            .into_iter()
            .map(|(supported, _, impulse)| (supported, impulse))
            .collect();
    }

    /// The state of one piece, or `None` if `id` is not a piece.
    pub fn piece(&self, id: &str) -> Option<PieceState<'_>> {
        let &index = self.structures.by_id.get(id)?;
        Some(self.piece_state(index))
    }

    /// Every piece in authored order.
    pub fn pieces(&self) -> impl Iterator<Item = PieceState<'_>> {
        (0..self.structures.pieces.len()).map(|index| self.piece_state(index))
    }

    fn piece_state(&self, index: usize) -> PieceState<'_> {
        let piece = &self.structures.pieces[index];
        let body = &self.world.bodies[piece.body];
        PieceState {
            id: &piece.id,
            center: body.translation().to_array(),
            rotation: body.rotation().to_array(),
            loose: piece.loose,
            sleeping: body.is_sleeping(),
            linear_velocity: body.linvel().to_array(),
            angular_velocity: body.angvel().to_array(),
        }
    }

    /// Whether a collider is a structure piece that has broken loose.
    pub(crate) fn is_loose_piece(&self, handle: ColliderHandle) -> bool {
        self.structures
            .by_collider
            .get(&handle)
            .is_some_and(|&index| self.structures.pieces[index].loose)
    }

    /// Whether an object is a structure piece that has broken loose.
    pub(crate) fn is_loose_id(&self, id: &str) -> bool {
        self.structures
            .by_id
            .get(id)
            .is_some_and(|&index| self.structures.pieces[index].loose)
    }

    /// The mass of a piece in kilograms, from its size and density.
    pub fn piece_mass(&self, id: &str) -> Option<f32> {
        let &index = self.structures.by_id.get(id)?;
        Some(self.world.bodies[self.structures.pieces[index].body].mass())
    }

    /// The glue that broke during the last step, in bond order.
    pub fn broken_bonds(&self) -> &[BrokenBond] {
        &self.structures.broken
    }

    /// The pieces that lost support during the last step, in authored order.
    pub fn released(&self) -> &[String] {
        &self.structures.released
    }
}

impl Structures {
    fn break_bond(&mut self, index: usize) {
        let bond = &mut self.bonds[index];
        bond.intact = false;
        bond.joint = None;
        self.broken.push(BrokenBond {
            between: [self.pieces[bond.piece].id.clone(), bond.other_id.clone()],
            point: bond.point.to_array(),
        });
    }
}

#[cfg(test)]
#[path = "structures_tests.rs"]
mod tests;

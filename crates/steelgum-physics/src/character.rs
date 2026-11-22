//! Capsule character movement over scene colliders.
//!
//! The character's position is the bottom of its capsule (its feet), in world
//! space. Each call moves it by the translation the game wants this tick,
//! sliding along walls, climbing steps and short slopes, and snapping down
//! onto the ground below. The game owns speed, gravity, jumping and stance;
//! this module only resolves collisions, so the same rules run headless.

use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::prelude::{Capsule, Pose, Vector};

use super::SceneColliders;

/// Clearance ignored by [`SceneColliders::character_fits`], in metres.
const FIT_SKIN: f32 = 0.01;

/// A standing, crouching or prone body as an upright capsule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterShape {
    /// Total height from feet to the top of the head, in metres.
    pub height: f32,
    /// Capsule radius, in metres. Must be less than half the height.
    pub radius: f32,
}

/// Limits on what the character can climb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterLimits {
    /// The tallest step the character walks up without jumping, in metres.
    pub max_step: f32,
    /// The steepest slope the character walks up, in degrees.
    pub max_slope_degrees: f32,
    /// How far the character drops to stay on the ground when walking off a
    /// small ledge or down a slope, in metres.
    pub snap_to_ground: f32,
}

impl Default for CharacterLimits {
    fn default() -> Self {
        Self {
            max_step: 0.35,
            max_slope_degrees: 45.,
            snap_to_ground: 0.2,
        }
    }
}

/// Where the character ended up after one move.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterMove {
    /// The new feet position.
    pub feet: [f32; 3],
    /// Whether the character stands on ground after the move.
    pub grounded: bool,
    /// Stable IDs of the objects the character touched while moving, in
    /// contact order without repeats.
    pub touched: Vec<String>,
}

impl SceneColliders {
    /// Move a character by `desired` metres this tick, resolving collisions.
    ///
    /// Include gravity in `desired` when the character is airborne. `dt` is the
    /// tick length in seconds, used for slope sliding.
    pub fn move_character(
        &self,
        shape: CharacterShape,
        limits: CharacterLimits,
        feet: [f32; 3],
        desired: [f32; 3],
        dt: f32,
    ) -> CharacterMove {
        let controller = KinematicCharacterController {
            autostep: Some(CharacterAutostep {
                max_height: CharacterLength::Absolute(limits.max_step),
                min_width: CharacterLength::Absolute(shape.radius),
                include_dynamic_bodies: false,
            }),
            max_slope_climb_angle: limits.max_slope_degrees.to_radians(),
            min_slope_slide_angle: limits.max_slope_degrees.to_radians(),
            snap_to_ground: Some(CharacterLength::Absolute(limits.snap_to_ground)),
            ..KinematicCharacterController::default()
        };
        let (capsule, pose) = capsule(shape, feet);
        let mut touched = Vec::new();
        let movement = controller.move_shape(
            dt,
            &self.world.query_pipeline(),
            &capsule,
            &pose,
            Vector::from_array(desired),
            |collision| {
                let id = &self.ids[&collision.handle];
                if !touched.contains(id) {
                    touched.push(id.clone());
                }
            },
        );
        let moved = Vector::from_array(feet) + movement.translation;
        CharacterMove {
            feet: moved.to_array(),
            grounded: movement.grounded,
            touched,
        }
    }

    /// Whether the character fits at `feet` without overlapping any collider.
    ///
    /// Use it for spawn clearance and before standing up from a crouch. A
    /// 1 cm skin means resting on the floor or touching a wall still fits.
    pub fn character_fits(&self, shape: CharacterShape, feet: [f32; 3]) -> bool {
        let inner = CharacterShape {
            height: shape.height - 2. * FIT_SKIN,
            radius: shape.radius - FIT_SKIN,
        };
        let (capsule, pose) = capsule(inner, [feet[0], feet[1] + FIT_SKIN, feet[2]]);
        self.world
            .query_pipeline()
            .intersect_shape(pose, &capsule)
            .next()
            .is_none()
    }
}

fn capsule(shape: CharacterShape, feet: [f32; 3]) -> (Capsule, Pose) {
    let half_height = (shape.height / 2. - shape.radius).max(0.);
    let [x, y, z] = feet;
    let centre = Vector::new(x, y + shape.height / 2., z);
    (
        Capsule::new_y(half_height, shape.radius),
        Pose::from_translation(centre),
    )
}

#[cfg(test)]
mod tests {
    use steelgum::Scene;

    use super::*;

    const STANDING: CharacterShape = CharacterShape {
        height: 1.78,
        radius: 0.28,
    };
    const TICK: f32 = 1. / 60.;

    const SCENE: &str = r#"{"version":1,"objects":[
      {"id":"floor","center":[0,-0.5,0],"size":[40,1,40],"color":[1,1,1],"solid":true},
      {"id":"wall","center":[0,1.5,-5],"size":[10,3,1],"color":[1,1,1],"solid":true},
      {"id":"step","center":[5,0.15,0],"size":[2,0.3,4],"color":[1,1,1],"solid":true},
      {"id":"ledge","center":[-5,0.6,0],"size":[2,1.2,4],"color":[1,1,1],"solid":true},
      {"id":"low-cover","center":[0,1.6,5],"size":[4,0.8,2],"color":[1,1,1],"solid":true}
    ]}"#;

    fn colliders() -> SceneColliders {
        SceneColliders::solids(&Scene::from_json(SCENE).unwrap())
    }

    /// Walk for a number of ticks at a fixed horizontal velocity with gravity.
    fn walk(
        colliders: &SceneColliders,
        mut feet: [f32; 3],
        velocity: [f32; 2],
        ticks: usize,
    ) -> CharacterMove {
        let mut last = None;
        for _ in 0..ticks {
            let step = [
                velocity[0] * TICK,
                -9.81 * TICK * TICK * 4.,
                velocity[1] * TICK,
            ];
            let moved =
                colliders.move_character(STANDING, CharacterLimits::default(), feet, step, TICK);
            feet = moved.feet;
            last = Some(moved);
        }
        last.unwrap()
    }

    #[test]
    fn walking_into_a_wall_stops_at_its_face() {
        let moved = walk(&colliders(), [0., 0., 0.], [0., -4.], 120);
        // The wall's near face is at z = -4.5; the capsule radius keeps the feet clear.
        assert!(
            moved.feet[2] > -4.5 + STANDING.radius - 0.05,
            "{:?}",
            moved.feet
        );
        assert!(
            moved.feet[2] < -4.5 + STANDING.radius + 0.05,
            "{:?}",
            moved.feet
        );
        assert!(moved.grounded);
        assert!(moved.touched.contains(&"wall".to_owned()));
    }

    #[test]
    fn a_low_step_is_climbed_and_a_tall_ledge_blocks() {
        let colliders = colliders();
        let onto_step = walk(&colliders, [2., 0., 0.], [4., 0.], 60);
        assert!(
            onto_step.feet[1] > 0.25,
            "climbed onto the step: {:?}",
            onto_step.feet
        );

        let at_ledge = walk(&colliders, [-2., 0., 0.], [-4., 0.], 60);
        assert!(
            at_ledge.feet[1] < 0.05,
            "stayed on the floor: {:?}",
            at_ledge.feet
        );
        assert!(
            at_ledge.feet[0] > -4. + STANDING.radius - 0.05,
            "{:?}",
            at_ledge.feet
        );
    }

    #[test]
    fn standing_room_is_checked_under_low_cover() {
        let colliders = colliders();
        let crouched = CharacterShape {
            height: 1.18,
            radius: 0.28,
        };
        // The cover's underside is at y = 1.2.
        assert!(colliders.character_fits(crouched, [0., 0., 5.]));
        assert!(!colliders.character_fits(STANDING, [0., 0., 5.]));
        assert!(colliders.character_fits(STANDING, [0., 0., 0.]));
    }
}

//! Bevy lights for scene objects that carry a `light`.
//!
//! The light sits at the object's centre. A spot light shines along the
//! object's local −Y axis, so the object's rotation aims it. The fixture's
//! own box glows in the light's colour (see `surface.rs`).

use bevy::prelude::*;
use steelgum::SceneObject;
use steelgum::scene_lights::Light;

use super::scene_rotation;

/// How much brighter than its base colour a lit fixture's box glows, in
/// linear units, so it reads as a lamp rather than a painted box.
pub(super) const FIXTURE_GLOW: f32 = 3.;
/// The inner cone, where a spot light is at full strength, as a share of the outer cone.
const SPOT_INNER_SHARE: f32 = 0.8;

/// Marks the light entity drawn for a scene object.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SceneLight {
    pub id: String,
}

/// The Bevy light of one scene object.
pub enum SceneLightSource {
    Point(PointLight),
    Spot(SpotLight),
}

/// Everything a scene object's light entity needs.
pub struct SceneLightParts {
    pub marker: SceneLight,
    pub source: SceneLightSource,
    pub transform: Transform,
}

impl SceneLightParts {
    pub fn spawn(self, commands: &mut Commands) -> Entity {
        match self.source {
            SceneLightSource::Point(light) => commands.spawn((self.marker, light, self.transform)),
            SceneLightSource::Spot(light) => commands.spawn((self.marker, light, self.transform)),
        }
        .id()
    }

    pub fn spawn_in(self, world: &mut World) -> Entity {
        match self.source {
            SceneLightSource::Point(light) => world.spawn((self.marker, light, self.transform)),
            SceneLightSource::Spot(light) => world.spawn((self.marker, light, self.transform)),
        }
        .id()
    }
}

/// The light an object casts, if it carries one.
pub fn scene_light(object: &SceneObject) -> Option<SceneLightParts> {
    let light = object.light?;
    let [r, g, b] = light.color();
    let color = Color::srgb_u8(r, g, b);
    let source = match light {
        Light::Point {
            intensity, range, ..
        } => SceneLightSource::Point(PointLight {
            color,
            intensity,
            range,
            ..default()
        }),
        Light::Spot {
            intensity,
            range,
            cone_degrees,
            ..
        } => {
            let outer = (cone_degrees / 2.).to_radians();
            SceneLightSource::Spot(SpotLight {
                color,
                intensity,
                range,
                outer_angle: outer,
                inner_angle: outer * SPOT_INNER_SHARE,
                ..default()
            })
        }
    };
    // A Bevy spot light shines along its forward axis, −Z; turning −Z onto
    // −Y makes an unrotated fixture shine straight down.
    let aim = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    Some(SceneLightParts {
        marker: SceneLight {
            id: object.id.clone(),
        },
        source,
        transform: Transform::from_translation(Vec3::from_array(object.center))
            .with_rotation(scene_rotation(object) * aim),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(light: &str, rotation: &str) -> SceneObject {
        serde_json::from_str(&format!(
            r#"{{"id":"lamp","uuid":"01900000-0000-7000-8000-000000000001","center":[1,3,2],"size":[0.4,0.1,0.4],"color":[9,9,9],"blocks":[],
                "light":{light}{rotation}}}"#
        ))
        .expect("a lamp object")
    }

    #[test]
    fn an_unrotated_spot_shines_down_from_the_centre() {
        let parts = scene_light(&lamp(
            r#"{"kind":"spot","color":[255,255,255],"intensity":800,"range":9,"cone_degrees":60}"#,
            "",
        ))
        .expect("a light");
        assert_eq!(parts.transform.translation, Vec3::new(1., 3., 2.));
        assert!(parts.transform.forward().y < -0.999);
        let SceneLightSource::Spot(spot) = parts.source else {
            panic!("a spot light");
        };
        assert!((spot.outer_angle - 30_f32.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn rotation_aims_a_spot_and_objects_without_lights_cast_none() {
        let parts = scene_light(&lamp(
            r#"{"kind":"spot","color":[255,255,255],"intensity":800,"range":9,"cone_degrees":60}"#,
            r#","rotation":[0,0,90]"#,
        ))
        .expect("a light");
        // Rolled a quarter turn about Z, local −Y points along +X.
        assert!(
            parts.transform.forward().x > 0.999,
            "{:?}",
            parts.transform.forward()
        );
        let plain: SceneObject = serde_json::from_str(
            r#"{"id":"box","uuid":"01900000-0000-7000-8000-000000000002","center":[0,0,0],"size":[1,1,1],"color":[1,1,1],"blocks":["movement","camera","projectiles"]}"#,
        )
        .expect("a box");
        assert!(scene_light(&plain).is_none());
    }
}

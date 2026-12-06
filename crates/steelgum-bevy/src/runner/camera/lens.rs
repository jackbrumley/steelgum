//! Lenses in a running game: each lens of the camera profile is a second
//! camera that draws into an image of its target size, shown in the middle
//! of the screen as an optic's eyepiece or on a scene object's faces as a
//! screen or mirror. A lens camera draws only while its lens is shown, and
//! sees what a camera that hides nothing sees. Only runs that draw frames
//! get lenses.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::window::PrimaryWindow;
use steelgum::camera::{CameraProfile, Lens, LensDisplay, LensView};

use super::eyepiece::{self, LensOverlay, ReticleImage};
use super::{ActiveCamera, CameraSystems, LayerPlan, Reported};
use crate::runner::logic::SceneLogic;
use crate::runner::scene_models::BoundModels;
use crate::scene::{DisplayedScene, SceneMesh, authored_rotation};
use steelgum_platform::error_chain::ErrorChain;

/// The 2D layer lens overlays draw on, below the prompt's 30 and the
/// frame-rate overlay's 31.
const OVERLAY_LAYER: usize = 29;
/// Overlays draw over the scene and under the prompt.
const OVERLAY_CAMERA_ORDER: isize = 98;

/// A lens's camera, named by its lens ID.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct LensCamera {
    pub lens: String,
}

/// A scene object already showing a lens's image.
#[derive(Component)]
struct LensScreen;

/// The profile's lenses and the image each draws into.
#[derive(Resource)]
struct Lenses(Vec<(Lens, Handle<Image>)>);

pub(super) fn plugin(app: &mut App, profile: &CameraProfile) {
    if profile.lenses.is_empty() {
        return;
    }
    let lenses = profile.lenses.clone();
    app.add_systems(
        Startup,
        move |commands: Commands,
              images: ResMut<Assets<Image>>,
              assets: Option<Res<AssetServer>>,
              plan: Res<LayerPlan>| {
            spawn(commands, images, assets.as_deref(), &plan, &lenses);
        },
    )
    .add_systems(
        PostUpdate,
        (follow, show_overlays, report_reticles, dress_screens)
            .after(CameraSystems)
            .before(bevy::transform::TransformSystems::Propagate),
    );
}

fn spawn(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    assets: Option<&AssetServer>,
    plan: &LayerPlan,
    lenses: &[Lens],
) {
    let mut drawn = Vec::new();
    for (index, lens) in lenses.iter().enumerate() {
        let [width, height] = lens.target_size;
        let image = images.add(Image::new_target_texture(
            width,
            height,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        commands.spawn((
            LensCamera {
                lens: lens.id.clone(),
            },
            Camera3d::default(),
            Camera {
                // Before the rig camera, so its image is ready to show.
                order: -1 - index as isize,
                is_active: false,
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget::from(image.clone())),
            Projection::Perspective(PerspectiveProjection {
                fov: lens.magnified_fov_degrees().to_radians(),
                near: lens.near_clip,
                aspect_ratio: lens.aspect_ratio(),
                ..default()
            }),
            Transform::default(),
            plan.unhidden(),
        ));
        if let LensDisplay::Overlay {
            screen_fraction,
            eyepiece,
        } = &lens.display
        {
            eyepiece::spawn(
                &mut commands,
                &mut images,
                assets,
                (&lens.id, *screen_fraction),
                eyepiece,
                image.clone(),
                OVERLAY_LAYER,
            );
        }
        drawn.push((lens.clone(), image));
    }
    if drawn
        .iter()
        .any(|(lens, _)| matches!(lens.display, LensDisplay::Overlay { .. }))
    {
        commands.spawn((
            Camera2d,
            Camera {
                order: OVERLAY_CAMERA_ORDER,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::layer(OVERLAY_LAYER),
        ));
    }
    commands.insert_resource(Lenses(drawn));
}

/// Where an object is now and how it is turned, from the scene logic.
fn object_pose(logic: Option<&SceneLogic>, object: &str) -> Option<(Vec3, Quat)> {
    let logic = logic?;
    let found = logic.scene().object(object)?;
    let pose = logic.pose(found);
    Some((
        Vec3::from_array(pose.center),
        authored_rotation(pose.rotation),
    ))
}

/// Place each lens camera and switch it on while its lens is shown.
fn follow(
    lenses: Res<Lenses>,
    active: Res<ActiveCamera>,
    logic: Option<Res<SceneLogic>>,
    mut cameras: Query<(&LensCamera, &mut Camera, &mut Transform, &mut Projection)>,
    mut reported: Local<Reported>,
) {
    let Some(camera_pose) = active.pose() else {
        return;
    };
    for (lens_camera, mut camera, mut transform, mut projection) in &mut cameras {
        let Some((lens, _)) = lenses
            .0
            .iter()
            .find(|(lens, _)| lens.id == lens_camera.lens)
        else {
            continue;
        };
        let object = match &lens.view {
            LensView::Object { object } => object_pose(logic.as_deref(), object),
            LensView::ActiveCamera => None,
        };
        let pose = lens.pose((camera_pose.position, camera_pose.rotation), object);
        let shown = lens.shown_in(active.mode()) && pose.is_some();
        if camera.is_active != shown {
            camera.is_active = shown;
        }
        let fov = lens.fov_degrees_at(active.magnification(lens)).to_radians();
        if let Projection::Perspective(perspective) = &mut *projection
            && perspective.fov != fov
        {
            perspective.fov = fov;
        }
        match pose {
            Some((position, rotation)) => {
                *transform = Transform::from_translation(position).with_rotation(rotation);
            }
            None => reported.once(format!(
                "lens {:?} looks from a scene object the running scene does not have",
                lens.id
            )),
        }
    }
}

/// Size each eyepiece part to its share of the screen, the surround to the
/// whole window, and show them with their lens.
fn show_overlays(
    lenses: Res<Lenses>,
    active: Res<ActiveCamera>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut overlays: Query<(&LensOverlay, &mut Sprite, &mut Visibility)>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let window = Vec2::new(window.width(), window.height());
    let side = window.min_element();
    for (overlay, mut sprite, mut visibility) in &mut overlays {
        let shown = lenses
            .0
            .iter()
            .any(|(lens, _)| lens.id == overlay.lens && lens.shown_in(active.mode()));
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let size = Some(overlay.part.size(window, side * overlay.screen_fraction));
        if sprite.custom_size != size {
            sprite.custom_size = size;
        }
    }
}

/// Report a reticle image that failed to load, once.
fn report_reticles(
    assets: Option<Res<AssetServer>>,
    reticles: Query<(&ReticleImage, &Sprite)>,
    mut reported: Local<Reported>,
) {
    let Some(assets) = assets else {
        return;
    };
    for (reticle, sprite) in &reticles {
        if let Some(bevy::asset::LoadState::Failed(error)) = assets.get_load_state(&sprite.image) {
            reported.once(format!(
                "the lens reticle {:?} did not load from the assets folder: {}",
                reticle.0,
                ErrorChain(&*error)
            ));
        }
    }
}

/// Show each object lens's image on its scene object, unlit, once the
/// object's mesh exists. An object drawn by a bound model has no box mesh
/// to show it on: the runner refuses that at start, and reports it here
/// for a scene that binds one later.
fn dress_screens(
    mut commands: Commands,
    lenses: Res<Lenses>,
    bound: Option<Res<BoundModels>>,
    displayed: Option<Res<DisplayedScene>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    meshes: Query<(Entity, &SceneMesh), Without<LensScreen>>,
    mut reported: Local<Reported>,
) {
    for (entity, mesh) in &meshes {
        let Some((lens, image)) = lenses.0.iter().find(|(lens, _)| {
            matches!(&lens.display, LensDisplay::Object { object } if *object == mesh.id)
        }) else {
            continue;
        };
        let model = bound
            .as_deref()
            .zip(displayed.as_deref())
            .and_then(|(bound, displayed)| {
                let object = displayed.scene().object(&mesh.id)?;
                bound.scene(displayed.path())?.get(object.uuid)
            });
        if let Some(model) = model {
            reported.once(screen_on_bound_model(&lens.id, &mesh.id, model.asset()));
            commands.entity(entity).insert(LensScreen);
            continue;
        }
        let material = materials.add(StandardMaterial {
            base_color_texture: Some(image.clone()),
            unlit: true,
            ..default()
        });
        commands
            .entity(entity)
            .insert((LensScreen, MeshMaterial3d(material)));
    }
}

/// Why a lens cannot show on an object drawn by a bound model.
pub(crate) fn screen_on_bound_model(lens: &str, object: &str, asset: &std::path::Path) -> String {
    format!(
        "lens {lens} shows its image on object {object}, which draws the bound model {}; \
         a lens screen draws on the object's box, so remove the binding or show the lens \
         on another object",
        asset.display()
    )
}

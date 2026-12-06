//! The ID pass behind visibility reports (`steelgum::capture::visibility`).
//!
//! [`IdPassPlugin`] gives every drawn mesh a proxy child on [`ID_LAYER`]: the
//! same mesh, unlit, in the flat colour of its scene object's code, or
//! [`UNLISTED_CODE`] for drawings that are no scene object, such as the
//! player's body. One camera, [`IdPassCamera`], sees only that layer. It is a
//! child of the camera that draws the frame, with its projection, so it
//! shares the view exactly, and it renders into its own image without
//! multisampling, tonemapping or fog, so every pixel holds an exact code.
//!
//! The camera renders only on frames where [`IdPassFrame::active`] is set,
//! so captures without a report cost nothing on the GPU. A run sets it
//! through its warm-up too: Bevy builds a view's pipelines while it draws,
//! so a pass drawn for the first time on the frame it is read comes back
//! empty. The plugin itself
//! is added only to runs that ask for a report. A frame that is due also
//! queues an [`IdPassRequest`]: after transforms settle, the plugin projects
//! each object's triangles on the CPU, reads the ID image back and stores
//! the report in [`VisibilityReports`] by screenshot name.

use std::collections::HashMap;
use std::time::Instant;

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems};
use bevy::camera::{CameraUpdateSystems, ClearColorConfig, ImageRenderTarget, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;
use bevy::render::render_resource::{Face, TextureFormat, TextureUsages};
use bevy::render::view::Msaa;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::{PrimaryWindow, WindowRef};
use steelgum::capture::visibility::{
    DrawnObject, IdFrame, UNLISTED_CODE, VisibilityReport, measure, object_code, object_color,
};

use crate::scene::SceneMesh;

mod project;

/// The render layer only the ID pass camera sees. Layers 29 to 31 hold the
/// lens overlay, the interaction prompt and the FPS overlay, and camera rig
/// regions start at 40.
pub const ID_LAYER: usize = 28;

/// Draws the ID pass. Scene lighting, sky and listeners leave it alone.
#[derive(Component)]
pub struct IdPassCamera;

/// A mesh's twin on [`ID_LAYER`], a child of the mesh it copies, drawn in
/// the colour of `code`.
#[derive(Component)]
pub struct IdProxy {
    pub code: u32,
}

/// A mesh that has its [`IdProxy`].
#[derive(Component)]
struct IdProxied;

/// Set by the capture run before [`IdPassSystems`]: render the ID pass this
/// frame.
#[derive(Resource, Default)]
pub struct IdPassFrame {
    pub active: bool,
}

/// A screenshot whose report is wanted, queued on the frame it is taken.
#[derive(Clone, Debug)]
pub struct IdPassRequest {
    pub name: String,
    pub focus: Vec<String>,
}

/// Requests of this frame, read once transforms settle.
#[derive(Resource, Default)]
pub struct IdPassRequests(pub Vec<IdPassRequest>);

/// Finished reports by screenshot name, or why one could not be made.
#[derive(Resource, Default)]
pub struct VisibilityReports(pub HashMap<String, Result<VisibilityReport, String>>);

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IdPassSystems;

/// The pass's image, camera and code table.
#[derive(Resource)]
struct IdPass {
    image: Handle<Image>,
    camera: Entity,
    /// Code by scene object ID, assigned as objects are first drawn.
    codes: HashMap<String, u32>,
    /// One unlit material per code and face culling.
    materials: HashMap<(u32, Option<Face>), Handle<StandardMaterial>>,
    /// What the frame's camera sees, for hiding proxies it would not draw.
    seen: RenderLayers,
}

/// Adds the ID pass to a run that asks for visibility reports.
pub struct IdPassPlugin;

impl Plugin for IdPassPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IdPassFrame>()
            .init_resource::<IdPassRequests>()
            .init_resource::<VisibilityReports>()
            .add_systems(PostStartup, create_pass)
            .configure_sets(
                PostUpdate,
                IdPassSystems
                    .before(TransformSystems::Propagate)
                    .before(CameraUpdateSystems),
            )
            .add_systems(
                PostUpdate,
                (aim_camera, follow_meshes, add_proxies)
                    .chain()
                    .in_set(IdPassSystems),
            )
            .add_systems(
                PostUpdate,
                read_requests
                    .after(VisibilitySystems::VisibilityPropagate)
                    .after(CameraUpdateSystems),
            );
    }
}

fn create_pass(
    mut commands: Commands,
    window: Single<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
) {
    let size = window.physical_size();
    let mut image = Image::new_target_texture(
        size.x.max(1),
        size.y.max(1),
        TextureFormat::Rgba8UnormSrgb,
        None,
    );
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let image = images.add(image);
    let camera = commands
        .spawn((
            IdPassCamera,
            Camera3d::default(),
            Camera {
                is_active: false,
                // Drawn before the frame's own cameras; it targets its own image.
                order: -1,
                clear_color: ClearColorConfig::Custom(Color::NONE),
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget::from(image.clone())),
            Msaa::Off,
            Tonemapping::None,
            DebandDither::Disabled,
            RenderLayers::layer(ID_LAYER),
            Transform::IDENTITY,
        ))
        .id();
    commands.insert_resource(IdPass {
        image,
        camera,
        codes: HashMap::new(),
        materials: HashMap::new(),
        seen: RenderLayers::default(),
    });
}

/// The camera that draws the frame: the lowest-ordered active 3D camera on
/// the primary window, or on the offscreen image that stands in for it.
fn frame_camera<'a>(
    cameras: impl Iterator<Item = (Entity, &'a Camera, &'a RenderTarget)>,
    primary: Entity,
    offscreen: Option<&Handle<Image>>,
) -> Option<Entity> {
    cameras
        .filter(|(_, camera, target)| {
            camera.is_active
                && match target {
                    RenderTarget::Window(WindowRef::Primary) => true,
                    RenderTarget::Window(WindowRef::Entity(window)) => *window == primary,
                    RenderTarget::Image(image) => Some(&image.handle) == offscreen,
                    _ => false,
                }
        })
        .min_by_key(|(_, camera, _)| camera.order)
        .map(|(entity, ..)| entity)
}

type FrameCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Camera,
        &'static RenderTarget,
        &'static Projection,
        Option<&'static RenderLayers>,
    ),
    (With<Camera3d>, Without<IdPassCamera>),
>;

/// Put the ID camera on the frame's camera, with its projection, and turn
/// it on for the frames that need it.
fn aim_camera(
    mut commands: Commands,
    frame: Res<IdPassFrame>,
    mut pass: ResMut<IdPass>,
    primary: Single<Entity, With<PrimaryWindow>>,
    offscreen: Option<Res<super::OffscreenTarget>>,
    cameras: FrameCameras,
    mut id_camera: Query<(&mut Camera, &mut Projection, Option<&ChildOf>), With<IdPassCamera>>,
) {
    let Ok((mut camera, mut projection, parent)) = id_camera.get_mut(pass.camera) else {
        return;
    };
    let chosen = frame_camera(
        cameras
            .iter()
            .map(|(entity, camera, target, ..)| (entity, camera, target)),
        *primary,
        offscreen.as_deref().map(|target| &target.0),
    );
    let Some((entity, _, _, frame_projection, layers)) =
        chosen.and_then(|entity| cameras.get(entity).ok())
    else {
        camera.is_active = false;
        return;
    };
    camera.is_active = frame.active;
    // Projection has no equality; copy it only on the frames that render.
    if frame.active {
        *projection = frame_projection.clone();
    }
    if parent.map(ChildOf::parent) != Some(entity) {
        commands.entity(pass.camera).insert(ChildOf(entity));
    }
    pass.seen = layers_of(layers);
}

type Meshes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Mesh3d,
        Option<&'static MeshMaterial3d<StandardMaterial>>,
        Option<&'static SkinnedMesh>,
        Option<&'static RenderLayers>,
        Option<&'static IdProxied>,
    ),
    Without<IdProxy>,
>;

/// Follow mesh changes, drop proxies whose mesh is gone, and hide proxies
/// of meshes the frame's camera does not see.
fn follow_meshes(
    mut commands: Commands,
    pass: Res<IdPass>,
    meshes: Meshes,
    mut proxies: Query<(Entity, &ChildOf, &mut Mesh3d, &mut Visibility), With<IdProxy>>,
) {
    for (proxy, owner, mut mesh, mut visibility) in &mut proxies {
        let Ok((_, owner_mesh, _, _, layers, _)) = meshes.get(owner.parent()) else {
            commands.entity(proxy).despawn();
            if let Ok(mut owner) = commands.get_entity(owner.parent()) {
                owner.remove::<IdProxied>();
            }
            continue;
        };
        if mesh.0 != owner_mesh.0 {
            mesh.0 = owner_mesh.0.clone();
        }
        let seen = layers_of(layers).intersects(&pass.seen);
        let wanted = if seen {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

/// Give every drawn mesh without one its proxy.
fn add_proxies(
    mut commands: Commands,
    mut pass: ResMut<IdPass>,
    meshes: Meshes,
    objects: Query<&SceneMesh>,
    parents: Query<&ChildOf>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (entity, mesh, material, skin, _, proxied) in &meshes {
        if proxied.is_some() {
            continue;
        }
        let code = match object_of(entity, &objects, &parents) {
            Some(id) => match pass.code(id) {
                Ok(code) => code,
                Err(message) => {
                    steelgum_platform::log::error(format_args!("Steelgum ID pass: {message}"));
                    continue;
                }
            },
            None => UNLISTED_CODE,
        };
        let cull = project::cull_of(material.and_then(|material| materials.get(&material.0)));
        let material = pass.material(code, cull, &mut materials);
        let mut proxy = commands.spawn((
            IdProxy { code },
            // Drawn whatever the view, so the warm-up builds the pipelines of
            // every proxy, not only those in view then.
            NoFrustumCulling,
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            Visibility::Hidden,
            RenderLayers::layer(ID_LAYER),
            ChildOf(entity),
        ));
        if let Some(skin) = skin {
            proxy.insert(skin.clone());
        }
        commands.entity(entity).insert(IdProxied);
    }
}

/// An entity's render layers: without the component it is on layer 0, as
/// Bevy draws it.
fn layers_of(layers: Option<&RenderLayers>) -> RenderLayers {
    match layers {
        Some(layers) => layers.clone(),
        None => RenderLayers::layer(0),
    }
}

/// The scene object a mesh draws: its own or its nearest ancestor's.
fn object_of<'a>(
    mut entity: Entity,
    objects: &'a Query<&SceneMesh>,
    parents: &Query<&ChildOf>,
) -> Option<&'a str> {
    loop {
        if let Ok(object) = objects.get(entity) {
            return Some(&object.id);
        }
        entity = parents.get(entity).ok()?.parent();
    }
}

impl IdPass {
    fn code(&mut self, id: &str) -> Result<u32, String> {
        if let Some(code) = self.codes.get(id) {
            return Ok(*code);
        }
        let code = object_code(self.codes.len())?;
        self.codes.insert(id.to_owned(), code);
        Ok(code)
    }

    fn material(
        &mut self,
        code: u32,
        cull: Option<Face>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        self.materials
            .entry((code, cull))
            .or_insert_with(|| {
                let [red, green, blue] = object_color(code);
                materials.add(StandardMaterial {
                    base_color: Color::srgb_u8(red, green, blue),
                    unlit: true,
                    fog_enabled: false,
                    cull_mode: cull,
                    double_sided: cull.is_none(),
                    ..default()
                })
            })
            .clone()
    }
}

/// Project this frame's requests on the CPU and read the ID image back for
/// each, finishing the report when the image arrives.
fn read_requests(
    mut commands: Commands,
    mut requests: ResMut<IdPassRequests>,
    pass: Res<IdPass>,
    drawn: project::Drawn,
) {
    if requests.0.is_empty() {
        return;
    }
    let started = Instant::now();
    let objects = drawn.objects(pass.camera, &pass.codes);
    let projected_ms = started.elapsed().as_secs_f64() * 1000.0;
    for request in std::mem::take(&mut requests.0) {
        let objects = objects.clone();
        commands
            .spawn(Screenshot::image(pass.image.clone()))
            .observe(
                move |captured: On<ScreenshotCaptured>, mut reports: ResMut<VisibilityReports>| {
                    let report = finish(
                        &captured.image,
                        objects.as_ref(),
                        &request.focus,
                        projected_ms,
                    );
                    reports.0.insert(request.name.clone(), report);
                },
            );
    }
}

fn finish(
    image: &Image,
    objects: Result<&Vec<DrawnObject>, &String>,
    focus: &[String],
    projected_ms: f64,
) -> Result<VisibilityReport, String> {
    let started = Instant::now();
    let objects = objects.map_err(Clone::clone)?;
    let rgba = image
        .data
        .as_deref()
        .ok_or("The ID pass was read back without pixels")?;
    let mut report = measure(
        IdFrame {
            width: image.width(),
            height: image.height(),
            rgba,
        },
        objects,
        focus,
    )?;
    let measured_ms = started.elapsed().as_secs_f64() * 1000.0;
    report.cpu_ms = ((projected_ms + measured_ms) * 100.0).round() / 100.0;
    Ok(report)
}

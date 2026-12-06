//! GPUI presentation boundary. The scene model never sees a GPU handle.

#[cfg(not(any(target_os = "linux", windows)))]
use crate::ui::tokens::{SPACE_2, VIEWPORT_UNAVAILABLE, VIEWPORT_UNAVAILABLE_TEXT};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AnyElement, Context, FocusHandle, Window};

pub(crate) type PendingScreenshot = Box<dyn FnOnce() -> anyhow::Result<Vec<u8>> + Send>;
#[cfg(not(any(target_os = "linux", windows)))]
use gpui::{IntoElement as _, div, prelude::*};
use steelgum::{Scene, review::SceneReview};

#[cfg(any(target_os = "linux", windows))]
mod bevy;
#[cfg(any(target_os = "linux", windows))]
mod camera;
pub(crate) mod external;
#[cfg(any(target_os = "linux", windows))]
mod frame;
#[cfg(any(target_os = "linux", windows))]
mod navigation;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditMode {
    Move,
    Resize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransformHandle {
    Face { axis: usize, sign: i8 },
    Corner([i8; 3]),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TransformPreview {
    pub center: [f32; 3],
    pub size: [f32; 3],
}

pub(crate) enum ViewportEvent {
    /// A click on an object, or on empty space with `None`. `extend` is true
    /// when Shift adds the object to the selection or removes it.
    Select {
        id: Option<String>,
        extend: bool,
    },
    Transform(Box<View>, TransformCommit),
}

#[derive(Clone, Default)]
pub(crate) struct PendingTransform(Rc<RefCell<Option<(View, TransformPreview)>>>);

#[cfg(any(target_os = "linux", windows))]
impl PendingTransform {
    pub fn active(&self) -> bool {
        self.0.borrow().is_some()
    }

    pub fn stage(&self, view: View, transform: TransformPreview) -> TransformCommit {
        *self.0.borrow_mut() = Some((view, transform));
        TransformCommit {
            transform,
            pending: self.clone(),
        }
    }

    pub fn for_frame(&self, frame: &View) -> Option<TransformPreview> {
        let pending = self.0.borrow();
        let (view, transform) = pending.as_ref()?;
        (Arc::ptr_eq(&view.review, &frame.review)
            && !frame.before
            && view.selection == frame.selection)
            .then_some(*transform)
    }
}

pub(crate) struct TransformCommit {
    pub transform: TransformPreview,
    pending: PendingTransform,
}

impl Drop for TransformCommit {
    fn drop(&mut self) {
        self.pending.0.borrow_mut().take();
    }
}

#[derive(Clone)]
pub(crate) struct View {
    pub quality: crate::settings::ViewportQuality,
    pub review: Arc<SceneReview>,
    pub project_root: Option<std::path::PathBuf>,
    pub rendering: Option<Arc<steelgum::rendering::ProjectRendering>>,
    pub render_scene: Option<usize>,
    pub materials: Option<Arc<steelgum::materials::MaterialLibrary>>,
    /// The UUID of every identified project file, which model bindings and
    /// preview model textures name.
    pub files: Arc<steelgum::identity::project_files::ProjectFiles>,
    /// The time the scene's environment is drawn at, such as a day cycle preview hour.
    pub clock: steelgum::environment::Clock,
    pub before: bool,
    pub selection: Option<String>,
    /// Other objects outlined with the selection: the rest of a multiple
    /// selection, or the members of a selected group.
    pub highlighted: Vec<String>,
    pub focus: bool,
    pub top_down: bool,
    pub edit_mode: Option<EditMode>,
    pub snap: bool,
    pub preview: Option<TransformPreview>,
    pub active_handle: Option<TransformHandle>,
    pub event_position: Option<[f32; 3]>,
    /// The share of the viewport's width, from its right edge, that the
    /// floating Properties pane covers, from 0 to [`MAX_COVERED_RIGHT`].
    /// The camera frames and centres on the part left visible.
    pub covered_right: f32,
}

/// The most of the viewport the Properties pane may hide from framing, so
/// a very narrow window still frames on a usable strip.
pub(crate) const MAX_COVERED_RIGHT: f32 = 0.6;

impl View {
    #[cfg(any(target_os = "linux", windows))]
    pub fn same_rendering(&self, other: &Self) -> bool {
        self.project_root == other.project_root
            && self.render_scene == other.render_scene
            && Arc::ptr_eq(&self.files, &other.files)
            && match (&self.materials, &other.materials) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && match (&self.rendering, &other.rendering) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (None, None) => true,
                _ => false,
            }
    }

    /// The view for a capture framed on the selection: a picture of its
    /// own, with no pane over it, so the framing uses the whole image.
    pub fn framed_capture(&self) -> Self {
        Self {
            covered_right: 0.,
            ..self.clone()
        }
    }

    pub fn scene_rendering(&self) -> Option<&steelgum::rendering::SceneRendering> {
        self.rendering.as_ref()?.scenes.get(self.render_scene?)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub fn displays_object(&self, object: &steelgum::SceneObject) -> bool {
        (!self.focus
            || self
                .focused_object_ids()
                .any(|visible| visible == object.id))
            && !(self.quality.hide_editor_overlays
                && self
                    .rendering
                    .as_ref()
                    .is_some_and(|rendering| rendering.editor_only(object.uuid)))
    }

    pub fn same_transform_context(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.review, &other.review)
            && self.selection == other.selection
            && self.before == other.before
            && self.focus == other.focus
            && self.top_down == other.top_down
            && self.edit_mode == other.edit_mode
    }

    pub fn selected_transform(&self) -> Option<TransformPreview> {
        let object = self.scene().object(self.selection.as_deref()?)?;
        Some(TransformPreview {
            center: object.center,
            size: object.size,
        })
    }

    /// The objects focus shows and frames: the selected object and the door
    /// it opens, or every object in a selected group.
    pub fn focused_object_ids(&self) -> impl Iterator<Item = &str> {
        let selected = self.selection.as_deref();
        // A selected object is no group, so it adds no members.
        let members = selected
            .filter(|id| self.scene().group(id).is_some())
            .into_iter()
            .flat_map(|id| self.scene().group_objects(id));
        let target = selected
            .and_then(|id| self.scene().object(id))
            .and_then(|object| object.behavior.as_ref())
            .and_then(steelgum::Behavior::target)
            .and_then(|uuid| self.scene().label_of(uuid));
        selected
            .into_iter()
            .chain(target)
            .chain(members.map(|object| object.id.as_str()))
    }

    pub fn scene(&self) -> &Scene {
        if self.before {
            self.review.before()
        } else {
            self.review.after()
        }
    }
}

/// What the Asset Studio's live view shows: a loaded subject posed as
/// `staging` says. The camera belongs to the [`StudioViewport`].
#[derive(Clone)]
pub(crate) struct StudioView {
    pub subject: Arc<crate::studio::live::LiveSubject>,
    pub staging: crate::studio::live::Staging,
    pub quality: crate::settings::ViewportQuality,
}

impl StudioView {
    /// Whether two views pose the same geometry and overlays.
    pub fn same_pose(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.subject, &other.subject) && self.staging == other.staging
    }
}

/// The Asset Studio's live 3D view, a second painter on the same live
/// renderer as the scene [`Viewport`].
#[derive(Default)]
pub(crate) struct StudioViewport {
    #[cfg(any(target_os = "linux", windows))]
    surface: bevy::StudioSurface,
    #[cfg(not(any(target_os = "linux", windows)))]
    camera: std::cell::Cell<Option<crate::studio::live::orbit::OrbitCamera>>,
}

impl StudioViewport {
    pub fn observe<T: 'static>(&self, cx: &mut Context<T>) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.observe(cx);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = cx;
    }

    pub fn camera(&self) -> Option<crate::studio::live::orbit::OrbitCamera> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.camera()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            self.camera.get()
        }
    }

    pub fn set_camera(&self, camera: crate::studio::live::orbit::OrbitCamera) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.set_camera(camera);
        #[cfg(not(any(target_os = "linux", windows)))]
        self.camera.set(Some(camera));
    }

    /// Width over height of the live view.
    pub fn aspect(&self) -> f32 {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.aspect()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            1.
        }
    }

    /// Whether the drawn frame shows `view` from the current camera.
    pub fn settled(&self, view: &StudioView) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.settled(view)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = view;
            true
        }
    }

    pub fn rendered_frames(&self) -> u64 {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.rendered_frames()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            0
        }
    }

    pub fn element(&self, view: StudioView) -> AnyElement {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.element(view)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = view;
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(VIEWPORT_UNAVAILABLE)
                .text_color(VIEWPORT_UNAVAILABLE_TEXT)
                .child("The live Asset Studio view is available on Linux and Windows.")
                .into_any_element()
        }
    }
}

#[derive(Default)]
pub(crate) struct Viewport {
    #[cfg(any(target_os = "linux", windows))]
    surface: bevy::Surface,
}

impl Viewport {
    pub fn observe<T: 'static>(&self, cx: &mut Context<T>) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.observe(cx);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = cx;
    }

    pub fn observe_window<T: 'static>(
        &self,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.observe_window(focus, window, cx);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = (focus, window, cx);
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn viewport_pointer(&self, object: Option<&str>) -> Option<gpui::Point<gpui::Pixels>> {
        self.surface.viewport_pointer(object)
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn displayed_camera_position(&self) -> Option<[f32; 3]> {
        self.surface.displayed_camera_position()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn frame_pending(&self) -> anyhow::Result<bool> {
        self.surface.frame_pending()
    }

    /// Whether the drawn frame shows `expected` from the current camera.
    pub fn settled(&self, expected: &View) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.settled(expected)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = expected;
            true
        }
    }

    pub fn capture(&self, expected: &View) -> anyhow::Result<PendingScreenshot> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.capture(expected)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = expected;
            anyhow::bail!("Viewport screenshots are available on Linux and Windows.")
        }
    }

    pub fn capture_framed(&self, view: &View) -> anyhow::Result<PendingScreenshot> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.capture_framed(view)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = view;
            anyhow::bail!("Viewport screenshots are available on Linux and Windows.")
        }
    }

    /// The world-space camera of a capture, once the viewport has drawn a frame.
    pub fn capture_camera(
        &self,
        view: &View,
        framed: bool,
    ) -> Option<crate::agent_activity::Camera> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.capture_camera(view, framed)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (view, framed);
            None
        }
    }

    pub fn external_snapshot(&self, view: &View) -> anyhow::Result<external::Snapshot> {
        #[cfg(any(target_os = "linux", windows))]
        {
            Ok(self.surface.external_snapshot(view))
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = view;
            anyhow::bail!("External previews need the Linux or Windows viewport.")
        }
    }

    pub fn rendered_frames(&self) -> u64 {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.rendered_frames()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            0
        }
    }

    pub fn reset_pan(&self) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.reset_pan();
    }

    pub fn frame_scene(&self, view: &View) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.frame_scene(view);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = view;
    }

    pub fn go_to_scene_start(&self, position: [f32; 3], yaw: f32, pitch: f32) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.go_to_scene_start(position, yaw, pitch);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = (position, yaw, pitch);
    }

    pub fn set_paused(&self, paused: bool) {
        #[cfg(any(target_os = "linux", windows))]
        self.surface.set_paused(paused);
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = paused;
    }

    pub fn target(&self, view: &View) -> [f32; 3] {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.target(view)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = view;
            [0.; 3]
        }
    }

    pub fn element(
        &self,
        view: View,
        focus: &FocusHandle,
        settings: crate::settings::ViewportSettings,
        select: impl Fn(ViewportEvent) + 'static,
    ) -> AnyElement {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.surface.element(view, focus, settings, select)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (focus, settings, select);
            let object_count = view.scene().objects().len();
            let selection = view.selection.as_deref().unwrap_or("None");
            let projection = if view.top_down { "2D" } else { "3D" };
            let scope = if view.focus {
                "Focused"
            } else {
                "Entire scene"
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(SPACE_2)
                .bg(VIEWPORT_UNAVAILABLE)
                .text_color(VIEWPORT_UNAVAILABLE_TEXT)
                .child("Live Bevy viewport is currently available on Linux and Windows.")
                .child(format!(
                    "{projection} · {scope} · {object_count} objects · Selection: {selection}"
                ))
                .into_any_element()
        }
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;

    #[test]
    fn released_transform_stays_visible_until_the_commit_finishes() {
        let view = View {
            quality: Default::default(),
            review: Arc::new(crate::demo().unwrap()),
            rendering: None,
            render_scene: None,
            materials: None,
            files: Default::default(),
            project_root: None,
            clock: steelgum::environment::Clock::START,
            before: false,
            selection: Some("plate".to_owned()),
            highlighted: Vec::new(),
            focus: false,
            top_down: false,
            edit_mode: Some(EditMode::Move),
            snap: false,
            preview: None,
            active_handle: None,
            event_position: None,
            covered_right: 0.,
        };
        let mut transform = view.selected_transform().unwrap();
        transform.center[0] += 1.;
        let pending = PendingTransform::default();
        let commit = pending.stage(view.clone(), transform);
        assert!(pending.for_frame(&view) == Some(transform));

        let mut earlier = view.clone();
        earlier.before = true;
        assert!(pending.for_frame(&earlier).is_none());
        let mut refreshed = view.clone();
        refreshed.review = Arc::new(crate::demo().unwrap());
        assert!(pending.for_frame(&refreshed).is_none());

        drop(commit);
        assert!(!pending.active());
        assert!(pending.for_frame(&view).is_none());
    }
}

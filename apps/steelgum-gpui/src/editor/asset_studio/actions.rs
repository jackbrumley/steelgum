//! Opening the Asset Studio, listing the project's models, choosing the
//! asset and clip, loading the live subject and inspecting the base.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use gpui::Context;
use serde_json::json;
use steelgum::look::AssetLook;

use super::{Catalog, Inspection, Listing, Placement, Subject};
use crate::editor::ReviewWindow;
use crate::editor::workspace::Tool;
use crate::studio::live::orbit::OrbitCamera;
use crate::studio::live::{ClipChoice, LiveSubject};
use steelgum_platform::error_chain::ErrorChain;

impl ReviewWindow {
    pub(in crate::editor) fn studio_project_root(&self) -> Result<PathBuf> {
        self.project
            .source
            .as_ref()
            .map(|(root, _)| root.clone())
            .context("Open a project to browse its assets.")
    }

    /// Show the Asset Studio and list the project's models.
    pub(in crate::editor) fn open_asset_studio(&mut self, cx: &mut Context<Self>) {
        self.menu_open = true;
        if self.expanded_tool != Some(Tool::AssetStudio) {
            self.expand_tool(Some(Tool::AssetStudio));
        }
        if matches!(self.studio.listing, Listing::NotListed) {
            self.refresh_studio_catalog(cx);
        }
        cx.notify();
    }

    /// Drop what the studio showed of the previous project. The live view
    /// and its camera stay, and the next subject is framed.
    pub(in crate::editor) fn forget_studio_project(&mut self) {
        let root = self.studio_project_root().ok();
        let studio = &mut self.studio;
        // Opening another scene of the same project keeps the studio as it is.
        if studio.project == root {
            return;
        }
        studio.project = root;
        studio.playback = super::Playback::Paused;
        studio.listing = Listing::NotListed;
        studio.look = None;
        studio.look_file = None;
        studio.clip = None;
        studio.time = 0.;
        studio.subject = Subject::Empty;
        studio.joint = None;
        studio.inspection = Inspection::None;
        studio.thumbnails = super::Thumbnails::default();
        studio.placement = Placement::Frame;
    }

    pub(in crate::editor) fn asset_studio_visible(&self) -> bool {
        self.expanded_tool == Some(Tool::AssetStudio) && !self.projects.closed
    }

    /// List the project's models and clips again, then render missing thumbnails.
    pub(in crate::editor) fn refresh_studio_catalog(&mut self, cx: &mut Context<Self>) {
        let Ok(root) = self.studio_project_root() else {
            return;
        };
        if matches!(self.studio.listing, Listing::Scanning { .. }) {
            return;
        }
        self.studio.listing = Listing::Scanning { then_show: None };
        cx.spawn(async move |this, cx| {
            let scanned = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { Catalog::scan(&scanned) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .studio_project_root()
                    .is_ok_and(|current| current == root)
                {
                    let listed = Listing::Listed(
                        result.map_err(|error| ErrorChain(error.as_ref()).to_string()),
                    );
                    let then_show = match std::mem::replace(&mut view.studio.listing, listed) {
                        Listing::Scanning { then_show } => then_show,
                        Listing::NotListed | Listing::Listed(_) => None,
                    };
                    view.render_studio_thumbnails(cx);
                    if let Some(asset) = then_show
                        && let Err(error) = view.studio_select_asset(&asset, cx)
                    {
                        view.status = Some(ErrorChain(error.as_ref()).to_string());
                    }
                } else {
                    view.studio.listing = Listing::NotListed;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The listing, or why it is not available yet.
    pub(in crate::editor) fn studio_catalog(&self) -> Result<&Catalog> {
        match &self.studio.listing {
            Listing::Listed(Ok(catalog)) => Ok(catalog),
            Listing::Listed(Err(message)) => {
                bail!("The project's models could not be listed: {message}")
            }
            Listing::Scanning { .. } | Listing::NotListed => {
                bail!("The project's models are still being listed. Try again shortly.")
            }
        }
    }

    /// Open the studio on `asset`, now if the project's models are listed
    /// or as soon as they are. A person or agent choosing a model from the
    /// Assets panel before the studio was ever opened gets it shown.
    pub(in crate::editor) fn studio_show_asset(
        &mut self,
        asset: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.open_asset_studio(cx);
        match &mut self.studio.listing {
            Listing::Scanning { then_show } => {
                *then_show = Some(asset.to_owned());
                Ok(())
            }
            Listing::NotListed | Listing::Listed(_) => self.studio_select_asset(asset, cx),
        }
    }

    /// Show one model on its own: a skinned model with a clip and ground
    /// joints suggested, any other model as it is.
    pub(in crate::editor) fn studio_select_asset(
        &mut self,
        asset: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let catalog = self.studio_catalog()?;
        let entry = catalog
            .model(asset)
            .with_context(|| format!("{} is not a model in this project.", asset.display()))?;
        if let Some(message) = &entry.error {
            bail!("{} could not be read: {message}", asset.display());
        }
        let clip = entry
            .skinned
            .then(|| catalog.clips_for(asset).into_iter().next())
            .flatten();
        let joints = entry.ground_joints.clone();
        let name = asset.file_stem().map_or_else(
            || asset.display().to_string(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let studio = &mut self.studio;
        studio.look = Some(AssetLook::of(name, asset.to_owned()));
        studio.look_file = None;
        studio.clip = clip;
        studio.time = 0.;
        studio.joint = None;
        studio.contact_joints = joints.clone();
        studio.trail_joints = joints;
        self.inspect_studio_base(cx);
        self.reload_studio_subject(Placement::Frame, cx);
        Ok(())
    }

    pub(in crate::editor) fn studio_select_clip(
        &mut self,
        clip: Option<ClipChoice>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Some(clip) = &clip {
            ensure!(
                self.studio_catalog()?.duration(clip).is_some(),
                "{} is not a clip in this project.",
                clip.label()
            );
        }
        self.studio.clip = clip;
        self.studio.time = 0.;
        self.reload_studio_subject(Placement::Keep, cx);
        Ok(())
    }

    /// The look being viewed, or why there is none.
    pub(in crate::editor) fn studio_look(&mut self) -> Result<&mut AssetLook> {
        self.studio
            .look
            .as_mut()
            .context("Choose an asset in the Asset Studio first.")
    }

    /// Load the live subject for the current look, clip and followed joints
    /// in the background, placing the camera as `placement` says once it is ready.
    pub(in crate::editor) fn reload_studio_subject(
        &mut self,
        placement: Placement,
        cx: &mut Context<Self>,
    ) {
        self.set_studio_playing(false, cx);
        let Some(look) = self.studio.look.clone() else {
            self.studio.subject = Subject::Empty;
            cx.notify();
            return;
        };
        let root = match self.studio_project_root() {
            Ok(root) => root,
            Err(error) => {
                self.studio.subject = Subject::Failed(ErrorChain(error.as_ref()).to_string());
                cx.notify();
                return;
            }
        };
        self.studio.placement = placement;
        let clip = self.studio.clip.clone();
        let followed = self.studio.followed();
        self.studio.generation += 1;
        let generation = self.studio.generation;
        self.studio.subject = Subject::Loading { generation };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { LiveSubject::load(&root, &look, clip.as_ref(), &followed) })
                .await;
            let _ = this.update(cx, |view, cx| {
                let studio = &mut view.studio;
                if !matches!(studio.subject, Subject::Loading { generation: current } if current == generation) {
                    return;
                }
                match result {
                    Ok(subject) => {
                        let framed = || {
                            OrbitCamera::framing(
                                &subject.bounds(studio.display.travel()),
                                studio.viewport.aspect(),
                            )
                        };
                        match (studio.placement, studio.viewport.camera()) {
                            (Placement::Exact(camera), _) => studio.viewport.set_camera(camera),
                            (Placement::Keep, Some(_)) => {}
                            (Placement::Keep, None) | (Placement::Frame, _) => {
                                studio.viewport.set_camera(framed())
                            }
                        }
                        studio.time = studio.time.min(subject.clip.as_ref().map_or(0., |clip| clip.duration));
                        if studio.joint.as_deref().is_some_and(|joint| subject.joint(joint).is_err()) {
                            studio.joint = None;
                        }
                        studio.subject = Subject::Ready(Arc::new(subject));
                    }
                    Err(error) => {
                        studio.subject = Subject::Failed(ErrorChain(error.as_ref()).to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Frame the subject's whole motion, keeping the camera's angle.
    pub(in crate::editor) fn frame_studio_subject(&mut self) -> Result<()> {
        let studio = &self.studio;
        let subject = studio
            .ready()
            .context("The Asset Studio has no subject loaded yet.")?;
        let bounds = subject.bounds(studio.display.travel());
        let aspect = studio.viewport.aspect();
        let camera = match studio.viewport.camera() {
            Some(mut camera) => {
                camera.frame(&bounds, aspect);
                camera
            }
            None => OrbitCamera::framing(&bounds, aspect),
        };
        studio.viewport.set_camera(camera);
        Ok(())
    }

    /// Place the live camera at an orbit around the current target.
    pub(in crate::editor) fn orbit_studio_camera(
        &mut self,
        yaw: f32,
        pitch: f32,
        distance: Option<f32>,
    ) -> Result<()> {
        ensure!(
            yaw.is_finite() && (-90. ..=90.).contains(&pitch),
            "Give a finite yaw and a pitch within ±90 degrees."
        );
        let mut camera = self
            .studio
            .viewport
            .camera()
            .context("The Asset Studio has no subject loaded yet.")?;
        camera.yaw_degrees = yaw.rem_euclid(360.);
        camera.pitch_degrees = pitch;
        if let Some(distance) = distance {
            ensure!(
                distance.is_finite() && (0.01..=10_000.).contains(&distance),
                "distance must be 0.01 to 10000 metres."
            );
            camera.distance = distance;
        }
        self.studio.viewport.set_camera(camera);
        Ok(())
    }

    /// Mark a joint in the view, or clear the mark with `None`.
    pub(in crate::editor) fn studio_select_joint(&mut self, joint: Option<String>) -> Result<()> {
        if let Some(name) = &joint {
            self.studio
                .ready()
                .context("The Asset Studio has no subject loaded yet.")?
                .joint(name)?;
        }
        self.studio.joint = joint;
        Ok(())
    }

    /// Inspect the base asset in the background, as `steelgum_inspect_asset` does.
    fn inspect_studio_base(&mut self, cx: &mut Context<Self>) {
        let Some(base) = self.studio.look.as_ref().map(|look| look.base.clone()) else {
            self.studio.inspection = Inspection::None;
            return;
        };
        let Ok(root) = self.studio_project_root() else {
            return;
        };
        self.studio.inspection = Inspection::Loading(base.clone());
        cx.spawn(async move |this, cx| {
            let asset = base.clone();
            let result = cx
                .background_executor()
                .spawn(async move { crate::studio::inspect::call(&root, json!({"asset": asset})) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if !matches!(&view.studio.inspection, Inspection::Loading(path) if *path == base) {
                    return;
                }
                view.studio.inspection = match result {
                    Ok(report) => Inspection::Ready(Arc::new(report)),
                    Err(error) => Inspection::Failed(ErrorChain(error.as_ref()).to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

//! What the Animation panel's commands do: choose assets and clips,
//! render the frames in the background, and play them back.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{Context, Image, ImageFormat};
use serde_json::Value;

use super::{Catalog, ClipChoice, Display, Overlay, PLAYBACK_TICK, Rendered, SPEED_RANGE};
use crate::editor::ReviewWindow;
use crate::editor::workspace::Tool;

/// Render the frames for `request` and load them for display.
fn render(root: &Path, state: &Path, request: Value) -> Result<Rendered> {
    let directory = crate::editor::capture_directory(state, root)?;
    let report = crate::studio::animation::strip(root, &directory, request)?;
    let mut times = Vec::new();
    let mut images = Vec::new();
    for frame in report["images"]
        .as_array()
        .context("The strip listed no frames")?
    {
        let path = frame["png_path"].as_str().context("A frame has no path")?;
        let bytes = std::fs::read(path).with_context(|| format!("Could not read {path}"))?;
        images.push(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
        times.push(frame["time"].as_f64().context("A frame has no time")? as f32);
    }
    Ok(Rendered {
        times,
        images,
        contacts: serde_json::from_value(report["contacts"].clone())
            .context("The strip reported contacts in an unexpected form")?,
    })
}

impl ReviewWindow {
    fn project_root(&self) -> Result<PathBuf> {
        self.project
            .source
            .as_ref()
            .map(|(root, _)| root.clone())
            .context("Open a project to view its animations.")
    }

    /// Show the Animation panel and read the project's models and clips.
    pub(in crate::editor) fn open_animation(&mut self, cx: &mut Context<Self>) {
        self.menu_open = true;
        if self.expanded_tool != Some(Tool::Animation) {
            self.expand_tool(Some(Tool::Animation));
        }
        if self.animation.catalog.is_none() {
            self.refresh_animation_catalog(cx);
        }
        cx.notify();
    }

    pub(in crate::editor) fn animation_visible(&self) -> bool {
        self.expanded_tool == Some(Tool::Animation) && !self.projects.closed
    }

    pub(in crate::editor) fn refresh_animation_catalog(&mut self, cx: &mut Context<Self>) {
        let Ok(root) = self.project_root() else {
            return;
        };
        if self.animation.scanning {
            return;
        }
        self.animation.scanning = true;
        cx.spawn(async move |this, cx| {
            let scanned = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { Catalog::scan(&scanned) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.animation.scanning = false;
                if view
                    .project_root()
                    .is_ok_and(|current| current == root)
                {
                    view.animation.catalog = Some(result.map_err(|error| format!("{error:#}")));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Choose the asset whose skeleton plays the clip, with a clip and joints suggested for it.
    pub(in crate::editor) fn animation_select_asset(
        &mut self,
        asset: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let catalog = self.loaded_catalog()?;
        let entry = catalog
            .model(asset)
            .with_context(|| format!("{} is not a model in this project.", asset.display()))?;
        if let Some(error) = &entry.error {
            bail!("{} could not be read: {error}", asset.display());
        }
        ensure!(
            entry.skinned,
            "{} has no skin, so no clip can play on it.",
            asset.display()
        );
        let joints = entry.ground_joints.clone();
        let clip = entry
            .animations
            .first()
            .map(|(name, _)| ClipChoice::Animation {
                asset: asset.to_owned(),
                name: name.clone(),
            })
            .or_else(|| {
                catalog
                    .clips
                    .iter()
                    .find(|clip| clip.skeleton == asset)
                    .map(|clip| ClipChoice::File(clip.path.clone()))
            });
        let viewer = &mut self.animation;
        viewer.asset = Some(asset.to_owned());
        viewer.extras.retain(|extra| extra != asset);
        viewer.contact_joints = joints.clone();
        viewer.trail_joints = joints;
        if viewer.clip.is_none() || clip.is_some() {
            viewer.clip = clip;
        }
        self.rerender_animation(cx);
        Ok(())
    }

    /// Add or remove another asset bound to the same skeleton, such as clothing.
    pub(in crate::editor) fn animation_toggle_extra(
        &mut self,
        asset: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let catalog = self.loaded_catalog()?;
        ensure!(
            catalog
                .model(asset)
                .is_some_and(|entry| entry.error.is_none()),
            "{} is not a readable model in this project.",
            asset.display()
        );
        let viewer = &mut self.animation;
        ensure!(
            viewer.asset.as_deref() != Some(asset),
            "{} is the main asset already.",
            asset.display()
        );
        if let Some(index) = viewer.extras.iter().position(|extra| extra == asset) {
            viewer.extras.remove(index);
        } else {
            viewer.extras.push(asset.to_owned());
        }
        self.rerender_animation(cx);
        Ok(())
    }

    pub(in crate::editor) fn animation_select_clip(
        &mut self,
        clip: ClipChoice,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let catalog = self.loaded_catalog()?;
        ensure!(
            catalog.duration(&clip).is_some(),
            "{} is not a clip in this project.",
            clip.label()
        );
        self.animation.clip = Some(clip);
        self.animation.time = 0.;
        self.rerender_animation(cx);
        Ok(())
    }

    pub(in crate::editor) fn animation_set_display(
        &mut self,
        display: Display,
        cx: &mut Context<Self>,
    ) {
        if self.animation.display != display {
            self.animation.display = display;
            self.rerender_animation(cx);
        }
    }

    pub(in crate::editor) fn animation_toggle_overlay(
        &mut self,
        overlay: Overlay,
        cx: &mut Context<Self>,
    ) {
        let overlays = &mut self.animation.overlays;
        if let Some(index) = overlays.iter().position(|shown| *shown == overlay) {
            overlays.remove(index);
        } else {
            overlays.push(overlay);
        }
        self.rerender_animation(cx);
    }

    /// Set the free camera's orbit and switch to it.
    pub(in crate::editor) fn animation_orbit(
        &mut self,
        yaw: f32,
        pitch: f32,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            yaw.is_finite() && (-89. ..=89.).contains(&pitch),
            "Give a finite yaw and a pitch within ±89 degrees."
        );
        self.animation.yaw = yaw.rem_euclid(360.);
        self.animation.pitch = pitch;
        self.animation.display = Display::Free;
        self.rerender_animation(cx);
        Ok(())
    }

    pub(in crate::editor) fn animation_set_joints(
        &mut self,
        contacts: Option<Vec<String>>,
        trails: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(contacts) = contacts {
            self.animation.contact_joints = contacts;
        }
        if let Some(trails) = trails {
            self.animation.trail_joints = trails;
        }
        self.rerender_animation(cx);
    }

    fn loaded_catalog(&self) -> Result<&Catalog> {
        match &self.animation.catalog {
            Some(Ok(catalog)) => Ok(catalog),
            Some(Err(error)) => bail!("The project's models could not be listed: {error}"),
            None => bail!("The project's models are still being listed. Try again shortly."),
        }
    }

    /// Render the frames again for the current settings; a newer render replaces an older one.
    fn rerender_animation(&mut self, cx: &mut Context<Self>) {
        self.set_animation_playing(false, cx);
        let viewer = &mut self.animation;
        viewer.error = None;
        let (Some(clip), Some(Ok(catalog))) = (&viewer.clip, &viewer.catalog) else {
            cx.notify();
            return;
        };
        let request = catalog
            .duration(clip)
            .with_context(|| format!("{} is no longer in this project.", clip.label()))
            .and_then(|duration| viewer.request(duration));
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                viewer.error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        let (root, state) = match self.project_root().and_then(|root| {
            Ok((
                root,
                crate::editor::state_directory()
                    .context("No Steelgum state directory is available")?,
            ))
        }) {
            Ok(paths) => paths,
            Err(error) => {
                self.animation.error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        self.animation.generation += 1;
        let generation = self.animation.generation;
        self.animation.rendering = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { render(&root, &state, request) })
                .await;
            let _ = this.update(cx, |view, cx| {
                let viewer = &mut view.animation;
                if viewer.generation != generation {
                    return;
                }
                viewer.rendering = false;
                match result {
                    Ok(rendered) => {
                        viewer.time = viewer
                            .time
                            .min(rendered.times.last().copied().unwrap_or(0.));
                        viewer.rendered = Some(rendered);
                    }
                    Err(error) => viewer.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::editor) fn set_animation_playing(
        &mut self,
        playing: bool,
        cx: &mut Context<Self>,
    ) {
        let viewer = &mut self.animation;
        viewer.playing = playing && viewer.rendered.is_some();
        if !viewer.playing {
            viewer.ticker = None;
            cx.notify();
            return;
        }
        if viewer.time >= viewer.duration() {
            viewer.time = 0.;
        }
        viewer.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PLAYBACK_TICK).await;
                let Ok(playing) = this.update(cx, |view, cx| {
                    let speed = view.animation.speed;
                    view.animation.advance(PLAYBACK_TICK.as_secs_f32() * speed);
                    cx.notify();
                    view.animation.playing
                }) else {
                    break;
                };
                if !playing {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(in crate::editor) fn animation_seek(
        &mut self,
        time: f32,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            time.is_finite() && time >= 0.,
            "time must be seconds, 0 or more."
        );
        self.animation.time = time.min(self.animation.duration());
        cx.notify();
        Ok(())
    }

    /// Move one rendered frame forward or back, pausing playback.
    pub(in crate::editor) fn animation_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.set_animation_playing(false, cx);
        let viewer = &mut self.animation;
        let (Some(rendered), Some(frame)) = (&viewer.rendered, viewer.frame()) else {
            return;
        };
        let last = rendered.times.len() - 1;
        let next = match (forward, viewer.looping) {
            (true, true) if frame == last => 0,
            (false, true) if frame == 0 => last,
            (true, _) => (frame + 1).min(last),
            (false, _) => frame.saturating_sub(1),
        };
        viewer.time = rendered.times[next];
        cx.notify();
    }

    pub(in crate::editor) fn animation_set_speed(
        &mut self,
        speed: f32,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            SPEED_RANGE.contains(&speed),
            "speed must be from {} to {}.",
            SPEED_RANGE.start(),
            SPEED_RANGE.end()
        );
        self.animation.speed = speed;
        cx.notify();
        Ok(())
    }
}

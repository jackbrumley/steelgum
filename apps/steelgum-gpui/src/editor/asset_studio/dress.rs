//! Dressing the base: layers bound to its skeleton by joint name,
//! attachments on joints, the overlays and clearance shown, and saving or
//! opening the result as a `steelgum.asset-look` document.

use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use gpui::Context;
use steelgum::look::{self, LookAttachment, LookLayer, LookOffset};

use super::catalog::fits_skeleton;
use super::{Display, GAP_RANGE, Overlay, Placement};
use crate::editor::ReviewWindow;

/// Add a layer to `layers` or remove it, keeping the order of the others.
fn toggle(layers: &mut Vec<LookLayer>, path: &Path) -> bool {
    match layers.iter().position(|layer| layer.path == path) {
        Some(index) => {
            layers.remove(index);
            false
        }
        None => {
            layers.push(LookLayer {
                path: path.to_owned(),
                hide_joints: Vec::new(),
            });
            true
        }
    }
}

/// Put an attachment in `attachments`, replacing one with the same ID.
fn place(attachments: &mut Vec<LookAttachment>, attachment: LookAttachment) {
    match attachments
        .iter_mut()
        .find(|other| other.id == attachment.id)
    {
        Some(existing) => *existing = attachment,
        None => attachments.push(attachment),
    }
}

impl ReviewWindow {
    /// Wear or take off a skinned layer on the base skeleton.
    pub(in crate::editor) fn studio_toggle_layer(
        &mut self,
        asset: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let look = self
            .studio
            .look
            .as_ref()
            .context("Choose an asset in the Asset Studio first.")?;
        ensure!(
            look.base != asset,
            "{} is the base already.",
            asset.display()
        );
        if !look.layers.iter().any(|layer| layer.path == asset) {
            let catalog = self.studio_catalog()?;
            let model = |path: &Path| {
                catalog
                    .model(path)
                    .with_context(|| format!("{} is not a model in this project.", path.display()))
            };
            fits_skeleton(model(asset)?, model(&look.base)?).map_err(anyhow::Error::msg)?;
        }
        let look = self.studio_look()?;
        if toggle(&mut look.layers, asset) {
            ensure!(
                look.layers.len() <= look::MAX_LAYERS,
                "A look holds at most {} layers.",
                look::MAX_LAYERS
            );
        }
        self.reload_studio_subject(Placement::Keep, cx);
        Ok(())
    }

    /// Hide the triangles of the base or a layer that lie wholly on `joints`.
    pub(in crate::editor) fn studio_hide_joints(
        &mut self,
        asset: &Path,
        joints: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let look = self.studio_look()?;
        if look.base == asset {
            look.hide_joints = joints;
        } else {
            let layer = look
                .layers
                .iter_mut()
                .find(|layer| layer.path == asset)
                .with_context(|| format!("{} is not the base or a layer.", asset.display()))?;
            layer.hide_joints = joints;
        }
        self.reload_studio_subject(Placement::Keep, cx);
        Ok(())
    }

    /// Put a model on a joint, or move the attachment with the same ID.
    pub(in crate::editor) fn studio_attach(
        &mut self,
        attachment: LookAttachment,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let catalog = self.studio_catalog()?;
        let readable = attachment
            .asset
            .extension()
            .is_some_and(|extension| extension == "json")
            || catalog
                .model(&attachment.asset)
                .is_some_and(|entry| entry.error.is_none());
        ensure!(
            readable,
            "{} is not a readable model in this project.",
            attachment.asset.display()
        );
        if let Some(subject) = self.studio.ready() {
            subject
                .joint(&attachment.joint)
                .with_context(|| format!("Attachment {}", attachment.id))?;
        }
        let look = self.studio_look()?;
        place(&mut look.attachments, attachment);
        ensure!(
            look.attachments.len() <= look::MAX_ATTACHMENTS,
            "A look holds at most {} attachments.",
            look::MAX_ATTACHMENTS
        );
        self.reload_studio_subject(Placement::Keep, cx);
        Ok(())
    }

    pub(in crate::editor) fn studio_detach(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let look = self.studio_look()?;
        let index = look
            .attachments
            .iter()
            .position(|attachment| attachment.id == id)
            .with_context(|| format!("The look has no attachment {id}."))?;
        look.attachments.remove(index);
        self.reload_studio_subject(Placement::Keep, cx);
        Ok(())
    }

    pub(in crate::editor) fn studio_set_display(
        &mut self,
        display: Display,
        cx: &mut Context<Self>,
    ) {
        self.studio.display = display;
        cx.notify();
    }

    /// Show or hide an overlay. Trails and contacts follow joints the
    /// subject must load, so toggling them loads it again.
    pub(in crate::editor) fn studio_toggle_overlay(
        &mut self,
        overlay: Overlay,
        cx: &mut Context<Self>,
    ) {
        let overlays = &mut self.studio.overlays;
        match overlays.iter().position(|shown| *shown == overlay) {
            Some(index) => {
                overlays.remove(index);
            }
            None => overlays.push(overlay),
        }
        if matches!(overlay, Overlay::Trails | Overlay::Contacts) && self.studio.clip.is_some() {
            self.reload_studio_subject(Placement::Keep, cx);
        }
        cx.notify();
    }

    pub(in crate::editor) fn studio_set_joints(
        &mut self,
        contacts: Option<Vec<String>>,
        trails: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(contacts) = contacts {
            self.studio.contact_joints = contacts;
        }
        if let Some(trails) = trails {
            self.studio.trail_joints = trails;
        }
        self.reload_studio_subject(Placement::Keep, cx);
    }

    /// Colour layer vertices that pass through the base or come within
    /// `gap` metres of it, or turn the colouring off with `None`.
    pub(in crate::editor) fn studio_set_clearance(
        &mut self,
        gap: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Some(gap) = gap {
            ensure!(
                gap.is_finite() && GAP_RANGE.contains(&gap),
                "gap must be from {} to {} metres.",
                GAP_RANGE.start(),
                GAP_RANGE.end()
            );
        }
        self.studio.clearance = gap;
        cx.notify();
        Ok(())
    }

    /// Save the look as `FOLDER/STEM.json` in the project's folder of looks.
    pub(in crate::editor) fn studio_save_look(
        &mut self,
        stem: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let root = self.studio_project_root()?;
        let look = self
            .studio
            .look
            .clone()
            .context("Choose an asset in the Asset Studio first.")?;
        let receipt = look::save(&root, stem, &look)?;
        self.status = Some(format!(
            "{} {}",
            if receipt.created { "Saved" } else { "Updated" },
            receipt.path.display()
        ));
        self.studio.look_file = Some(receipt.path);
        cx.notify();
        Ok(())
    }

    /// Open a saved look and show it.
    pub(in crate::editor) fn studio_open_look(
        &mut self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let root = self.studio_project_root()?;
        let opened = look::load(&root, path)?;
        if opened.base.as_os_str().is_empty() {
            bail!("{} names no base asset.", path.display());
        }
        self.studio.look = Some(opened);
        self.studio.look_file = Some(path.to_owned());
        self.studio.joint = None;
        self.reload_studio_subject(Placement::Frame, cx);
        Ok(())
    }
}

/// An attachment from command arguments, with the offset parts not given left at rest.
pub(in crate::editor) fn attachment(
    id: String,
    asset: std::path::PathBuf,
    joint: String,
    translation: Option<[f32; 3]>,
    rotation_degrees: Option<[f32; 3]>,
    scale: Option<f32>,
) -> LookAttachment {
    let rest = LookOffset::default();
    LookAttachment {
        id,
        asset,
        joint,
        offset: LookOffset {
            translation: translation.unwrap_or(rest.translation),
            rotation_degrees: rotation_degrees.unwrap_or(rest.rotation_degrees),
            scale: scale.unwrap_or(rest.scale),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_toggle_and_attachments_replace_by_id() {
        let mut layers = Vec::new();
        assert!(toggle(&mut layers, Path::new("coat.glb")));
        assert!(toggle(&mut layers, Path::new("boots.glb")));
        assert!(!toggle(&mut layers, Path::new("coat.glb")));
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].path, Path::new("boots.glb"));

        let mut attachments = Vec::new();
        place(
            &mut attachments,
            attachment(
                "lamp".into(),
                "lamp.glb".into(),
                "hand_r".into(),
                None,
                None,
                None,
            ),
        );
        place(
            &mut attachments,
            attachment(
                "lamp".into(),
                "lamp.glb".into(),
                "hand_l".into(),
                Some([0., 0.1, 0.]),
                None,
                Some(2.),
            ),
        );
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].joint, "hand_l");
        assert_eq!(attachments[0].offset.translation, [0., 0.1, 0.]);
        assert_eq!(attachments[0].offset.rotation_degrees, [0.; 3]);
        assert_eq!(attachments[0].offset.scale, 2.);
    }
}

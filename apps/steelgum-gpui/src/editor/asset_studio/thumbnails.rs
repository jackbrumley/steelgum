//! Thumbnails for the Asset Studio's browser, rendered in the background
//! through `steelgum_render`'s job and cached by file fingerprint.
//!
//! A thumbnail is named by the SHA-256 of the model file, so an unchanged
//! model never renders twice and an edited one renders again. The cache
//! lives in the per-user state folder, outside the project.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui::{Context, Task};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::editor::ReviewWindow;
use steelgum_platform::error_chain::ErrorChain;

/// Bump when the thumbnail camera, lighting or size changes, so old images
/// are not reused. Version 3 faces the glTF front and draws glTF textures
/// under the studio's environment lighting.
const CACHE: &str = "asset-thumbnails-v3";
const SIZE: [u32; 2] = [160, 160];

/// One model's thumbnail.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) enum Thumbnail {
    Waiting,
    Ready(PathBuf),
    Failed(String),
}

#[derive(Default)]
pub(in crate::editor) struct Thumbnails {
    pub(in crate::editor) by_model: BTreeMap<PathBuf, Thumbnail>,
    /// The background task rendering the missing ones, while it runs.
    task: Option<Task<()>>,
}

impl Thumbnails {
    pub(in crate::editor) fn get(&self, model: &Path) -> Option<&Thumbnail> {
        self.by_model.get(model)
    }

    pub(in crate::editor) fn summary(&self) -> Value {
        let count = |wanted: fn(&Thumbnail) -> bool| {
            self.by_model
                .values()
                .filter(|thumbnail| wanted(thumbnail))
                .count()
        };
        json!({
            "ready": count(|thumbnail| matches!(thumbnail, Thumbnail::Ready(_))),
            "waiting": count(|thumbnail| matches!(thumbnail, Thumbnail::Waiting)),
            "failed": count(|thumbnail| matches!(thumbnail, Thumbnail::Failed(_))),
        })
    }
}

/// The cached thumbnail file for a model with these bytes.
fn cache_path(cache: &Path, bytes: &[u8]) -> PathBuf {
    cache.join(format!("{:x}.png", Sha256::digest(bytes)))
}

/// The cached thumbnail for `model`, rendering it first when the cache has none.
fn thumbnail(root: &Path, cache: &Path, model: &Path) -> Result<PathBuf> {
    let full = steelgum::project::resolve_project_path(root, model)?;
    let bytes =
        std::fs::read(&full).with_context(|| format!("Could not read {}", full.display()))?;
    let path = cache_path(cache, &bytes);
    if path.is_file() {
        return Ok(path);
    }
    let work = cache.join("work");
    let report = crate::studio::render_into(
        root,
        &work,
        json!({
            "path": model,
            "views": [{"name": "thumbnail", "orbit": {
                "yaw_degrees": crate::studio::live::orbit::DEFAULT_YAW,
                "pitch_degrees": crate::studio::live::orbit::DEFAULT_PITCH,
            }}],
            "size": SIZE,
        }),
    )?;
    let rendered = report["captures"][0]["png_path"]
        .as_str()
        .context("The render saved no thumbnail")?;
    std::fs::copy(rendered, &path)
        .with_context(|| format!("Could not cache the thumbnail at {}", path.display()))?;
    Ok(path)
}

impl ReviewWindow {
    /// Render the listed models' missing thumbnails one at a time in the background.
    pub(in crate::editor) fn render_studio_thumbnails(&mut self, cx: &mut Context<Self>) {
        let (Ok(root), Some(state)) = (self.studio_project_root(), crate::user_dirs::state())
        else {
            self.status =
                Some("Thumbnails need an open project and a Steelgum state folder.".into());
            return;
        };
        let Some(catalog) = self.studio.catalog() else {
            return;
        };
        let models: Vec<PathBuf> = catalog
            .models
            .iter()
            .filter(|model| model.error.is_none())
            .map(|model| model.path.clone())
            .collect();
        let thumbnails = &mut self.studio.thumbnails;
        thumbnails.by_model = models
            .iter()
            .map(|model| (model.clone(), Thumbnail::Waiting))
            .collect();
        let cache = state.join(CACHE);
        thumbnails.task = Some(cx.spawn(async move |this, cx| {
            for model in models {
                let (root, cache, asked) = (root.clone(), cache.clone(), model.clone());
                let result = cx
                    .background_executor()
                    .spawn(async move { thumbnail(&root, &cache, &asked) })
                    .await;
                let shown = match result {
                    Ok(path) => Thumbnail::Ready(path),
                    Err(error) => Thumbnail::Failed(ErrorChain(error.as_ref()).to_string()),
                };
                let applied = this.update(cx, |view, cx| {
                    view.studio.thumbnails.by_model.insert(model, shown);
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_named_by_the_model_bytes() {
        let cache = Path::new("cache");
        let first = cache_path(cache, b"glTF one");
        assert_eq!(first, cache_path(cache, b"glTF one"));
        assert_ne!(first, cache_path(cache, b"glTF two"));
        assert_eq!(
            first.extension().and_then(|extension| extension.to_str()),
            Some("png")
        );
        let mut thumbnails = Thumbnails::default();
        thumbnails
            .by_model
            .insert("a.glb".into(), Thumbnail::Ready(first));
        thumbnails
            .by_model
            .insert("b.glb".into(), Thumbnail::Failed("broken".into()));
        assert_eq!(
            thumbnails.summary(),
            json!({"ready": 1, "waiting": 0, "failed": 1})
        );
    }
}

//! Which clip the Asset Studio plays, as people and agents name it.

use std::path::PathBuf;

use anyhow::{Result, ensure};
use serde_json::{Value, json};

/// A clip file, or an animation stored in a GLB, written `MODEL.glb#NAME`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClipChoice {
    File(PathBuf),
    Animation { asset: PathBuf, name: String },
}

impl ClipChoice {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        if let Some((asset, name)) = text.rsplit_once('#') {
            ensure!(
                !name.is_empty() && (asset.ends_with(".glb") || asset.ends_with(".gltf")),
                "Name a GLB animation as MODEL.glb#NAME"
            );
            return Ok(Self::Animation {
                asset: asset.into(),
                name: name.to_owned(),
            });
        }
        ensure!(
            text.ends_with(steelgum::animation::CLIP_EXTENSION),
            "Name a clip as PATH.clip.json or MODEL.glb#NAME"
        );
        Ok(Self::File(text.into()))
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::Animation { asset, name } => format!("{}#{name}", asset.display()),
        }
    }

    /// The clip source of a `steelgum_render` pose or an animation strip.
    pub(crate) fn request(&self) -> Value {
        match self {
            Self::File(path) => json!({"file": path}),
            Self::Animation { asset, name } => json!({"animation": name, "asset": asset}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_files_and_glb_animations() {
        assert_eq!(
            ClipChoice::parse("models/hero.glb#Walk").unwrap(),
            ClipChoice::Animation {
                asset: "models/hero.glb".into(),
                name: "Walk".into()
            }
        );
        assert_eq!(
            ClipChoice::parse("clips/walk.clip.json").unwrap(),
            ClipChoice::File("clips/walk.clip.json".into())
        );
        assert!(ClipChoice::parse("walk.json").is_err());
        assert!(ClipChoice::parse("hero.glb#").is_err());
        let walk = ClipChoice::parse("models/hero.glb#Walk").unwrap();
        assert_eq!(walk.label(), "models/hero.glb#Walk");
        assert_eq!(walk.request()["animation"], "Walk");
    }
}

//! Steelgum animation clip files, version 1 (`NAME.clip.json`).
//!
//! ```json
//! {"format": "steelgum-clip", "version": 1,
//!  "skeleton": "assets/character.glb",
//!  "clip": {"name": "wave", "duration": 1.0,
//!    "joints": {"spine": {"rotation": {"times": [0, 1], "values": [[0, 0, 0, 1], [0, 0, 0.7071, 0.7071]]}}},
//!    "root_motion": {"translation": {"times": [0, 1], "values": [[0, 0, 0], [0, 0, 1.2]]}},
//!    "attachments": [{"name": "prop", "asset": "assets/prop.glb", "parent": "hand_r",
//!      "transform": {"translation": {"times": [0], "values": [[0, 0.05, 0.1]]}}}]}}
//! ```
//!
//! Joint curves are local, relative to the parent joint, as in glTF. The
//! skeleton is a project-relative GLB whose skin defines the joints; loading
//! a clip checks every joint it names against that skin. The `format` and
//! `version` fields leave room for a binary or glTF form later.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{AnimationError, Clip, Skeleton, invalid};
use steelgum_platform::error_chain::ErrorChain;

pub const CLIP_FORMAT: &str = "steelgum-clip";
pub const CLIP_VERSION: u32 = 1;
pub const CLIP_EXTENSION: &str = ".clip.json";
const MAX_CLIP_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClipFile {
    pub format: String,
    pub version: u32,
    /// Project-relative GLB whose skin the clip's joints belong to.
    pub skeleton: PathBuf,
    pub clip: Clip,
}

impl ClipFile {
    pub fn new(skeleton: PathBuf, clip: Clip) -> Self {
        Self {
            format: CLIP_FORMAT.to_owned(),
            version: CLIP_VERSION,
            skeleton,
            clip,
        }
    }

    /// Read a clip file and check its format, version and skeleton path.
    /// Check the clip against its skeleton with [`Clip::validate`].
    pub fn read(path: &Path) -> Result<Self, AnimationError> {
        let io = |source| AnimationError::Io {
            path: path.display().to_string(),
            source,
        };
        let size = std::fs::metadata(path).map_err(io)?.len();
        if size > MAX_CLIP_BYTES {
            return Err(invalid(format!(
                "{} is over {MAX_CLIP_BYTES} bytes",
                path.display()
            )));
        }
        let bytes = std::fs::read(path).map_err(io)?;
        Self::parse(&bytes)
            .map_err(|error| invalid(format!("{}: {}", path.display(), ErrorChain(&error))))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, AnimationError> {
        // Check the header first, so a newer file says so instead of failing on a new field.
        #[derive(Deserialize)]
        struct Header {
            format: Option<String>,
            version: Option<u32>,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|error| {
            invalid(format!(
                "not a Steelgum animation clip: {}",
                ErrorChain(&error)
            ))
        })?;
        if header.format.as_deref() != Some(CLIP_FORMAT) {
            return Err(invalid(format!(
                "not a Steelgum animation clip: format must be {CLIP_FORMAT:?}"
            )));
        }
        match header.version {
            Some(CLIP_VERSION) => {}
            Some(version) => {
                return Err(invalid(format!(
                    "animation clip version {version} is not supported; this Steelgum reads version {CLIP_VERSION}"
                )));
            }
            None => return Err(invalid("the animation clip has no version")),
        }
        let file: Self = serde_json::from_slice(bytes)
            .map_err(|error| invalid(format!("invalid animation clip: {}", ErrorChain(&error))))?;
        crate::project::validate_relative(&file.skeleton)
            .map_err(|error| invalid(format!("skeleton: {}", ErrorChain(&error))))?;
        Ok(file)
    }

    /// Check the clip against the skeleton its file names.
    pub fn validate(&self, skeleton: &Skeleton) -> Result<(), AnimationError> {
        self.clip.validate(skeleton)
    }

    pub fn to_json(&self) -> Result<String, AnimationError> {
        let mut text = serde_json::to_string(self).map_err(AnimationError::Write)?;
        text.push('\n');
        Ok(text)
    }
}

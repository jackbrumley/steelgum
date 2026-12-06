//! Steelgum animation clip files (`NAME.clip.json`), the registered kind
//! `steelgum.animation-clip` at version 2.
//!
//! ```json
//! {"kind": "steelgum.animation-clip", "version": 2,
//!  "uuid": "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f",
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
//! a clip checks every joint it names against that skin. A clip file keeps
//! its own UUID inside the file, so it needs no `.uid` sidecar.

use crate::kinds::TextLayout;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{AnimationError, Clip, Skeleton, invalid};
use crate::identity::Uuid;
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, MigrationContext, Problem, Scope,
    Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

pub const CLIP_VERSION: u32 = 2;
pub const CLIP_EXTENSION: &str = ".clip.json";
const MAX_CLIP_BYTES: u64 = 64 * 1024 * 1024;

/// A keyframed clip for the skeleton of one model.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipFile {
    /// Always `steelgum.animation-clip`.
    pub kind: String,
    pub version: u32,
    /// The clip file's identity. Tools mint it when they create the file,
    /// and it never changes.
    pub uuid: Uuid,
    /// Project-relative GLB whose skin the clip's joints belong to.
    pub skeleton: PathBuf,
    pub clip: Clip,
}

impl EngineKind for ClipFile {
    const ID: KindId = KindId::new("steelgum.animation-clip");
    const VERSION: u32 = CLIP_VERSION;
    const LABEL: &'static str = "Animation clip";
    const DESCRIPTION: &'static str = "Keyframed local joint curves, root motion and attachment tracks for the skeleton of one GLB, in a `NAME.clip.json` file anywhere in the project. Joint names must be on the skeleton's skin.";
    const LOCATION: Location = Location::Patterns(&["**/*.clip.json"]);
    const SCOPE: Scope = Scope::Authored;
    // Version 1 stored `"format": "steelgum-clip"` and `version`, but no `kind`.
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: migrate_v1_identity,
        }]
    }

    /// Model paths and every keyframe rule that needs no skeleton. The
    /// joint names wait for [`ClipFile::validate`], which has the skeleton.
    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        let mut problems = self.check_paths();
        if let Err(error) = self.clip.check_keyframes() {
            problems.push(Problem {
                pointer: "/clip".into(),
                message: ErrorChain(&error).to_string(),
            });
        }
        problems
    }

    /// A clip names no other file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

/// Version 2 replaces the `format` marker with the header and gives the
/// file its UUID, derived from the project UUID and the file's path.
fn migrate_v1_identity(value: &mut Value, context: &MigrationContext<'_>) -> Result<(), String> {
    const V1_FORMAT: &str = "steelgum-clip";
    let project = context.project()?;
    let object = value
        .as_object_mut()
        .ok_or("a clip file is a JSON object")?;
    match object.remove("format") {
        Some(Value::String(format)) if format == V1_FORMAT => {}
        other => {
            return Err(format!(
                "a version 1 clip has \"format\": {V1_FORMAT:?}, not {}",
                other.map_or("nothing".to_owned(), |found| found.to_string())
            ));
        }
    }
    let uuid = crate::identity::files::derive(project, context.document);
    object.insert("uuid".into(), json!(uuid));
    Ok(())
}

impl ClipFile {
    /// A new clip file with a new UUID.
    pub fn new(skeleton: PathBuf, clip: Clip) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: CLIP_VERSION,
            uuid: Uuid::mint(),
            skeleton,
            clip,
        }
    }

    /// Read a clip file and check its header and paths. Check the clip
    /// against its skeleton with [`Clip::validate`].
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

    /// Parse a clip file at the current version. An older file names the
    /// upgrade command; a newer one asks for a newer Steelgum.
    pub fn parse(bytes: &[u8]) -> Result<Self, AnimationError> {
        let value = crate::json_text::parse_value(bytes).map_err(|error| {
            invalid(format!(
                "not a Steelgum animation clip: {}",
                ErrorChain(&error)
            ))
        })?;
        // Check the header first, so a newer file says so instead of failing on a new field.
        crate::kinds::engine_kind::<Self>()
            .map_err(|error| invalid(ErrorChain(&error).to_string()))?
            .require_current(&value)
            .map_err(|error| invalid(ErrorChain(&error).to_string()))?;
        let file: Self = serde_json::from_value(value)
            .map_err(|error| invalid(format!("invalid animation clip: {}", ErrorChain(&error))))?;
        if let Some(problem) = file.check_paths().first() {
            return Err(invalid(problem.to_string()));
        }
        Ok(file)
    }

    /// Every model path the file names must be project-relative.
    fn check_paths(&self) -> Vec<Problem> {
        let attachments = self.clip.attachments.iter().enumerate().map(|(at, track)| {
            (
                format!("/clip/attachments/{at}/asset"),
                track.asset.as_path(),
            )
        });
        [("/skeleton".to_owned(), self.skeleton.as_path())]
            .into_iter()
            .chain(attachments)
            .filter_map(|(pointer, path)| {
                let error = crate::project::validate_relative(path).err()?;
                Some(Problem {
                    pointer,
                    message: ErrorChain(&error).to_string(),
                })
            })
            .collect()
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

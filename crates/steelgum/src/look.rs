//! Asset looks: a base model with skinned layers bound to its skeleton by
//! joint name and rigid attachments on its joints, for any game.
//!
//! A look is the data behind "this body, wearing these layers, holding or
//! carrying these items". The editor's Asset Studio builds and saves one,
//! and agents author the same file through `steelgum_edit_document`. It is
//! the registered document kind `steelgum.asset-look`: projects list a
//! folder of looks in `steelgum.json` `data_documents`, and [`save`]
//! declares `looks/` when a project has none yet.
//!
//! Joint names cannot be checked here, because reading a model's skeleton
//! needs `steelgum-model`. The Asset Studio reports an unknown joint when
//! it loads the look.

use crate::kinds::TextLayout;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use glam::{EulerRot, Mat4, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::animation::Transform;
use crate::documents::{self, DocumentError, DocumentReceipt};
use crate::json_patch::PatchOp;
use crate::kinds::{
    EngineKind, FileBase, KindContext, KindId, Location, NamedFile, NamedFiles, Problem, Scope,
    Unheaded,
};
use crate::project::{MANIFEST_FILE, ProjectManifest, resolve_project_path};

pub const LOOK_VERSION: u32 = 1;
/// The folder [`save`] declares when the project lists no folder of looks.
pub const DEFAULT_FOLDER: &str = "looks";
/// The `data_documents` ID of the folder [`save`] declares.
pub const DEFAULT_DECLARATION: &str = "asset-looks";
/// Layers worn over the base; the base and its layers stay within the
/// posed render limit of 16 assets.
pub const MAX_LAYERS: usize = 15;
pub const MAX_ATTACHMENTS: usize = 32;
const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.001..=1000.;

/// A base model, the skinned layers worn over it and the attachments on its joints.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetLook {
    /// Always `steelgum.asset-look`: looks carry the file header from
    /// version 1.
    pub kind: String,
    pub version: u32,
    /// Display name on one line.
    #[schemars(length(min = 1, max = crate::MAX_DISPLAY_NAME_LENGTH))]
    pub name: String,
    /// The project-relative `.glb` or `.gltf` model the look is built on.
    /// When it has a skin, that skin is the skeleton every layer and
    /// attachment binds to.
    pub base: PathBuf,
    /// Leave out the base's triangles that lie wholly on these joints, such
    /// as skin a layer covers, as a game hides a covered surface.
    #[serde(default)]
    pub hide_joints: Vec<String>,
    /// Skinned models worn over the base, in drawing order, bound to the
    /// base skeleton by joint name.
    #[serde(default)]
    #[schemars(length(max = MAX_LAYERS))]
    pub layers: Vec<LookLayer>,
    /// Rigid models placed on joints of the base skeleton.
    #[serde(default)]
    #[schemars(length(max = MAX_ATTACHMENTS))]
    pub attachments: Vec<LookAttachment>,
}

/// One skinned model worn over the base.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookLayer {
    /// The project-relative skinned `.glb` or `.gltf` model.
    pub path: PathBuf,
    /// Leave out this layer's triangles that lie wholly on these joints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide_joints: Vec<String>,
}

/// One rigid model that follows a joint.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookAttachment {
    /// Stable ID, unique in the look: lowercase letters, digits, `-` and `_`.
    #[schemars(length(min = 1))]
    pub id: String,
    /// The project-relative model: `.glb`, `.gltf` or a preview model `.json`.
    pub asset: PathBuf,
    /// The base skeleton's joint it follows, by name.
    #[schemars(length(min = 1))]
    pub joint: String,
    /// Where the model sits relative to the joint.
    #[serde(default)]
    pub offset: LookOffset,
}

/// A placement relative to a joint.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookOffset {
    /// Metres along the joint's own axes.
    #[serde(default)]
    pub translation: [f32; 3],
    /// Degrees about X, then Y, then Z, each about the axes the previous
    /// rotation left (intrinsic XYZ), as joint overrides use.
    #[serde(default)]
    pub rotation_degrees: [f32; 3],
    /// Uniform scale of the attached model.
    #[serde(default = "unit_scale")]
    #[schemars(range(min = 0.001, max = 1000))]
    pub scale: f32,
}

fn unit_scale() -> f32 {
    1.
}

impl Default for LookOffset {
    fn default() -> Self {
        Self {
            translation: [0.; 3],
            rotation_degrees: [0.; 3],
            scale: unit_scale(),
        }
    }
}

impl LookOffset {
    /// The offset as a local transform relative to the joint.
    pub fn transform(&self) -> Transform {
        let [x, y, z] = self.rotation_degrees.map(f32::to_radians);
        Transform {
            translation: Vec3::from_array(self.translation),
            rotation: Quat::from_euler(EulerRot::XYZ, x, y, z),
            scale: Vec3::splat(self.scale),
        }
    }

    /// The attachment's world matrix, given its joint's world matrix.
    pub fn world(&self, joint_world: Mat4) -> Mat4 {
        joint_world * self.transform().matrix()
    }

    fn is_valid(&self) -> bool {
        self.translation
            .iter()
            .chain(&self.rotation_degrees)
            .all(|value| value.is_finite())
            && SCALE_RANGE.contains(&self.scale)
    }
}

impl AssetLook {
    /// A look of the base alone.
    pub fn of(name: impl Into<String>, base: PathBuf) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: LOOK_VERSION,
            name: name.into(),
            base,
            hide_joints: Vec::new(),
            layers: Vec::new(),
            attachments: Vec::new(),
        }
    }

    /// Every model the look draws: the base, then its layers.
    pub fn skinned_paths(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.base.as_path())
            .chain(self.layers.iter().map(|layer| layer.path.as_path()))
    }

    fn problems(&self, root: &Path, named_files: NamedFiles) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut problem = |pointer: String, message: String| {
            problems.push(Problem { pointer, message });
        };
        if !crate::valid_name(&self.name) {
            problem(
                "/name".into(),
                format!(
                    "needs a display name of up to {} characters on one line",
                    crate::MAX_DISPLAY_NAME_LENGTH
                ),
            );
        }
        if let Err(message) = model_file(root, &self.base, &["glb", "gltf"], named_files) {
            problem("/base".into(), message);
        }
        if let Some(joint) = self.hide_joints.iter().position(String::is_empty) {
            problem(
                format!("/hide_joints/{joint}"),
                "joint names cannot be empty".into(),
            );
        }
        let mut worn = BTreeSet::from([self.base.as_path()]);
        for (index, layer) in self.layers.iter().enumerate() {
            let at = format!("/layers/{index}");
            if let Err(message) = model_file(root, &layer.path, &["glb", "gltf"], named_files) {
                problem(format!("{at}/path"), message);
            }
            if !worn.insert(layer.path.as_path()) {
                problem(
                    format!("{at}/path"),
                    format!("{} is already in the look", layer.path.display()),
                );
            }
            if let Some(joint) = layer.hide_joints.iter().position(String::is_empty) {
                problem(
                    format!("{at}/hide_joints/{joint}"),
                    "joint names cannot be empty".into(),
                );
            }
        }
        let mut ids = BTreeSet::new();
        for (index, attachment) in self.attachments.iter().enumerate() {
            let at = format!("/attachments/{index}");
            if !crate::identity::valid_label(&attachment.id) || !ids.insert(attachment.id.as_str())
            {
                problem(
                    format!("{at}/id"),
                    format!(
                        "{:?} must be unique and use only lowercase letters, digits, - and _",
                        attachment.id
                    ),
                );
            }
            if let Err(message) = model_file(
                root,
                &attachment.asset,
                &["glb", "gltf", "json"],
                named_files,
            ) {
                problem(format!("{at}/asset"), message);
            }
            if attachment.joint.is_empty() {
                problem(format!("{at}/joint"), "name the joint it follows".into());
            }
            if !attachment.offset.is_valid() {
                problem(
                    format!("{at}/offset"),
                    format!(
                        "needs finite numbers and a scale from {} to {}",
                        SCALE_RANGE.start(),
                        SCALE_RANGE.end()
                    ),
                );
            }
        }
        problems
    }
}

/// Check a model path's extension and that it stays inside the project.
/// With [`NamedFiles::Check`] the file must also exist; with
/// [`NamedFiles::Skip`] the disk is not read.
fn model_file(
    root: &Path,
    path: &Path,
    extensions: &[&str],
    named_files: NamedFiles,
) -> Result<(), String> {
    let extension = path.extension().and_then(|extension| extension.to_str());
    if !extension.is_some_and(|extension| extensions.contains(&extension)) {
        return Err(format!(
            "{} must be a .{} file",
            path.display(),
            extensions.join(", .")
        ));
    }
    let shown = |error: crate::project::ProjectError| {
        steelgum_platform::error_chain::ErrorChain(&error).to_string()
    };
    if named_files == NamedFiles::Skip {
        return crate::project::validate_relative(path).map_err(shown);
    }
    let resolved = resolve_project_path(root, path).map_err(shown)?;
    if !resolved.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    Ok(())
}

impl EngineKind for AssetLook {
    const ID: KindId = KindId::new("steelgum.asset-look");
    const VERSION: u32 = LOOK_VERSION;
    const LABEL: &'static str = "Asset look";
    const DESCRIPTION: &'static str = "A base model, skinned layers bound to its skeleton by joint name, and rigid attachments on its joints. The editor's Asset Studio shows, poses and saves looks.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        self.problems(context.root, context.named_files)
    }

    fn named_files(&self) -> Vec<NamedFile> {
        let mut files = vec![NamedFile::path(
            "/base".into(),
            self.base.clone(),
            FileBase::Project,
        )];
        for (index, layer) in self.layers.iter().enumerate() {
            files.push(NamedFile::path(
                format!("/layers/{index}/path"),
                layer.path.clone(),
                FileBase::Project,
            ));
        }
        for (index, attachment) in self.attachments.iter().enumerate() {
            files.push(NamedFile::path(
                format!("/attachments/{index}/asset"),
                attachment.asset.clone(),
                FileBase::Project,
            ));
        }
        files
    }
}

/// Read and check a look file.
pub fn load(root: &Path, path: &Path) -> Result<AssetLook, DocumentError> {
    let full = resolve_project_path(root, path)?;
    let text = std::fs::read_to_string(&full).map_err(|source| DocumentError::Io {
        path: path.to_owned(),
        source,
    })?;
    let value =
        crate::json_text::parse_value(text.as_bytes()).map_err(|source| DocumentError::Json {
            path: path.to_owned(),
            source,
        })?;
    let context = KindContext {
        root,
        document: path,
        named_files: crate::kinds::NamedFiles::Check,
    };
    crate::kinds::load::<AssetLook>(value, &context).map_err(|error| DocumentError::Kind {
        path: path.to_owned(),
        error,
    })
}

/// The folder the project declares for looks, if any.
pub fn folder(root: &Path) -> Result<Option<PathBuf>, DocumentError> {
    let manifest = ProjectManifest::discover(root)?
        .ok_or_else(|| DocumentError::Invalid("the project's steelgum.json is missing".into()))?;
    Ok(manifest
        .data_documents
        .iter()
        .find(|declared| declared.kind == AssetLook::ID.as_str())
        .and_then(|declared| declared.folder.clone()))
}

/// Save `look` as `FOLDER/STEM.json` in the project's folder of looks,
/// creating the file or replacing every field of an existing one. A project
/// without a folder of looks gets [`DEFAULT_FOLDER`] declared first.
pub fn save(root: &Path, stem: &str, look: &AssetLook) -> Result<DocumentReceipt, DocumentError> {
    if !crate::identity::valid_label(stem) {
        return Err(DocumentError::Invalid(format!(
            "look file name {stem:?} must use only lowercase letters, digits, - and _"
        )));
    }
    let folder = match folder(root)? {
        Some(folder) => folder,
        None => declare_folder(root)?,
    };
    let folder = folder.to_str().ok_or_else(|| {
        DocumentError::Invalid(format!("{} is not valid UTF-8", folder.display()))
    })?;
    let name = format!(
        "{}/{stem}.json",
        folder.replace('\\', "/").trim_end_matches('/')
    );
    let value = serde_json::to_value(look).map_err(|error| {
        DocumentError::Invalid(format!(
            "could not write the look: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })?;
    match documents::read(root, &name) {
        Ok(current) => {
            let fields = value.as_object().ok_or_else(|| {
                DocumentError::Invalid("a look must serialise as an object".into())
            })?;
            // `add` replaces an existing field, so each field takes the new value.
            let patch: Vec<PatchOp> = fields
                .iter()
                .map(|(key, value)| PatchOp::Add {
                    path: format!("/{key}"),
                    value: value.clone(),
                })
                .collect();
            documents::edit(root, &name, Some(&current.sha256), None, &patch)
        }
        Err(DocumentError::Missing { .. }) => documents::edit(root, &name, None, Some(&value), &[]),
        Err(error) => Err(error),
    }
}

/// Declare [`DEFAULT_FOLDER`] as the project's folder of looks.
fn declare_folder(root: &Path) -> Result<PathBuf, DocumentError> {
    let manifest = documents::read(root, MANIFEST_FILE)?;
    let declaration = json!({
        "id": DEFAULT_DECLARATION,
        "label": "Asset looks",
        "folder": DEFAULT_FOLDER,
        "kind": AssetLook::ID.as_str(),
    });
    let operation = match manifest.node.get("data_documents") {
        Some(_) => PatchOp::Add {
            path: "/data_documents/-".into(),
            value: declaration,
        },
        None => PatchOp::Add {
            path: "/data_documents".into(),
            value: json!([declaration]),
        },
    };
    documents::edit(
        root,
        MANIFEST_FILE,
        Some(&manifest.sha256),
        None,
        &[operation],
    )?;
    Ok(PathBuf::from(DEFAULT_FOLDER))
}

#[cfg(test)]
mod tests;

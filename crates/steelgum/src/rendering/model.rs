//! Static triangle geometry baked from a game's visual assets, and the
//! preview model files that store it: the registered kind
//! `steelgum.preview-model`.
//!
//! Version 2 of a preview model file adds the file header and the file's
//! own `uuid`, its identity. Version 1 stored only `parts`.
//!
//! [`save_preview_model`] is how a tool writes one from its parts: it
//! creates the file with a minted UUID or replaces the geometry of the
//! revision the caller read, keeping the UUID, through the same checked
//! document edit as `steelgum_edit_document`.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::documents::{self, DocumentError, DocumentReceipt};
use crate::identity::Uuid;
use crate::json_patch::PatchOp;
use crate::kinds::{
    EngineKind, KindContext, Location, Migration, MigrationContext, NamedFile, Problem, Scope,
    TextLayout, Unheaded,
};

use super::material::{ImageRef, PbrMaterial};

const MAX_MODEL_BYTES: u64 = 4 * 1024 * 1024;
/// The only preview model file version this engine reads.
pub const PREVIEW_MODEL_VERSION: u32 = 2;
/// Where preview model files live: named `*.preview.json`, or any JSON
/// file in a `previews` folder.
pub const PREVIEW_MODEL_PATTERNS: &[&str] = &["**/*.preview.json", "**/previews/*.json"];

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelBinding {
    /// The UUID of the model file: a preview model, which stores it
    /// itself, or a `.glb` or `.gltf` file, which keeps it in its sidecar.
    #[schemars(extend("x-steelgum-ref" = "preview_model"))]
    pub asset: Uuid,
    /// The UUIDs of the objects in the scene the model is drawn in place of.
    #[schemars(extend("items" = {"type": "string", "format": "uuid", "minLength": 36, "maxLength": 36, "x-steelgum-ref": "object"}))]
    pub objects: Vec<Uuid>,
    /// Origin relative to the object's center, in fractions of its size.
    #[serde(default = "bottom_center")]
    pub anchor: [f32; 3],
}

impl ModelBinding {
    /// The model file this binding draws: a preview model, which stores
    /// its own UUID, or a `.glb` or `.gltf` file with a `.uid` sidecar.
    pub fn asset_path<'a>(
        &self,
        files: &'a crate::identity::project_files::ProjectFiles,
    ) -> Result<&'a Path, crate::identity::project_files::ProjectFileError> {
        files.path(self.asset)
    }
}

const fn bottom_center() -> [f32; 3] {
    [0., -0.5, 0.]
}

impl ModelBinding {
    /// The model's origin in the object's own axes, from the object's
    /// center: the anchor's fractions of `size`. A renderer turns it with
    /// the object, so the model turns with its box.
    pub fn offset(&self, size: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| self.anchor[axis] * size[axis])
    }
}

/// What kind of file a model binding's asset is. The file extension of
/// the file its UUID names decides it: every reader of a binding goes
/// through [`ModelFormat::of`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormat {
    /// A `.glb` or `.gltf` file, drawn at rest with its textures.
    Gltf,
    /// A baked preview model `.json` ([`StaticModel`]).
    Preview,
}

impl ModelFormat {
    pub fn of(asset: &Path) -> Result<Self, String> {
        match asset.extension().and_then(|extension| extension.to_str()) {
            Some("glb" | "gltf") => Ok(Self::Gltf),
            Some("json") => Ok(Self::Preview),
            _ => Err(format!(
                "{} is not a .glb, .gltf or preview model .json file",
                asset.display()
            )),
        }
    }
}

/// Triangle geometry to draw, read from a preview model file or built in memory.
pub struct StaticModel {
    pub parts: Vec<MeshPart>,
}

/// A preview model file.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewModel {
    kind: String,
    version: u32,
    /// The file's identity, which stays when the file moves.
    pub uuid: Uuid,
    pub parts: Vec<MeshPart>,
}

impl PreviewModel {
    /// A new preview model file a tool writes, with a minted UUID.
    pub fn new(parts: Vec<MeshPart>) -> Self {
        Self {
            kind: Self::ID.to_owned(),
            version: PREVIEW_MODEL_VERSION,
            uuid: Uuid::mint(),
            parts,
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.parts.is_empty() || !self.parts.iter().all(MeshPart::valid) {
            return Err("preview model has invalid triangle data".into());
        }
        for (index, part) in self.parts.iter().enumerate() {
            part.check_surface()
                .map_err(|reason| format!("preview model part {index}: {reason}"))?;
        }
        Ok(())
    }
}

impl EngineKind for PreviewModel {
    const ID: &'static str = "steelgum.preview-model";
    const VERSION: u32 = PREVIEW_MODEL_VERSION;
    const LABEL: &'static str = "Preview model";
    const DESCRIPTION: &'static str = "Static triangle geometry baked from a game's visual assets, drawn in place of scene objects that `rendering.scenes[].preview_models` name.";
    const LOCATION: Location = Location::Patterns(PREVIEW_MODEL_PATTERNS);
    const SCOPE: Scope = Scope::Authored;
    // Version 1 stored neither `kind` nor `version`.
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };
    // Megabytes of vertex arrays: indented, each index would take a line.
    const LAYOUT: TextLayout = TextLayout::Compact;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: upgrade_from_v1,
        }]
    }

    /// The geometry rules, and texture images named by file UUID: a path
    /// would break when the image moves. Render files Steelgum writes for
    /// one job are read with [`StaticModel::parse`], which takes paths.
    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        if let Err(message) = self.validate() {
            return vec![Problem {
                pointer: "/parts".to_owned(),
                message,
            }];
        }
        self.textures()
            .filter(|(_, image)| image.is_path())
            .map(|(pointer, _)| Problem {
                pointer,
                message: "a preview model in a project names each texture image by its file UUID: {\"kind\": \"asset\", \"file\": UUID}. Give the image a .uid sidecar with steelgum --adopt-files".into(),
            })
            .collect()
    }

    /// The texture images the parts' materials read, by file UUID.
    fn named_files(&self) -> Vec<NamedFile> {
        self.textures()
            .filter_map(|(pointer, image)| match image {
                ImageRef::Asset { file } => Some(NamedFile::uuid(format!("{pointer}/file"), *file)),
                ImageRef::File { .. } | ImageRef::Gltf { .. } => None,
            })
            .collect()
    }
}

impl PreviewModel {
    /// Every texture image of every part, with the JSON Pointer to it.
    fn textures(&self) -> impl Iterator<Item = (String, &ImageRef)> {
        self.parts.iter().enumerate().flat_map(|(index, part)| {
            part.material.iter().flat_map(move |material| {
                material.textures().map(move |(role, slot)| {
                    (
                        format!("/parts/{index}/material/{role}_texture/image"),
                        &slot.image,
                    )
                })
            })
        })
    }
}

/// Version 1 to 2: give the file the UUID derived from the project UUID
/// and its project-relative path, as every file's.
fn upgrade_from_v1(value: &mut Value, context: &MigrationContext<'_>) -> Result<(), String> {
    let project = context.project()?;
    let file = value
        .as_object_mut()
        .ok_or("the preview model is not a JSON object")?;
    let uuid = crate::identity::files::derive(project, context.document);
    file.insert("uuid".into(), Value::String(uuid.to_string()));
    Ok(())
}

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshPart {
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub positions: Vec<[f32; 3]>,
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub normals: Vec<[f32; 3]>,
    /// Linear RGBA vertex colours.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub roughness: f32,
    #[serde(default, serialize_with = "crate::json_text::stored_f32::value")]
    pub metallic: f32,
    /// Texture coordinates, one list per UV set with a pair per vertex.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "crate::json_text::stored_f32::array_lists"
    )]
    pub uvs: Vec<Vec<[f32; 2]>>,
    /// Unit tangents with the bitangent sign in `w`, required with a normal map.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::json_text::stored_f32::optional_arrays"
    )]
    pub tangents: Option<Vec<[f32; 4]>>,
    /// The full surface, for textured parts. Its `roughness` and `metallic`
    /// equal the part's own; vertex colours multiply its base colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<PbrMaterial>,
}

/// Create the preview model file `document`, a project-relative path its
/// name patterns match such as `assets/door.preview.json`, from `parts`, or
/// replace the parts of the revision with `expected_sha256`.
///
/// A new file gets its header and a minted UUIDv7; a replaced file keeps
/// its UUID. The whole document is checked as `steelgum.preview-model`
/// and must fit the 4 MiB [`StaticModel::read`] accepts. It is written
/// only if the file is still absent, or still the revision the caller read.
pub fn save_preview_model(
    root: &Path,
    document: &str,
    parts: &[MeshPart],
    expected_sha256: Option<&str>,
) -> Result<DocumentReceipt, DocumentError> {
    if documents::resolve(root, document)?.kind_id() != Some(PreviewModel::ID) {
        return Err(DocumentError::Invalid(format!(
            "{document} is not a preview model file. Name it NAME.preview.json, or put it in a previews folder"
        )));
    }
    let parts = serde_json::to_value(parts).map_err(|error| {
        DocumentError::Invalid(format!(
            "could not write the preview model's parts: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })?;
    let path = "/parts".to_owned();
    let operation = match expected_sha256 {
        Some(_) => PatchOp::Replace { path, value: parts },
        None => PatchOp::Add { path, value: parts },
    };
    let receipt = documents::plan(root, document, expected_sha256, None, &[operation])?;
    if receipt.after.len() as u64 > MAX_MODEL_BYTES {
        return Err(DocumentError::Invalid(format!(
            "{document} would be {} bytes, over the 4 MiB a preview model may hold. Split the geometry across several files or simplify it",
            receipt.after.len()
        )));
    }
    documents::commit(root, &receipt)?;
    Ok(receipt)
}

impl StaticModel {
    /// Read a preview model file at the current version. An older file is
    /// refused with an error naming the upgrade command.
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_MODEL_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MODEL_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "preview model exceeds 4 MiB",
            ));
        }
        Self::parse(&bytes)
    }

    /// Parse the text of a preview model file at the current version, with
    /// no size limit, such as a posed piece a tool wrote for one render job.
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let value = crate::json_text::parse_value(bytes)?;
        crate::kinds::engine_kind::<PreviewModel>()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
            .require_current(&value)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        // Geometry is large, so the header check above replaces a schema
        // check, and the typed rules below check the rest.
        let model: PreviewModel = serde_json::from_value(value)?;
        model.validate().map_err(invalid)?;
        Ok(Self { parts: model.parts })
    }
}

impl MeshPart {
    /// An untextured part coloured per vertex, with a plain surface: no UV
    /// sets, no tangents and no material. Code that builds geometry (floors,
    /// overlays, exported previews) uses this, so a new optional texture
    /// field does not break every caller.
    pub fn vertex_coloured(
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        colors: Vec<[f32; 4]>,
        indices: Vec<u32>,
        roughness: f32,
        metallic: f32,
    ) -> Self {
        Self {
            positions,
            normals,
            colors,
            indices,
            roughness,
            metallic,
            uvs: Vec::new(),
            tangents: None,
            material: None,
        }
    }

    /// The part's surface: its material, or a plain one from its factors.
    pub fn surface(&self) -> PbrMaterial {
        match &self.material {
            Some(material) => material.clone(),
            None => PbrMaterial::plain(self.roughness, self.metallic),
        }
    }

    /// Check the material, the UV sets its textures read and the tangents a
    /// normal map needs.
    pub fn check_surface(&self) -> Result<(), String> {
        let count = self.positions.len();
        if let Some(set) = self.uvs.iter().position(|uvs| uvs.len() != count) {
            return Err(format!("UV set {set} does not have one pair per vertex"));
        }
        if !self
            .uvs
            .iter()
            .flatten()
            .flatten()
            .all(|value| value.is_finite())
        {
            return Err("UVs must be finite".into());
        }
        if let Some(tangents) = &self.tangents
            && (tangents.len() != count
                || !tangents.iter().flatten().all(|value| value.is_finite()))
        {
            return Err("tangents need one finite value per vertex".into());
        }
        let Some(material) = &self.material else {
            return Ok(());
        };
        material.validate()?;
        if material.roughness != self.roughness || material.metallic != self.metallic {
            return Err("roughness and metallic must equal the material's".into());
        }
        for (role, slot) in material.textures() {
            if slot.uv_set as usize >= self.uvs.len() {
                return Err(format!(
                    "the {role} texture reads UV set {}, which the part does not have",
                    slot.uv_set
                ));
            }
        }
        if material.normal_texture.is_some() && self.tangents.is_none() {
            return Err("a normal map needs tangents".into());
        }
        Ok(())
    }

    fn valid(&self) -> bool {
        let count = self.positions.len();
        count > 0
            && self.normals.len() == count
            && self.colors.len() == count
            && !self.indices.is_empty()
            && self.indices.len().is_multiple_of(3)
            && self.indices.iter().all(|&index| (index as usize) < count)
            && self
                .positions
                .iter()
                .chain(&self.normals)
                .flatten()
                .all(|value| value.is_finite())
            && self
                .colors
                .iter()
                .flatten()
                .all(|value| (0. ..=1.).contains(value))
            && (0. ..=1.).contains(&self.roughness)
            && (0. ..=1.).contains(&self.metallic)
    }
}

#[cfg(test)]
#[path = "model_save_tests.rs"]
mod save_tests;

#[cfg(test)]
#[path = "model_texture_tests.rs"]
mod texture_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rendering::material::{ImageRef, TextureSlot};
    use steelgum_platform::error_chain::ErrorChain;

    const PARTS: &str = r#"[{"positions":[[0,0,0],[1,0,0],[0,1,0]],
        "normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],
        "indices":[0,1,2],"roughness":0.5}]"#;

    #[test]
    fn reads_only_the_current_version() {
        let current = format!(
            r#"{{"kind":"steelgum.preview-model","version":2,"uuid":"01900000-0000-7000-8000-0000000000f1","parts":{PARTS}}}"#
        );
        assert_eq!(
            StaticModel::parse(current.as_bytes()).unwrap().parts.len(),
            1
        );
        let older = format!(r#"{{"parts":{PARTS}}}"#);
        let error = StaticModel::parse(older.as_bytes()).err().unwrap();
        let message = ErrorChain(&error).to_string();
        assert!(message.contains(crate::kinds::UPGRADE_COMMAND), "{message}");
    }

    #[test]
    fn a_new_file_round_trips_with_a_minted_uuid() {
        let parts: Vec<MeshPart> = serde_json::from_str(PARTS).unwrap();
        let text = serde_json::to_vec(&PreviewModel::new(parts)).unwrap();
        assert_eq!(StaticModel::parse(&text).unwrap().parts.len(), 1);
    }

    #[test]
    fn the_upgrade_needs_the_project_uuid() {
        let kind = crate::kinds::engine_kind::<PreviewModel>().unwrap();
        let context = MigrationContext::without_project(Path::new("assets/door.preview.json"));
        let older: Value = serde_json::from_str(&format!(r#"{{"parts":{PARTS}}}"#)).unwrap();
        assert!(kind.upgrade(older, &context).is_err());
    }

    fn triangle() -> MeshPart {
        MeshPart::vertex_coloured(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![[0., 0., 1.]; 3],
            vec![[1.; 4]; 3],
            vec![0, 1, 2],
            0.5,
            0.,
        )
    }

    #[test]
    fn a_binding_names_its_format_by_extension_and_offsets_by_its_anchor() {
        assert_eq!(
            ModelFormat::of(Path::new("a/rifle.glb")),
            Ok(ModelFormat::Gltf)
        );
        assert_eq!(
            ModelFormat::of(Path::new("a/rifle.gltf")),
            Ok(ModelFormat::Gltf)
        );
        assert_eq!(
            ModelFormat::of(Path::new("a/rifle.preview.json")),
            Ok(ModelFormat::Preview)
        );
        for wrong in ["a/rifle.obj", "a/rifle"] {
            let reason = ModelFormat::of(Path::new(wrong)).unwrap_err();
            assert!(
                reason.contains(wrong) && reason.contains(".glb"),
                "{reason}"
            );
        }
        let binding: ModelBinding =
            serde_json::from_str(r#"{"asset":"01900000-0000-7000-8000-0000000000a1","objects":["01900000-0000-7000-8000-0000000000a2"]}"#).unwrap();
        assert_eq!(binding.offset([2., 4., 6.]), [0., -2., 0.]);
    }

    #[test]
    fn a_textured_part_needs_its_uv_set_and_tangents_for_a_normal_map() {
        let mut part = triangle();
        assert_eq!(part.surface(), PbrMaterial::plain(0.5, 0.));
        let mut material = PbrMaterial::plain(0.5, 0.);
        material.normal_texture = Some(TextureSlot {
            image: ImageRef::File {
                path: "n.png".into(),
            },
            uv_set: 1,
            transform: Default::default(),
            sampler: Default::default(),
        });
        part.material = Some(material);
        part.uvs = vec![vec![[0., 0.]; 3]];
        assert!(part.check_surface().unwrap_err().contains("UV set 1"));
        part.uvs.push(vec![[1., 1.]; 3]);
        assert!(part.check_surface().unwrap_err().contains("tangents"));
        part.tangents = Some(vec![[1., 0., 0., 1.]; 3]);
        part.check_surface().unwrap();
        part.roughness = 0.4;
        assert!(part.check_surface().unwrap_err().contains("roughness"));
        part.roughness = 0.5;
        part.uvs[0].pop();
        assert!(part.check_surface().unwrap_err().contains("UV set 0"));
    }
}

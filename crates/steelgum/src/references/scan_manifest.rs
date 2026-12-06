//! The definitions and references `steelgum.json` holds. References to
//! scenes, scene objects and preview model files store UUIDs; each is
//! reported with its target's label: a scene's path, an object's label in
//! its scene, a file's path.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::Collector;
use crate::Scene;
use crate::identity::Uuid;
use crate::identity::project_files::ProjectFiles;
use crate::project::ProjectManifest;
use crate::references::{IdKind, RefKind};
use crate::rendering::model::PreviewModel;

/// What the manifest names outside itself: the loaded scenes and the
/// files that store their own UUID, to report each target's label.
pub(super) struct ManifestTargets<'a> {
    pub(super) scenes: &'a BTreeMap<&'a Path, Scene>,
    pub(super) identified: Option<&'a ProjectFiles>,
}

impl ManifestTargets<'_> {
    /// The path of the loaded scene with this UUID.
    fn scene_path(&self, uuid: Uuid) -> Option<&Path> {
        (self.scenes.iter())
            .find(|(_, scene)| scene.uuid() == uuid)
            .map(|(path, _)| *path)
    }

    /// A reference to the scene `uuid`, labelled with its path.
    fn scene(&self, out: &mut Collector, uuid: Uuid, pointer: String, kind: RefKind) {
        let label = self.scene_path(uuid).map_or_else(
            || uuid.to_string(),
            |path| path.to_string_lossy().into_owned(),
        );
        out.identified(&label, uuid, pointer, kind, IdKind::Scene);
    }

    /// A reference to the object `uuid` of the scene `scene`, labelled
    /// with its label there.
    fn object(&self, out: &mut Collector, uuid: Uuid, pointer: String, kind: RefKind, scene: Uuid) {
        let path = self.scene_path(scene);
        let label = path
            .and_then(|path| self.scenes.get(path))
            .and_then(|scene| scene.label_of(uuid))
            .map_or_else(|| uuid.to_string(), str::to_owned);
        out.identified(&label, uuid, pointer, kind, IdKind::Object);
        let scenes: Vec<PathBuf> = path.into_iter().map(Path::to_owned).collect();
        out.scoped(&scenes);
    }

    /// A reference to the object `uuid` in whichever scene defines it.
    fn object_anywhere(&self, out: &mut Collector, uuid: Uuid, pointer: String, kind: RefKind) {
        let found =
            (self.scenes.iter()).find_map(|(path, scene)| Some((*path, scene.label_of(uuid)?)));
        let label = found.map_or_else(|| uuid.to_string(), |(_, label)| label.to_owned());
        out.identified(&label, uuid, pointer, kind, IdKind::Object);
        let scenes: Vec<PathBuf> = found.into_iter().map(|(path, _)| path.to_owned()).collect();
        out.scoped(&scenes);
    }

    /// A reference to the preview model file `uuid`, labelled with its path.
    fn preview_model(&self, out: &mut Collector, uuid: Uuid, pointer: String) {
        let path = (self.identified).and_then(|files| files.path(uuid).ok());
        let label = path.map_or_else(
            || uuid.to_string(),
            |path| path.to_string_lossy().into_owned(),
        );
        let kind = RefKind::PreviewModelAsset;
        out.identified(&label, uuid, pointer, kind, IdKind::PreviewModel);
    }

    /// The definition of every preview model file, with the UUID it stores.
    pub(super) fn preview_model_files(&self, out: &mut Collector<'_>) {
        let Some(files) = self.identified else {
            return;
        };
        let kind = <PreviewModel as crate::kinds::EngineKind>::ID.as_str();
        for (uuid, path) in files.of_kind(kind) {
            out.file_definition(path, uuid, RefKind::PreviewModelFile, IdKind::PreviewModel);
        }
    }
}

pub(super) fn manifest_references(
    manifest: &ProjectManifest,
    targets: &ManifestTargets<'_>,
    out: &mut Collector,
) {
    targets.scene(out, manifest.scene, "/scene".into(), RefKind::StartingScene);
    for (at, binding) in manifest.gameplay_bindings.iter().enumerate() {
        let base = format!("/gameplay_bindings/{at}");
        let kind = RefKind::GameplayBindingScene;
        targets.scene(out, binding.scene, format!("{base}/scene"), kind);
        out.value(
            &binding.role,
            format!("{base}/role"),
            RefKind::GameplayRoleDefinition,
            IdKind::GameplayRole,
        );
        // A role is unique per scene, so its definition carries the scene.
        let scenes: Vec<PathBuf> = (targets.scene_path(binding.scene).into_iter())
            .map(Path::to_owned)
            .collect();
        out.scoped(&scenes);
        let pointer = format!("{base}/object");
        let kind = RefKind::GameplayBindingObject;
        targets.object(out, binding.object, pointer, kind, binding.scene);
    }
    for (at, setting) in manifest.game_settings.iter().enumerate() {
        let pointer = format!("/game_settings/{at}/id");
        out.value(
            &setting.id,
            pointer,
            RefKind::GameSettingDefinition,
            IdKind::GameSetting,
        );
    }
    for (at, property) in manifest.object_properties.iter().enumerate() {
        let pointer = format!("/object_properties/{at}/id");
        let kind = RefKind::ObjectPropertyDefinition;
        out.value(&property.id, pointer, kind, IdKind::ObjectProperty);
    }
    for (at, action) in manifest.screen_actions.iter().enumerate() {
        let pointer = format!("/screen_actions/{at}/id");
        let kind = RefKind::ScreenActionDefinition;
        out.value(&action.id, pointer, kind, IdKind::ScreenAction);
    }
    screen_references(manifest, out);
    if let Some(input) = &manifest.input {
        input_references(input, out);
    }
    if let Some(rendering) = &manifest.rendering {
        rendering_references(rendering, targets, out);
    }
    for (at, document) in manifest.data_documents.iter().enumerate() {
        let base = format!("/data_documents/{at}");
        let kind = RefKind::DataDocumentDefinition;
        out.value(
            &document.id,
            format!("{base}/id"),
            kind,
            IdKind::DataDocument,
        );
        let paths = [("path", &document.path), ("folder", &document.folder)];
        for (field, path) in paths {
            if let Some(path) = path {
                let pointer = format!("{base}/{field}");
                out.path(path, pointer, RefKind::DataDocumentFile, IdKind::Asset);
            }
        }
    }
}

/// The label of the record a stored UUID names. The manifest loader has
/// checked that every reference resolves, so a miss reports the UUID itself.
fn label_of<'a>(records: impl IntoIterator<Item = (&'a str, Uuid)>, uuid: Uuid) -> String {
    records
        .into_iter()
        .find(|(_, record)| *record == uuid)
        .map_or_else(|| uuid.to_string(), |(label, _)| label.to_owned())
}

fn input_references(input: &crate::input::InputConfig, out: &mut Collector) {
    let contexts = || {
        input
            .contexts
            .iter()
            .map(|context| (context.id.as_str(), context.uuid))
    };
    for (at, context) in input.contexts.iter().enumerate() {
        let base = format!("/input/contexts/{at}");
        let kind = RefKind::InputContextDefinition;
        let pointer = format!("{base}/id");
        out.identified(
            &context.id,
            context.uuid,
            pointer,
            kind,
            IdKind::InputContext,
        );
        if let Some(parent) = context.parent {
            let kind = RefKind::InputContextParent;
            let label = label_of(contexts(), parent);
            let pointer = format!("{base}/parent");
            out.identified(&label, parent, pointer, kind, IdKind::InputContext);
        }
    }
    for (at, action) in input.actions.iter().enumerate() {
        let base = format!("/input/actions/{at}");
        let kind = RefKind::InputActionDefinition;
        let pointer = format!("{base}/id");
        out.identified(&action.id, action.uuid, pointer, kind, IdKind::InputAction);
        let kind = RefKind::InputActionContext;
        let label = label_of(contexts(), action.context);
        let pointer = format!("{base}/context");
        out.identified(&label, action.context, pointer, kind, IdKind::InputContext);
    }
}

fn screen_references(manifest: &ProjectManifest, out: &mut Collector) {
    let screens = || {
        manifest
            .screens
            .iter()
            .map(|screen| (screen.id.as_str(), screen.uuid))
    };
    for (at, screen) in manifest.screens.iter().enumerate() {
        let base = format!("/screens/{at}");
        out.identified(
            &screen.id,
            screen.uuid,
            format!("{base}/id"),
            RefKind::ScreenDefinition,
            IdKind::Screen,
        );
        for (index, button) in screen.buttons.iter().enumerate() {
            let button_base = format!("{base}/buttons/{index}");
            if let Some(action) = &button.action {
                let pointer = format!("{button_base}/action");
                out.value(
                    action,
                    pointer,
                    RefKind::ScreenButtonAction,
                    IdKind::ScreenAction,
                );
            }
            if let Some(target) = button.target_screen {
                let pointer = format!("{button_base}/target_screen");
                let label = label_of(screens(), target);
                let kind = RefKind::ScreenButtonTarget;
                out.identified(&label, target, pointer, kind, IdKind::Screen);
            }
        }
        for (index, label) in screen.hud_labels.iter().enumerate() {
            if let Some(binding) = &label.binding {
                let pointer = format!("{base}/hud_labels/{index}/binding/key");
                out.value(&binding.key, pointer, RefKind::HudBinding, IdKind::HudValue);
            }
        }
    }
}

fn rendering_references(
    rendering: &crate::rendering::ProjectRendering,
    targets: &ManifestTargets<'_>,
    out: &mut Collector,
) {
    for (at, uuid) in rendering.editor_only_objects.iter().enumerate() {
        let pointer = format!("/rendering/editor_only_objects/{at}");
        targets.object_anywhere(out, *uuid, pointer, RefKind::EditorOnlyObject);
    }
    for (at, settings) in rendering.scenes.iter().enumerate() {
        let base = format!("/rendering/scenes/{at}");
        let scene = settings.scene;
        targets.scene(out, scene, format!("{base}/scene"), RefKind::RenderingScene);
        if let Some(grid) = &settings.enclosure_grid {
            let walls = [
                ("west", grid.west),
                ("east", grid.east),
                ("north", grid.north),
                ("south", grid.south),
                ("floor", grid.floor),
                ("ceiling", grid.ceiling),
                ("origin", grid.origin),
            ];
            for (field, uuid) in walls {
                let pointer = format!("{base}/enclosure_grid/{field}");
                targets.object(out, uuid, pointer, RefKind::EnclosureGridObject, scene);
            }
        }
        if let Some(start) = &settings.editor_camera_start {
            let pointer = format!("{base}/editor_camera_start/anchor");
            targets.object(out, start.anchor, pointer, RefKind::CameraAnchor, scene);
        }
        for (index, model) in settings.preview_models.iter().enumerate() {
            let model_base = format!("{base}/preview_models/{index}");
            targets.preview_model(out, model.asset, format!("{model_base}/asset"));
            for (object_at, uuid) in model.objects.iter().enumerate() {
                let pointer = format!("{model_base}/objects/{object_at}");
                targets.object(out, *uuid, pointer, RefKind::PreviewModelObject, scene);
            }
        }
    }
}

//! Typed traversal of the authored model, listing every ID each file defines
//! or names with its JSON Pointer.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::files::{ProjectFiles, route_scene};
use super::{IdKind, Problem, RefKind, Reference, token};
use crate::materials::{MATERIALS_FILE, MaterialLibrary};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use crate::{Behavior, Scene};

/// Every typed definition and reference in the loaded files, and the files
/// whose text no longer parses.
pub(super) fn scan(files: &ProjectFiles) -> (Vec<Reference>, Vec<Problem>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let manifest_path = Path::new(MANIFEST_FILE);
    match ProjectManifest::parse(manifest_path, files.manifest.as_bytes()) {
        Ok(manifest) => {
            manifest_references(&manifest, &mut Collector::new(manifest_path, &mut found))
        }
        Err(error) => problems.push(problem(manifest_path, error)),
    }
    for (path, text) in &files.scenes {
        match Scene::from_json(text) {
            Ok(scene) => scene_references(&scene, &mut Collector::new(path, &mut found)),
            Err(error) => problems.push(problem(path, format!("invalid scene: {error}"))),
        }
    }
    if let Some(text) = &files.materials {
        let path = Path::new(MATERIALS_FILE);
        match MaterialLibrary::parse(text) {
            Ok(library) => material_references(&library, &mut Collector::new(path, &mut found)),
            Err(error) => problems.push(problem(path, error)),
        }
    }
    for (path, text) in &files.playtests {
        match serde_json::from_str::<Route>(text) {
            Ok(route) => route_references(path, route, &mut Collector::new(path, &mut found)),
            Err(error) => problems.push(problem(path, format!("invalid playtest route: {error}"))),
        }
    }
    (found, problems)
}

fn problem(file: &Path, message: impl ToString) -> Problem {
    Problem {
        file: file.to_owned(),
        message: message.to_string(),
    }
}

/// Adds references found in one file.
struct Collector<'a> {
    file: &'a Path,
    found: &'a mut Vec<Reference>,
    /// The scene object or group whose entry is being read.
    holder: Option<String>,
}

impl<'a> Collector<'a> {
    fn new(file: &'a Path, found: &'a mut Vec<Reference>) -> Self {
        Self {
            file,
            found,
            holder: None,
        }
    }

    fn push(&mut self, id: &str, pointer: String, kind: RefKind, target: IdKind, key: bool) {
        self.found.push(Reference {
            id: id.to_owned(),
            file: self.file.to_owned(),
            pointer,
            kind,
            label: kind.label(),
            target: Some(target),
            scene: None,
            key,
            holder: self.holder.clone(),
        });
    }

    fn value(&mut self, id: &str, pointer: String, kind: RefKind, target: IdKind) {
        self.push(id, pointer, kind, target, false);
    }

    fn path(&mut self, path: &Path, pointer: String, kind: RefKind, target: IdKind) {
        self.value(&path.to_string_lossy(), pointer, kind, target);
    }

    /// An object or group in `scene`'s ID space, or every scene's when `None`.
    fn object(&mut self, id: &str, pointer: String, kind: RefKind, scene: Option<&Path>) {
        self.push(id, pointer, kind, IdKind::Object, false);
        self.scoped(scene);
    }

    fn object_key(&mut self, id: &str, pointer: String, kind: RefKind, scene: &Path) {
        self.push(id, pointer, kind, IdKind::Object, true);
        self.scoped(Some(scene));
    }

    fn scoped(&mut self, scene: Option<&Path>) {
        if let Some(last) = self.found.last_mut() {
            last.scene = scene.map(Path::to_owned);
        }
    }
}

fn scene_references(scene: &Scene, out: &mut Collector) {
    let here = out.file.to_owned();
    for (at, object) in scene.objects().iter().enumerate() {
        let base = format!("/objects/{at}");
        out.holder = Some(object.id.clone());
        out.object(
            &object.id,
            format!("{base}/id"),
            RefKind::ObjectDefinition,
            Some(&here),
        );
        match &object.behavior {
            Some(Behavior::OpenDoorOnEnter { target, .. }) => out.object(
                target,
                format!("{base}/behavior/target"),
                RefKind::DoorTarget,
                Some(&here),
            ),
            Some(Behavior::EnterScene {
                scene: destination,
                arrival,
            }) => {
                out.path(
                    destination,
                    format!("{base}/behavior/scene"),
                    RefKind::ExitScene,
                    IdKind::Scene,
                );
                out.object(
                    arrival,
                    format!("{base}/behavior/arrival"),
                    RefKind::ExitArrival,
                    Some(destination),
                );
            }
            None => {}
        }
        if let Some(material) = &object.material {
            out.value(
                material,
                format!("{base}/material"),
                RefKind::MaterialAssignment,
                IdKind::Material,
            );
        }
        for key in object.properties.keys() {
            let pointer = format!("{base}/properties/{}", token(key));
            out.push(
                key,
                pointer,
                RefKind::PropertyValue,
                IdKind::ObjectProperty,
                true,
            );
        }
    }
    for (at, group) in scene.groups().iter().enumerate() {
        let base = format!("/groups/{at}");
        out.holder = Some(group.id.clone());
        out.object(
            &group.id,
            format!("{base}/id"),
            RefKind::GroupDefinition,
            Some(&here),
        );
        for (index, member) in group.members.iter().enumerate() {
            let pointer = format!("{base}/members/{index}");
            out.object(member, pointer, RefKind::GroupMember, Some(&here));
        }
        for key in group.properties.keys() {
            let pointer = format!("{base}/properties/{}", token(key));
            out.push(
                key,
                pointer,
                RefKind::PropertyValue,
                IdKind::ObjectProperty,
                true,
            );
        }
        let Some(structure) = &group.structure else {
            continue;
        };
        for piece in structure.densities.keys() {
            let pointer = format!("{base}/structure/densities/{}", token(piece));
            out.object_key(piece, pointer, RefKind::StructureDensity, &here);
        }
        for (index, bond) in structure.bonds.iter().enumerate() {
            for (end, id) in bond.between.iter().enumerate() {
                let pointer = format!("{base}/structure/bonds/{index}/between/{end}");
                out.object(id, pointer, RefKind::StructureBond, Some(&here));
            }
        }
    }
}

fn manifest_references(manifest: &ProjectManifest, out: &mut Collector) {
    out.path(
        &manifest.scene,
        "/scene".into(),
        RefKind::StartingScene,
        IdKind::Scene,
    );
    for (at, binding) in manifest.gameplay_bindings.iter().enumerate() {
        let base = format!("/gameplay_bindings/{at}");
        out.path(
            &binding.scene,
            format!("{base}/scene"),
            RefKind::GameplayBindingScene,
            IdKind::Scene,
        );
        out.value(
            &binding.role,
            format!("{base}/role"),
            RefKind::GameplayRoleDefinition,
            IdKind::GameplayRole,
        );
        out.object(
            &binding.object,
            format!("{base}/object"),
            RefKind::GameplayBindingObject,
            Some(&binding.scene),
        );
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
        for (at, context) in input.contexts.iter().enumerate() {
            let base = format!("/input/contexts/{at}");
            let kind = RefKind::InputContextDefinition;
            out.value(
                &context.id,
                format!("{base}/id"),
                kind,
                IdKind::InputContext,
            );
            if let Some(parent) = &context.parent {
                let kind = RefKind::InputContextParent;
                out.value(parent, format!("{base}/parent"), kind, IdKind::InputContext);
            }
        }
        for (at, action) in input.actions.iter().enumerate() {
            let base = format!("/input/actions/{at}");
            let kind = RefKind::InputActionDefinition;
            out.value(&action.id, format!("{base}/id"), kind, IdKind::InputAction);
            let kind = RefKind::InputActionContext;
            out.value(
                &action.context,
                format!("{base}/context"),
                kind,
                IdKind::InputContext,
            );
        }
    }
    if let Some(rendering) = &manifest.rendering {
        rendering_references(rendering, out);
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
        let paths = [
            ("path", &document.path),
            ("folder", &document.folder),
            ("schema", &document.schema),
        ];
        for (field, path) in paths {
            if let Some(path) = path {
                let pointer = format!("{base}/{field}");
                out.path(path, pointer, RefKind::DataDocumentFile, IdKind::Asset);
            }
        }
    }
}

fn screen_references(manifest: &ProjectManifest, out: &mut Collector) {
    for (at, screen) in manifest.screens.iter().enumerate() {
        let base = format!("/screens/{at}");
        out.value(
            &screen.id,
            format!("{base}/id"),
            RefKind::ScreenDefinition,
            IdKind::Screen,
        );
        if let Some(action) = &screen.action {
            let kind = RefKind::ScreenAction;
            out.value(action, format!("{base}/action"), kind, IdKind::ScreenAction);
        }
        for (index, button) in screen.buttons.iter().flatten().enumerate() {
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
            if let Some(target) = &button.target_screen {
                let pointer = format!("{button_base}/target_screen");
                out.value(target, pointer, RefKind::ScreenButtonTarget, IdKind::Screen);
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

fn rendering_references(rendering: &crate::rendering::ProjectRendering, out: &mut Collector) {
    for (at, id) in rendering.editor_only_objects.iter().enumerate() {
        let pointer = format!("/rendering/editor_only_objects/{at}");
        out.object(id, pointer, RefKind::EditorOnlyObject, None);
    }
    for (at, settings) in rendering.scenes.iter().enumerate() {
        let base = format!("/rendering/scenes/{at}");
        let scene = Some(settings.scene.as_path());
        out.path(
            &settings.scene,
            format!("{base}/scene"),
            RefKind::RenderingScene,
            IdKind::Scene,
        );
        if let Some(grid) = &settings.enclosure_grid {
            let walls = [
                ("west", &grid.west),
                ("east", &grid.east),
                ("north", &grid.north),
                ("south", &grid.south),
                ("floor", &grid.floor),
                ("ceiling", &grid.ceiling),
                ("origin", &grid.origin),
            ];
            for (field, id) in walls {
                let pointer = format!("{base}/enclosure_grid/{field}");
                out.object(id, pointer, RefKind::EnclosureGridObject, scene);
            }
        }
        if let Some(start) = &settings.editor_camera_start {
            let pointer = format!("{base}/editor_camera_start/anchor");
            out.object(&start.anchor, pointer, RefKind::CameraAnchor, scene);
        }
        for (index, model) in settings.preview_models.iter().enumerate() {
            let model_base = format!("{base}/preview_models/{index}");
            let pointer = format!("{model_base}/asset");
            out.path(
                &model.asset,
                pointer,
                RefKind::PreviewModelAsset,
                IdKind::Asset,
            );
            for (object_at, id) in model.objects.iter().enumerate() {
                let pointer = format!("{model_base}/objects/{object_at}");
                out.object(id, pointer, RefKind::PreviewModelObject, scene);
            }
        }
    }
}

fn material_references(library: &MaterialLibrary, out: &mut Collector) {
    for (at, material) in library.materials.iter().enumerate() {
        let base = format!("/materials/{at}");
        let kind = RefKind::MaterialDefinition;
        out.value(&material.id, format!("{base}/id"), kind, IdKind::Material);
        for (role, path) in material.textures.paths() {
            let pointer = format!("{base}/textures/{role}");
            out.path(path, pointer, RefKind::MaterialTexture, IdKind::Asset);
        }
    }
}

/// The fields of a playtest route Steelgum owns. The game owns the rest.
#[derive(Deserialize)]
pub(super) struct Route {
    scene: Option<PathBuf>,
    #[serde(default)]
    expected_trigger: Option<String>,
    #[serde(default)]
    expected_door: Option<String>,
}

/// Top-level route fields with Steelgum types, which untyped matching skips.
pub(super) const ROUTE_FIELDS: [&str; 3] = ["scene", "expected_trigger", "expected_door"];

fn route_references(path: &Path, route: Route, out: &mut Collector) {
    if let Some(scene) = &route.scene {
        out.path(
            scene,
            "/scene".into(),
            RefKind::PlaytestScene,
            IdKind::Scene,
        );
    }
    let scene = route_scene(path, route.scene);
    let expected = [
        ("expected_trigger", route.expected_trigger),
        ("expected_door", route.expected_door),
    ];
    for (field, id) in expected {
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            out.object(
                &id,
                format!("/{field}"),
                RefKind::PlaytestObject,
                Some(&scene),
            );
        }
    }
}

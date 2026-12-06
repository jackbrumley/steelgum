//! The manifest's references to scenes, scene objects and preview model
//! files in the step from version 1 to 2: each path or label becomes the
//! UUID the project upgrade gives the record it named.
//!
//! - A scene path becomes the scene's UUID, derived from its path as the
//!   scene's own step derives it: the starting `scene`, each gameplay
//!   binding's `scene` and each `rendering.scenes[].scene`.
//! - An object label in a known scene becomes the object's UUID, derived
//!   from that scene's path and the label: a binding's `object`, the
//!   enclosure grid's seven objects, the camera `anchor` and each preview
//!   model's `objects`. A label its scene does not define is refused.
//! - `rendering.editor_only_objects` named labels for every scene, so each
//!   label becomes one UUID for every scene that defines it. A label no
//!   scene defines is refused.
//! - A preview model's `asset` path becomes the UUID the preview model
//!   file's own step stores in it, derived from the same path.
//!
//! Every path is the one the file had before the upgrade, so a scene the
//! upgrade moves into `scenes/` keeps the UUID these references derive.
//! The labels come from [`MigrationContext::labels`], which the project
//! upgrade fills from the scenes before it raises the manifest.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::identity::{Uuid, files};
use crate::kinds::{LabelIndex, MigrationContext};
use crate::scene_migration::derived_object;

/// The enclosure grid's object fields.
const GRID_OBJECTS: [&str; 7] = [
    "west", "east", "north", "south", "floor", "ceiling", "origin",
];

/// Store every scene, object and preview model reference of `manifest`
/// as the UUID of the record it names.
pub(super) fn upgrade(
    manifest: &mut Map<String, Value>,
    project: Uuid,
    context: &MigrationContext<'_>,
) -> Result<(), String> {
    let references = References { project, context };
    if let Some(start) = manifest.get_mut("scene") {
        *start = references.scene(start, "/scene")?.0;
    }
    if let Some(bindings) = manifest.get_mut("gameplay_bindings") {
        references.bindings(bindings)?;
    }
    if let Some(rendering) = manifest.get_mut("rendering") {
        references.rendering(rendering)?;
    }
    Ok(())
}

struct References<'a, 'b> {
    project: Uuid,
    context: &'a MigrationContext<'b>,
}

impl References<'_, '_> {
    /// The UUID of the scene a path names, with the path.
    fn scene(&self, stored: &Value, pointer: &str) -> Result<(Value, String), String> {
        let path = text(stored, pointer)?;
        let uuid = files::derive(self.project, Path::new(&path));
        Ok((json!(uuid), path))
    }

    /// The scene labels, which only the project upgrade and the history
    /// checks give. A manifest without object references needs none.
    fn labels(&self) -> Result<&LabelIndex, String> {
        self.context.labels()
    }

    /// The UUID of the object labelled as `stored` says in the scene at `scene`.
    fn object(&self, scene: &str, stored: &Value, pointer: &str) -> Result<Value, String> {
        let label = text(stored, pointer)?;
        if !self.labels()?.defines(Path::new(scene), &label) {
            return Err(format!(
                "{pointer} names {label:?}, which {scene} does not define"
            ));
        }
        Ok(json!(derived_object(
            self.project,
            Path::new(scene),
            &label
        )))
    }

    fn bindings(&self, bindings: &mut Value) -> Result<(), String> {
        let bindings = bindings
            .as_array_mut()
            .ok_or("/gameplay_bindings is not an array")?;
        for (at, binding) in bindings.iter_mut().enumerate() {
            let base = format!("/gameplay_bindings/{at}");
            let binding = object(binding, &base)?;
            let (uuid, scene) =
                self.scene(field(binding, "scene", &base)?, &format!("{base}/scene"))?;
            let pointer = format!("{base}/object");
            let found = self.object(&scene, field(binding, "object", &base)?, &pointer)?;
            binding.insert("scene".into(), uuid);
            binding.insert("object".into(), found);
        }
        Ok(())
    }

    fn rendering(&self, rendering: &mut Value) -> Result<(), String> {
        let rendering = object(rendering, "/rendering")?;
        if let Some(labels) = rendering.get_mut("editor_only_objects") {
            *labels = self.editor_only(labels)?;
        }
        let Some(scenes) = rendering.get_mut("scenes") else {
            return Ok(());
        };
        let scenes = scenes
            .as_array_mut()
            .ok_or("/rendering/scenes is not an array")?;
        for (at, settings) in scenes.iter_mut().enumerate() {
            let base = format!("/rendering/scenes/{at}");
            let settings = object(settings, &base)?;
            let (uuid, scene) =
                self.scene(field(settings, "scene", &base)?, &format!("{base}/scene"))?;
            settings.insert("scene".into(), uuid);
            self.scene_settings(settings, &scene, &base)?;
        }
        Ok(())
    }

    /// The object references of one scene's settings, all in `scene`.
    fn scene_settings(
        &self,
        settings: &mut Map<String, Value>,
        scene: &str,
        base: &str,
    ) -> Result<(), String> {
        if let Some(grid) = settings.get_mut("enclosure_grid") {
            let pointer = format!("{base}/enclosure_grid");
            let grid = object(grid, &pointer)?;
            for name in GRID_OBJECTS {
                let wall = field(grid, name, &pointer)?;
                let found = self.object(scene, wall, &format!("{pointer}/{name}"))?;
                grid.insert(name.into(), found);
            }
        }
        if let Some(start) = settings.get_mut("editor_camera_start") {
            let pointer = format!("{base}/editor_camera_start");
            let start = object(start, &pointer)?;
            let anchor = field(start, "anchor", &pointer)?;
            let found = self.object(scene, anchor, &format!("{pointer}/anchor"))?;
            start.insert("anchor".into(), found);
        }
        if let Some(models) = settings.get_mut("preview_models") {
            let pointer = format!("{base}/preview_models");
            let models = models
                .as_array_mut()
                .ok_or_else(|| format!("{pointer} is not an array"))?;
            for (index, model) in models.iter_mut().enumerate() {
                self.preview_model(model, scene, &format!("{pointer}/{index}"))?;
            }
        }
        Ok(())
    }

    fn preview_model(&self, model: &mut Value, scene: &str, base: &str) -> Result<(), String> {
        let model = object(model, base)?;
        let asset = text(field(model, "asset", base)?, &format!("{base}/asset"))?;
        let uuid = files::derive(self.project, Path::new(&asset));
        model.insert("asset".into(), json!(uuid));
        let objects = model
            .get_mut("objects")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| format!("{base}/objects is not an array"))?;
        for (at, label) in objects.iter_mut().enumerate() {
            *label = self.object(scene, label, &format!("{base}/objects/{at}"))?;
        }
        Ok(())
    }

    /// One UUID for every scene that defines each label, in label order
    /// and then scene path order.
    fn editor_only(&self, labels: &Value) -> Result<Value, String> {
        let pointer = "/rendering/editor_only_objects";
        let labels = labels
            .as_array()
            .ok_or_else(|| format!("{pointer} is not an array"))?;
        let mut objects = Vec::new();
        for (at, label) in labels.iter().enumerate() {
            let label = text(label, &format!("{pointer}/{at}"))?;
            let scenes = self.labels()?.scenes_defining(&label);
            if scenes.is_empty() {
                return Err(format!(
                    "{pointer}/{at} names {label:?}, which no scene defines"
                ));
            }
            objects.extend(
                (scenes.into_iter())
                    .map(|scene| json!(derived_object(self.project, scene, &label))),
            );
        }
        Ok(Value::Array(objects))
    }
}

fn object<'a>(value: &'a mut Value, pointer: &str) -> Result<&'a mut Map<String, Value>, String> {
    value
        .as_object_mut()
        .ok_or_else(|| format!("{pointer} is not an object"))
}

fn field<'a>(record: &'a Map<String, Value>, name: &str, base: &str) -> Result<&'a Value, String> {
    record
        .get(name)
        .ok_or_else(|| format!("{base}/{name} is missing"))
}

fn text(value: &Value, pointer: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{pointer} is not a string"))
}

#[cfg(test)]
#[path = "project_scene_references_tests.rs"]
mod tests;

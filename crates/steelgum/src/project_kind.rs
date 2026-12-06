//! The project manifest as the registered document kind `steelgum.project`:
//! its rules and the migration from version 1.
//!
//! Version 2 adds the file header, requires the project `uuid` and gives a
//! `uuid` to every input context and action, screen, screen button and HUD
//! label, and a `mode` (`hold` or `toggle`) to every input action, which
//! version 1 always held. The references between them (a context's `parent`, an action's
//! `context` and a button's `target_screen`) store the target's UUID. A
//! gameplay binding's `requirement` names a collision layer: `solid`
//! becomes `{"blocks": "movement"}`, `non-solid` `{"passes": "movement"}`,
//! and `any`, the old default, is dropped.
//! References to scenes, scene objects and files keep their labels and
//! paths until scenes carry UUIDs (step F1 of `docs/data-formats.md`).
//! Version 2 also adds `game`, the game's ID and its own document kinds,
//! which a version 1 manifest never has, and requires every data document
//! to name a registered kind: the game's JSON `schema` path is gone,
//! because a game kind carries its schema.

use crate::kinds::TextLayout;
use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Value};

use crate::identity::Uuid;
use crate::kinds::{
    EngineKind, FileBase, KindContext, Location, Migration, MigrationContext, NamedFile, Problem,
    Scope, Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

use super::screen::validate_screen;
use super::{MANIFEST_FILE, PROJECT_VERSION, ProjectError, ProjectManifest, ScreenKind};

impl EngineKind for ProjectManifest {
    const ID: &'static str = "steelgum.project";
    const VERSION: u32 = PROJECT_VERSION;
    const LABEL: &'static str = "Project manifest";
    const DESCRIPTION: &'static str = "The project: its name, starting scene, runner, screens, input actions, gameplay bindings, render settings and the data documents tools may edit.";
    const LOCATION: Location = Location::Fixed(MANIFEST_FILE);
    const SCOPE: Scope = Scope::Authored;
    // Version 1 stored `version` but no `kind`.
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: upgrade_from_v1,
        }]
    }

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        match self.validate(context.document) {
            Ok(()) => Vec::new(),
            Err(error) => vec![Problem {
                pointer: String::new(),
                message: ErrorChain(&error).to_string(),
            }],
        }
    }

    /// The model files the render settings bind to scene objects. Scenes,
    /// screens and data documents are read through their own kinds.
    fn named_files(&self) -> Vec<NamedFile> {
        let Some(rendering) = &self.rendering else {
            return Vec::new();
        };
        let mut files = Vec::new();
        for (scene, appearance) in rendering.scenes.iter().enumerate() {
            for (index, binding) in appearance.preview_models.iter().enumerate() {
                files.push(NamedFile::path(
                    format!("/rendering/scenes/{scene}/preview_models/{index}/asset"),
                    binding.asset.clone(),
                    FileBase::Project,
                ));
            }
        }
        files
    }
}

impl ProjectManifest {
    /// The rules of a manifest the schema cannot state.
    pub(super) fn validate(&self, path: &Path) -> Result<(), ProjectError> {
        let invalid = |reason| ProjectError::Invalid {
            path: path.to_owned(),
            reason,
        };
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            return Err(invalid("the project name must be a single nonempty line"));
        }
        super::validate_relative(&self.scene)?;
        if crate::scene_directory::require_scene_folder(&self.scene).is_err() {
            return Err(invalid(
                "the starting scene must be under scenes/, where every scene file lives. Run `steelgum --upgrade-project` to move the project's scenes there",
            ));
        }
        if self.runner.is_some() && self.bundled_runner.is_some() {
            return Err(invalid("choose one project runner"));
        }
        if let Some(assets) = &self.assets {
            super::validate_relative(assets)?;
        }
        if let Some(runner) = &self.runner {
            super::validate_relative(&runner.manifest)?;
            if runner.manifest.file_name().and_then(|value| value.to_str()) != Some("Cargo.toml")
                || runner.binary.is_empty()
                || !runner
                    .binary
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            {
                return Err(invalid(
                    "the runner requires a Cargo.toml path and a Cargo binary name",
                ));
            }
        }
        if let Some(menu) = &self.pause_menu {
            menu.validate().map_err(invalid)?;
        }
        self.validate_screens(path)?;
        crate::game_settings::validate(&self.game_settings).map_err(invalid)?;
        crate::gameplay_bindings::validate_declarations(path, &self.gameplay_bindings)?;
        if let Some(rendering) = &self.rendering {
            rendering.validate(path)?;
        }
        if let Some(input) = &self.input {
            input.validate().map_err(|source| ProjectError::Input {
                path: path.to_owned(),
                source,
            })?;
        }
        let declaration = |reason| ProjectError::Declaration {
            path: path.to_owned(),
            reason,
        };
        if let Some(game) = &self.game {
            crate::kinds::game::validate(game).map_err(declaration)?;
        }
        crate::documents::validate_declarations(&self.data_documents, self.game.as_ref())
            .map_err(declaration)?;
        crate::object_properties::validate_definitions(&self.object_properties).map_err(
            |source| ProjectError::ObjectProperties {
                path: path.to_owned(),
                source,
            },
        )?;
        self.validate_uuids(path)
    }

    fn validate_screens(&self, path: &Path) -> Result<(), ProjectError> {
        let invalid = |reason| ProjectError::Invalid {
            path: path.to_owned(),
            reason,
        };
        let mut actions = HashSet::new();
        for action in &self.screen_actions {
            if !crate::identity::valid_label(&action.id)
                || !actions.insert(action.id.as_str())
                || !crate::pause_menu::valid_label(&action.label)
            {
                return Err(invalid(
                    "screen action IDs must be unique and labels need 1 to 24 printable ASCII characters",
                ));
            }
        }
        let menus: HashSet<Uuid> = self
            .screens
            .iter()
            .filter(|screen| screen.kind == ScreenKind::Menu)
            .map(|screen| screen.uuid)
            .collect();
        let mut ids = HashSet::new();
        for screen in &self.screens {
            if !crate::identity::valid_label(&screen.id)
                || screen.id == "pause-menu"
                || !ids.insert(&screen.id)
            {
                return Err(invalid(
                    "screen IDs must be unique and pause-menu is reserved",
                ));
            }
            validate_screen(screen, &menus, &actions).map_err(invalid)?;
        }
        let prompts = self
            .screens
            .iter()
            .filter(|screen| screen.interaction_prompt.is_some())
            .count();
        if prompts > 1 {
            return Err(invalid(
                "only one HUD screen may show the interaction prompt",
            ));
        }
        Ok(())
    }

    /// Every record UUID in the manifest names one record.
    fn validate_uuids(&self, path: &Path) -> Result<(), ProjectError> {
        let screens = self.screens.iter().flat_map(|screen| {
            let buttons = screen.buttons.iter().map(|button| button.uuid);
            let labels = screen.hud_labels.iter().map(|label| label.uuid);
            std::iter::once(screen.uuid).chain(buttons).chain(labels)
        });
        let input = self.input.iter().flat_map(|input| {
            let contexts = input.contexts.iter().map(|context| context.uuid);
            contexts.chain(input.actions.iter().map(|action| action.uuid))
        });
        let mut seen = HashSet::new();
        for uuid in std::iter::once(self.uuid).chain(screens).chain(input) {
            if !seen.insert(uuid) {
                return Err(ProjectError::DuplicateUuid {
                    path: path.to_owned(),
                    uuid,
                });
            }
        }
        Ok(())
    }
}

/// Record kinds in the names of migrated UUIDs, `steelgum/KIND/SCOPE/LABEL`.
/// They match [`crate::references::IdKind`]'s names where one exists.
const INPUT_CONTEXT: &str = "input_context";
const INPUT_ACTION: &str = "input_action";
const SCREEN: &str = "screen";
/// Buttons and HUD labels are unique per screen, so their scope is the
/// screen's label.
const SCREEN_BUTTON: &str = "screen_button";
const HUD_LABEL: &str = "hud_label";
/// The label of the button a version 1 screen's `button_label` described.
const SINGLE_BUTTON: &str = "primary";

/// Version 1 to 2: give records UUIDs derived from the project UUID and
/// their labels, and store references between them as UUIDs.
fn upgrade_from_v1(value: &mut Value, _context: &MigrationContext<'_>) -> Result<(), String> {
    require_data_document_kinds(value)?;
    let manifest = value
        .as_object_mut()
        .ok_or("the manifest is not a JSON object")?;
    let project = match manifest.get("uuid") {
        Some(Value::String(text)) => {
            Uuid::parse(text).map_err(|error| format!("/uuid: {}", ErrorChain(&error)))?
        }
        Some(_) => return Err("/uuid must be a string".into()),
        None => {
            return Err(
                "the manifest has no project \"uuid\". Commit one minted UUIDv7 to every branch first (step P1 of docs/data-formats.md), so every branch derives the same record UUIDs"
                    .into(),
            );
        }
    };
    if let Some(input) = manifest.get_mut("input") {
        upgrade_input(input, project)?;
    }
    if let Some(screens) = manifest.get_mut("screens") {
        upgrade_screens(screens, project)?;
    }
    if let Some(bindings) = manifest.get_mut("gameplay_bindings") {
        upgrade_binding_requirements(bindings)?;
    }
    Ok(())
}

/// Version 2 requires every data document to name a registered kind. A
/// document with only the game's JSON `schema` has no kind to name, and
/// inventing one would be a guess, so the step refuses it with the fix.
fn require_data_document_kinds(value: &Value) -> Result<(), String> {
    let Some(documents) = value.get("data_documents") else {
        return Ok(());
    };
    let documents = documents
        .as_array()
        .ok_or("/data_documents is not an array")?;
    for (at, document) in documents.iter().enumerate() {
        let has = |field: &str| document.get(field).is_some();
        if has("schema") || !has("kind") {
            return Err(format!(
                "/data_documents/{at} has no registered kind. Version 2 requires one
 for every data document: remove the entry, upgrade, then declare the file's game kind under \"game\" (docs/data-formats.md, Game kinds) and list the file again"
            ));
        }
    }
    Ok(())
}

/// Version 1's `solid` and `non-solid` requirements as the collision layer
/// a bound object must block or let through.
fn upgrade_binding_requirements(bindings: &mut Value) -> Result<(), String> {
    let bindings = bindings
        .as_array_mut()
        .ok_or("/gameplay_bindings is not an array")?;
    for (at, binding) in bindings.iter_mut().enumerate() {
        let pointer = format!("/gameplay_bindings/{at}");
        let binding = binding
            .as_object_mut()
            .ok_or_else(|| format!("{pointer} is not an object"))?;
        let Some(requirement) = binding.get("requirement") else {
            continue;
        };
        let upgraded = match requirement.as_str() {
            Some("solid") => serde_json::json!({"blocks": "movement"}),
            Some("non-solid") => serde_json::json!({"passes": "movement"}),
            Some("any") => {
                binding.remove("requirement");
                continue;
            }
            _ => {
                return Err(format!(
                    "{pointer}/requirement must be \"any\", \"solid\" or \"non-solid\""
                ));
            }
        };
        binding.insert("requirement".into(), upgraded);
    }
    Ok(())
}

fn upgrade_input(input: &mut Value, project: Uuid) -> Result<(), String> {
    let input = input.as_object_mut().ok_or("/input is not an object")?;
    let contexts = entries(input, "contexts", "/input")?;
    let labels = labels(contexts, "/input/contexts")?;
    for (at, context) in contexts.iter_mut().enumerate() {
        let context = object(context, &format!("/input/contexts/{at}"))?;
        let id = label(context, &format!("/input/contexts/{at}"))?;
        context.insert("uuid".into(), derived(project, INPUT_CONTEXT, None, &id));
        if let Some(parent) = context.get_mut("parent") {
            let pointer = format!("/input/contexts/{at}/parent");
            *parent = reference(parent, &labels, project, INPUT_CONTEXT, &pointer)?;
        }
    }
    let actions = entries(input, "actions", "/input")?;
    for (at, action) in actions.iter_mut().enumerate() {
        let action = object(action, &format!("/input/actions/{at}"))?;
        let id = label(action, &format!("/input/actions/{at}"))?;
        action.insert("uuid".into(), derived(project, INPUT_ACTION, None, &id));
        // Version 1 held every action.
        action.insert("mode".into(), Value::from("hold"));
        let pointer = format!("/input/actions/{at}/context");
        let context = action
            .get_mut("context")
            .ok_or_else(|| format!("{pointer} is missing"))?;
        *context = reference(context, &labels, project, INPUT_CONTEXT, &pointer)?;
    }
    Ok(())
}

fn upgrade_screens(screens: &mut Value, project: Uuid) -> Result<(), String> {
    let screens = screens.as_array_mut().ok_or("/screens is not an array")?;
    let labels = labels(screens, "/screens")?;
    for (at, screen) in screens.iter_mut().enumerate() {
        let base = format!("/screens/{at}");
        let screen = object(screen, &base)?;
        let id = label(screen, &base)?;
        screen.insert("uuid".into(), derived(project, SCREEN, None, &id));
        list_single_button(screen, &base)?;
        if let Some(buttons) = screen.get_mut("buttons") {
            let buttons = buttons
                .as_array_mut()
                .ok_or_else(|| format!("{base}/buttons is not an array"))?;
            for (index, button) in buttons.iter_mut().enumerate() {
                let pointer = format!("{base}/buttons/{index}");
                let button = object(button, &pointer)?;
                let button_id = label(button, &pointer)?;
                let uuid = derived(project, SCREEN_BUTTON, Some(&id), &button_id);
                button.insert("uuid".into(), uuid);
                if let Some(target) = button.get_mut("target_screen") {
                    let pointer = format!("{pointer}/target_screen");
                    *target = reference(target, &labels, project, SCREEN, &pointer)?;
                }
            }
        }
        if let Some(hud_labels) = screen.get_mut("hud_labels") {
            let hud_labels = hud_labels
                .as_array_mut()
                .ok_or_else(|| format!("{base}/hud_labels is not an array"))?;
            for (index, hud_label) in hud_labels.iter_mut().enumerate() {
                let pointer = format!("{base}/hud_labels/{index}");
                let hud_label = object(hud_label, &pointer)?;
                let label_id = label(hud_label, &pointer)?;
                let uuid = derived(project, HUD_LABEL, Some(&id), &label_id);
                hud_label.insert("uuid".into(), uuid);
            }
        }
    }
    Ok(())
}

/// Version 1 let a screen without `buttons` describe one button with
/// `button_label` and `action`. Version 2 lists every button, so each has
/// a UUID. A screen with `buttons` ignored both fields.
fn list_single_button(screen: &mut Map<String, Value>, base: &str) -> Result<(), String> {
    let label = screen.remove("button_label");
    let action = screen.remove("action");
    if screen.contains_key("buttons") {
        return Ok(());
    }
    let label = match label {
        Some(Value::String(label)) if !label.is_empty() => label,
        Some(Value::String(_)) | None if action.is_none() => return Ok(()),
        Some(Value::String(_)) | None => {
            return Err(format!(
                "{base}/action needs a button_label: version 1 refused an action on a screen with neither buttons nor a button_label"
            ));
        }
        Some(_) => return Err(format!("{base}/button_label is not a string")),
    };
    let mut button = Map::new();
    button.insert("id".into(), SINGLE_BUTTON.into());
    button.insert("label".into(), label.into());
    if let Some(action) = action {
        button.insert("action".into(), action);
    }
    screen.insert("buttons".into(), Value::Array(vec![Value::Object(button)]));
    Ok(())
}

/// The UUID the migration gives a record that existed before it.
fn derived(project: Uuid, kind: &str, scope: Option<&str>, label: &str) -> Value {
    Value::String(Uuid::derive(project, kind, scope, label).to_string())
}

/// A reference by label becomes the UUID of the record it named. A label
/// no record has is an error, so every reference resolves as before.
fn reference(
    stored: &Value,
    labels: &HashSet<String>,
    project: Uuid,
    kind: &str,
    pointer: &str,
) -> Result<Value, String> {
    let target = stored
        .as_str()
        .ok_or_else(|| format!("{pointer} is not a string"))?;
    if !labels.contains(target) {
        return Err(format!("{pointer} names {target:?}, which is not declared"));
    }
    Ok(derived(project, kind, None, target))
}

fn entries<'a>(
    parent: &'a mut Map<String, Value>,
    field: &str,
    base: &str,
) -> Result<&'a mut Vec<Value>, String> {
    parent
        .get_mut(field)
        .and_then(Value::as_array_mut)
        .ok_or_else(|| format!("{base}/{field} is not an array"))
}

fn object<'a>(value: &'a mut Value, pointer: &str) -> Result<&'a mut Map<String, Value>, String> {
    value
        .as_object_mut()
        .ok_or_else(|| format!("{pointer} is not an object"))
}

fn label(record: &Map<String, Value>, pointer: &str) -> Result<String, String> {
    record
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{pointer}/id is not a string"))
}

/// The labels of a list of records, which references may name.
fn labels(records: &[Value], pointer: &str) -> Result<HashSet<String>, String> {
    records
        .iter()
        .enumerate()
        .map(|(at, record)| {
            record
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("{pointer}/{at}/id is not a string"))
        })
        .collect()
}

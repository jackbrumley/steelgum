//! What operations name by label or UUID, resolved to the UUIDs a scene
//! stores.
//!
//! An agent names a trigger's target, a scene exit's destination and
//! arrival, a material and an interactable's input action by label or
//! UUID, so a batch can create a door and the trigger that opens it
//! together. A UUID-shaped string is read as
//! a UUID; anything else is a label (or, for a scene, a project-relative
//! path). A label resolves in the scene as the earlier operations left it.

use std::path::Path;

use serde::Deserialize;

use crate::identity::index::ProjectIndex;
use crate::identity::{Lookup, Uuid};
use crate::interaction::{Interactable, InteractableInput};
use crate::logic::Activation;
use crate::references::IdKind;
use crate::scene_edit::SceneEditError;
use crate::{Behavior, SceneDocument};

/// A behavior as an operation gives it: every reference by label or UUID.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BehaviorInput {
    OpenDoorOnEnter {
        /// The door object in this scene.
        target: String,
        lift: f32,
    },
    EnterScene {
        /// The destination scene's project-relative path or UUID.
        scene: String,
        /// The arrival object in the destination scene.
        arrival: String,
    },
    Activate {
        /// The object in this scene whose mover activates.
        target: String,
        on: Activation,
    },
}

/// Where operations look up what they name outside the scene: the
/// project's scene files and `materials.json`, or nowhere for an edit
/// outside a project.
pub(crate) struct Lookups<'a>(pub(crate) Option<&'a Path>);

impl Lookups<'_> {
    fn worktree(&self, what: &str) -> Result<&Path, SceneEditError> {
        self.0.ok_or_else(|| {
            SceneEditError::Batch(format!("{what} cannot be looked up outside a project"))
        })
    }

    pub(super) fn material(&self, material: &str) -> Result<Uuid, SceneEditError> {
        let worktree = self.worktree(&format!("material {material:?}"))?;
        Ok(crate::materials::resolve(worktree, material)?)
    }

    /// The stored interactable, its input action resolved among the
    /// actions the project's `input` section declares. A UUID is kept as
    /// given; the scene check compares it with the input section.
    pub(super) fn interactable(
        &self,
        input: InteractableInput,
    ) -> Result<Interactable, SceneEditError> {
        let action = match Lookup::parse(&input.action).map_err(invalid)? {
            Lookup::Uuid(uuid) => uuid,
            lookup @ Lookup::Label(_) => {
                let worktree = self.worktree(&format!("input action {:?}", input.action))?;
                let failed = |problem: String| {
                    SceneEditError::Batch(format!(
                        "interactable action {:?}: {problem}",
                        input.action
                    ))
                };
                let index = ProjectIndex::load(worktree).map_err(|error| {
                    failed(steelgum_platform::error_chain::ErrorChain(&error).to_string())
                })?;
                let record =
                    index
                        .resolve(&lookup, IdKind::InputAction, None)
                        .map_err(|error| {
                            failed(steelgum_platform::error_chain::ErrorChain(&error).to_string())
                        })?;
                record.uuid.ok_or_else(|| {
                    failed(format!(
                        "the input action in {} has no UUID yet. Run {}",
                        record.file.display(),
                        crate::kinds::UPGRADE_COMMAND
                    ))
                })?
            }
        };
        Ok(input.with_action(action))
    }

    /// The stored behavior, its references resolved in `document`.
    pub(super) fn behavior(
        &self,
        input: BehaviorInput,
        document: &SceneDocument,
    ) -> Result<Behavior, SceneEditError> {
        Ok(match input {
            BehaviorInput::OpenDoorOnEnter { target, lift } => Behavior::OpenDoorOnEnter {
                target: in_scene(document, &target)?,
                lift,
            },
            BehaviorInput::Activate { target, on } => Behavior::Activate {
                target: in_scene(document, &target)?,
                on,
            },
            BehaviorInput::EnterScene { scene, arrival } => {
                let (scene, arrival) = self.exit(document, &scene, &arrival)?;
                Behavior::EnterScene { scene, arrival }
            }
        })
    }

    /// A scene exit's destination and arrival. A scene named by UUID that
    /// is this scene resolves its arrival here; any other destination is
    /// read from the project.
    fn exit(
        &self,
        document: &SceneDocument,
        scene: &str,
        arrival: &str,
    ) -> Result<(Uuid, Uuid), SceneEditError> {
        let lookup = Lookup::parse(scene).map_err(invalid)?;
        if lookup == Lookup::Uuid(document.uuid) {
            return Ok((document.uuid, in_scene(document, arrival)?));
        }
        let worktree = self.worktree(&format!("scene {scene:?}"))?;
        let path = match lookup {
            Lookup::Uuid(uuid) => crate::scene_links::SceneDirectory::load(worktree, &[])?
                .resolve(uuid)?
                .to_owned(),
            Lookup::Label(path) => path.into(),
        };
        let destination = crate::scene_links::read_scene(worktree, &path)?.scene;
        let uuid = match Lookup::parse(arrival).map_err(invalid)? {
            Lookup::Uuid(uuid) => uuid,
            Lookup::Label(label) => match destination.uuid_of(&label) {
                Some(uuid) => uuid,
                None => return Err(SceneEditError::MissingObject(label)),
            },
        };
        Ok((destination.uuid(), uuid))
    }
}

/// The UUID of the object `text` names in the scene: a trigger's target or
/// an arrival. A group label is refused here, naming the group.
fn in_scene(document: &SceneDocument, text: &str) -> Result<Uuid, SceneEditError> {
    match Lookup::parse(text).map_err(invalid)? {
        Lookup::Uuid(uuid) => Ok(uuid),
        Lookup::Label(label) => {
            if let Some(object) = document.objects.iter().find(|object| object.id == label) {
                return Ok(object.uuid);
            }
            if document.groups.iter().any(|group| group.id == label) {
                return Err(SceneEditError::Batch(format!(
                    "{label:?} is a group; a trigger target or an arrival is an object"
                )));
            }
            Err(SceneEditError::MissingObject(label))
        }
    }
}

fn invalid(error: crate::identity::IdentityError) -> SceneEditError {
    SceneEditError::Batch(steelgum_platform::error_chain::ErrorChain(&error).to_string())
}

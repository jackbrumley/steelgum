//! The kinds of IDs a project defines and the kinds of places that name them.

use serde::{Deserialize, Serialize};

/// What an ID names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdKind {
    /// A scene object or group. They share one ID space in each scene.
    Object,
    /// A surface material in `materials.json`.
    Material,
    /// A scene file, by project-relative path.
    Scene,
    /// Any other project file, by project-relative path.
    Asset,
    /// A preview model file, which stores its own UUID.
    PreviewModel,
    InputAction,
    InputContext,
    Screen,
    ScreenAction,
    /// A value key a running game publishes for HUD labels.
    HudValue,
    ObjectProperty,
    GameSetting,
    GameplayRole,
    DataDocument,
}

/// Where and how a file names an ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    ObjectDefinition,
    GroupDefinition,
    MaterialDefinition,
    SceneFile,
    AssetFile,
    PreviewModelFile,
    InputActionDefinition,
    InputContextDefinition,
    ScreenDefinition,
    ScreenActionDefinition,
    ObjectPropertyDefinition,
    GameSettingDefinition,
    GameplayRoleDefinition,
    DataDocumentDefinition,
    GroupMember,
    TriggerTarget,
    ExitScene,
    ExitArrival,
    StructureDensity,
    StructureBond,
    MaterialAssignment,
    PropertyValue,
    StartingScene,
    GameplayBindingScene,
    GameplayBindingObject,
    EditorOnlyObject,
    RenderingScene,
    EnclosureGridObject,
    CameraAnchor,
    PreviewModelObject,
    PreviewModelAsset,
    ScreenButtonAction,
    ScreenButtonTarget,
    HudBinding,
    InteractableAction,
    InputActionContext,
    InputContextParent,
    DataDocumentFile,
    MaterialTexture,
    PlaytestScene,
    PlaytestObject,
    PlaytestExpectObject,
    PlaytestExpectScene,
    PlaytestTransitionScene,
    PlaytestExit,
    PlaytestArrival,
    DataValue,
    DataKey,
}

impl RefKind {
    /// Whether this place declares the ID rather than naming it.
    pub fn is_definition(self) -> bool {
        matches!(
            self,
            Self::ObjectDefinition
                | Self::GroupDefinition
                | Self::MaterialDefinition
                | Self::SceneFile
                | Self::AssetFile
                | Self::PreviewModelFile
                | Self::InputActionDefinition
                | Self::InputContextDefinition
                | Self::ScreenDefinition
                | Self::ScreenActionDefinition
                | Self::ObjectPropertyDefinition
                | Self::GameSettingDefinition
                | Self::GameplayRoleDefinition
                | Self::DataDocumentDefinition
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ObjectDefinition => "scene object",
            Self::GroupDefinition => "scene group",
            Self::MaterialDefinition => "surface material",
            Self::SceneFile => "scene file",
            Self::AssetFile => "project file",
            Self::PreviewModelFile => "preview model file",
            Self::InputActionDefinition => "input action",
            Self::InputContextDefinition => "input context",
            Self::ScreenDefinition => "screen",
            Self::ScreenActionDefinition => "screen action",
            Self::ObjectPropertyDefinition => "object property declaration",
            Self::GameSettingDefinition => "game setting",
            Self::GameplayRoleDefinition => "gameplay binding role",
            Self::DataDocumentDefinition => "data document",
            Self::GroupMember => "group member",
            Self::TriggerTarget => "trigger target",
            Self::ExitScene => "scene exit destination",
            Self::ExitArrival => "scene exit arrival",
            Self::StructureDensity => "structure piece density",
            Self::StructureBond => "structure bond",
            Self::MaterialAssignment => "material assignment",
            Self::PropertyValue => "typed property value",
            Self::StartingScene => "starting scene",
            Self::GameplayBindingScene => "gameplay binding scene",
            Self::GameplayBindingObject => "gameplay binding object",
            Self::EditorOnlyObject => "editor-only object",
            Self::RenderingScene => "scene rendering settings",
            Self::EnclosureGridObject => "enclosure grid wall",
            Self::CameraAnchor => "editor camera anchor",
            Self::PreviewModelObject => "preview model object",
            Self::PreviewModelAsset => "preview model asset",
            Self::ScreenButtonAction => "screen button action",
            Self::ScreenButtonTarget => "screen button target",
            Self::HudBinding => "HUD binding",
            Self::InteractableAction => "interactable action",
            Self::InputActionContext => "input action context",
            Self::InputContextParent => "input context parent",
            Self::DataDocumentFile => "data document file",
            Self::MaterialTexture => "material texture",
            Self::PlaytestScene => "playtest scene",
            Self::PlaytestObject => "playtest expected object",
            Self::PlaytestExpectObject => "playtest expectation object",
            Self::PlaytestExpectScene => "playtest expectation scene",
            Self::PlaytestTransitionScene => "playtest transition scene",
            Self::PlaytestExit => "playtest transition exit",
            Self::PlaytestArrival => "playtest transition arrival",
            Self::DataValue => "untyped data value",
            Self::DataKey => "untyped data key",
        }
    }
}

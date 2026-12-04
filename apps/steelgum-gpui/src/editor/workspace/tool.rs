use super::app_settings::SettingsPage;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::editor) enum Tool {
    Scenes,
    SceneDraft,
    Objects,
    Warnings,
    Assets,
    AssetStudio,
    Changes,
    Ui,
    Build,
    Agents,
    /// One agent activity entry, opened from the Agents panel.
    AgentEntry,
    Settings,
    Project,
    Starter,
    SettingsPage(SettingsPage),
}

impl Tool {
    pub(super) fn section(self) -> Self {
        match self {
            Self::SettingsPage(_) => Self::Settings,
            Self::SceneDraft => Self::Scenes,
            Self::AgentEntry => Self::Agents,
            tool => tool,
        }
    }

    pub(in crate::editor) fn label(self) -> &'static str {
        match self {
            Self::Scenes => "Scenes",
            Self::SceneDraft => "Scene File",
            Self::Objects => "Objects",
            Self::Warnings => "Warnings",
            Self::Assets => "Assets",
            Self::AssetStudio => "Asset Studio",
            Self::Changes => "Changes",
            Self::Ui => "UI",
            Self::Build => "Build Game",
            Self::Agents => "Agents",
            Self::AgentEntry => "Agent Activity",
            Self::Project => "Project Settings",
            Self::Starter => "New Project",
            Self::Settings => "Settings",
            Self::SettingsPage(page) => page.label(),
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Scenes => "Browse and open the project's scenes.",
            Self::SceneDraft => "Name a new scene or copy the current scene.",
            Self::Objects => "Select and edit objects in the current scene.",
            Self::Warnings => "Inspect potential issues in the working scene.",
            Self::Assets => "Browse and import assets and preview images.",
            Self::AssetStudio => {
                "Browse every model, view it live, dress it, play clips and check clearance."
            }
            Self::Changes => "Review Git changes to scenes, assets, and code.",
            Self::Ui => "Design and preview menus and HUDs.",
            Self::Build => "Build the game, run playtests, and review output.",
            Self::Agents => "See what coding agents are doing through Steelgum's MCP tools.",
            Self::AgentEntry => "Inspect one agent tool call and its images.",
            Self::Project => "Edit the project's name, starting scene, and assets folder.",
            Self::Starter => "Create a project from a starter template.",
            Self::Settings | Self::SettingsPage(_) => "Adjust local Steelgum preferences.",
        }
    }
}

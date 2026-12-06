//! Which surfaces reach each Steelgum operation, what the operation does
//! and the document kinds and asset types it handles.
//!
//! A surface is an MCP tool, an editor command ID or a command line. Command
//! lines start with `steelgum` (the desktop binary's flags, and `steelgum
//! --live` subcommands) or `cargo dev` (the development tool). The
//! capability coverage test checks every name here against the registries,
//! and `steelgum_list_capabilities` serves the table with the registries'
//! own descriptions.

use steelgum::assets::AssetType;
use steelgum::kinds::{EngineKind, KindId};

/// What an operation does to the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    /// Reports on project data or the open window without changing them.
    Reads,
    /// Changes or creates authored project data.
    Authors,
    /// Copies outside files into the project.
    Imports,
    /// Writes new files or builds from existing ones.
    Generates,
    /// Draws images of project content.
    Renders,
    /// Checks the project or the game and reports problems.
    Verifies,
    /// Runs a command, the server or an update.
    Runs,
}

/// The document kinds an operation handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kinds {
    None,
    /// These engine kinds, by kind ID.
    Listed(&'static [KindId]),
    /// Every registered kind, the engine's and the game's.
    Every,
}

/// One operation and every surface that runs it.
pub(crate) struct Operation {
    pub(crate) id: &'static str,
    /// The code that owns the operation, for a reader checking the claim.
    pub(crate) owner: &'static str,
    pub(crate) action: Action,
    pub(crate) kinds: Kinds,
    pub(crate) asset_types: &'static [AssetType],
    pub(crate) mcp: &'static [&'static str],
    pub(crate) editor: &'static [&'static str],
    pub(crate) cli: &'static [&'static str],
}

impl Operation {
    const fn kinds(mut self, kinds: &'static [KindId]) -> Self {
        self.kinds = Kinds::Listed(kinds);
        self
    }

    const fn every_kind(mut self) -> Self {
        self.kinds = Kinds::Every;
        self
    }

    const fn assets(mut self, asset_types: &'static [AssetType]) -> Self {
        self.asset_types = asset_types;
        self
    }
}

const fn op(
    id: &'static str,
    owner: &'static str,
    action: Action,
    mcp: &'static [&'static str],
    editor: &'static [&'static str],
    cli: &'static [&'static str],
) -> Operation {
    Operation {
        id,
        owner,
        action,
        kinds: Kinds::None,
        asset_types: &[],
        mcp,
        editor,
        cli,
    }
}

pub(crate) const OPERATIONS: &[Operation] = &[
    op(
        "project.read",
        "steelgum::project::ProjectManifest::discover and steelgum::playtest::routes",
        Action::Reads,
        &["steelgum_project"],
        &["panel.scenes"],
        &[],
    )
    .kinds(&[<steelgum::project::ProjectManifest as EngineKind>::ID]),
    op(
        "project.validate",
        "steelgum::compatibility::check_project",
        Action::Verifies,
        &["steelgum_validate"],
        &[],
        &["cargo dev verify-game"],
    )
    .every_kind(),
    op(
        "project.changes",
        "editor::project_changes, Git status grouped by file kind",
        Action::Reads,
        &[],
        &["panel.changes"],
        &[],
    ),
    op(
        "game.verify",
        "steelgum::verify_game::verify",
        Action::Verifies,
        &["steelgum_verify_game"],
        &[],
        &["cargo dev verify-game"],
    )
    .kinds(&[<steelgum::audio::SoundBank as EngineKind>::ID])
    .assets(&[AssetType::Audio]),
    op(
        "game.build",
        "steelgum::job::CargoBuild",
        Action::Generates,
        &[],
        &["game.build"],
        &[],
    ),
    op(
        "game.capture",
        "steelgum::capture and game_capture::play, the runner capture interface",
        Action::Renders,
        &["steelgum_play"],
        &[],
        &[],
    ),
    op(
        "playtest.run",
        "steelgum::playtest::run_and_record",
        Action::Verifies,
        &["steelgum_run_playtest"],
        &["playtest.run"],
        &["cargo dev --playtest"],
    ),
    op(
        "scene.read",
        "steelgum::scene_links::read_scene",
        Action::Reads,
        &["steelgum_scene"],
        &["panel.objects"],
        &[],
    )
    .kinds(&[steelgum::SCENE_KIND]),
    op(
        "scene.edit",
        "steelgum::scene_ops through live_bridge::authoring_tools::edit_scene",
        Action::Authors,
        &["steelgum_edit_scene", "steelgum_edit_object"],
        &[],
        &[],
    )
    .kinds(&[steelgum::SCENE_KIND]),
    op(
        "document.read",
        "steelgum::documents: the project's documents and the registered kinds",
        Action::Reads,
        &["steelgum_documents"],
        &[],
        &[],
    )
    .every_kind(),
    op(
        "document.edit",
        "steelgum::documents patch and create",
        Action::Authors,
        &["steelgum_edit_document"],
        &[],
        &["steelgum --edit-document"],
    )
    .every_kind(),
    op(
        "input.edit",
        "steelgum::documents patch of the manifest's input, checked by steelgum::input::InputConfig::validate",
        Action::Authors,
        &["steelgum_edit_document"],
        &[],
        &[],
    )
    .kinds(&[<steelgum::project::ProjectManifest as EngineKind>::ID]),
    op(
        "materials.read",
        "steelgum::materials library and its uses",
        Action::Reads,
        &["steelgum_materials"],
        &[],
        &[],
    )
    .kinds(&[<steelgum::materials::MaterialLibrary as EngineKind>::ID])
    .assets(&[AssetType::Texture]),
    op(
        "materials.edit",
        "steelgum::materials edit of materials.json",
        Action::Authors,
        &["steelgum_edit_material"],
        &[],
        &[],
    )
    .kinds(&[<steelgum::materials::MaterialLibrary as EngineKind>::ID])
    .assets(&[AssetType::Texture]),
    op(
        "materials.assign",
        "steelgum::scene_edit::apply_scene_edit with material assignments",
        Action::Authors,
        &["steelgum_assign_material"],
        &[],
        &[],
    )
    .kinds(&[<steelgum::materials::MaterialLibrary as EngineKind>::ID]),
    op(
        "references.find",
        "steelgum::references::find_references",
        Action::Reads,
        &["steelgum_find_references"],
        &[],
        &["steelgum --find-references"],
    )
    .every_kind(),
    op(
        "references.rename",
        "steelgum::references::rename_id",
        Action::Authors,
        &["steelgum_rename_id"],
        &[],
        &["steelgum --rename-id"],
    )
    .every_kind(),
    op(
        "files.adopt",
        "steelgum::identity::files::adopt_files",
        Action::Generates,
        &["steelgum_adopt_assets"],
        &[],
        &["steelgum --adopt-files"],
    )
    .kinds(&[<steelgum::identity::files::FileIdentity as EngineKind>::ID]),
    op(
        "project.upgrade",
        "steelgum::kinds::upgrade_project",
        Action::Authors,
        &["steelgum_upgrade_project"],
        &["project.upgrade"],
        &["steelgum --upgrade-project"],
    )
    .every_kind(),
    op(
        "asset.inspect",
        "steelgum_model::inspect",
        Action::Reads,
        &["steelgum_inspect_asset"],
        &[],
        &["steelgum --inspect-asset"],
    )
    .assets(&[AssetType::Model]),
    op(
        "asset.rebuild_skeleton",
        "steelgum_model::rebuild_skeleton",
        Action::Generates,
        &["steelgum_rebuild_skeleton"],
        &[],
        &["steelgum --rebuild-skeleton"],
    )
    .assets(&[AssetType::Model]),
    op(
        "recipe.run",
        "steelgum_blender::plan and steelgum_blender::run through recipes::execute",
        Action::Generates,
        &["steelgum_run_recipe"],
        &["recipe.run", "recipe.cancel"],
        &["steelgum --run-recipe"],
    )
    .kinds(&[steelgum::recipe::RECIPE_KIND]),
    op(
        "animation.strip",
        "studio::animation::strip",
        Action::Renders,
        &["steelgum_animation_strip"],
        // The Asset Studio resolves the same clip plan to pose a chosen
        // asset and clip live.
        &["studio.select_asset", "studio.select_clip"],
        &["steelgum --animation-strip"],
    )
    .assets(&[AssetType::Model]),
    op(
        "look.read",
        "steelgum::look::load, a document of the asset look kind",
        Action::Reads,
        &["steelgum_documents"],
        &["studio.open_look"],
        &[],
    )
    .kinds(&[<steelgum::look::AssetLook as EngineKind>::ID])
    .assets(&[AssetType::Model]),
    op(
        "look.save",
        "steelgum::look::save through steelgum::documents::edit",
        Action::Authors,
        &["steelgum_edit_document"],
        &["studio.save_look"],
        &[],
    )
    .kinds(&[<steelgum::look::AssetLook as EngineKind>::ID])
    .assets(&[AssetType::Model]),
    op(
        "asset.render",
        "studio::render, the offscreen render job",
        Action::Renders,
        &["steelgum_render"],
        &[],
        &[],
    )
    .kinds(&[<steelgum::materials::MaterialLibrary as EngineKind>::ID])
    .assets(&[AssetType::Model, AssetType::Texture]),
    op(
        "asset.import",
        "steelgum::assets::import::import_asset and steelgum::assets::set_provenance, through asset_import::run",
        Action::Imports,
        &["steelgum_import_asset"],
        &["assets.import", "panel.assets"],
        &["steelgum --import-asset"],
    )
    .kinds(&[<steelgum::identity::files::FileIdentity as EngineKind>::ID])
    .assets(&[AssetType::Model, AssetType::Texture, AssetType::Audio]),
    op(
        "flags.list",
        "review_flags::list",
        Action::Reads,
        &["steelgum_flags"],
        &["settings.agent_access"],
        &[],
    ),
    op(
        "flags.resolve",
        "review_flags::resolve",
        Action::Authors,
        &["steelgum_resolve_flag"],
        &[],
        &[],
    ),
    op(
        "window.status",
        "live_bridge::Query::Status",
        Action::Reads,
        &["steelgum_status"],
        &[],
        &["steelgum --live status"],
    ),
    op(
        "window.objects",
        "live_bridge::Query::ListObjects",
        Action::Reads,
        &["steelgum_list_objects"],
        &["panel.objects"],
        &["steelgum --live list-objects"],
    ),
    op(
        "window.capture",
        "live_bridge::Query::Capture and Query::CaptureWindow",
        Action::Renders,
        &["steelgum_capture"],
        &[],
        &["steelgum --live capture", "steelgum --live capture-window"],
    ),
    op(
        "editor.list_commands",
        "editor::workspace::commands::all",
        Action::Reads,
        &["steelgum_list_commands"],
        &["workspace.command_palette"],
        &["steelgum --live list-commands"],
    ),
    op(
        "editor.run_command",
        "ReviewWindow::run_command",
        Action::Runs,
        &["steelgum_run_command"],
        &["workspace.command_palette"],
        &["steelgum --live run COMMAND_ID"],
    ),
    op(
        "server.build",
        "mcp_supervisor: the build and project folder serving the tools, and switching them",
        Action::Runs,
        &["steelgum_server"],
        &[],
        &["steelgum --version", "steelgum --mcp"],
    ),
    op(
        "setup.check",
        "steelgum::dependencies::check_all, run by setup::check",
        Action::Verifies,
        &["steelgum_status"],
        &["setup.check"],
        &["steelgum --check-setup"],
    ),
    op(
        "app.update",
        "steelgum_update::check_for_updates and begin_install",
        Action::Runs,
        &[],
        &["updates.check", "settings.updates"],
        &["steelgum --check-updates", "steelgum --update"],
    ),
    op(
        "capabilities.list",
        "capabilities::index, generated from the operation table and the MCP, editor and command line registries",
        Action::Reads,
        &["steelgum_list_capabilities"],
        &[],
        &["steelgum --list-capabilities"],
    ),
];

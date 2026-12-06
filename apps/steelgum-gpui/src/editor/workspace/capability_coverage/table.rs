//! Which surfaces reach each Steelgum operation, and why the rest do not.
//!
//! A surface is an MCP tool, an editor command ID or a command line. Command
//! lines start with `steelgum` (the desktop binary's flags, and `steelgum
//! --live` subcommands) or `cargo dev` (the development tool).

/// One operation and every surface that runs it.
pub(super) struct Operation {
    pub(super) id: &'static str,
    /// The code that owns the operation, for a reader checking the claim.
    pub(super) owner: &'static str,
    pub(super) mcp: &'static [&'static str],
    pub(super) editor: &'static [&'static str],
    pub(super) cli: &'static [&'static str],
}

/// A surface or operation that is allowed to break a coverage rule.
pub(super) struct Exemption {
    pub(super) id: &'static str,
    pub(super) reason: &'static str,
}

const fn op(
    id: &'static str,
    owner: &'static str,
    mcp: &'static [&'static str],
    editor: &'static [&'static str],
    cli: &'static [&'static str],
) -> Operation {
    Operation {
        id,
        owner,
        mcp,
        editor,
        cli,
    }
}

const fn exempt(id: &'static str, reason: &'static str) -> Exemption {
    Exemption { id, reason }
}

pub(super) const OPERATIONS: &[Operation] = &[
    op(
        "project.read",
        "steelgum::project::ProjectManifest::discover and steelgum::playtest::routes",
        &["steelgum_project"],
        &["panel.scenes"],
        &[],
    ),
    op(
        "project.validate",
        "steelgum::compatibility::check_project",
        &["steelgum_validate"],
        &[],
        &["cargo dev verify-game"],
    ),
    op(
        "project.changes",
        "editor::project_changes, Git status grouped by file kind",
        &[],
        &["panel.changes"],
        &[],
    ),
    op(
        "game.verify",
        "steelgum::verify_game::verify",
        &["steelgum_verify_game"],
        &[],
        &["cargo dev verify-game"],
    ),
    op(
        "game.build",
        "steelgum::job::CargoBuild",
        &[],
        &["game.build"],
        &[],
    ),
    op(
        "game.capture",
        "steelgum::capture and game_capture::play, the runner capture interface",
        &["steelgum_play"],
        &[],
        &[],
    ),
    op(
        "playtest.run",
        "steelgum::playtest::run_and_record",
        &["steelgum_run_playtest"],
        &["playtest.run"],
        &["cargo dev --playtest"],
    ),
    op(
        "scene.read",
        "steelgum::scene_links::read_scene",
        &["steelgum_scene"],
        &["panel.objects"],
        &[],
    ),
    op(
        "scene.edit",
        "steelgum::scene_ops through live_bridge::authoring_tools::edit_scene",
        &["steelgum_edit_scene", "steelgum_edit_object"],
        &[],
        &[],
    ),
    op(
        "document.read",
        "steelgum::documents: the project's documents and the registered kinds",
        &["steelgum_documents"],
        &[],
        &[],
    ),
    op(
        "document.edit",
        "steelgum::documents patch and create",
        &["steelgum_edit_document"],
        &[],
        &[],
    ),
    op(
        "materials.read",
        "steelgum::materials library and its uses",
        &["steelgum_materials"],
        &[],
        &[],
    ),
    op(
        "materials.edit",
        "steelgum::materials edit of materials.json",
        &["steelgum_edit_material"],
        &[],
        &[],
    ),
    op(
        "materials.assign",
        "steelgum::scene_edit::apply_scene_edit with material assignments",
        &["steelgum_assign_material"],
        &[],
        &[],
    ),
    op(
        "references.find",
        "steelgum::references::find_references",
        &["steelgum_find_references"],
        &[],
        &["steelgum --find-references"],
    ),
    op(
        "references.rename",
        "steelgum::references::rename_id",
        &["steelgum_rename_id"],
        &[],
        &["steelgum --rename-id"],
    ),
    op(
        "files.adopt",
        "steelgum::identity::files::adopt_files",
        &["steelgum_adopt_assets"],
        &[],
        &["steelgum --adopt-files"],
    ),
    op(
        "project.upgrade",
        "steelgum::kinds::upgrade_project",
        &["steelgum_upgrade_project"],
        &["project.upgrade"],
        &["steelgum --upgrade-project"],
    ),
    op(
        "asset.inspect",
        "steelgum_model::inspect",
        &["steelgum_inspect_asset"],
        &[],
        &["steelgum --inspect-asset"],
    ),
    op(
        "asset.rebuild_skeleton",
        "steelgum_model::rebuild_skeleton",
        &["steelgum_rebuild_skeleton"],
        &[],
        &["steelgum --rebuild-skeleton"],
    ),
    op(
        "recipe.run",
        "steelgum_blender::plan and steelgum_blender::run through recipes::execute",
        &["steelgum_run_recipe"],
        &["recipe.run", "recipe.cancel"],
        &["steelgum --run-recipe"],
    ),
    op(
        "animation.strip",
        "studio::animation::strip",
        &["steelgum_animation_strip"],
        // The Asset Studio resolves the same clip plan to pose a chosen
        // asset and clip live.
        &["studio.select_asset", "studio.select_clip"],
        &["steelgum --animation-strip"],
    ),
    op(
        "look.read",
        "steelgum::look::load, a document of the asset look kind",
        &["steelgum_documents"],
        &["studio.open_look"],
        &[],
    ),
    op(
        "look.save",
        "steelgum::look::save through steelgum::documents::edit",
        &["steelgum_edit_document"],
        &["studio.save_look"],
        &[],
    ),
    op(
        "asset.render",
        "studio::render, the offscreen render job",
        &["steelgum_render"],
        &[],
        &[],
    ),
    op(
        "asset.import",
        "editor::assets, copying a file into the assets folder",
        &[],
        &["panel.assets"],
        &[],
    ),
    op(
        "flags.list",
        "review_flags::list",
        &["steelgum_flags"],
        &["settings.agent_access"],
        &[],
    ),
    op(
        "flags.resolve",
        "review_flags::resolve",
        &["steelgum_resolve_flag"],
        &[],
        &[],
    ),
    op(
        "window.status",
        "live_bridge::Query::Status",
        &["steelgum_status"],
        &[],
        &["steelgum --live status"],
    ),
    op(
        "window.objects",
        "live_bridge::Query::ListObjects",
        &["steelgum_list_objects"],
        &["panel.objects"],
        &["steelgum --live list-objects"],
    ),
    op(
        "window.capture",
        "live_bridge::Query::Capture and Query::CaptureWindow",
        &["steelgum_capture"],
        &[],
        &["steelgum --live capture", "steelgum --live capture-window"],
    ),
    op(
        "editor.list_commands",
        "editor::workspace::commands::all",
        &["steelgum_list_commands"],
        &["workspace.command_palette"],
        &["steelgum --live list-commands"],
    ),
    op(
        "editor.run_command",
        "ReviewWindow::run_command",
        &["steelgum_run_command"],
        &["workspace.command_palette"],
        &["steelgum --live run COMMAND_ID"],
    ),
    op(
        "server.build",
        "mcp_supervisor: the build serving the tools, and switching it",
        &["steelgum_server"],
        &[],
        &["steelgum --version", "steelgum --mcp"],
    ),
    op(
        "setup.check",
        "steelgum::dependencies::check_all, run by setup::check",
        &["steelgum_status"],
        &["setup.check"],
        &["steelgum --check-setup"],
    ),
    op(
        "app.update",
        "steelgum_update::check_for_updates and begin_install",
        &[],
        &["updates.check", "settings.updates"],
        &["steelgum --check-updates", "steelgum --update"],
    ),
];

/// Operations that lack an MCP tool or a human surface. A reason starting
/// `Gap:` is missing work, and docs/agent-interface.md's Tool requests table
/// names the operation ID. Any other reason is a decision.
pub(super) const MISSING_SURFACES: &[Exemption] = &[
    exempt(
        "project.changes",
        "Gap: no MCP tool lists Git changes grouped like the Changes panel; steelgum_list_objects covers only the open scene's objects",
    ),
    exempt(
        "game.build",
        "Gap: no headless MCP tool builds the game with diagnostics; agents reach Build Game only through steelgum_run_command with a window open",
    ),
    exempt(
        "game.capture",
        "Gap: no editor command or CLI takes shots through the runner capture interface; steelgum --capture only forwards to the bundled player",
    ),
    exempt(
        "scene.edit",
        "Gap: no CLI runs a scene batch, and the Properties form edits objects outside the editor command registry",
    ),
    exempt(
        "document.read",
        "Gap: no editor command or CLI lists documents, reads one or describes a registered kind's schema",
    ),
    exempt(
        "document.edit",
        "Gap: no CLI patches or creates a document; the Game Settings page edits only game settings, outside the command registry",
    ),
    exempt(
        "materials.read",
        "Gap: no editor command or CLI lists the material library and which objects use each material",
    ),
    exempt(
        "materials.edit",
        "Gap: no editor command or CLI adds or replaces a surface material",
    ),
    exempt(
        "materials.assign",
        "Gap: no editor command or CLI assigns materials; the editor has no material picker",
    ),
    exempt(
        "asset.render",
        "Gap: no editor command or CLI renders an isolated view; steelgum --render-job only runs a job file the MCP server wrote",
    ),
    exempt(
        "asset.import",
        "Gap: no MCP tool imports an asset file; only the Assets panel copies one in",
    ),
    exempt(
        "flags.resolve",
        "Gap: no editor command or CLI marks a review flag handled",
    ),
    exempt(
        "app.update",
        "Installing an update replaces the binary that serves the agent, so the person decides when; steelgum_server reports the running build",
    ),
];

const NAVIGATION: &str = "Window navigation, not an operation on project data; agents run it through steelgum_run_command";
const VIEW: &str = "Changes what the open window shows, not project data; agents run it through steelgum_run_command and see it with steelgum_capture";
const PLAY_SESSION: &str = "Runs the game in the open window's play session; agents see the running game through steelgum_play and run routes through steelgum_run_playtest";
const PLAYBACK: &str = "Moves the Asset Studio's playhead over the clip it already posed; agents render chosen clip times with steelgum_animation_strip";
const STUDIO: &str = "Changes the Asset Studio's unsaved look or live view, not project data; agents run it through steelgum_run_command, see it with steelgum_capture target asset_studio, and pose the same look headless with steelgum_render";
const SWITCH_PROJECT: &str = "Changes which project the open window holds, not project data; agents run it through steelgum_run_command when Settings -> Agent Access allows it";
const SETUP_CHOICE: &str = "Changes Settings → Setup on this computer, not project data; agents run it through steelgum_run_command and read the result in steelgum_status's setup block";
const UNDO: &str =
    "The open window's Undo history; agent edits to the scene it shows enter it as \"agent edit\"";

/// Surfaces that run no Steelgum operation, with the reason.
pub(super) const SURFACES_WITHOUT_OPERATION: &[Exemption] = &[
    exempt("workspace.find_tool", NAVIGATION),
    exempt("workspace.toggle_menu", NAVIGATION),
    exempt("scene.open", VIEW),
    exempt("asset.preview", VIEW),
    exempt("panel.warnings", NAVIGATION),
    exempt("panel.ui", NAVIGATION),
    exempt("panel.build", NAVIGATION),
    exempt("panel.agents", NAVIGATION),
    exempt("panel.settings", NAVIGATION),
    exempt("panel.close_properties", NAVIGATION),
    exempt("settings.general", NAVIGATION),
    exempt("settings.viewport", NAVIGATION),
    exempt("settings.environment", NAVIGATION),
    exempt("settings.game", NAVIGATION),
    exempt("settings.debug", NAVIGATION),
    exempt("setup.open", NAVIGATION),
    exempt("setup.show_problems", VIEW),
    exempt("setup.close_problems", VIEW),
    exempt("setup.dismiss", SETUP_CHOICE),
    exempt("setup.remind", SETUP_CHOICE),
    exempt("setup.set_path", SETUP_CHOICE),
    exempt("setup.clear_path", SETUP_CHOICE),
    exempt(
        "setup.copy_command",
        "Copies an install command to the person's clipboard; agents read the commands in steelgum_status's setup block",
    ),
    exempt("panel.asset_studio", NAVIGATION),
    exempt("studio.open_agent_entry", NAVIGATION),
    exempt(
        "studio.refresh",
        "Lists the project's models and clips again for the Asset Studio's browser; agents find them with steelgum_inspect_asset",
    ),
    exempt("studio.filter", STUDIO),
    exempt("studio.search", STUDIO),
    exempt("studio.toggle_layer", STUDIO),
    exempt("studio.hide_joints", STUDIO),
    exempt("studio.attach", STUDIO),
    exempt("studio.detach", STUDIO),
    exempt("studio.clear_clip", STUDIO),
    exempt("studio.display", STUDIO),
    exempt("studio.toggle_overlay", STUDIO),
    exempt("studio.set_joints", STUDIO),
    exempt("studio.orbit", STUDIO),
    exempt("studio.frame", STUDIO),
    exempt("studio.select_joint", STUDIO),
    exempt("studio.toggle_clearance", STUDIO),
    exempt("studio.toggle_play", PLAYBACK),
    exempt("studio.play", PLAYBACK),
    exempt("studio.pause", PLAYBACK),
    exempt("studio.seek", PLAYBACK),
    exempt("studio.step_forward", PLAYBACK),
    exempt("studio.step_back", PLAYBACK),
    exempt("studio.set_speed", PLAYBACK),
    exempt("studio.toggle_loop", PLAYBACK),
    exempt("project.open", SWITCH_PROJECT),
    exempt("project.open_recent", SWITCH_PROJECT),
    exempt("project.open_example", SWITCH_PROJECT),
    exempt("history.undo", UNDO),
    exempt("history.redo", UNDO),
    exempt("object.select", VIEW),
    exempt("object.deselect", VIEW),
    exempt("viewport.focus_object", VIEW),
    exempt("viewport.frame_scene", VIEW),
    exempt("viewport.scene_start", VIEW),
    exempt("viewport.view_3d", VIEW),
    exempt("viewport.view_2d", VIEW),
    exempt("revision.before", VIEW),
    exempt("revision.after", VIEW),
    exempt("game.play", PLAY_SESSION),
    exempt("game.play_scene", PLAY_SESSION),
    exempt("game.stop", PLAY_SESSION),
    exempt("game.restart", PLAY_SESSION),
    exempt(
        "review.save_flag",
        "The person's request to an agent; agents read flags with steelgum_flags and close them with steelgum_resolve_flag",
    ),
    exempt("steelgum --help", "Prints the command line usage"),
    exempt(
        "steelgum --agent",
        "Older scene report and review request text read through the editor's project loader, not the operations steelgum_scene and steelgum_flags use",
    ),
    exempt(
        "steelgum --render-job",
        "Internal: the short-lived renderer process that steelgum_render starts with a job file it wrote",
    ),
    exempt(
        "steelgum --animation-strip-job",
        "Internal: the short-lived renderer process that the animation strip operation starts with a job file it wrote",
    ),
    exempt(
        "steelgum --scene",
        "Forwards --scene and --capture to the bundled steelgum-player runner",
    ),
    exempt(
        "cargo dev",
        "Builds and relaunches the Steelgum desktop app on each save; engine development tooling",
    ),
    exempt(
        "cargo dev --build-only",
        "Builds the Steelgum desktop app itself; engine development tooling",
    ),
    exempt(
        "cargo dev write-fixture",
        "Writes a migration fixture in Steelgum's own schemas folder from the step's output; engine development tooling, not a project operation",
    ),
];

/// Tools allowed to break the naming rule.
pub(super) const NAMING_EXEMPTIONS: &[Exemption] = &[exempt(
    "steelgum_server",
    "Answered by the MCP supervisor, not the project: it reports the serving build and can switch it to another engine worktree",
)];

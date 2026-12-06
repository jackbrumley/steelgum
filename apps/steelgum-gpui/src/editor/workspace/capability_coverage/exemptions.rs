//! The surfaces and operations allowed to break a capability coverage
//! rule, each with its reason.

/// A surface or operation that is allowed to break a coverage rule.
pub(super) struct Exemption {
    pub(super) id: &'static str,
    pub(super) reason: &'static str,
}

const fn exempt(id: &'static str, reason: &'static str) -> Exemption {
    Exemption { id, reason }
}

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
        "input.edit",
        "Gap: no editor command or CLI edits an input action's bindings or mode; agents patch the manifest's /input/actions with steelgum_edit_document",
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
    exempt(
        "cargo dev mint-uuid",
        "Prints a new UUID for a registry constant in Steelgum's own source; engine development tooling, not a project operation",
    ),
];

/// Tools allowed to break the naming rule.
pub(super) const NAMING_EXEMPTIONS: &[Exemption] = &[exempt(
    "steelgum_server",
    "Answered by the MCP supervisor, not the project: it reports the serving build and project folder, and can switch them to another engine worktree or project folder",
)];

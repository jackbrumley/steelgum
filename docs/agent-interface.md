# Steelgum agent interface

Steelgum aims to let a coding agent do most of the work on a game: read the
project, change it, see the result, test it and hand back a reviewable Git
diff. The maintainer reviews and steers from the editor. This page records
how the agent interface is built and what comes next.

## Principles

1. **One command layer.** Each operation is a typed, validated command in the
   `steelgum` crate. A command checks the base revision, rejects a stale file,
   writes atomically and returns what changed. The editor, the CLI and MCP
   call the same command. A new editor feature gets its MCP tool by exposing
   that command, so the two cannot drift apart.
2. **Headless first, live as an extra.** Project tools work from the game
   folder without a window. Several agents in several worktrees can each run
   their own server. Live tools attach to an open Steelgum window for what the
   person is looking at: the selection, the viewport and the Undo history.
3. **The person controls access.** **Settings → Agent Access** turns the MCP
   tools on or off, and they start off. Every call reads the setting, so
   turning it off stops running servers at their next call. The server is not
   a network service. A coding agent starts `steelgum --mcp` as its own child
   process and talks to it over standard input and output. It opens no port,
   so only programs running on the computer as the same user can reach it.
4. **Code in files, data through tools.** Agents edit Rust with ordinary file
   tools, and the Git diff is the review. MCP is for what an agent cannot see
   (rendered frames, the running game, live state) and for data with rules
   (stable IDs, references, validation, stale checks).
5. **Move tuning into data.** When an agent changes a Rust constant only to
   tune the game, move that value into authored data instead. The editor and
   MCP can then edit, validate and preview it. Groundsector's walk speed and
   cover resistance already work this way through `game_settings`.
6. **Few generic tools.** Prefer a small set of verbs over a schema the game
   can extend, rather than one tool per editor feature. Every tool definition
   costs agent context.
7. **Files stay the source of truth.** Every edit writes project files.
   Nothing lives only in editor memory.
8. **Add a tool when an agent hits a wall without it.** The same rule as
   adding engine concepts only when a game needs them.

## Available tools

`steelgum --mcp` serves both sets. See the
[desktop workspace guide](../apps/steelgum-gpui/README.md#live-editor-and-mcp)
for setup and arguments.

`steelgum --mcp` is a supervisor that runs the server as a worker process.
After a rebuild it moves the session to the new build once the worker is
idle, and sends `notifications/tools/list_changed`, so a running agent
session gets new tools without a restart. `--engine-worktree PATH` serves
the tools from another Steelgum worktree's debug build, and
`steelgum_server` reports or switches the build at runtime. The worker gets
the agent's process ID in `STEELGUM_MCP_CLIENT_PID`, because its own parent
is the supervisor. See
[Fresh tools after a rebuild](../apps/steelgum-gpui/README.md#fresh-tools-after-a-rebuild).

### Working in a game worktree

An agent on a game branch works in a game worktree, but its MCP server
started with the main checkout as `--project`. `steelgum_server` with
`{"project": "/absolute/game-worktree"}` points every project tool
(`steelgum_run_recipe`, `steelgum_edit_document`, `steelgum_validate` and
the rest) at the worktree without restarting the session. The folder must
hold a valid `steelgum.json`; otherwise the call names the problem and keeps
the current project. The switch waits until the worker is idle, reports the
`previous_project` and the new `project`, and lasts for the session,
through worker restarts after a rebuild or a crash. It never writes the
person's settings, and `{"project": null}` returns to the configured
project. With no arguments `steelgum_server` reports the current project
root. Agent Access and every per-call check still apply. Every live window
query carries the session's project root, and the window refuses, in the
same step that handles the query, one that would act on another project,
naming both folders;
`steelgum_status` and `steelgum_list_commands` report `session_project` and
`project_mismatch` instead, and `steelgum_run_command` `project.open` with
the session's folder opens it in the window. A person without an agent
passes `--project PATH` to each CLI command, such as
`steelgum --run-recipe`, or opens the worktree in the editor. See
[Working in a game worktree](../apps/steelgum-gpui/README.md#working-in-a-game-worktree).

Claude Code keeps each tool's input schema from the time it connected.
After a schema change, such as a new argument, the supervisor's hot swap
and `list_changed` may not refresh the schemas the client shows, so the
agent may still see the old arguments. Reconnect the client (`/mcp` in
Claude Code) to load the new schemas. The server itself already serves
them: `tools/list` returns the current schema.

| Tool | Needs a window | Purpose |
|---|---|---|
| `steelgum_project` | No | Manifest, scene files and playtest routes |
| `steelgum_scene` | No | A saved scene's objects, groups and fingerprint |
| `steelgum_validate` | No | Whether the project loads with this engine: each problem in `steelgum.json`, materials, scenes, routes and registered data with its file, field and reason; warnings for coplanar faces and for referenced files whose sidecar records no provenance (`no_provenance`) |
| `steelgum_verify_game` | No | `cargo dev verify-game` through MCP: compatibility, the Steelgum path dependency, fmt, Clippy, tests and the declared sound events against the sound banks, with each step's result. `only` and `skip` select steps; a failed Cargo step returns its first error's `location` and its `errors`; `verbose` adds the last log lines |
| `steelgum_edit_object` | No | Change an object's center, size, color, `blocks` (its collision layers: `movement`, `bodies`, `camera`, `projectiles`), behavior, mover, interactable or typed properties; a one-operation `steelgum_edit_scene` batch |
| `steelgum_edit_scene` | No | A batch of object and group operations against one scene revision, applied in order and written once. Each operation checks its own targets and new IDs; the scene and project rules check only the result, so a batch may pass through an invalid scene. `create_object` and `set_object` take `blocks`, the object's collision layers (`create_object` defaults to every layer). Goes through the open window's Undo history when it shows the scene. `dry_run` checks it and returns the changes without writing |
| `steelgum_documents` | No | List the editable JSON documents and the registered document kinds, read one document (or one JSON Pointer inside it) with its sha256, or describe a kind with its JSON Schema |
| `steelgum_edit_document` | No | Patch `steelgum.json`, a playtest route, a document of a registered kind (an engine kind or the game's own; at its fixed path, or a path its name patterns match, such as `assets/door.preview.json`), or create one; checked by the kind's schema and rules, Steelgum's rules and the game's check command before writing. A new record gets a minted `uuid`, a new file of a kind that stores its own file `uuid` (a preview model, a clip) gets a minted one, a label in a reference field becomes the UUID it names, and a change to an existing `uuid`, `kind` or `version` is refused; `identity` lists each. `dry_run` returns the changed values and planned text without writing. `steelgum --edit-document` runs it from a shell |
| `steelgum_run_playtest` | No | Build the game and run one route, saved to the editor's playtest history. Routes for games on the runner kit assert on declared state; reports include the final state, frame times and the run's mode (rules-only unless the route sets `"mode": "full"`). `trace_state` adds a per-tick state timeline. `cargo dev --playtest` runs the same operation from a shell |
| `steelgum_play` | No | Build the game, or another worktree of it, and screenshot listed views of the running game, returned inline, with each screenshot's declared state, frame times and image warnings, and with `visibility` or `focus` a report of which scene objects it shows and which are hidden ([Visibility reports](#visibility-reports)). Version 2 runners render offscreen with no window. `describe: true` returns the game declaration: shot fields, state keys and their schemas. `GAME --describe` and `GAME --capture` run the same from a shell |
| `steelgum_render` | No | Still PNGs of one model asset, skinned assets posed on one skeleton, a few scene objects or material swatches in isolation, rendered offscreen, returned inline; optional clearance between posed assets |
| `steelgum_inspect_asset` | No | A glTF model's meshes, materials, bounds, skeleton, skins, animation clips and morph targets, with warnings such as a flat rig. `steelgum --inspect-asset MODEL.glb` prints the same report |
| `steelgum_import_asset` | No | Copy a GLB or glTF model with the buffers and images it names, a PBR texture set or a WAV sound into the assets folder, check it loads and record its provenance (source, author, SPDX licence, purchase note, and the required `imported` date, `YYYY-MM-DD`) in each file's `.uid` sidecar; reports bounds, joints, materials with texture maps, UV sets and texture sizes, or the sound's format. `asset` records or corrects the provenance of a file already there. `steelgum --import-asset` and the `assets.import` editor command run the same operation |
| `steelgum_list_capabilities` | No | Every operation with the MCP tools, editor commands and command lines that run it, what it does and the document kinds and asset types it handles, generated from the registries; filters `kind`, `asset_type` and `text`. `steelgum --list-capabilities` prints the same |
| `steelgum_rebuild_skeleton` | No | Rebuild a skinned GLB's joint hierarchy from a reference skeleton by joint name and write a new GLB inside the project, keeping mesh, weights, materials and bind pose; `dry_run` reports the matches and bind-pose error. `steelgum --rebuild-skeleton` runs it from a shell |
| `steelgum_animation_strip` | No | Any clip on skinned assets at chosen times from several views, as one labelled PNG grid or separate frames, with ground, skeleton, joint trail and contact overlays; returns root positions, contact states and each contact joint's slide in metres. `steelgum --animation-strip` runs the same operation |
| `steelgum_run_recipe` | No | Run a `steelgum.recipe` document in headless Blender: a blockout, UV unwrap, bake, decimate, levels of detail, procedural texture, decal or preview render. Outputs are checked (models load, images have their size) and written as new files; inputs never change. Returns the written files, preview images inline, the step's notes and the run's log folder. `dry_run` validates and lists the planned outputs and whether Blender was found. `steelgum --run-recipe` and the editor's `recipe.run` run the same operation |
| `steelgum_materials` | No | The surface material library, its fingerprint, the file of each texture UUID and which objects use each material |
| `steelgum_edit_material` | No | Add a surface material to `materials.json`, or replace the one its `uuid` names (refused without it, as in document edits), validating every texture; textures are given as a path or file UUID, and a path gets a `.uid` sidecar |
| `steelgum_assign_material` | No | Set or clear the material of objects and groups in a saved scene, in one edit |
| `steelgum_find_references` | No | Every definition of and reference to an ID, a project file path or a record's UUID, each with its file, JSON Pointer, kind and stored `uuid`, and game code lines that spell it out. `steelgum --find-references` runs the same search from a shell |
| `steelgum_rename_id` | No | Relabel an object, group or material, named by label or UUID (with `scene` when several scenes define the label): one field in one file. It keeps its UUID, and every reference stores that UUID, so none changes; `dry_run` returns the plan. Game code string literals block the write unless allowed. `steelgum --rename-id` runs it from a shell |
| `steelgum_upgrade_project` | No | Raise every authored file of the project to its kind's current format version in one stale-checked batch, with the `.uid` sidecars migrated file references need; `dry_run` returns the per-file plan. `steelgum --upgrade-project` and the editor command `project.upgrade` run the same operation |
| `steelgum_adopt_assets` | No | Give every file in a project folder a `.uid` sidecar with a new UUID, skipping files that have one and Steelgum's own formats; `dry_run` lists the files. `steelgum --adopt-files` runs it from a shell |
| `steelgum_flags` | No | Objects the person flagged for review, with notes |
| `steelgum_resolve_flag` | No | Mark a flag handled, with what changed |
| `steelgum_server` | No | The worker's binary, build time, commit and protocol versions, and the session's project root; `engine_worktree` switches to another Steelgum worktree's build, `project` points the project tools at another project folder for the rest of the session |
| `steelgum_status` | Yes | Open project, selection, build state, and `setup`: the setup check of the external tools this computer needs (see [Setup check](#setup-check)) |
| `steelgum_list_objects` | Yes | Displayed objects and changes against Git |
| `steelgum_capture` | Yes | PNG of the viewport or a framed object; with `target`, the whole editor window or one panel as drawn (Linux X11): `toolbar`, `navigation`, `workspace` (the centre with its toolbars and the Properties pane over it), `scene` (the viewport alone, left of Properties), `properties` or `asset_studio` (the Asset Studio's live view, inspector and transport). Viewport and window captures wait while the viewports draw until they show the last command, and fail with the stalled step instead of capturing an earlier frame: after 20 s with no new frame, or 60 s of frames that never settle |
| `steelgum_list_commands` | Yes | The editor's command IDs with titles, shortcuts, arguments, enabled state and `disabled_reason`, plus the window state with `recent_projects` and `last_project_error` |
| `steelgum_run_command` | Yes | Run one editor command by ID, as a button or shortcut would, and return the window state |

Review flags replace copying requests through the clipboard. The person flags
an object with a note. The agent lists open flags, makes the change and
resolves the flag with a short account. Flags live in the Steelgum state
directory per worktree and never enter Git.

### Setup check

`steelgum::dependencies` owns the external tools and libraries Steelgum
relies on: Git, a working GPU driver, rustup, the Rust toolchain the project
pins, the ALSA development files on Linux, Blender and sccache. The README's
[setup table](../README.md#set-up-a-development-machine) lists each one
with its minimum version and install commands, generated from the registry.

- `steelgum_status` returns `setup` with `state` (`not_started`, `checking`
  or `checked`), `problems_window_open`, `problems` (the IDs the problems
  window lists for the open project), `dismissed`, `error` (why the check
  could not run, if it could not) and `report`. The report has `os`,
  `ready` (no required dependency has a problem), `rust_channel` and
  `dependencies`. Each dependency has `id`, `name`, `requirement`,
  `category`, `features`, `purpose`, `minimum_version`, `minimum_reason`, `status`
  (`found`, `too_old`, `missing` or `broken`) with its `version`, `path`,
  `found`, `minimum` or `reason`, `path_in_settings`, and `install` with
  this system's `commands`, `downloads` and `note`.
- Editor commands: `setup.check` checks again, `setup.open` opens
  **Settings → Setup**, `setup.show_problems` and `setup.close_problems`
  show and close the problems window, `setup.set_path {dependency, path}`
  and `setup.clear_path {dependency}` choose where a dependency is,
  `setup.dismiss {dependency}` and `setup.remind {dependency}` silence or
  restore an optional dependency at launch, and
  `setup.copy_command {dependency, index}` copies an install command.
  Capture the window with `steelgum_capture` target `window`.
- `steelgum --check-setup [--json] [--project PATH]` prints the same report
  from a shell and fails when a required dependency has a problem.
- A feature that cannot start a dependency says which one, what it is for,
  and how to install it on this system, and points to Settings → Setup.
  Game builds (Cargo), project reads (Git) and renders (the GPU driver) do
  so today. A feature about to run a tool calls
  `dependencies::locate(DependencyId::..., &context)` with
  `setup::context(&setup::saved_overrides()?, Some(project))`.

### Agent activity

Every tool accepts an optional `agent` string of up to 80 characters, such
as `"groundsector-1a/roof-check"`. Each Claude session starts its own MCP
server, but its subagents share that server, so a subagent should pass its
own name on every call. The server removes the argument before the tool
reads its arguments, so it never changes a result.

The MCP worker appends one entry per tool call to its worktree's activity
log, `agent-activity-v3/<sha256 of the worktree path>.jsonl` in the
Steelgum state directory. Calls refused because agent access is off, and
calls with an invalid `agent`, are not logged. Nor is `steelgum_server`,
which the supervisor answers itself: it reports on or switches the server
rather than acting on a project's files, and the worker owns the log. It
still accepts and checks `agent`. The log keeps the latest 500
entries. Images are copied to `<sha256>.images/` beside it, named
`<seq>-<index>.png`, because capture folders are reused. When the copies
pass 64 MB, the oldest entries lose their images first and count them in
`pruned_images`. Writers hold `<sha256>.lock`, reread the log and replace
it atomically. Readers reject a line that does not decode, sequence numbers
that do not increase, image names outside the image folder and cameras that
are not finite or do not have exactly one projection, naming the file and
line.

```json
{"seq": 42, "at": "2026-12-04T10:15:02+10:00",
 "session": {"server_pid": 4120, "server_started": "2026-12-04T09:58:11.204+10:00",
             "parent_pid": 4100, "client": {"name": "claude-code", "version": "2.1.0"},
             "agent": "groundsector-1a/roof-check"},
 "tool": "steelgum_render", "summary": "Rendered 1 isolated view(s)",
 "scene": "scenes/training-lane.json", "objects": ["shack-roof-a", "shack-roof-b"],
 "images": [{"name": "front", "file": "42-0.png", "bytes": 183204,
             "camera": {"eye": [0.0, 2.4, -6.1], "target": [0.0, 1.5, 0.0],
                        "up": [0.0, 1.0, 0.0], "vertical_fov_degrees": 30.0}}]}
```

- `session` names the MCP worker process (its PID and start time), the
  coding agent's PID as `parent_pid`, the `clientInfo` from `initialize`
  and the call's `agent`. The worker reads the agent's PID from
  `STEELGUM_MCP_CLIENT_PID`, which the supervisor sets, and falls back to
  its own parent process when the variable is unset (a worker run without
  the supervisor). The panel groups a session by `parent_pid`, so it stays
  one row when the supervisor restarts its worker after a rebuild.
- `error` holds the tool's error when the call failed, and `summary` then
  starts with "Failed:".
- `steelgum_validate`, `steelgum_verify_game` and `steelgum_inspect_asset`
  are logged like every other tool, with a summary of errors, warnings,
  failed steps or the inspected asset and joint.
- `objects` lists IDs the call changed, framed or read by ID: edited and
  created objects, assigned materials, flags, rendered objects, a framed
  capture, a `steelgum_scene` read with `id_prefix`, the ID a
  `steelgum_find_references` call searched for, or an object's new ID after
  `steelgum_rename_id`.
- `images` come from `steelgum_render`, `steelgum_play` and
  `steelgum_capture`. A camera has `vertical_fov_degrees` for a perspective
  view or `orthographic_height` in metres for an orthographic one.
  `steelgum_render` and `steelgum_capture` report a camera for every image
  and include it in their results; a `focus_joint` view reports the camera
  aimed at that joint's region. `steelgum_play` images have none, because
  the game places its own camera from the shot. A `steelgum_capture` of the
  editor window or a panel is logged under the target's name, with no
  camera.
- `studio` records the glTF models, clip and time a `steelgum_render` or
  `steelgum_animation_strip` call showed: `assets` (each `path` and
  `hide_joints`), `clip` (`file`, or `animation` with an optional
  `asset`), `time` and `in_place`. A render records it when it names a
  `.glb` or `.gltf` `path` or `assets`, and a strip always. Version 3 of
  the log added this field; the editor starts a new `agent-activity-v3`
  log and leaves older logs behind, as local tool state. The Agent
  Activity pane's **Look Around in Asset Studio**, or the
  `studio.open_agent_entry {seq, image}` command, opens these models in
  the Asset Studio from the image's camera, so a person can look around
  what the agent saw. A strip's grid image has no camera, so it opens
  framed. Scene captures still open in the scene.
- `steelgum_list_commands` and `steelgum_run_command` are logged with the
  command they listed or ran. The `panel.agents` command opens the Agents
  panel, so an agent can capture it with `steelgum_capture` target
  `navigation`.
- An entry that could not copy an image, or a log that could not be
  written, adds `activity_log_error` to the tool's result.

The editor's **Agents** panel watches the log. It shows one row per agent
session in a colour derived from it, the latest call and its time, with
`agent` names grouped under their session. A row expands to its recent
calls, with object IDs that select the object in the open scene and image
thumbnails that open in the **Agent Activity** pane with their camera pose.
The panel makes the same sense for a person scripting `steelgum --mcp`
without an AI agent.

## Planned tools

These are plans, in rough order. Each one follows the principles above.

| Tool | Purpose | Depends on |
|---|---|---|
| `apply_edits` | One all-or-nothing change across several files, such as a scene batch and the `steelgum.json` entries that name its objects | `steelgum_edit_scene` and `steelgum_edit_document`, which each cover one file |
| Authoring CLI | `steelgum --edit-scene`, so scripts stop rewriting scene files themselves. `steelgum --edit-document` is done | None. The command exists in `steelgum::scene_ops` |
| `describe` | Schemas for scenes, the manifest and game-registered object properties | Typed object properties |
| `capture` (headless) | A whole scene or a game camera preset, rendered offscreen with the scene's own lighting | `steelgum_render`'s offscreen renderer, extended to scene lighting |
| Clip export contract | A runner command that writes `.clip.json` files through `ClipBuilder`, with engine-owned `seconds`, `fps` and travel and game-declared parameters | `steelgum::animation::ClipBuilder` |
| `build` | Cargo build with diagnostics | Exposing `steelgum::job::CargoBuild`, which the editor and playtests already share |
| Playtest comparison | Compare a run with the previous one for the same route | None. `steelgum::playtest::history` already reads the saved runs |
| Scripted `play` telemetry | Return game state and telemetry alongside the frames of a scripted `steelgum_play` shot | A game state report in the runner interface |
| `changes` | Git status and diffs grouped like the Changes panel | Moving the grouping into the command layer |
| `logs` | Build, game and update logs | None |


### Authoring through tools

The goal is that an agent working on a game edits Rust with file tools and
everything else through Steelgum. An audit of Groundsector's history on
2026-11-22 listed what agents still edited by hand.

| Data | Hand edits seen | Tool |
|---|---|---|
| Scene objects: add, duplicate, delete, nudge | Bulk adds of near-identical targets, armory items and cover sets; a 63-box shack | `steelgum_edit_scene` |
| Pitched roofs and angled panels | Roofs and gables built from stepped boxes | `rotation` in scene version 4 |
| Groups: create, nest, move | Groups listed by hand, including a 63-member group | `steelgum_edit_scene` (`create_group`, `assign`, `move`, `rotate`, `duplicate_group`) |
| Typed properties on objects and groups | `role`, `cover`, `resistance` set on 53 objects in one commit | `steelgum_edit_scene` (`set_object`, `set_group`) |
| Behaviors: doors and scene exits | Written once per scene | `steelgum_edit_scene` (`behavior`) |
| Doors, lifts, sliders and their triggers; interactable objects | Game code: Groundsector's `logic.rs`, door colliders in `campaign.rs`, and each station's prompt | `steelgum_edit_scene` and `steelgum_edit_object` (`mover`, `interactable`, `behavior` `activate`), whose input schemas come from the engine types; problems name JSON Pointers such as `/objects/7/mover/speed` |
| Scene environment and lights | Groundsector's sun clock, lamps and `--time-of-day` lived in game code | `steelgum_edit_scene` (`set_environment`, and `light` on `create_object` and `set_object`) |
| Sound banks | Groundsector's weapon and field cues were loaded and checked in game code | `steelgum_documents` (`{"kind": "steelgum.sound-bank"}` for the schema) and `steelgum_edit_document` on a bank listed in `data_documents`; every clip's file, format and length is checked before writing |
| Camera rigs and lenses | Groundsector's shoulder camera, hip and sight fields of view, overview, scope picture and first-person head hiding were game code | `steelgum_documents` (`{"kind": "steelgum.camera-profile"}` for the schema) and `steelgum_edit_document` on the profile listed in `data_documents`; problems name JSON Pointers such as `/rigs/1/view/pitch_limits_degrees`. `steelgum_play` shots pick a rig with `rig` |
| Character profiles | Groundsector's stances, speeds, jump, climb, vault, stamina and look limits were constants in `movement.rs`, `traversal.rs` and `field.rs` | `steelgum_documents` (`{"kind": "steelgum.character-profile"}` for the schema) and `steelgum_edit_document` on a profile listed in `data_documents`; stance, tier, direction, lock, drain, free look and action rules are checked with JSON Pointers before writing, and a running game reloads the profile. The runner's declared commands `character-lock-tier`, `character-unlock-tier`, `character-start-drain`, `character-stop-drain`, `character-hold-input`, `character-release-input`, `character-suspend` and `character-resume` reach tier locks, held drains, input holds and suspension from a playtest route step's `commands` |
| `steelgum.json`: input actions, screens, object property declarations, game settings, gameplay bindings, preview models, editor-only objects, rendering | The most edited file: 12 commits | `steelgum_edit_document` on `steelgum.json`; the whole manifest, including binding conflicts, is checked before writing |
| Playtest routes | Created once, edited rarely | `steelgum_edit_document` (create `playtests/NAME.json`); a game can register a schema for the `playtests` folder |
| Game data, such as Groundsector's arsenal catalogue | Hand-tuned hand frames, sight anchors and icons; checked only by `cargo test` | `steelgum_edit_document` once the game declares it as a [game kind](data-formats.md#game-kinds) (`groundsector.arsenal-catalogue`) and lists it under `data_documents`; the kind's schema checks every edit, and the game loads the file through `documents::load` instead of `include_str!` |
| Capture shot lists | Passed to `steelgum_play`, never saved | None needed |
| Asset imports: GLBs, audio, textures | Made by Blender scripts and copied in | `steelgum_import_asset` copies a model with the files it names, a texture set or a sound, checks it loads and records its provenance |
| IDs repeated across files | Preview models, editor-only objects, gameplay bindings and catalogue IDs kept in step by hand | `steelgum_find_references` lists every place an ID appears; `steelgum_rename_id` renames objects, groups and materials everywhere. Deleting an object is refused while any document still names it. Catalogue IDs in game data are found as untyped matches but not renamed |

Still missing from the editor: manifest and data document edits do not
enter the open window's Undo history, and rotation has no field in the
Properties form, so a rotated box shows an unrotated outline and handles.

The playtest job lives in the `steelgum` crate (`steelgum::playtest`, with
the shared build and process handling in `steelgum::job`). **Build Game →
Playtests**, `steelgum_run_playtest` and `cargo dev --playtest` all call it,
so a route builds, runs and passes the same way from each. The MCP server
itself still ships inside the desktop binary as `steelgum --mcp`.

Checks exit with the codes in `steelgum::check_exit::CheckExit`, so a script
or CI job tells a failure from a check that never ran without reading the
output:

| Code | Meaning |
| --- | --- |
| 0 | The check ran and passed. |
| 1 | The check ran and failed: a route whose expectations failed, a headless run with state problems or a failed `verify-game` step. |
| 2 | The check could not run: bad arguments, an unreadable or refused route, a failed build or a runner error. |

`GAME --playtest ROUTE`, `GAME --headless`, `cargo dev --playtest` and
`cargo dev verify-game` use these codes. The playtest job reads the runner's
code the same way: any code other than 0 or 1, or a report that disagrees
with the code, is an error rather than a result. `steelgum_run_playtest`
returns a failed route as `"passed": false` and a route that could not run
as a tool error.

### Game compatibility and verification

`steelgum::compatibility::check_project` reads every authored file of a game
and returns one report. Each problem has the file, the JSON Pointer of the
field, a kind and a message. Every Steelgum file type denies unknown fields,
so a file written for a newer engine fails on the first one. The check finds
the field at serde's position, removes it and parses again, so the report
names every unknown field. A version newer than the engine reads is reported
as `needs a newer Steelgum: scene version N, this engine supports up to M`.
Data documents are checked against their registered kinds, and each game
kind's history folder is checked. Their check commands
are game code, so the check does not run them. `steelgum_validate` returns
this report.

`steelgum::verify_game::verify` adds the Steelgum path dependency check,
which also reports a game `Cargo.lock` that is stale against Steelgum's
crates and asks for `cargo update -p steelgum` in the game, and the game's `cargo fmt --check`, Clippy and tests, with `--locked` when the
game has a `Cargo.lock`. `cargo dev verify-game GAME [--json] [--verbose]
[--only STEP[,STEP]] [--skip STEP[,STEP]]` and `steelgum_verify_game` (with
`only`, `skip` and `verbose` arguments) both call it, after
`steelgum::verify_game::select_steps` checks the step names. The steps are
`compatibility`, `steelgum-dependency`, `format`, `clippy` and `test`. A
failed Cargo step reports its first error's `file:line` and its error lines;
the full log is echoed and kept only with `--verbose`. A game's CI can
replace its own fmt, Clippy and test steps with:

```sh
cd steelgum && cargo dev verify-game ../game --json
```

### References and safe renames

`steelgum_find_references` takes an `id` and returns its `definitions`,
`references`, `untyped` matches, `code` warnings and `problems`. It walks the
typed model, not the text, so a match is a real use of the ID. Each entry
gives the `file`, a JSON `pointer`, a `kind` such as `group_member`,
`trigger_target`, `exit_arrival`, `structure_bond`, `material_assignment`,
`gameplay_binding_object`, `editor_only_object`, `preview_model_object`,
`hud_binding`, `playtest_object`, `playtest_exit` or `playtest_arrival`, and
a readable `label`. Object and group references also give the `scenes` whose
ID space they belong to, and those inside a scene give the `holder`, the
object or group whose entry holds them. `kind` narrows the search to one kind
of ID, and `scene` to one scene's objects and groups.

```json
{"id": "door", "kind": "object", "scene": "scenes/ground.json"}
```

A playtest route stores every scene and object it names as a UUID, and
the tools report each with the UUID and its target's label. A route's
`expected_trigger` and `expected_door` belong to every scene the route can
reach: its starting scene, the `from` and `to` scenes of
its `expected_transitions`, and every scene their `enter_scene` exits lead
to. This is `LinkedScenes::reachable`, the same rule route validation uses.
Each transition's `exit` belongs to its `from` scene and its `arrival` to its
`to` scene, and its `from` and `to` are typed scene references. A scripted
route's `expect` entries, in its steps and its own, name an `object` (kind
`playtest_expect_object`) that belongs to the entry's `scene` when it names
one, a typed scene reference (`playtest_expect_scene`), and otherwise to
every scene the route can reach. `steelgum.json` stores the UUID of every
scene, object and preview model file it names; each such reference
belongs to the scene that defines the object, including an
`editor_only_objects` entry, and a preview model `asset` (kind
`preview_model_asset`) names a `preview_model_file` record by the UUID the
file stores.

The search covers every scene in `scenes/`, `steelgum.json`,
`materials.json`, the playtest routes and registered `data_documents`.
Steelgum has no types for game data or for the fields of a route the game
owns, so exact string values and keys equal to the ID there are listed under
`untyped`. A file that fails to load is listed under `problems` rather than
skipped.

Game code is a Steelgum gap (see "Games drive the engine" in `AGENTS.md`),
and until it is ported a rename cannot change it. The search lists each line
of game code that spells the ID as a whole string literal under `code`, with
its `file`, `line` and `text`: `"id"` in Rust, and `"id"`, `'id'` or
`` `id` `` in scripts. Comments that quote the ID match too, and code that
builds the ID from parts is not found. The code files are the ones the game
audit counts (`code_paths` in `scripts/game_audit_scan.py`): `.rs` files under
the top-level `src`, `tests`, `benches` and `examples` folders and a root
`build.rs`, and `.py`, `.sh`, `.ps1`, `.js`, `.mjs`, `.cjs` and `.ts` scripts
anywhere, skipping `target`, `.git`, `node_modules`, `__pycache__`, `.venv`,
`venv` and `.claude`. The two rules are kept the same. A code file that cannot be
read as UTF-8 text is listed under `problems`.

`searched` lists the scenes, playtest routes and data documents the search
read. A game has many code files, so `searched.code` gives their `count` and
the files that `matched`; `verbose: true` (`--verbose`) adds every code file
searched as `files`. A rename's result has the same `searched`.

`steelgum_rename_id` renames an object or group (`kind: "object"`) or a
surface material (`kind: "material"`). A rename is a label edit: the record
keeps its UUID, and every typed reference, inside scenes, in other scenes'
exits, in `steelgum.json` and in playtest routes, stores that UUID, so the
rename writes one field in one file. `from` is the label or the UUID. When
several scenes define the label, pass `scene` or the UUID. With
`dry_run: true` it returns the `file` it would change with its
`sha256_before` and its `change` (`pointer`, `old` and `new`), the
`references` that keep naming the record by UUID, and writes nothing.
Passing that fingerprint back as `expected_sha256` applies exactly that
plan, and a file that changed since is rejected. The result is checked by
the engine's own rules before anything is written.

The rename refuses while any searched file fails to load, and when the new
label is taken in the record's scene (or, for a material, the library).
It also refuses to write while game code spells the old ID as a string
literal, and says the code must be ported first; `allow_code_references:
true` writes anyway and leaves the code unchanged. A dry run always succeeds
past this check and lists the `code` matches. Untyped matches are reported
and left unchanged. Input actions, screens and other IDs game code reads are
not renamed, because Steelgum cannot change the code.

From a shell, `steelgum --find-references [--kind KIND] [--scene PATH]
[--verbose] ID|UUID` and `steelgum --rename-id [--scene PATH] [--dry-run]
[--allow-code-references] [--verbose] object|material FROM|UUID TO` print
readable text, with each UUID in brackets after its label and the planned
change as `pointer: "old" → "new"`. `--json` prints the same JSON as the
MCP tools, and `--project PATH` picks the project folder.

#### Labels and UUIDs

`id` may be a record's UUID instead of a label. The search then covers that
one record: its definition, every reference that stores its UUID, and
references that still name its label (in `steelgum.json` and playtest
routes) within its scene. `kind` and `scene` must agree with the record. The
report gives the record's label as `id` and its `uuid`; a label search gives
`uuid` when every definition of the label is one record. Each definition and
each reference that stores a UUID gives it as `uuid` beside its `id`, which
for a reference is its target's label.

A rename is a label edit. The record keeps its UUID, so every reference
that stores it, inside scenes, in other scenes' exits and in objects'
materials, stays as it is: a material rename and a rename of an object that
only scenes name change one field in one file. `from` may be the record's
UUID, which names one record in its own scene, so it takes no `scenes:
"all"`. The plan's `records` lists each relabelled record's `file` and
`uuid`. References in `steelgum.json` and playtest routes still name objects
by label until step F6 of [Data formats](data-formats.md#work-plan) stores
their UUIDs; until then the rename rewrites them in the same edit, and the
several-scene rename and its shared-entry refusal remain for them.

`steelgum --adopt-files [--project PATH] [--dry-run] [--json] FOLDER` gives
every file in a project folder, and the folders below it, a `.uid` sidecar
with a new UUID, so authored data can refer to it (see
[File identity](data-formats.md#files)). Files that already have one,
hidden files and Steelgum's own formats are left alone. `.` adopts the
whole project. A dry run lists provisional UUIDs and writes nothing.
`steelgum_adopt_assets` runs the same operation.

`steelgum --upgrade-project [--project PATH] [--dry-run] [--json]` raises
every authored file of a project to its kind's current version as one
change (see [The upgrade command](data-formats.md#the-upgrade-command)).
Loaders refuse an older file with an error naming this command. The text
lists each file with its kind and versions and the sidecars it writes;
`--json` prints the same report as `steelgum_upgrade_project`. In the
editor, a project that fails to open because of older files offers
**Upgrade Project Files** (`project.upgrade`) in the status line; the
command upgrades it and opens it.

In the editor, **Find References** in the properties of a selected object
or group lists the same results and the game code to port; clicking one
inside a scene opens that scene on the object or group that holds it.

### Document kinds and dry runs

Engine data assets are documents of a registered kind (see
[Registered document kinds](architecture.md#registered-document-kinds)).
An agent authors a new one in three calls:

1. `steelgum_documents` with no arguments lists the project's documents,
   each with its `kind`, and the registered `kinds` with their versions,
   descriptions and where each lives.
2. `steelgum_documents` with `{"kind": "steelgum.surface-materials"}`
   returns that kind's JSON Schema: every field, its description and its
   limits.
3. `steelgum_edit_document` creates or patches the document. A new
   document of a kind starts with its header, `{"kind": ID, "version": N}`
   (only `{"version": N}` for a kind that predates the `kind` field). A
   problem is reported at its JSON Pointer, for example
   `/materials/0/roughness: 3 is above the maximum 1`. A document stored in
   an older version is refused with an error naming
   `steelgum --upgrade-project`; an edit never upgrades it.

A game's own data works the same way through a game kind (see
[Game kinds](data-formats.md#game-kinds)). `steelgum.json` declares it as
`"game": {"id": "GAME", "kinds": [{"id": "GAME.NAME", "version": 1}]}`,
its schema is `schemas/GAME.NAME/v1.json` in the project with a `title`,
a `description` and the header stated as Steelgum writes it, and each
`data_documents` entry names it as `kind`. The kind then appears in
`steelgum_documents`, and its files start with
`{"kind": "GAME.NAME", "version": 1}`. A data document must name a
registered kind; an undeclared one is refused with the fix.

A document edit settles record identity before its checks, using the
records and references the kind's schema marks (see
[Schema keywords](data-formats.md#schema-keywords)):

- A new record gets a minted UUIDv7, written directly after its `id`.
  Never send one: a new record that brings a `uuid` is refused.
- A reference field takes a label or a UUID. A label resolves in the edited
  document when it defines that kind of record, so one patch can add an
  input context and an action in it; a project file by its path, through
  its `.uid` sidecar; anything else through the project index. An unknown
  or ambiguous label is refused at its pointer.
- An existing record keeps its `uuid`. A patch that replaces or removes
  it, or leaves a record without the `uuid` it had, such as an `upsert` of
  a whole record that omits it, is refused. A copied record must drop its
  `uuid` to get a new one. A label edit keeps the UUID.
- A patch that changes `kind` or `version` is refused; only
  `steelgum --upgrade-project` writes them.
- A kind whose files store their own UUID in a top-level `uuid`, such as
  a preview model or a clip, gets it on create: the new file's `uuid` is
  minted directly after its header and listed in `identity` with
  `kind: "asset"`, the file's path as `id` and pointer `""`. A new file
  that brings a `uuid`, and a patch that replaces or removes an existing
  file's `uuid`, are refused.

A file of a kind found by name, such as `assets/door.preview.json` or
`assets/body/previews/male-aim.json`, is a document by its path. Its
kind's text layout decides how the file is written: indented, keeping
unchanged text, or compact for bulk data such as preview model geometry,
rewritten whole. `steelgum::rendering::model::save::save_preview_model`
writes a preview model from its mesh parts through the same edit: it adds
`/parts` to a new file or replaces them in the revision the caller read, and
also refuses a file over the 4 MiB the reader accepts. Saving the parts the
read revision already holds writes nothing and returns
`PreviewModelSave::Unchanged`, so a rebake is repeatable; either outcome
gives the file's `uuid()`.

`steelgum --edit-document [--project PATH] [--sha256 SHA256 | --initial FILE] [--dry-run] [--json] DOCUMENT PATCH.json`
runs the same edit from a shell: `PATCH.json` holds the patch operations,
`--sha256` names the revision to change, and without it the document is
created. It prints the path, the new `sha256` and each `identity` entry,
or with `--json` the whole receipt.

The reply's `identity` lists each record minted and each label resolved,
with its `pointer`, `action` (`minted` or `resolved`), record `kind`, `id`
and `uuid`. A dry run marks minted UUIDs `"provisional": true`, because the
real edit mints its own.

`dry_run: true` on `steelgum_edit_document` or `steelgum_edit_scene` runs
every check and writes nothing. A document dry run returns `changes`, each
written value before and after, the planned `text` (up to 64 KiB) and
`planned_sha256`. A scene dry run returns the changed IDs, the new
`objects` and `groups` with the current ones under `before`, what a
delete would leave naming a missing object under `dangling`, and
`planned_sha256`. In both, the file's own fingerprint
stays in `sha256` or `working_sha256`, so the same call without `dry_run`
applies the change. A dry run never goes through the open window and is not
logged as agent activity.

A scene reply gives each object or group in `created`, `changed`,
`deleted` and `emptied_groups` as `{"id": LABEL, "uuid": UUID}`, and the
scene's own `scene_uuid`. A batch cannot delete a record and make another
under the same label, or empty a group and make it again: the new record
would get a new UUID while the label kept naming the old one. The
operation that makes it is refused, in a dry run too; change the existing
record instead, or use another label (a later batch may reuse the label).

A batch that takes the last member out of a group, by deleting it or
moving it out, removes the group too, and its parent in turn if that is
left empty. The reply's `deleted` lists every removed ID, so the reference
checks below cover the group, and `emptied_groups` and `notes` name each
group removed that way, such as `group "walls" was removed because it
became empty`. A group a `delete_group` or `ungroup` names is not listed
there.

A scene delete, `delete_object` or `delete_group` in `steelgum_edit_scene`
or the editor's Delete, must leave nothing naming what it removes. A trigger
in the scene whose target (`activate` or `open_door_on_enter`) is deleted
refuses the batch from the deleter's side, for example "deleting
exit-door leaves switch-pad's trigger target missing"; delete or change the
trigger in the same batch, before or after the delete. The check runs on the
batch's result. References in other documents, such as a
playtest route's expected objects, `steelgum.json` gameplay bindings and
editor-only objects, or another scene's exit arrival, come from the same
search as `steelgum_find_references`, run on the scene as the batch leaves
it. They are listed under `dangling` with `references`, untyped matches,
`code` lines and unsearchable `problems`. A dry run lists them, and a real
delete is refused while any typed reference or problem remains; remove or
change them first. An entry that applies to every scene, such as an
editor-only object, still resolves while another scene defines the ID.

A running game applies these edits live when it adds
`steelgum_bevy::live_reload::LiveReloadPlugin` and runs with
`STEELGUM_LIVE_RELOAD=1` (see [Live reload](architecture.md#live-reload)),
which the editor's Play sets. Games on the runner kit add the plugin
themselves.

### Asset looks

`steelgum.asset-look` is the registered kind for a look: a `base` model,
its `hide_joints`, skinned `layers` bound to the base skeleton by joint
name (each with its own `hide_joints`), and `attachments`, rigid models on
joints. An attachment has an `id`, an `asset` (`.glb`, `.gltf` or a
preview model `.json`), the `joint` it follows and an `offset`
(`translation` in metres along the joint's axes, `rotation_degrees`
intrinsic XYZ, uniform `scale`); its world matrix is the joint's world
matrix times the offset. Looks are documents in a folder the project
declares in `steelgum.json` `data_documents` with `"kind":
"steelgum.asset-look"`. The kind checks every path, duplicate layers and
attachment IDs; joint names are checked when the Asset Studio loads the
look. Author one with `steelgum_edit_document` on `looks/NAME.json`, or in
the editor with `studio.save_look {name}`, which declares `looks/` when the
project has no folder of looks yet.

### Isolated renders

`steelgum_render` shows one thing with nothing around it: a model asset
by `path`, a few scene objects or groups by stable ID, or a row of surface material
swatches (`"materials": ["concrete", "gravel"]`, 1 m cubes reading left to right from the front). It draws on a plain background
with the studio lighting (a key, fill and rim light that follow the camera
and a sky-to-ground environment), and no scene, HUD or motion. glTF models
are drawn with their materials and textures: base colour,
metallic-roughness, normal, occlusion and emissive maps, alpha mask or
blend, double-sided faces, UV sets 0 and 1 and one UV transform per
material. A texture that is missing or cannot be decoded fails the render
with the image's name; so does a texture on UV set 2 or later, or
transforms that differ between one material's textures. Scene objects use the preview model `steelgum.json` binds to them,
or their box with its surface material. Posed bodies work through preview
model JSON, such as Groundsector's `groundsector --export-body-previews DIR` output.

```json
{"path": "assets/base-body/previews/male-aim-m4a1.json",
 "views": [
   {"name": "whole", "ortho": "left"},
   {"name": "hands", "orbit": {"yaw_degrees": 110, "pitch_degrees": 10, "distance": 0.7},
    "focus": [-0.1, 1.48, 0.4]}
 ]}
```

Views use world axes, as in `steelgum_play`: orbit yaw 0 and `front` look
from −Z toward +Z, which shows the front of a subject facing −Z, and yaw 90
and `left` look from −X. Positive pitch looks down. glTF models face +Z, so
a glTF model's front is at yaw 180 and `back`; Groundsector's bodies and
body previews face +Z. The Asset Studio's live view keeps this yaw but opens
a new subject at yaw 215, pitch 12: the glTF front, a little to the model's
left and above. Its browser thumbnails use the same angle. This paragraph is
the one record of the camera convention; check which way an asset faces in
a fitted view when it is not a glTF model. An orbit without `distance`, or an ortho view without `frame`,
fits the subject. `focus` defaults to the centre of the subject's bounds,
which the result returns, so a fitted view can aim the close-ups that follow.
`size` defaults to 768 × 768 pixels, and `show_bounds` draws the bounding
box and world axes. Images over 1 MiB are returned by path only.

The MCP server checks the request and resolves the subject, then runs
`steelgum --render-job JOB.json`. That short-lived process renders with
Bevy into an offscreen image, without a window, and saves one PNG per view
beside the job in the state directory's capture runs. Keeping it in its own
process keeps GPU state and renderer failures out of the MCP server.

### Skinned assets and poses

`steelgum_render` poses several skinned assets on one skeleton. `assets`
lists them, inner layers first; each binds to the skeleton by joint name with
its own inverse bind matrices. The skeleton comes from `skeleton`, or the
first asset with a skin. A single `path` with a `pose`, `clearance` or a
`focus_joint` view is posed the same way.

```json
{"assets": [{"path": "assets/character.glb", "hide_joints": ["spine_02"]},
            {"path": "assets/jacket.glb"}],
 "pose": {"clip": {"file": "anims/wave.clip.json"}, "time": 0.4, "in_place": true,
          "joints": {"hand_r": {"euler_degrees": [0, 0, -20], "relative": true}}},
 "clearance": {"gap": 0.005, "pairs": "first"},
 "views": [
   {"name": "whole", "orbit": {"yaw_degrees": 180}},
   {"name": "hand", "orbit": {"yaw_degrees": 120, "pitch_degrees": 15, "distance": 0.4},
    "focus_joint": "hand_r"}
 ]}
```

- `pose.clip` is a clip `file`, an `animation` name in the skeleton's GLB
  (or in `asset`), or a `locomotion` bake: a gait or posture from a
  `steelgum.locomotion-profile`, posed on the skeleton through a
  `steelgum.rig-map`, both named by data document ID or project path. See
  the animation strip example below. `time` is in seconds; times past the end hold the last
  keys. `in_place` drops root motion. Without a clip the skeleton stands at
  rest.
- `pose.fit_preview` fits the pose to a preview model `.json` of the
  skeleton's asset posed elsewhere, whose first parts are that asset's
  primitives in order; its other parts are drawn as they are. A clip is the
  better source; this serves exports made before clips existed.
- `pose.joints` overrides joints in local space, relative to the parent
  joint: `rotation` as a quaternion `[x, y, z, w]` or `euler_degrees` about
  X, then Y, then Z (intrinsic), and `translation` in metres. `relative`
  composes with the sampled pose instead of replacing it.
- `hide_joints` leaves out an asset's triangles lying wholly on those joints,
  as a game hides a surface another asset covers.
- A view's `focus_joint` looks at the box around the geometry that joint and
  the joints below it move, and fits it when `distance` or `frame` is left
  out. `distance` is the framing distance.
- `clearance` measures assets' vertices against another asset's surface:
  the smallest distance (negative passes through), where it occurs, and the
  joints with vertices through or nearer than `gap`. `pairs` picks what is
  measured: `"first"`, the default, measures every asset against the first
  (the body); `"all"` measures every asset against each one listed before
  it; or a list of `{"outer": PATH, "inner": PATH}`.
- Clearance splits the inner asset into shells joined by shared edges and
  reports them as `inner_shells`. A closed shell, every edge joining two
  consistently wound triangles, has an inside: the distance is signed by the
  nearest point's pseudo-normal, and deep points are confirmed by the
  shell's winding number, so a fold in a posed mesh is not read as
  penetration. A shell wound inside out counts as `inside_out` and is
  signed the other way. An open shell, such as most garments, has no
  inside: within `sign_radius` (3 × `gap`, at least 5 mm) the nearest face's
  side gives the sign, and a point beside an open border counts as outside.
  Farther vertices are measured unsigned, counted under `unsigned`, and the
  pair reports `inner_open: true`. A garment against another garment
  therefore reports only nearby pokes, not the far side of an open shell.
- Clip attachments are drawn at their sampled places.

The MCP server samples the pose and skins every asset on the CPU, writes the
posed geometry beside the job and reports the pose, joint views, hidden
triangles, attachments and clearance under `posed`. Posed assets are drawn
with their glTF materials and textures, times their vertex colours.

### Rebuilding a flat skeleton

Some exporters write every joint of a rig as a root, in model space. The
mesh skins correctly, and `steelgum_render` can still pose it on another
skeleton by joint name, but a local-space clip cannot drive it on its own
skeleton: a joint's rotation never reaches the joints below it.
`steelgum_inspect_asset` warns "no hierarchy: local-space clips will not
retarget" and estimates each joint's tail and length from the nearest joint
ahead along its bind +Y axis, within 20°. Joints with none, such as
fingertips, report no tail.

`steelgum_rebuild_skeleton` rebuilds the hierarchy from a reference skeleton GLB:

```json
{"asset": "assets/base-body/base-male.rig.glb",
 "skeleton": "assets/base-body/base-male.glb",
 "output": "assets/base-body/base-male.rebuilt.glb"}
```

- Joints match by name. Matched joints take the reference's parents and
  rest transforms. Asset joints the reference lacks stay roots where they
  were (`unmatched`); reference joints the asset lacks become plain nodes so
  chains stay whole (`reference_only`). At least three joints must match.
- The rigid motion that lays the reference's joints onto the asset's, such
  as a half turn between a source rig and its game export, is fitted from
  the matched joints' heads and axes and kept on a `SkeletonAlignment` node
  above the root joints. A clip curve on a root joint composes with it.
- New inverse bind matrices keep every joint's rest skinning matrix, so the
  mesh, weights, materials and textures are unchanged. `bind_pose_error` is
  the largest rest-pose vertex movement; nothing is written above 0.1 mm.
  `joint_fit` reports how far the aligned reference joints sit from the
  asset's own, which the inverse binds absorb.
- `dry_run` reports without writing. `output` must be a `.glb` in a folder
  that exists inside the project, and an existing file is replaced only
  with `overwrite`. The asset must be a GLB, and its own clips must not
  animate its joints.

`steelgum --rebuild-skeleton ASSET.glb --skeleton REFERENCE.glb --output OUT.glb`
runs the same operation on files from a shell; `--dry-run` reports only.

### Recipes

A recipe is a `steelgum.recipe` document (see
[Recipes](data-formats.md#recipes)) listed in `steelgum.json`
`data_documents`. Write one with `steelgum_edit_document`, read its schema
with `steelgum_documents`, then run it:

```json
{"recipe": "recipes/crate.json"}
```

- `steelgum_run_recipe` loads and checks the recipe with every input
  present, finds Blender, writes the step scripts built into Steelgum and a
  job file into a temporary folder, and runs
  `blender --background --factory-startup --python-exit-code 1 --python steelgum_recipe.py -- job.json`
  as a cancellable job limited to the recipe's `timeout_seconds`.
- Blender writes every output into the work folder and a structured result
  (`steelgum.recipe-result`). The run fails, writing nothing, when the step
  reports a failure, Blender exits without a result, an output is missing or
  unexpected, a model does not load with Steelgum's glTF reader, or an image
  is not the promised size.
- Outputs are then published into the project together through
  `file_edit::publish_files`. An existing output stops the run unless
  `overwrite` is set, and then it is replaced with a stale check. An output
  may never be one of the recipe's inputs.
- The result lists `written` (path, JSON Pointer, created or replaced,
  bytes, and a model's node, mesh, triangle and material counts and whether
  it has UVs, or an image's size), `captures` (preview renders of each model
  output and each image output, returned inline), the step's `notes` and
  `run_folder`, a per-user folder with Blender's full log and the previews.
- `dry_run` returns the `plan` (inputs and outputs with their pointers,
  formats and whether each is created or replaced) and whether Blender was
  found, without starting it.
- Blender is found by `steelgum::dependencies`, like every external tool:
  the path set in Settings → Setup, then `PATH`, then where its installers
  put it. It must be 4.2 or newer. When it is missing, too old or broken,
  the run stops before anything starts and the error names Blender, the
  problem and the install steps for this computer. A project that lists a
  recipe makes the editor's launch check name Blender too.

`steelgum --run-recipe [--project PATH] [--dry-run] [--overwrite] RECIPE.json`
runs the same operation from a shell and prints the same JSON. In the
editor, the Assets panel lists the project's recipes under **Recipes**;
clicking one runs `recipe.run`, and `recipe.cancel` stops a run.

### Animation clips

Steelgum animation clips are `NAME.clip.json` files of the registered kind
`steelgum.animation-clip`, version 2. Each keeps its identity as a
top-level `uuid` that tools mint; never type or copy one. They store local joint transforms, relative to each parent joint,
as glTF animations do. `steelgum::animation` reads, checks, samples and
writes them; see [Skeletal animation](architecture.md#skeletal-animation).

```json
{"kind": "steelgum.animation-clip", "version": 2,
 "uuid": "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f", "skeleton": "assets/character.glb",
 "clip": {"name": "wave", "duration": 1.0,
   "joints": {"forearm_r": {
     "rotation": {"times": [0, 0.5, 1], "values": [[0, 0, 0, 1], [0, 0, 0.38, 0.92], [0, 0, 0, 1]]}}},
   "root_motion": {"translation": {"times": [0, 1], "values": [[0, 0, 0], [0, 0, 1.2]]}},
   "attachments": [{"name": "prop", "asset": "assets/prop.glb", "parent": "hand_r",
     "transform": {"translation": {"times": [0], "values": [[0, 0.04, 0.09]]}}}]}}
```

- `skeleton` is the project-relative GLB whose skin defines the joints.
  Every joint and attachment parent must exist there.
- Each curve has increasing `times` in seconds, one value per time, and an
  optional `interpolation`: `linear` (the default; rotations by spherical
  interpolation) or `step`. Rotations are quaternions `[x, y, z, w]`. A joint
  track can have `translation`, `rotation` and `scale`; parts without a curve
  keep the rest pose. Joints without a track stay at rest.
- `duration` is in seconds and covers every key.
- `root_motion` is the body's travel, kept apart from the joints.
- An attachment follows its `parent` joint, or the root without one.

A game that poses a skeleton procedurally exports clips through
`steelgum::animation::ClipBuilder`, not a format of its own. Each
`WorldFrame` gives a `time`, the travel as `root`, joint transforms by name
in the character's own space, posed at the origin, in any order and any
subset, and attachments relative to a joint (`Placement::Local`) or in the
character's space (`Placement::Character`). Unknown joint names are errors
that name them. `ClipFile::new(skeleton, clip).to_json()` gives the file.

### Animation strips

`steelgum_animation_strip` draws one clip on skinned assets at several times
and from several views in one offscreen render, and measures the motion.
The editor's **Animation** panel and `steelgum --animation-strip
[--project PATH] REQUEST.json OUT_DIR` run the same operation. The CLI it reads the tool's arguments from `REQUEST.json`, with
paths relative to the project (the current folder by default), writes the
images to `OUT_DIR` and prints the result.

```json
{"assets": [{"path": "assets/character.glb"}, {"path": "assets/boots.glb"}],
 "clip": {"file": "anims/walk.clip.json"},
 "times": {"count": 6},
 "views": [{"name": "side", "ortho": "left"},
           {"name": "three-quarter", "orbit": {"yaw_degrees": 35, "pitch_degrees": 12}},
           {"name": "foot", "orbit": {"yaw_degrees": 90, "distance": 0.6}, "focus_joint": "foot_l"}],
 "travel": "root_motion",
 "overlays": {"skeleton": true, "trails": ["foot_l", "foot_r"],
              "contacts": {"joints": ["foot_l", "foot_r"]}}}
```

A procedural gait or posture is baked on the fly from a locomotion
profile and a rig map, so tuning a profile with `steelgum_edit_document`
and drawing a strip is the whole loop. `bake` is a `gait` (`stance`,
`speed` in m/s, `heading_degrees` off the facing, `steady` for a body
steadying a held item, `cycles`, `fps`) or a `posture` (`id`, `seconds`).
An optional `hold` makes the body hold an item throughout: `profile` (a
`steelgum.hold-profile`), `frames` (a `steelgum.hold-frames`), `item`,
`style`, `mode` (`aim` or `ready`) and `aim_degrees` (turn left, lift).
The item's model is drawn in the hands:

```json
{"assets": [{"path": "assets/base-male.glb"}],
 "clip": {"locomotion": {"profile": "locomotion", "rig_map": "body-rig",
   "bake": {"kind": "gait", "stance": "crouch", "speed": 2.34,
            "heading_degrees": 0, "steady": true, "cycles": 1, "fps": 30},
   "hold": {"profile": "body-hold", "frames": "item-holds", "item": "m4a1",
            "style": "shouldered", "mode": "ready", "aim_degrees": [0, 0]}}},
 "times": {"count": 6},
 "views": [{"name": "side", "ortho": "left"}],
 "overlays": {"contacts": {"joints": ["foot_l", "foot_r"]}}}
```

- `assets`, `skeleton` and `clip` work as in `steelgum_render`: assets bind
  to one skeleton by joint name, and the clip is a `.clip.json` `file` or a
  GLB `animation`. Clip attachments are drawn.
- `times` is a list of seconds, `{"count": N}` spread evenly over the clip
  with both ends included, or `{"fps": F, "from": A, "to": B}`, with `from`
  and `to` defaulting to the clip's start and end.
- `views` are `steelgum_render` views. A view without `focus` or
  `focus_joint` keeps one camera fitted to every drawn frame, so travel shows.
  A `focus_joint` view follows that joint in each frame.
  `turntable_degrees_per_second` turns every orbit view with clip time.
- `travel` is `root_motion` (the default), `in_place`, or `treadmill`: on
  the spot, with the ground and trails scrolling back by the root's travel.
  Treadmill subtracts the root's translation only.
- `mode` `strip` (the default) returns one PNG inline: a row per view, named
  on the left, and a column per time, labelled in seconds. At most 24 times
  and 6 views. `frames` writes `VIEW-NNN.png` per view and time index and
  lists them under `images` without inlining them; at most 600 images.
- `overlays.ground` (on by default) is a checked floor at the lowest vertex
  of every asset in the rest pose. `skeleton` draws bones and joints through
  the body. `trails` draws the paths of the named joints over the whole clip.
  `contacts` rings the ground under each named joint, green while it is
  within `threshold` metres of the ground. The default threshold is the
  joint's rest height above the ground plus 3 cm.

The result reports `ground_height`, and per drawn frame the `time`, the
`root` position with root motion and each contact joint's state. Under
`contacts`, each joint has its `threshold`, total `slide` (horizontal metres
travelled while in contact), `contact_seconds` and `intervals` with `start`,
`end` and `slide`. Contacts and slide are measured over the whole clip at 60
samples per second with root motion applied, whatever the travel or the
drawn times, so a planted foot shows a slide near 0. Posed assets are drawn
with their glTF materials and textures, as in `steelgum_render`.

### Game declaration and scripted playtests

A game on Steelgum's runner kit (see
[Runner kit and game declaration](architecture.md#runner-kit-and-game-declaration))
prints its game declaration with `GAME --describe`. `steelgum_play` with
`describe: true` returns it as `declaration`, with `state_schema` and
`shot_fields_schema` for forms:

```json
{"declaration": {"version": 1, "capture": {"offscreen": true, "orbit_targets": [], "motions": []},
                 "shot_fields": [],
                 "state": {"goal.reached": {"description": "The player has reached the goal.",
                                            "schema": {"type": "boolean"}},
                           "player.position": {"description": "The player's centre in world space, in metres.",
                                               "schema": {"type": "array", "items": {"type": "number"},
                                                          "minItems": 3, "maxItems": 3}}},
                 "commands": {}, "clip_parameters": [], "tools": []},
 "state_schema": {"type": "object", "properties": {"goal.reached": {"type": "boolean"}}},
 "shot_fields_schema": {"type": "object", "properties": {}}}
```

Each `steelgum_play` capture then carries the game's published `state`
when the screenshot was taken, any `state_problems` (a value that breaks
its schema or a key the game did not declare) and `frame_times`:
`{"frames": 45, "mean_ms": 6.1, "p95_ms": 7.9, "max_ms": 11.2}` over the
frames since the shot's previous screenshot, after the first shot's
warm-up. Offscreen frames run unthrottled, so the times are the frames'
own cost. A strip lists these per frame in `frame_results`. The runner
writes them to `capture-results.json` in the capture folder.

A scripted playtest route holds input actions for fixed ticks and tests
declared state or the scene events the game reported:

```json
{"scene": "scenes/room.json",
 "steps": [{"ticks": 45, "actions": ["move-forward"],
            "expect": [{"state": "logic.movers", "equals": {"door": "open"}, "object": "door"}]},
           {"ticks": 90, "actions": ["move-forward"]}],
 "expect": [{"state": "goal.reached", "equals": true, "label": "Reach the goal", "object": "goal"},
            {"event": "mover-opened", "object": "door", "equals": 1},
            {"state": "player.position", "near": [0, 0.3, -3.86], "within": 0.15}]}
```

Every runner declares the engine's scene logic state, so any game's route
can assert on it: `logic.movers` (each mover's phase by object ID),
`logic.triggers` (the enter triggers the player stands in),
`interaction.available` (`{"object", "action", "prompt"}` or null) and
`interaction.progress` (a hold's ticks held over its ticks needed). A hold
counts whole fixed ticks, so a route that holds an action for
`hold_seconds` times the tick rate uses it on its last tick. The runner reports `trigger-activated`,
`mover-opened`, `mover-closed` and `interacted` scene events at their
objects. `playtests/door-lever.json` walks to the door game's lever, checks
its prompt, presses `interact` and waits for the door to open and close.
A state test cannot yet expect null, because a route reads `"equals": null`
as no test.

- A step's `expect` is tested after its last tick, the route's `expect`
  after every step. `expected_transitions` checks scene transitions in
  order, as `{from, exit, to, arrival}`. Every scene and object a route
  names is a UUID; the runner turns them into the paths and labels the game
  reports through `playtest::RouteNames`, and refuses a route naming a UUID
  no scene file has.
- A route copied for a duplicated scene is pointed at the copy with
  `steelgum::playtest::retarget(route_path, &mut route, &source, &copy)`.
  It rewrites every reference field the route stores
  (`RouteInfo::references`, the list the reference scan also reads): the
  source scene's UUID becomes the copy's, and each object or group of the
  source becomes the copy's record with the same label. References to other
  scenes stay as they are, and game-owned fields are kept. A source object
  the copy does not define is an error naming its pointer and label, and
  nothing is rewritten. It returns each rewritten pointer with its UUID
  before and after. A route without `scene` keeps the start its file name
  gives. Creating or duplicating a scene returns no label-to-UUID map: a
  copy keeps every label, so the two scenes already hold the map, and a
  second copy of it could drift from them. No MCP or CLI tool reaches it
  yet (see **Tool requests**).
- A state test uses `equals` (numbers within one part in a million),
  `at_least` and `at_most`, or `near` with `within` (a number, or numbers
  compared by Euclidean distance). An event test counts events of a kind,
  filtered by `object` and `scene`; it passes on at least one unless it
  sets `equals`, `at_least` or `at_most`.
- `label`, `object` and `scene` set what the result shows and inspects;
  `id` keeps an assertion's identity stable across runs. It defaults to the
  key, or `event-KIND`, with `@TICK` for a step's test.
- A step can also hold actions at an analog strength, turn the view and
  issue the game's declared commands:

  ```json
  {"ticks": 30, "actions": ["sprint"],
   "analog": {"move-forward": 0.6, "move-left": 1},
   "turn_degrees": [90, -10],
   "commands": [{"command": "equip", "arguments": {"primary": "rifle"}}]}
  ```

  `actions` hold at full strength. `analog` holds each action at a
  strength above 0 and at most 1, as a stick would; an action is in one or
  the other. An axis is a pair of opposing actions (see
  [Input actions](input-actions.md#action-values-axes-and-look)), so a
  movement `[x, y]` is written on its actions: Groundsector's
  `"strafe": -1, "forward": -0.6` is `{"move-left": 1, "move-back": 0.6}`.
  `turn_degrees` turns the view `[yaw left, pitch up]` over the whole
  step, spread evenly over its ticks through the input look turn, which
  the game applies as a player's look. `commands` are delivered in order
  as `GameCommand` messages on the step's first tick; each `command` names
  one in the declaration's `commands` and its `arguments` must fit that
  command's schema.
- The runner refuses a route before the game runs when an action is not in
  the project's input section, a key or command is not declared, a test
  does not fit the key's schema or command arguments do not fit the
  command's schema. Each problem names its place as a JSON Pointer, such as
  `/steps/2/commands/0/arguments/primary: expected a string`. Editing a
  route with `steelgum_edit_document` checks only its scene and objects;
  these checks need the built game's declaration and run when the route
  is played.

The report's assertions carry `state`, `observed` and, for a step's test,
`tick`. The report adds the final `state`, any `state_problems` and
`frame_times` per tick; a headless route renders nothing, so these are the
cost of the game's own systems. `goal_reached` is true when every
expectation passed. `playtests/door-room.json` is the door game's route,
`playtests/door-room-analog.json` walks it at part speed with analog
holds, `playtests/door-lever.json` opens the door with the lever, and
`playtests/door-room-toggle.json` switches `move-forward` to toggle with the
runner's `input-set-mode` command, walks to the goal from one press and
stops with the next.

An input action's default mode is its `mode` in `steelgum.json`; agents
change it with `steelgum_edit_document`, for example
`{"op": "replace", "path": "/input/actions/3/mode", "value": "toggle"}`,
and the edit is refused unless the input still validates. No other tool is
needed.

The runner declares `input-set-mode {action, mode}` for every game with
default input or player bindings. It sets an input action to `hold` or
`toggle` for the session, as a player's bindings file does, so a route
replays with a player's toggle and an agent tries one with
`steelgum_run_command`. It writes no file.

### Runner capture interface

`steelgum_play` builds the project's Cargo runner, or the same project in
another Git worktree given as `worktree`, then runs `RUNNER --describe`
from the project root. The game declaration it prints (see
[Game declaration and scripted playtests](#game-declaration-and-scripted-playtests))
states what its capture mode accepts:

```json
{"kind": "steelgum.game-declaration", "version": 1,
 "capture": {"offscreen": true,
             "orbit_targets": ["feet", "hands", "head", "weapon"],
             "motions": ["idle", "walk", "sprint", "crouch_idle", "crouch_walk", "prone_idle", "prone_crawl"]},
 "shot_fields": [{"id": "view", "label": "View", "kind": "choice",
                  "choices": ["first_person", "third_person"]},
                 {"id": "optic", "label": "Optic", "kind": "choice",
                  "choices": ["optic-red-dot", "optic-holographic", "optic-2x-red-dot"]}],
 "state": {}, "commands": {}, "clip_parameters": [], "tools": []}
```

`shot_fields` declare extra shot fields the game reads, in the same form
as `object_properties` (`number`, `choice` or `flag`), so Steelgum checks
their values before running the game. They cannot redefine Steelgum's own
fields. A shot's `rig` names a camera rig of the project's camera profile
(see [Camera rigs](architecture.md#camera-rigs)). Rigs are project data,
not part of the declaration, so `steelgum_play` reads them from the project
itself; a project without a camera profile has none.
`steelgum::capture` owns this contract: it checks each request against the
declaration's `CaptureInterface`, names any unknown field or
value, and writes the shot list. `steelgum_play` with `describe: true`
returns the declaration without taking shots.

The declaration, the shot list and the capture results are exchange kinds
(`steelgum.game-declaration`, `steelgum.capture-shot-list` and
`steelgum.capture-results`; see "Exchange formats" in
[Data formats](data-formats.md)). The runner and the editor must come from
the same Steelgum build: a runner that cannot print its declaration, or
prints another version, is refused with an error that says to rebuild
both. The `--capture-interface` flag and the version 1 shot list, which
older runners read, are gone.

Steelgum then runs
`RUNNER [--scene PATH] --capture SHOTS.json --capture-dir DIR`. The
runner shows each shot, saves `DIR/<name>.png`, prints each saved path on
stdout and exits with success once every file exists. The shot list is
written with every field the runner times filled in; a request may leave
out `yaw_degrees`, `pitch_degrees`, `wait_frames` and `input`:

```json
{"kind": "steelgum.capture-shot-list", "version": 2, "offscreen": true, "shots": [
  {"name": "range", "position": [0, 5.5], "yaw_degrees": 0, "pitch_degrees": -2,
   "aim": true, "weapon": "m4a1", "wait_frames": 45},
  {"name": "third", "position": [0, 11], "view": "third_person"},
  {"name": "feet", "position": [0, 11], "stance": "crouch",
   "orbit": {"yaw_degrees": 60, "pitch_degrees": 15, "distance": 1.1, "target": "feet"}},
  {"name": "gait-4", "position": [0, 11], "pose": {"motion": "walk", "phase": 0.75},
   "orbit": {"yaw_degrees": 90, "distance": 2.6, "height": 0.9}}
]}
```

`position` is the player's feet as world X and Z. Yaw 0 faces −Z and 90
faces −X. Pitch is within ±88°. `aim` raises the weapon to the sights, and
the optional `weapon` names a game catalogue weapon to equip first. The
optional `stance` names a stance of the player's character profile, such
as `crouch`. The runner places the character and then puts it in that
stance at once, through the same fit check a toggled stance uses
(`CharacterMotor::set_stance`). A shot without `stance` places it in the
profile's start stance, so each shot starts the same whatever the one
before it left. A stance the profile lacks fails the capture and lists the
profile's stances; a stance that does not fit where the character stands
fails it too. `examples/door-game/shots/crouch.json` shows the door game
standing and crouched through its `first_person` and `inspect` rigs. The
first shot waits at least 240 frames while assets load.

The optional `orbit` (`{"yaw_degrees": 90, "pitch_degrees": 5, "distance": 2}`)
shows the player's body from a camera circling them: yaw 0 looks at their
front and 90 at their left side, pitch within ±80° and distance 0.3–20 m.
With `aim`, the body shoulders the weapon, for checking poses and holds.
By default the camera circles a point just below the eyes. One of these
moves it:

- `height`: 0–3 m above the player's feet.
- `focus`: a point from the player's feet along their facing, as
  `[right, up, forward]` metres.
- `target`: a named point from `orbit_targets`, which the game takes from
  the drawn body, such as `feet`, `hands`, `head` or `weapon`.

The optional `rig` shows the shot through a camera rig from `rigs`, such
as `{"name": "eyes", "position": [0, 3.7], "rig": "first_person"}`. The
runner switches to it while it places the player and settles its field of
view and shoulder offset at once on the shot's first frame. A shot without
`rig` shows the profile's default rig. With an orbit rig,
`rig_orbit` (`{"yaw_degrees": 120, "pitch_degrees": 10, "distance": 1.5,
"center_offset": [0, 0.9, 0]}`) shows it from that yaw, pitch and
distance in the rig's own terms, kept within the rig's limits, with its
centre moved right, up and back in the player's facing frame; it needs `rig`, and the runner reports a rig
that is not an orbit. A version 1 runner refuses both by name.

The optional `pose` holds a motion from `motions` at `phase`, a fraction of
one cycle from 0 up to 1, while the player stands still. `steelgum_play`
also takes `pose.strip`, 2–12 frames: it expands the shot into that many
shots named `<name>-1` and onwards, at evenly spaced phases from `phase`
through one cycle, and joins them four to a row into `<name>.png`. Frames
after the first wait 8 frames unless the shot sets `wait_frames`. Only the
joined strip is returned inline; the result lists each frame's path.

`offscreen` asks the runner to render without a window. A Bevy runner
builds its app without `WinitPlugin` and adds
`steelgum_bevy::capture::OffscreenPlugin` (feature `offscreen-capture`).
The primary `Window` entity stays with its size, so game systems that read
it still work, but no OS window, surface or display connection is created.
Every camera that targets the primary window renders into one image of
that size, a timed loop at 60 frames a second replaces the window's event
loop, and `steelgum_bevy::capture::screenshot` reads the image. This needs
only the GPU, so it works the same on Wayland, X11 and Windows, and without
a display. Groundsector also silences audio in capture mode.

The optional `input` plays a script once the player is placed. Each step
holds input actions from the project's `input` section for `frames` frames
by pressing each action's first binding without modifiers, so the game reads
them like a player's keys. `turn_degrees` turns the view over the step as
`[yaw, pitch]`, left and up positive, and `shot` saves a screenshot when the
step ends. The shot's own screenshot follows the script and `wait_frames`.
A pose strip cannot play a script. To see the frame right after a shot,
fire for one frame and save the next step's screenshot, for example
`[{"actions": ["fire"], "frames": 1}, {"frames": 1, "shot": "fired"}]`:

```json
{"name": "walk-and-fire", "position": [0, 5.5], "weapon": "m4a1", "input": [
  {"actions": ["move-forward"], "frames": 90, "shot": "walked"},
  {"frames": 30, "turn_degrees": [-20, 0]},
  {"actions": ["aim", "fire"], "frames": 20}
]}
```

#### Visibility reports

A screenshot alone cannot show that the object it was meant to frame is
behind a wall. A shot with `"visibility": true`, or with `focus`, also
returns a report of the scene objects each of its screenshots shows, keyed
by stable object ID:

```json
{"name": "doorway", "position": [0, 3.7], "rig": "first_person", "focus": ["goal"]}
```

```json
"visibility": {"width": 1280, "height": 720,
  "objects": {
    "door": {"state": "visible", "visible_pixels": 61234, "projected_pixels": 61240,
             "visible_share": 1.0,
             "screen_box": {"left": 402, "top": 288, "width": 476, "height": 310}},
    "goal": {"state": "hidden", "visible_pixels": 0, "projected_pixels": 5210,
             "visible_share": 0.0, "hidden_behind": "door"}},
  "behind_camera": ["start-wall"],
  "warnings": ["goal is hidden behind door (0 of 5,210 projected pixels visible)"],
  "cpu_ms": 2.1}
```

- `visible_pixels` and `screen_box` come from an ID pass the runner draws
  on the GPU beside the image: every drawn mesh, unlit, in a colour that
  encodes its scene object, and anything else drawn, such as the player's
  body, in one shared colour. `projected_pixels` counts the pixels the
  object's meshes would cover with nothing in front of them, rasterised on
  the CPU from the same frame's transforms. `visible_share` divides them,
  and `hidden_behind` names the scene object over most of the hidden part.
- `state` is `visible` (at least 95% shows), `partly_hidden`, `hidden`
  (in the frame, nothing shows), `off_screen` or `behind_camera`. Objects
  outside the frame are listed by ID in `off_screen` and `behind_camera`
  unless they are in `focus`, which always gets an entry.
- `focus` lists up to 16 object IDs the shot is about. Each one that is not
  fully visible adds a warning, and one the camera does not draw at all
  says so.
- Every screenshot also carries `warnings` about the image itself: a frame
  of one flat colour is blank. A report whose ID pass shows nothing adds
  "nothing but the sky or the background".
- The ID pass renders only on frames that save a reported screenshot, so
  shots without `visibility` or `focus` cost nothing extra. Each screenshot
  reports `capture_frame_ms`, the frame that drew it, and a report its
  `cpu_ms`; compare a reported shot with a plain one to see the GPU's share.
- `steelgum::capture::visibility` owns the codes, the counting and the
  states, without Bevy; `steelgum_bevy::capture::id_pass` draws the pass.
  Skinned meshes are projected in their rest pose, so the projected area of
  an animated body is approximate; scene objects and bound models are not
  skinned. `steelgum_capture` of the editor viewport has no report yet.

Groundsector applies its shot fields in `src/capture.rs` and
`src/capture/shots.rs`. Steelgum keeps the ten latest capture runs per
worktree in its state directory. The `steelgum_play` result no longer
carries `interface_version` or `interface_note`, and `describe: true`
returns `declaration` without a separate `interface`.

`worktree` must be an absolute path to the same project in another Git
worktree of the same repository, such as one made with
`git worktree add ../game-review COMMIT`. Steelgum does not create
worktrees itself: games such as Groundsector find Steelgum through
relative path dependencies, so the worktree's place on disk matters.

The runner interface is the command line the editor uses to launch a game
(`--scene PATH --playtest PATH`). `steelgum::capture::ShotList` is the
shared typed parser for shot lists, with the timing of warm-ups, scripts and
step screenshots. Games on the runner kit use it; they receive every field
Steelgum does not time or place, such as `aim`, `orbit`, `pose` and their
declared fields, in `ShotStage`. The runner reads `rig`, `rig_orbit` and
`stance` itself.

## Tool naming

This section owns the words MCP tool names use. The capability coverage test
reads its tables, so a name and its vocabulary cannot drift apart.

A tool name is `steelgum_`, an optional verb, then an optional noun, in
lower-case words joined by `_`. With the client's `mcp__steelgum__` prefix it
fits in 64 characters.

- A tool that changes something starts with a verb from **Verbs**. A
  read-only tool (`readOnlyHint`) may be a bare noun, such as
  `steelgum_scene`.
- The noun is the rest of the name. It is an ID kind that the identity index
  registers (`IdKind`: `object`, `material`, `scene`, `asset`,
  `input_action` and the rest), or a word from **Nouns**. A tool that returns
  many adds `s`, as in `steelgum_materials`.
- Each verb and noun has exactly one meaning. A verb or noun no tool uses is
  removed.
- No name starts with a word from **Not verbs**. Use the word beside it.
- Adding a verb or noun needs Jack's explicit approval, recorded with its date
  in **Approved**. Agents do not add one on their own; they ask.

### Verbs

| Verb | Meaning | Approved |
| --- | --- | --- |
| `adopt` | Give existing files a stable identity | 2026-12-05 |
| `assign` | Set one reference on many objects or groups | 2026-12-04 |
| `capture` | Take pixels from the open window | 2026-12-04 |
| `edit` | Change or create project data, validated, with a stale check | 2026-12-04 |
| `find` | Search the project for matches | 2026-12-04 |
| `import` | Copy outside files into the project, check them and record their provenance | 2026-12-05 |
| `inspect` | Report on one asset file | 2026-12-04 |
| `list` | Return many entries of one kind | 2026-12-06 |
| `play` | Build and run the game to take shots | 2026-12-04 |
| `rebuild` | Write a new project file from an existing one with one structure replaced; the source is unchanged | 2026-12-04 |
| `rename` | Change an ID and every reference to it | 2026-12-04 |
| `render` | Draw project content offscreen | 2026-12-04 |
| `resolve` | Close a review flag | 2026-12-04 |
| `run` | Start a job or a registered command and report its result | 2026-12-04 |
| `upgrade` | Rewrite project files to the current format versions | 2026-12-05 |
| `validate` | Check project files without building | 2026-12-04 |
| `verify` | Run checks that build the game | 2026-12-04 |

### Nouns

Nouns for things that are not an `IdKind` record.

| Noun | Meaning | Approved |
| --- | --- | --- |
| `animation_strip` | Images of one clip on skinned assets at chosen times, with its measurements | 2026-12-04 |
| `capability` | An operation Steelgum offers, with the surfaces that run it and what it handles | 2026-12-05 |
| `command` | A registered editor command, listed with its arguments and whether it can run, or run by ID | 2026-12-04 |
| `document` | A project data file of a registered document kind | 2026-12-04 |
| `flag` | A review flag a person left for an agent | 2026-12-04 |
| `game` | The game the project builds | 2026-12-04 |
| `id` | A record's readable ID, its label | 2026-12-04 |
| `playtest` | A playtest route and its run | 2026-12-04 |
| `project` | The project: its manifest, scenes and routes | 2026-12-04 |
| `recipe` | A `steelgum.recipe` document: one content step run in a digital content creation tool | 2026-12-05 |
| `reference` | A place in project data that names an ID | 2026-12-04 |
| `server` | The MCP server and the Steelgum build serving it | 2026-12-04 |
| `skeleton` | A skinned asset's joint hierarchy | 2026-12-04 |
| `status` | The open window's state | 2026-12-04 |

### Not verbs

| Word | Use instead |
| --- | --- |
| `add` | `edit` |
| `change` | `edit` |
| `check` | `validate` or `verify` |
| `create` | `edit` |
| `delete` | `edit` |
| `execute` | `run` |
| `fetch` | a bare noun read tool |
| `get` | a bare noun read tool |
| `launch` | `run` or `play` |
| `modify` | `edit` |
| `read` | a bare noun read tool |
| `remove` | `edit` |
| `search` | `find` |
| `set` | `edit` or `assign` |
| `show` | a bare noun read tool |
| `start` | `run` |
| `update` | `edit` |

## Capability coverage

Every Steelgum operation should be reachable from MCP and from a human
surface: an editor command or a command line. A test checks this against the
real registries. Run it with:

```sh
cd apps/steelgum-gpui && cargo test --locked capability_coverage
```

`apps/steelgum-gpui/src/capabilities/table.rs` lists each operation with
the MCP tools, editor command IDs and command lines that run it, what it
does and the document kinds and asset types it handles;
`steelgum_list_capabilities` serves it. The exemptions below live in
`apps/steelgum-gpui/src/editor/workspace/capability_coverage/exemptions.rs`. The test loads the MCP worker's tool list and the supervisor's
`steelgum_server`, the editor command table, the `steelgum` command table in
`src/cli.rs`, the `steelgum --live` parser and the `cargo dev` usage text.
`cargo dev` is a separate binary, so its usage text is the only record the
desktop crate can read. The test fails when:

- an MCP tool, editor command or top-level command line runs no listed
  operation and has no entry in `SURFACES_WITHOUT_OPERATION`;
- a table entry names a tool, command ID or command line that does not exist,
  or a `steelgum --live` line that does not parse;
- an operation has no MCP tool, or no editor command or command line, and no
  entry in `MISSING_SURFACES`. A reason starting `Gap:` is missing work and
  needs a row below in **Tool requests** that names the operation ID, such as
  `scene.edit`;
- an exemption is stale: its surface is gone, it now runs an operation, or
  the operation now has both surfaces;
- an MCP tool is missing from **Available tools**, or a row there names no
  tool;
- a tool name breaks the rules in [Tool naming](#tool-naming), or a verb or
  noun there has no tool, no meaning or no approval date;
- an operation names a document kind the engine does not register, or a
  registered MCP tool is missing from the capability index.

Editor commands that only change what the window shows (panels, settings
pages, selection, the camera, the play session) are exempt with that reason.
An agent runs them through `steelgum_run_command`.

## Tool requests

Agents add an entry here when a missing tool slowed down or blocked a task.
Name the task, what was missing, and the tool that would have helped. Move an
entry into **Planned tools** once it is scheduled.

| Date | Task | Missing | Tool that would help |
|---|---|---|---|
| 2026-12-06 | Building visibility reports for captures | The editor viewport draws through its own Bevy worker and reads pixels back with wgpu directly, so `steelgum_capture` of the viewport or a framed object cannot yet carry the ID pass the runner draws | `visibility` and `focus` on `steelgum_capture`'s viewport target: `IdPassPlugin` in the viewport worker, read back with the viewport image and measured by `visibility::measure` |
| 2026-12-06 | Freezing format versions once they reach `dev` (the `frozen-version` hygiene rule) | Game kinds follow the same rule against the game's `main`, but `hygiene_schemas.frozen_versions` runs only on Steelgum's own `schemas/`, and `cargo dev verify-game` and `steelgum_verify_game` have no step for it | A `schemas` step in `steelgum::verify_game` that checks the game's `schemas/` against its `main` with the same rule (base, frozen files, wording), reached by `cargo dev verify-game`, `steelgum_verify_game` and so every landing |
| 2026-12-06 | Porting item 11: viewing a baked gait in the Asset Studio | `steelgum_render` and `steelgum_animation_strip` take a `locomotion` clip source, but the Asset Studio's clip picker takes only a `.clip.json` or `MODEL.glb#NAME`, and the agent activity log records no locomotion clip, so **Look Around in Asset Studio** cannot reopen a locomotion strip | A locomotion choice in the Asset Studio clip picker (profile, rig map, stance or posture, speed) that poses through the same `Rig::clip`, and a `locomotion` field on the activity log's `studio.clip` (a new log version) |
| 2026-12-06 | Porting item 11: a body's demo walk in a running game | Bakes show a steady gait; nothing advances `Locomotion` from a live `CharacterMotor` in the runner yet | A runner plugin that advances every character's `Locomotion` from its motor each frame and poses its skinned looks through `RigSolver`, with `steelgum_play` showing it |
| 2026-12-06 | Groundsector's scene authoring test: playing a route through a duplicated scene | Pointing a route at a duplicated scene meant rewriting its scene and object UUIDs by hand; `steelgum::playtest::retarget` now does it in Rust, but no tool reaches it | A `retarget` option on `steelgum_edit_document` for a playtest route (`{"retarget": {"from": SCENE, "to": SCENE}}`), or the same on `steelgum_create_scene` when it duplicates (copy the named routes onto the new scene), with `steelgum --edit-document` calling the same operation. Needs Jack's approval if it adds a verb or noun |
| 2026-12-06 | Recording provenance on project files outside the assets folder, such as the door game's sound clips adopted with `steelgum --adopt-files` | `steelgum_edit_document` refuses a `.uid` sidecar (it reads only `.json` documents, and tools own sidecars), and `steelgum_import_asset` with `asset` records provenance only for files inside the assets folder, so these files can get no provenance through any tool | `steelgum_import_asset` with `asset` accepting any adopted project file, through `files::set_provenance` (the sidecar owner), with the same required source, author, licence and `imported` date |
| 2026-12-06 | Running Groundsector's prop recipes with `steelgum_run_recipe` on the `props` branch in its worktree | The agent's MCP server was started with `--project ../groundsector`, so recipe outputs, document edits and validation went to the main checkout, and pointing it at the worktree needed a new agent session | Done: `steelgum_server` with `project` switches the session's project folder at runtime |
| 2026-12-06 | Groundsector's armory weapons (logged on its `gs-scene-models` branch) | The runner ignored `preview_models` bindings, so the game drew its weapons with code in `training_view/armory.rs` | Done: the runner draws every bound model at its anchor, turned with its object, through the same loader as the editor viewport; a bad binding stops the run with the file and the reason |
| 2026-12-06 | Groundsector's scene authoring test (logged as `gs-project-fixture`) | A test that plays a project copy had to list the files to copy by hand, and missed new ones such as bound models and sound clips | Done: `steelgum::project::copy_closure(root, destination)` behind the `test-support` feature copies the manifest, scenes, routes, data documents and every file they name; a missing file names its referrer |
| 2026-12-06 | Drawing bound models in the runner | Live reload follows scenes and materials, not model files or `steelgum.json` bindings, so a re-baked `.preview.json` or `.glb`, or an edited binding, needs a restart of Play | Live reload of bound model files and the manifest's rendering section, redrawing the bound objects in place |
| 2026-12-06 | Drawing bound models in the runner | A binding has an anchor but no rotation, so a `.glb` authored muzzle-forward cannot lie flat in its box without turning the box; Groundsector keeps baked laid-flat previews instead of its textured `.glb` files | A `rotation` on a model binding (a `steelgum.project` format version with its migration) |
| 2026-12-06 | Switching Groundsector's movement to the character controller (porting item 8) | Capture shots could not put the runner's character in a stance: `CharacterMotor` changed stance only through actions, so Groundsector kept `set_stance_for_capture` for the training lane's crouch shot | Done: `CharacterMotor::set_stance`, and the runner applies a shot's `stance` from the character profile |
| 2026-12-05 | Building the recipe runner (porting item 15) | UV-placed decals land on whichever island sits at that UV, and nothing shows a model's UV layout, so placing one meant a test bake and a render | A `uv_layout` style for `render_preview`, or a UV view in the Asset Studio |
| 2026-12-05 | Building the recipe runner (porting item 15) | Groundsector's `convert_weapon_pack.py` opens third-party `.blend` files, merges them, scales each to a real length, orients it and gives it one material; no recipe step does that | A `convert` recipe step: import a `.blend`, `.fbx` or `.obj`, merge, scale to a length along an axis, orient, assign a flat material |
| 2026-12-05 | Writing preview-model files (Groundsector body_previews.rs) | Groundsector's `--export-body-previews` serialised `StaticModel` itself to write preview model files, game code doing engine work that blocks its format upgrade, and its baker replaced the whole folder, so every file would get a new UUID | Done: `steelgum::rendering::model::save::save_preview_model` (create with a minted file UUID, or replace the parts of a read revision keeping it), `steelgum_edit_document` on any path a kind's name patterns match with the file UUID minted on create, and `steelgum --edit-document`. Switch notes: [Engine porting plan](engine-porting.md#switching-groundsectors-body-preview-export). Still needed: a document delete, for previews a bake no longer produces |
| 2026-12-05 | Collision layers: query cost of objects that block nothing (deferred) | Every object, including triggers and markers that block nothing, gets a sensor collider, which adds about 30% to `cast_ray` in a trigger-heavy scene (0.5 to 0.7 µs with 400 crates and 400 pads, `measure_layer_query_cost`). Do it when profiling shows a trigger-heavy scene paying for it | `SceneColliders` skips colliders for objects whose `blocks` is empty, and `SceneColliders::follow` inserts one when `Logic::set_blocks` gives such an object a layer |
| 2026-12-05 | Game kinds: changing a game kind's format after version 1 | A migration step is a Rust function, and a game may not write Rust beyond its plugin's registration, so game kinds are refused above version 1 and a game kind's format cannot change without breaking its documents | Data-only migrations: a JSON transform file per step in the kind's `schemas/` folder (rename, move, set and remove at JSON Pointers, applied to each item of an array), run by `Kind::step` for game kinds and checked against the step's fixtures by the kind history check |
| 2026-12-05 | Game kinds: writing a game kind's schema and example as an agent | `schemas/GAME.NAME/v1.json` and `example.json` are not documents, so `steelgum_edit_document` cannot create or patch them, and the header properties must be copied from the error text | A `steelgum_create_kind`-style operation (needs an approved verb or noun) that declares the kind under `game.kinds`, writes the schema with its header and an example, and the history files as documents `steelgum_edit_document` can patch before the kind is committed |
| 2026-12-06 | Manifest references as UUIDs inside the unshipped `steelgum.project` version 2 | Raising Steelgum's own `steelgum.json` through the changed 1 to 2 step needed the last version 1 manifest and version 6 scene from Git laid out by hand in a temporary folder, `steelgum --upgrade-project` run on it, and the one changed field copied back, because later commits had already edited the version 2 file | A `cargo dev` command that reruns a changed unshipped step on a file's last pre-step revision from Git and reports the fields it would change in the current file |
| 2026-12-05 | Replacing `solid` with collision layers inside the unshipped scene version 7 | Raising the door game's `room.json` through the changed 6 to 7 step needed a one-off test that ran `kinds::upgrade_project` on a copy holding the version 6 file from Git, and duplicating the room beside it needed a one-off call to `scene_create::create_scene`, which only writes to the project root's `scenes/` | A `cargo dev` command that re-runs the last migration step of an unshipped version on named files from their pre-step Git revision, and a folder argument for `steelgum_create_scene` and **Duplicate Current Scene** |
| 2026-12-05 | Integrating F5 and F6 on `formats`: labels in route and interactable fields | A route's object label resolves across every scene in `steelgum_edit_document`, so a label two scenes define needs a UUID, although the route's `scene`, a transition's `from`/`to` or an expectation's `scene` says where to look. The editor's Interactable form shows the action as a UUID | A schema mark that scopes an object reference to a sibling scene field, read by `documents/identity.rs`, and an input action picker in the Interactable form |
| 2026-12-05 | Swapping a Groundsector door's `open_door_on_enter` trigger for a `mover` and an `activate` trigger | `steelgum_edit_scene` checked the scene rules after every operation, so no order of the two changes could pass and the swap took three calls | Done: `steelgum_edit_scene` checks the scene rules once, on the batch's result |
| 2026-12-05 | Sweeping every editor menu as an agent (QA pass) | No command reaches the new-project starter, the Environment pane's day-cycle preview (Play, speed, scrub), Flag for Review without writing the clipboard, or a review flag's resolution from the window. Rename and the Properties form's fields run outside the command registry | `project.new {parent, name}`, `environment.preview {time?, playing?, speed?}`, a `review.save_flag` option that skips the clipboard, and `object.rename {object_id, name}` through the same operation as the Properties form |
| 2026-12-05 | Checking the Asset Studio's clip list and Play button for a GLB without animations | The window state's `asset_studio` did not list the clips offered for the chosen asset, and no command scrolls the sidebar, so a window capture could not show the Clips rows below the model list | Done: `clips` and `wearables` in the `asset_studio` state. Still needed: a `workspace.scroll_sidebar` command or a `navigation` capture target that renders the whole sidebar |
| 2026-12-04 | Building the Asset Studio | The live view cannot pick a joint by clicking the model or place an attachment with a gizmo; a look's joint names are only checked when the studio loads it | Joint picking in the live view, an attachment gizmo whose drag runs `studio.attach`, and a `steelgum_validate` check of look joint names. Textured live parts are done: CPU-posed parts keep their UVs, tangents and glTF material, and the live view, strips, `steelgum_render` and thumbnails draw them through one material builder |
| 2026-11-22 | Reviewing Groundsector's engine gaps | No way to see the game's own view through MCP | Done: `steelgum_play` |
| 2026-12-05 | Porting sound banks (porting item 5) | The editor has no audio output, so nothing can audition a sound event's clips, pitch range or distance without playing the game | An editor audition of a sound bank event, at a scene position for a spatial one, through an editor command so MCP can run it |
| 2026-12-05 | Porting the scene environment (porting item 4) | `steelgum_play` shows the sun at the scene's own time only; checking a time-of-day sun at dawn and dusk needs a hand-run `--time-of-day` | A `time_of_day` shot field in the runner capture interface, so a shot list captures the same scene at several hours |
| 2026-12-05 | Porting sound banks (porting item 5) | A WAV fixture for the door game had to be generated with a one-off Rust program calling `steelgum::audio::wav::tone` | A sound synthesis recipe as a registered document, rendered by Steelgum (porting item 15) |
| 2026-12-04 | Checking Groundsector's layered clothing in the rifle-aim pose | `steelgum_render` clearance measured every asset against every earlier one and signed open garments by their faces, so a helmet read 21.5 cm through the plate carrier and the shirt 20 cm through the trousers. The rig and garment GLBs are flat, so local-space clips could not drive them, and fixing that needed a script | Done: clearance against closed and open shells with `pairs`, the flat-rig warning in `steelgum_inspect_asset`, and `steelgum_rebuild_skeleton` (added under an older name and renamed on 2026-12-04). Still needed: the rest of asset import (porting item 15) |
| 2026-11-22 | Reviewing Groundsector's training lane | Gameplay meaning lives in object ID prefixes, which tools cannot validate | Typed object properties with `describe` and `apply_edits` |
| 2026-11-22 | Building Groundsector's in-game controls screen | Capture shots cannot open a menu or screen, so the new screen could only be checked by a simulated-input test | Capture shots that name a menu screen or game overlay to show |
| 2026-11-22 | Adding typed property fields to the Properties form | `steelgum_capture` grabs only the 3D viewport, so an agent cannot see the editor's panels to check a UI change | Done: `steelgum_capture` `target` of `window`, `toolbar`, `navigation`, `scene` or `properties` (Linux X11 for now) |
| 2026-11-22 | Generating Groundsector's base bodies | No way to view a GLB or check its skeleton through Steelgum, so previews were rendered with a Blender script | Done: views and bounds in `steelgum_render`, and `steelgum_inspect_asset` with the joint list |
| 2026-11-22 | Groundsector armory playtest feedback | Each interactable (armory, kit stations, benches, rover) draws its own prompt in game code | Done in the runner kit: the `interactable` object field, the `interaction_prompt` HUD widget and `Interacted` events (porting item 2), and the prompt's `center` anchor and `offset` for a place below the reticle. Still needed: a preview of the prompt widget in the editor's screen preview |
| 2026-11-22 | Testing **Save Flag and Copy** and the Agent Access page | No way for an agent to press an editor button and read the result | Done: `steelgum_editor_commands` (renamed to `steelgum_list_commands` on 2026-12-04) and `steelgum_run_command` over the editor command registry |
| 2026-11-22 | Retiring the software and LibGodot viewports | Another agent's unfinished edits broke the shared checkout's build, so verifying only this change needed a hand-made worktree with linked target folders | Done: `python3 scripts/verify.py --changed` checks only the packages the changes reach, and `cargo dev land --check BRANCH` verifies a branch in a temporary worktree that keeps its build cache |
| 2026-11-22 | Adding Groundsector CI against Steelgum `dev` | No single command checks a game project against the current engine, so the workflow repeats fmt, Clippy and test steps and their `--locked` handling | Done: `cargo dev verify-game <path>`, with `--json`, and `steelgum_verify_game` |
| 2026-11-22 | Designing input actions for Groundsector | Finding every key the game reads meant grepping `KeyCode` and `MouseButton` across its source | A runner report, through MCP, of the inputs a running game reads that are not authored actions |
| 2026-11-22 | Building Groundsector's breakable training shack | MCP can edit an existing object but cannot add objects or groups, so 63 pieces and the `shack` group went in through a generated JSON edit | Done: `steelgum_edit_scene` batches that create objects and groups, validated as a whole and written with the stale-revision check |
| 2026-11-22 | Building Groundsector's breakable training shack | Scene objects are axis-aligned boxes with no rotation, so the pitched roof had to be stepped and the door could only stand fully open | Done: object `rotation` in scene version 4, honoured by rendering, collision and picking. The coplanar check skips rotated boxes, and structure pieces must stay unrotated |
| 2026-11-22 | Building Groundsector's breakable training shack | The attached MCP server was an older build: it lacked `steelgum_render` and refused Groundsector's `steelgum.json`, so a fresh server had to be started by hand against a worktree | Done: the `steelgum --mcp` supervisor restarts its worker on a rebuilt binary and announces the new tool list; `steelgum_server` reports the build |
| 2026-11-22 | Building Groundsector's breakable training shack | Checking that the player fits through the doorway meant working out the collision half-width by hand | A clearance query: can the player's stance pass between two points, and which object blocks it |
| 2026-11-22 | Moving the playtest job into the `steelgum` crate | Checking that callers and Groundsector still build meant a full Cargo build of each, and nothing listed which public `steelgum` items a game uses | A command that reports which `steelgum` APIs dependent games and apps call, so an agent can check a crate change without building them |
| 2026-11-22 | Reviewing Groundsector's skeleton for weapon handling | No way to see the soldier's body from outside in a given pose and weapon, so hand, shoulder and head placement can only be judged from Blender renders or by Jack playing | Orbit and stance done in `steelgum_play`. Done: `steelgum_inspect_asset` lists a GLB's joints, and `steelgum_render` poses skinned assets and frames a `focus_joint` |
| 2026-11-22 | Fixing Groundsector's crouch feet | `steelgum_play` builds the shared checkout, so other agents' broken uncommitted work blocked it, and an orbit centred on the body cannot frame the feet or show a walk mid-step | Done: `steelgum_play` `worktree`, orbit `target` and `focus`, and `pose` with `strip` |
| 2026-11-22 | Building Groundsector's third-person view | `steelgum_play` shots show only first person or an orbit, so the game's own third-person camera needed a hand-run `--capture` | Done: game-declared shot fields through the runner capture interface, version 2 |
| 2026-11-22 | Reviewing the soldier's body and gait through sub-agents | Each `steelgum_play` call opened a game window on the person's desktop | Done: offscreen capture in runner capture interface version 2 |
| 2026-11-22 | Building the MCP authoring tools | Checking the new tools against Groundsector meant copying the game folder by hand, because a scene or document edit writes the files it is given | Done: `dry_run` on `steelgum_edit_scene` and `steelgum_edit_document` |
| 2026-11-22 | Auditing Groundsector's hand-edited data | Finding what agents changed meant reading `git log -p` for each file | Done: `steelgum_find_references`, with `steelgum_rename_id` for safe renames |
| 2026-11-22 | Building `steelgum_render` | The MCP server refused Groundsector because its `steelgum.json` used an input binding newer than the engine checkout, and nothing reports that mismatch up front | Done: the compatibility report in `steelgum_validate` and `cargo dev verify-game`, naming each unknown field and newer file version |
| 2026-11-22 | Showing Groundsector's real body in first person | `steelgum_play` shots pick a catalogue weapon but not its attachments, so a red dot or holographic sight on the real held weapon could only be checked in a unit test, and no shot can show the instant of a shot's muzzle and tracer | Done: Groundsector's declared `optic` and `muzzle` shot fields; the frame after a shot is a one-frame `fire` input step followed by a step with `shot` |
| 2026-11-22 | Building Groundsector's layered clothing | `steelgum_render` shows one model, so dressing a body in several garment GLBs that share its skeleton, and posing them like a game export, needed a Python script (`tools/dress_preview.py`) that fits joint transforms to a posed preview. Checking that garment layers stay apart was a hand-written clearance script. A long-running MCP session also kept its old tool list and then lost its renderer when the binary was rebuilt | Done: `steelgum_render` `assets` on one skeleton with a `pose` (a clip, a GLB animation, a fit to a posed preview, or joint overrides) and `clearance`. Games export clips through `steelgum::animation::ClipBuilder`. Done: an MCP server that picks up a rebuilt binary |
| 2026-11-22 | Building destructible structures in `steelgum-physics` | Glue strengths and blast settings could only be tuned by printing joint loads from tests, and nothing shows which bonds a scene infers or which ones a blast breaks | A physics debug view through MCP and in the editor: inferred bonds coloured by load, anchors, supported and loose pieces, and a step-through of a scripted blast with `broken_bonds` per step |
| 2026-11-22 | Seating Groundsector's rifle butts in the shoulder and the index finger on the trigger | No query reports where one mesh touches or sinks into another, so butt-to-skin depth, fingertip-to-trigger distance and the shoulder's skin profile came from hand-written winding-number and ray-cast tests over CPU-skinned bodies. Trigger points were read off ASCII side silhouettes of each weapon. `steelgum_render` failed with "Could not start the renderer" after a rebuild, and orbit shots cannot frame a hand, so the finger and thumb poses could not be seen | A contact query through MCP: the signed distance from a point, or the closest approach between two meshes, on a posed skinned body and a placed model. A side or section silhouette of a model with picked points reported in model space. `steelgum_play` shots with an orbit `focus` on a named bone. Done for isolated renders: `steelgum_render` `focus_joint` and `clearance` between posed assets. Still needed: point queries and placed-model contact, and `focus_joint` in `steelgum_play` |
| 2026-11-22 | Landing the MCP capture, outliner and authoring branches on `dev` | Moving `dev` under another agent's uncommitted refactor meant `update-ref`, then a hand-run `git merge-file` for each dirty file, and nothing tested Groundsector against a Steelgum branch it needs | Done: `cargo dev land BRANCH` rebases, verifies, fast-forwards `dev` and reports conflicts by file. It refuses a main checkout with uncommitted tracked changes instead of merging into them. Still open: a `--steelgum PATH` option for game checks |
| 2026-11-22 | Matching a live Groundsector grenade throw to its headless playtest | `steelgum_play` input steps count rendered frames while the game simulates on fixed ticks, so a scripted walk covered a different distance from the replay of the same steps and the throw started elsewhere. Groundsector now locks one fixed tick per capture frame itself | Done in the runner kit: captures and playtests run one fixed tick per frame, and playtest routes press the same input actions as capture scripts |
| 2026-11-22 | Tuning Groundsector's breakable shack | Steelgum's `Blast` falls off linearly to zero and pushes every piece the same whatever its face or mass; support ignores a piece's weight, so a lone post stands on its floor glue; loose pieces feel no air drag; and touching pieces need a 4 mm authored gap so they do not snag. The game now does blast falloff, face and mass scaling, drag and post toppling itself | In `steelgum-physics`: a blast falloff curve and face-area and mass-limited pushes, air drag on loose bodies, a support rule that tips slender pieces with no lateral glue, and a contact skin or low friction between neighbouring pieces so authors can place them flush |
| 2026-11-22 | Making Groundsector's player collide with fallen shack pieces | `character_fits` and `move_character` test every collider, with no filter, so the game wrote its own oriented-box test against loose pieces, and the player cannot stand on debris | Done: `ColliderFilter` (every collider, loose pieces only, or all but named objects) on `move_character`, `character_fits`, `cast_character` and the overlap query `character_overlaps`, and `move_character` steps onto loose pieces and stands on them. The runner carries a character with a moving lift or door it stands on. Still needed: carrying a character on a moving loose piece |
| 2026-11-22 | Verifying Groundsector's shack fixes | Groundsector `main` already used the unmerged `materials` Steelgum branch, so `steelgum_play` could not build it, and the attached MCP server had no `worktree` field to point it at a checkout that builds | The attached MCP server rebuilt with `steelgum_play` `worktree`, and a game build check that names the engine branch a game needs |
| 2026-11-22 | Adding surface materials and texturing Groundsector's training lane | Fetching CC0 sets meant scripting ambientCG and Poly Haven downloads, packing ORM maps by hand and writing the source record | Partly done: `steelgum_import_asset` imports downloaded colour, normal and ORM maps as a texture set with their source and licence. Still needed: downloading a CC0 material by asset ID, packing ORM maps, and adding the material to `materials.json` |
| 2026-11-22 | Testing the new material MCP tools | The coding agent's MCP server runs the shared checkout's binary, so new tools on a branch needed a hand-written stdio client | Done: `steelgum --mcp --engine-worktree PATH`, and `steelgum_server` with `engine_worktree` |
| 2026-11-22 | Checking the cost of textured scenes | Frame rate is only readable from the FPS overlay in a `steelgum_play` screenshot, and it is still settling after the player moves | Done for games on the runner kit: `frame_times` per screenshot in the `steelgum_play` result |
| 2026-11-22 | Assigning materials to the training lane | Choosing objects meant matching ID prefixes in a script; the editor has no material picker | A material field in **Objects → Edit Properties** and selection by query in `steelgum_assign_material` |
| 2026-12-04 | Building `cargo dev verify-game` in an agent worktree | In a worktree under `.claude/worktrees`, Cargo joins the `dev` alias from the worktree's and the main checkout's `.cargo/config.toml`, so `cargo dev` passes its arguments twice and fails. Verification needed `cargo run --locked -p steelgum-dev --` instead | Done: `cargo dev` drops the repeated alias words, so it works in worktrees under `.claude/worktrees` |
| 2026-12-04 | Running `cargo dev verify-game` on Groundsector from an agent worktree | Groundsector's `../steelgum` path dependencies always build the main checkout, so a worktree's engine change cannot be verified against the game without moving folders | A way to build a game against a chosen Steelgum checkout, such as a generated Cargo `[patch]` or path override that `verify-game --engine` applies |
| 2026-12-04 | Building the Agents panel | The new panel could only be checked by launching the editor by hand, and no tool reports where `steelgum_play` placed the camera, so its images carry no camera pose | Panel capture done: `panel.agents` and `steelgum_capture` with a panel target. Still needed: a runner capture contract that reports each shot's camera eye, target and field of view |
| 2026-12-04 | Reading Groundsector's `verify-game` results | Failed Cargo steps printed 60 raw log lines with no file:line, and every run repeated the slow Cargo steps when only the compatibility step mattered | Done: the first error's `file:line` in each summary, error lines only unless `--verbose`, and `--only`/`--skip` in `cargo dev verify-game` and `steelgum_verify_game` |
| 2026-12-04 | Formatting and checking `steelgum-bevy` in an agent worktree | `steelgum-bevy` is excluded from the root workspace, so in a worktree under `.claude/worktrees` Cargo walks up to the main checkout's workspace. Cargo commands run inside `crates/steelgum-bevy`, and `cargo fmt --all` in `apps/steelgum-gpui`, fail. Formatting needed `rustfmt` on single files | Done: `steelgum-bevy` is its own Cargo workspace |
| 2026-12-04 | Building the document kind registry and live reload | `crates/steelgum-bevy` tests ran in no verification step or CI job, and from a worktree nested inside the main checkout Cargo treated the crate as a member of the outer checkout's workspace | Done: `scripts/verify.py` checks `steelgum-bevy` with every feature, and the crate is its own workspace like the other Bevy packages |
| 2026-12-04 | Building live reload | No tool shows a running game applying an edit, so the reload path is proven only by a headless Bevy test | A `steelgum_play` step that applies a scene or document edit between two shots, and a runner report of the reloads and rejections it saw |
| 2026-12-04 | Testing the editor command tools from Groundsector against the person's editor | Editor tests had filled the person's Recent Projects with deleted temporary projects, the editor could not reopen its last project, and no command could open another | Done: isolated test state, recent-project pruning and fallback, `project.open` and `project.open_recent` behind an Agent Access setting, and `disabled_reason` |
| 2026-12-04 | Building the runner kit | The door game had no input actions, so a scripted route could not drive it, and starter projects that play the bundled game declare none | Done: `GameSetup::default_input` for a bundled game's actions. Still needed: an editor view of a game's declaration and its published state during Play |
| 2026-12-04 | Building the runner kit | Its code could only be written, not compiled or run, while the maintainer needed the CPU, and nothing checks a branch's Rust without a build | A light check that names type and borrow errors in changed files without a full build, or a scheduled verification queue that runs when the machine is idle |
| 2026-12-04 | Checking capability coverage | Scene and document authoring has no command line, and the editor cannot list documents or show a kind's schema: coverage gaps `scene.edit`, `document.read` and `document.edit` | The planned authoring CLI (`steelgum --edit-scene`, `--documents`) over `steelgum::scene_ops` and `steelgum::documents`, and editor commands for the Properties form's edits. Done: `steelgum --edit-document` closes `document.edit` |
| 2026-12-04 | Checking capability coverage | Materials can be listed, edited and assigned only through MCP: coverage gaps `materials.read`, `materials.edit` and `materials.assign` | A Materials panel with editor commands, and `steelgum --materials`, `--edit-material` and `--assign-material` over the same operations |
| 2026-12-04 | Checking capability coverage | Shots through the runner capture interface and isolated renders have no editor command or command line: coverage gaps `game.capture` and `asset.render` | `steelgum --play SHOTS.json` and `steelgum --render REQUEST.json` that call the same operations as `steelgum_play` and `steelgum_render` |
| 2026-12-04 | Checking capability coverage | A review flag can be marked handled only through MCP: coverage gap `flags.resolve` | A **Resolve** action on each flag under **Settings → Agent Access**, registered as an editor command |
| 2026-12-04 | Checking capability coverage | Building the game with diagnostics has no headless MCP tool: coverage gap `game.build` | The planned `build` tool over `steelgum::job::CargoBuild` |
| 2026-12-04 | Checking capability coverage | Git changes grouped like the Changes panel have no MCP tool: coverage gap `project.changes` | The planned `changes` tool |
| 2026-12-04 | Checking capability coverage | Only the Assets panel imported an asset file | Done: `steelgum_import_asset`, `steelgum --import-asset` and the `assets.import` command over `steelgum::assets::import::import_asset`, which the Assets panel's import form submits |
| 2026-12-04 | Adding analog, turn and command steps to scripted routes | `steelgum_edit_document` cannot check a scripted route's actions, commands or state keys, because the declaration comes from the built game and nothing marks a route as scripted rather than game-specific, so a bad `equip` argument surfaces only when the route plays | A declaration the editor caches from the game's last `--describe`, and a format marker on scripted routes, so route edits run `ScriptedRoute::check` before writing |
| 2026-12-04 | Adding view turns to scripted routes | Mouse motion is not an input, so games read raw mouse motion beside the input look turn that routes drive, and a game's look sensitivity stays game code | Partly done: the runner's character controller turns the player by mouse motion while the cursor is grabbed, at the character profile's `degrees_per_pixel` times `Character::look_scale`. Still needed: mouse motion and gamepad sticks as bindable inputs that feed the look turn and analog holds, with look sensitivity as a player setting |
| 2026-12-05 | Porting interaction prompts and scene logic (items 2 and 3) | A playtest route cannot expect a state to be null, such as no interaction available, because it reads `"equals": null` as no test | A null test in scripted route expectations, such as `"equals": null` kept as a test or an `is_null` field |
| 2026-12-05 | Porting interaction prompts and scene logic (items 2 and 3) | The editor has no general form for an engine type's JSON Schema, so the Mover and Interactable sections came with a small generator that cannot edit nested objects such as an interactable's `requires` | A schema form component shared by every Properties section, registered document kinds and game declarations, with nested objects and arrays |
| 2026-12-05 | Moving Groundsector onto the runner kit | The game still reads the mouse to capture the cursor and to click on its own screens, so `src/game.rs` keeps two raw mouse reads | Partly done: the runner's `CursorCapture` grabs and frees the cursor (play start, focus loss, screens opening and closing, a click after a release) and delivers `PointerClick` messages over open screens; drawing screens and hit-testing their buttons stay in the game until the engine owns authored screens (porting item 6) |
| 2026-12-05 | Moving Groundsector onto the runner kit | The game applies the player's own key bindings file itself, in play mode only | Done: `GameSetup::player_bindings(GAME_ID)` applies `<config>/<game id>/input.json` in play, refuses a broken file by name and logs refused changes; `PlayerBindingsFile` gives a rebind screen the path. Still needed: an engine rebind screen (porting item 6) |
| 2026-12-05 | Converting Groundsector's training routes to scripted routes | Running all 7 routes through `Runner::playtest` takes about 5 minutes because each one loads every asset, and a temporary project without assets fills the log with missing-path errors | Done: routes run rules-only by default (asset files never read, textures not decoded, no HUD widgets); `"mode": "full"` loads everything |
| 2026-12-05 | Tuning Groundsector's training routes | The scripted playtest report has only the final state, so debugging a route needed a temporary per-tick print | Done: `--trace-state`, the route's `trace_state` and `trace_state` on `steelgum_run_playtest` add a `timeline` of changed state, applied input and a generic note for steps whose input changed nothing. The game's reasons are not known to the runner |
| 2026-12-05 | Switching Groundsector's arsenal pad and rover boarding onto interactables (interaction switch steps 5 and 6) | Scene logic measured interactions and triggers at authored places plus movers, so the driven rover left its boarding interactable at its spawn; reach ran from the body's centre, so a floor pad needed about 0.94 m of radius for 0.35 m of floor standing and more prone; the prompt widget anchored only to window corners | Done: `Logic::place` and the runner's `GamePlaced` for game-moved objects, followed by triggers, interactions, `SceneColliders::follow` and meshes; reach from the subject's box; the prompt's `center` anchor and pixel `offset` |
| 2026-12-05 | Reviewing scene batches and references for the interaction switch | A batch that emptied a group listed it among the deleted objects without saying why, and a scripted route's `expect[].object` IDs were untyped data values | Done: `emptied_groups` and `notes` in the `steelgum_edit_scene` reply, and `playtest_expect_object` and `playtest_expect_scene` references |
| 2026-12-05 | Porting the character controller (porting item 8) | Checking a profile's jump arc, step height and climb and vault paths meant writing Rust tests against `steelgum-physics`; nothing shows them in the editor or through MCP | A character profile preview in the editor viewport, run as an editor command MCP can call: each stance's shape at a placed body, the jump arc, and the climb or vault path the motor would take from there, or why it refuses |
| 2026-12-05 | Porting the character controller (porting item 8) | The door game's floor was not solid, because its old walk test had no ground; a motor with gravity needed the scene edited by hand to stand on it | A validation warning, in `steelgum_validate` and the editor, when a scene with a character has no solid object under the character's start |
| 2026-12-05 | Committing Groundsector's runner switch | `game_audit` treats moved and renamed files during an approved port switch the same as new code, so the ledger needed a manual baseline update | A proposal, needing Jack's decision: a `--port` mode that accepts moves when total lines and flags fall |
| 2026-12-05 | Running Groundsector's rover-drill route | `GAME --playtest ROUTE` printed "failed" and its failed assertions but a script saw no distinct code for a failed route, and a hold of exactly `hold_seconds` never completed because the runner summed f32 frame times | Done: the `CheckExit` codes (0 passed, 1 failed, 2 could not run) in the runner, `cargo dev --playtest` and `cargo dev verify-game`, and holds counted in whole fixed ticks |
| 2026-12-05 | Porting camera rigs (porting item 7) | Nothing shows a rig's camera without building and running the game: tuning a shoulder offset, an orbit's distance or a lens's magnification means a `steelgum_play` build per try, and the editor viewport cannot look through a rig | An editor camera preview that places the viewport camera through a profile rig from a chosen subject pose, through an editor command so MCP can run it |
| 2026-12-05 | Porting camera rigs (porting item 7) | Lens displays and views name scene objects, but references do not know the camera profile, so renaming an object leaves its lens pointing at nothing until the game runs | Typed references for `steelgum.camera-profile` object fields in `steelgum_find_references` and `steelgum_rename_id` |
| 2026-12-05 | Measuring rules-only playtests on a Groundsector copy | Rules-only mode cut the seven debug-build routes from about 160 s to about 90 s, but the rest is the game's own per-tick systems (rover-drill: 1,026 ticks at 54 ms mean), including visual work such as body posing that a rules-only run never shows, and no tool says which systems cost the time | Per-system timings in the playtest report, and a runner system set for presentation work that rules-only runs skip, so engine-owned visuals (camera rigs, animation, HUD) stop costing playtest time as they port |
| 2026-12-05 | Switching Groundsector's third-person camera to a camera-profile `shoulder` rig (porting item 7) | The shoulder rig only pulls in along its sphere cast. Groundsector's `shoulder_camera.rs` scores fallback spots when the right shoulder has no room (left shoulder, straight behind, swung out to either side, overhead) and eases between them. Switching now would lose that behaviour, so the camera clips into walls and corners | Done: `steelgum.camera-profile` version 2 gives `shoulder` rigs `fallback` `spots` (named offsets with aim offsets and score bonuses, own and stay bonuses, framing and `move_seconds`), edited with `steelgum_edit_document`; `CameraRuntime::shoulder_spot` names the spot in use |
| 2026-12-05 | Keeping the training range's 1,500 m `far_clip` after the camera switch (porting item 7) | The rig camera ignores `rendering.scenes` `far_clip`, so the switch list asks the game to set `RigCamera`'s `Projection` itself on each room change: new game code | Done: `CameraPlugin` gives the rig and lens cameras the displayed scene's `far_clip` (`steelgum::rendering::game_far_clip`) and follows scene changes; near planes stay on the rig and lens |
| 2026-12-05 | Applying the scene's `far_clip` to the rig camera (porting item 7) | `rendering` in `steelgum.json` is read once when a game starts: live reload follows documents and scenes but not the manifest, so an edited `far_clip`, sun or ambient light shows only after a restart | Live reload of the manifest's `rendering` block, applied by its owners (the camera's far clip and the scene lighting) |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | The shoulder rig snaps its convergence distance to the aim ray's hit each frame. Groundsector eases it in log space at 14 per second (`FOCUS_RATE` in `shoulder_camera.rs`), so sweeping the aim from a near wall onto the far range does not jerk the camera sideways | Done: `steelgum.camera-profile` version 3 gives `shoulder` rigs `converge_seconds`, eased by ratio so near-to-far and far-to-near take the same time, and settled for capture shots |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | The runner reads the look from the `CameraSubject` entity's `Transform` rotation and finds eye joints among its descendants. Groundsector's trigger body (`PlayerBody` with `Subject`) is a box at the body's centre, and its posed soldier model is a separate entity that faces the yaw only, so neither can carry the look pitch and head turn without tilting the body or the trigger box | Done: `CameraSubject` `look` (`SubjectLook::Facing` or `Degrees([yaw, pitch])`) and `joints` (`JointSearch::Subject` or `Under(entity)`) |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | A `joint` eye fails when the subject has no such joint. Groundsector's project has one camera profile but its switch room and connected rooms have no posed body, so their first-person view needs the subject eye while the training scenes need the head joint | Done: joint eyes take `when_missing` `error` or `subject_eye`, and the runner publishes `camera.eye` `missing_joint` while it falls back |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | The `scope` lens has one fixed `magnification`, and an overlay is a bare square sprite. Groundsector's optics have their own magnification per item (`ordnance` data, 3x and up shows the full scope), and its scope draws a round eyepiece with a black surround and reticle marks (`scope.rs`) | Done: `CameraRequest::LensMagnification { lens, magnification }`, and overlay `eyepiece` `square` or `round` with `surround_color` and a `reticle` PNG |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | The rover's seats need two views (`field_view::rover_camera`): the driver's seat 1.52 m up and 0.2 m forward of the rover root facing its heading, and the observation mast 2.1 m up looking along the rover's yaw plus the mast's swivel and tilt. The switch list suggests moving `CameraSubject` to the rover, which is game glue | Done: a `mount` eye (`{"kind": "mount", "object": "rover", "offset": [...], "look": "mount_and_subject"}`) following the object's `SceneLogic` pose, picked by `CameraRequest::UseRig`; `look` is `subject`, `mount` or `mount_and_subject` |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | Two game cameras are not rigs: the arsenal's orbit round the player (drag-controlled yaw, pitch and distance, a sideways framing offset of 0.32 of the distance, pulled in front of walls) and capture shots' `orbit` field (centres below the eyes, at a height, offset in the facing frame, or on a body point such as the weapon grip). After the switch the rig camera overwrites any `Transform` a game writes in `Update` | Done: orbit centres `facing` and `eye` (a joint or mount), `framing_offset`, `distance_limits_metres`, `pull_in` `sphere`, `CameraRequest::Orbit`, and a capture shot's `rig_orbit` for its orbit `rig` |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | `BoxProbe::solids` blocks the shoulder camera only on `solid` objects. Groundsector's floor and ceiling are not `solid` (players walk on them by other rules) and its drill mannequins block cameras too (`flight::blocks_shots`), so the camera would rise through the training range's ceiling. Supplying `CameraCollision` means new game code | Per-object collision layers in scene data (for example `blocks: ["camera", "shots"]`) that `BoxProbe` reads, so scenes say what stops a camera. Done: scene version 7 `blocks`, and `BoxProbe::camera_blockers` keeps the objects that block `camera` |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs (porting item 7) | Groundsector hides the soldier when walls pull the shoulder camera inside its head (`ShoulderCamera::inside_body`). The rig scores `inside_metres` but neither hides the subject nor reports the distance | Done: `shoulder` rigs take `hide_subject_metres`; closer than that, the camera sees only the scene layer, and `CameraPose::inside_subject` and the `camera.inside_subject` state report it |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs, round 3 (porting item 7) | First person looks from the posed body's eye (`training_view.rs` `display_aim`), which blends from near the head at ready to the weapon frame's eye on the sight line when aimed (`src/training/infantry/body.rs:56-62`, `hold.rs:210`), so iron sights and red dots sit at the screen centre (test `the_aimed_eye_looks_down_the_sight_line`). Eye kinds are only the subject eye, a joint plus a fixed offset, or a mount, and none follows the sight | Done: the `subject_point` eye kind reads a named point the game supplies each frame in `CameraSubject::points` (for example `eye`), with a `when_missing` fallback; shoulder rigs pivot on an eye point too (camera profile version 4). The aim port (item 12) later supplies the sight point from the engine |
| 2026-12-05 | Switching Groundsector's camera to camera-profile rigs, round 3 (porting item 7) | Capture orbits centre on body points (`infantry_view.rs:84-105`): feet and hands as midpoints of two joints, and the held weapon's grip, which is not a joint. The lane baseline's `lane-orbit-pose` targets `hands`. The orbit `eye` centre takes one joint, rig centres are fixed in data, and shot `rig_orbit` carries only yaw, pitch and distance, not the per-shot `height` or `focus` offset | Done: the `midpoint` eye kind centres between two to eight joints, a grip is a `subject_point` the subject supplies until held items attach at runtime, and orbit requests and shot `rig_orbit` take `center_offset` in the facing frame (camera profile version 4) |
| 2026-12-05 | Keeping Groundsector building against Steelgum dev | Steelgum dev 8b76b25 added `uvs`, `tangents` and `material` to `MeshPart`, so Groundsector's one `MeshPart` literal (`src/training_view/body_previews.rs:318`) no longer compiles against dev, and adding the fields would grow game code past its ledger | A `MeshPart` constructor for untextured vertex-coloured parts (or `Default`), and `verify-game` against Groundsector in every engine landing so API changes never break the paired game |
| 2026-12-05 | Switching Groundsector's movement to the character controller (porting item 8) | Once a `Character` exists, `gather_input` in `runner/character.rs` turns the body with every mouse move while play is live, and `Look` is only `Fixed` or `Free`. Groundsector's hold-to-free-look turns only the head (±1.4 rad yaw, ±0.65 rad pitch), keeps the body facing, and eases the head back at 17 per second (`movement.rs` `look_with_view`, `game.rs:548`) | Done: `look.free_look` (`held` with an action, head yaw and pitch limits and a return rate, profile version 3), `CharacterMotor::head_degrees()` for the body pose and `view_angles()`, body plus head, for the camera and aim, published as `character.view` |
| 2026-12-05 | Switching Groundsector's movement to the character controller (porting item 8) | Groundsector holds the player still during its overview and cover cameras and while the drill knocks them down (`game.rs` `walk` and `player_input` return early). The runner moves the character whenever the cursor is captured; an input context can drop the movement keys but mouse look ignores contexts, and `suspend()` takes the body out of the world | Done: `Character::input_holds` (`InputHolds`, a set of named sources), the `character-hold-input` and `character-release-input` commands and the `character.input-holds` state. Mouse look stays outside input contexts, since it is not an action a context can list; an input hold stops it with the rest |
| 2026-12-05 | Switching Groundsector's movement to the character controller (porting item 8) | The walk cycle needs the movement direction relative to the facing (`movement/gait.rs:95`), but the motor exposes only scalar `speed()` and `heading()` | Done: `CharacterMotor::velocity()`, world `[x, y, z]` per second over the last step, leaving out what a platform carried |
| 2026-12-05 | Running nine builders and two other sessions at once | Each worktree compiled every dependency from scratch, 59 worktrees held about 137 GB of build output, and builds, `verify-game` and renders all started freely, pushing load past 90 on 16 threads with swap in use | A shared build queue for every heavy job (Cargo builds, `verify-game`, renders), on top of the `verify.py` slots, plus a shared `sccache` compile cache configured for every worktree |
| 2026-12-05 | Switching Groundsector's movement to the character controller (porting item 8) | A tier applies whenever its action is held, in any direction. Groundsector sprints only while moving forward (`shift && forward > 0`), so the switch would let the player sprint sideways and backwards at 7.4 m/s | Done: each tier's `directions` is `any` or a `cone` of `max_degrees` from the facing; outside it the body moves at the base tier (character profile version 2) |
| 2026-12-05 | Switching Groundsector's movement to the character controller (porting item 8) | Nothing can lock a tier: aiming must stop sprinting, and holding breath must stop it too (the switch list notes this) | Done: `controls.tier_locks` locks a tier while an action such as `aim` is held, and `Character::tier_locks` (a `TierLocks` set of tier and source) or the `character-lock-tier` and `character-unlock-tier` commands lock it from other sources. Still needed: item 12's aim state locking it when ADS is a toggle rather than a held action |
| 2026-12-05 | Keeping Groundsector's hold-breath stamina cost after the character switch (porting item 8, later item 12) | `Stamina::spend` is private to the motor, so a held breath (4 units a tick and a 3 s limit while aiming) can no longer drain the engine's stamina | Done: the profile's `drains`, such as `{"id": "breath", "actions": ["aim", "sprint"], "stamina_per_second": 13.333, "max_seconds": 3}`, run while their actions are held, or while `Character::held_drains` or the `character-start-drain` command holds them; `character.draining` publishes the running ones |
| 2026-12-05 | Boarding and leaving Groundsector's rover after the character switch (porting item 8, until item 13) | The switch list removes `Character` while seated and adds it back on exit, which resets the motor: stamina refills and the look resets, and the game writes the remove and add glue | Done: `CharacterMotion::suspend` and `resume(feet)`, also the `character-suspend` and `character-resume` commands, keep the stance, look and stamina (which recovers as at rest) and leave the entity's `Transform` to the game while seated |
| 2026-12-05 | Matching Groundsector's body to the floor after the character switch (porting item 8) | The motor rests the capsule about 1.4 cm above the floor (Rapier's contact offset), so a body posed from `feet()` floats 1.4 cm above the ground in captures | Done: `CharacterMotor::ground_point()` and `CharacterMotion::ground_point()` lower the feet by the gap the solver keeps, measured by `move_body` as `GroundContact::gap` |
| 2026-12-05 | Wiring the character controller's eye height into the camera rig | The rig takes its look from the subject `Transform`, which the character runner turns by yaw only, so a character's pitch and a game's head look never reach a first-person view | Done: `CameraSubject` `look` (`SubjectLook::Degrees`), which the character runner fills from the motor's yaw and pitch each tick while the character is not suspended. A game's head look on top of it is still open |
| 2026-12-05 | Scene version 7 (step F1): references inside scenes store UUIDs | Agents would have to copy UUIDs into `steelgum_edit_scene` behaviors, and could not create a door and its trigger in one batch | Done: `BehaviorInput` takes a label or UUID for a target, exit scene and arrival, and `material` a label or UUID (F1). Step F5: `steelgum_edit_document` mints new records' UUIDs and resolves labels in reference fields, `steelgum_find_references` and `steelgum_rename_id` take a UUID, and the scene, batch, material and reference tools report `uuid` beside `id`. Still missing (step T1): `uuid` beside the selection and capture object IDs of the window tools |
| 2026-12-05 | Moving Groundsector's toggle aim onto engine input | A player could only hold an action; the game latched aim itself | Done: a required `mode` (`hold` or `toggle`) on each input action in `steelgum.json`, the game's default, which agents set with `steelgum_edit_document` on `/input/actions/N/mode`; the same `mode` on each `steelgum.player-bindings` entry, which overrides it in `InputMap::apply_player_bindings`; `ActionState` latching a toggled action until the next press, context loss, focus loss or `end_toggles`; and the runner's `input-set-mode` command for routes and `steelgum_run_command` |
| 2026-12-05 | Choosing hold or toggle for an input action without an agent | No editor command or CLI edits an input action; only `steelgum_edit_document` reaches the manifest's input (`input.edit`) | An editor input page over the manifest's actions, and the engine rebind screen (porting item 6) for players |
| 2026-12-05 | Trial `steelgum --upgrade-project` on Groundsector: its body preview export | Groundsector's `src/training_view/body_previews.rs` writes preview model files itself with serde. That no longer builds, since `StaticModel` has no `Serialize`, and the files would lack the version 2 header and their own `uuid`. `steelgum_edit_document` cannot create one either: it resolves only fixed paths, data documents and playtests, so `assets/**/*.preview.json` and `**/previews/*.json` are unknown names; it mints UUIDs only for records with an `id`, not a file's top-level `uuid`; and a patch is no way to send skinned geometry. `PreviewModel::new` mints the header and UUID, but only Rust code can call it | One engine operation that writes a preview model file from mesh parts: it writes the `steelgum.preview-model` header, mints the file `uuid` for a new file and keeps an existing file's `uuid` when it rewrites one, validates the parts and writes through `file_edit`. It is reachable from an MCP tool, an editor command and a CLI command. The posed source (a rig GLB, a pose and attachments, skinned on the CPU) belongs with the engine's animation and attachments, so the game's export and `tools/bake_body_previews.py` can be deleted |

## Editor work for agents

- The editor command registry gives each editor action a stable ID, a title,
  an enabled check and one run function. Toolbar buttons, keyboard shortcuts,
  the command palette (**Ctrl+Shift+P**) and `steelgum_run_command` all run
  commands through it. A new editor action that a person can trigger gets a
  registry entry, so an agent reaches it the same way.
- Each command's enabled check returns the reason it is disabled, such as
  "No project is open". `steelgum_list_commands` reports it as
  `disabled_reason`, and a refused `steelgum_run_command` names it.
- `project.open {path}` opens an absolute project folder,
  `project.open_recent {index}` opens an entry of the window state's
  `recent_projects` and `project.open_example` opens the bundled Door Game
  example. They let an agent recover a window with no project. The
  project loads in the background, so the state reports `busy` until it
  finishes. Agents may run them only when **Settings → Agent Access → Agents
  may open and switch projects** is on, which it is not by default. None
  runs while the window has unsaved project edits. The project menu and the
  command palette are never gated.
- At startup the editor drops recent projects whose folder is gone. If the
  last project fails to reopen, it opens the next recent project that loads
  and shows a notice naming the failed path. The window state reports the
  failure as `last_project_error` with `path` and `message`.
- `object.select` and `viewport.focus_object` take an object or a group ID.
  Focus on a group shows every object in it and frames the group's bounds.
  Focus fits the bounds to the view with a small margin, so a small object
  fills most of the frame. It frames and centres within the part of the
  viewport the floating Properties pane leaves visible. The window state
  reports `selected_kind`.
- Opening another panel keeps the selection, focus and camera.
- The drawn viewport lags a command by a frame or more. The window state
  reports `viewport.camera_moving` until the drawn frame shows the current
  camera, and viewport and window captures wait for it.
- The viewport renders on demand, so its FPS readout counts frames drawn in
  the last half second, not the window's frame rate. A still scene during a
  capture reads a few FPS without any stall.
- The Agents panel names a session by its agent labels, or else by the
  folder the client works in, with the client and PID on a second line.
- The Asset Studio is command first. `panel.asset_studio` opens it and
  lists the project's models; `studio.filter {kind}` (`all`, `skinned`,
  `rigid`) and `studio.search {text}` narrow the list;
  `studio.select_asset {asset}` shows a model, playing the first clip on
  its skeleton or else standing in its rest pose. Chosen while the
  studio is still listing the models, it is shown once the list is
  ready, and the state reports it as `show_when_listed`. Dressing:
  `studio.toggle_layer {asset}`, `studio.hide_joints {asset, joints}`,
  `studio.attach {id, asset, joint, translation?, rotation_degrees?,
  scale?}` and `studio.detach {id}`. Clips: `studio.select_clip {clip}`
  (`PATH.clip.json` or `MODEL.glb#NAME`), `studio.clear_clip`,
  `studio.toggle_play`, `studio.play`, `studio.pause`,
  `studio.seek {time}`, `studio.step_forward`, `studio.step_back`,
  `studio.set_speed {speed}`, `studio.toggle_loop` and
  `studio.display {mode}` (`turntable`, `treadmill`, `free`). A model's
  clips are its own GLB animations, then those of other models with the
  same joint names, then clip files whose skeleton has them. Play, the
  frame steps and seeking stay disabled until a clip is chosen; their
  buttons look disabled and give the reason as a tooltip. View:
  `studio.toggle_overlay {overlay}` (`ground`, `skeleton`, `trails`,
  `contacts`), `studio.set_joints {contacts?, trails?}`,
  `studio.orbit {yaw_degrees, pitch_degrees?, distance?}`, `studio.frame`
  (**F**), `studio.select_joint {joint?}` and
  `studio.toggle_clearance {gap?}`. Looks: `studio.save_look {name}` and
  `studio.open_look {path}`. `studio.refresh` lists the models again and
  `studio.open_agent_entry {seq, image?}` opens an agent's render. The
  window state's `asset_studio` reports the look, clip, playhead, overlays,
  the `clips` a skinned base can play (as `studio.select_clip` takes them),
  the `wearables` it can wear with whether each is worn,
  marked joint, clearance gap, the live camera as a world-space pose,
  `camera_moving` until the drawn frame shows it, and the thumbnail
  counts. Captures wait for the studio view to settle, and `steelgum_capture` target `asset_studio`
  shows it. The old Animation panel and its `animation.*` commands are
  gone.

- **Settings → Agent Access** turns the MCP tools on or off, chooses whether
  agents may open and switch projects, copies the MCP configuration for the
  running executable, and lists the open project's open review flags.
- **Agents** in the sidebar shows each agent session's recent tool calls,
  the objects they touched and the images they rendered. See
  [Agent activity](#agent-activity).
- Editor tests never touch the person's recent projects or settings. In test
  builds `crate::user_dirs` gives each test process a private temporary state
  and configuration folder, and a test fails if other editor code reaches the
  real folders directly.
- Agent edits to a scene the window shows enter its Undo history as "agent
  edit". Edits to other scenes are written directly and recorded in the
  activity log.
- A finer permission choice: read-only, edit data, or build and play.

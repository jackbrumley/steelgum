# Steelgum desktop review experiment

The native Steelgum workspace opens a project, previews its scenes, and
reviews authored changes against Git. Source development and packaged
installs share the workspace. Packaged installs include the Door Game player.

From the Steelgum checkout, enter this directory and run:

```sh
cd apps/steelgum-gpui
cargo run --locked
```

For automatic rebuilds, run this from the Steelgum repository root:

```sh
cargo dev
```

It watches the desktop source and Steelgum core. The previous window
stays open during the build and restarts once the build succeeds. A
compile error leaves the previous window open and shows diagnostics in
the terminal. Scene edits in an open worktree refresh inside the window.
Press **Ctrl+C** to stop the watcher.

The watcher builds with every CPU at normal priority. To leave room for
other apps, cap Cargo's jobs with `CARGO_BUILD_JOBS=4 cargo dev`.
To open a project on launch, pass its worktree to the watcher. An optional
second argument selects a scene. Launching without arguments reopens the
last project.

```sh
cargo dev /path/to/worktree scenes/room.json
```

Both commands use Cargo and the Rust toolchain. The installed Steelgum
application runs directly.

The directory pins Rust 1.99.1. On Debian-based Linux systems, the build uses
`pkg-config`, `libxcb1-dev`, `libfreetype-dev`, `libfontconfig1-dev`,
`libwayland-dev`, `libxkbcommon-dev` and `libxkbcommon-x11-dev`. To open the
window you need a graphical session and a supported GPU adapter. Use the MSVC
Rust target and Windows build tools for the Windows experiment.

To run one playtest route without opening the desktop app, pass the game's
worktree and the route's path inside it. Add `--release` for a release build:

```sh
cargo dev --playtest /path/to/game playtests/route.json
```

It builds the project's Cargo runner, runs the route, prints the result as
JSON and exits with status 1 when the route fails and 2 when it could not
run (see `steelgum::check_exit`). It uses the same operation
as **Build Game → Playtests** and saves the result to that route's
**History**. Press **Ctrl+C** to stop the build or run.

Run `cargo dev --build-only` from the repository root to build and link the
same binary the watcher starts, without opening a window. The full repository
verification runs this command. If the linker reports `-lxkbcommon-x11`
missing on Linux Mint, Ubuntu, or Debian, install the development package:

```sh
sudo apt install libxkbcommon-x11-dev
```

## Open and review a game

- Use the top-left menu button to collapse the tools. **Ctrl+K** opens and
  focuses **Find a tool**. Type part of a tool name and press **Enter** to
  open the first match.
- **Changes** opens the right pane. Select **Pressure plate** and switch
  between **Before** and **After** to see the colour change. **Objects**
  lists the selected revision's objects and shows the selection's dimensions.
  Click a row or viewport object to select it. Use Up, Down, Home, and End in
  the focused list. Press F2 in After, or choose Rename, to edit its display
  name. Enter saves, and Escape cancels. Saves preserve the stable object ID
  and reject changes when the scene on disk differs from the loaded copy.
- Use **Flag for Review** on the selection, add an optional note, then
  choose **Save Flag and Copy**. Agents can read the saved flag with the
  `steelgum_flags` MCP tool. The clipboard text includes the scene
  path, stable object ID, exact Git base for a worktree, and changed object
  properties. Select **Include viewport screenshot** to attach the path to
  a captured PNG. **Assets** browses files under the project asset directory
  and previews PNG and JPEG images.
- In **3D**, left-drag to look from a fixed camera position and
  **Alt + left-drag** to orbit. Hold right-click to zoom into the clicked
  point without moving the camera. Release it to restore the normal view.
  Middle-drag pans in either view. Choose **2D** for a top-down view with
  scroll zoom.
  Scenes with a configured starting view open at that camera in **3D**.
  **Go to Scene Start** returns to it. **Frame Scene** brings the whole
  scene into view.
  **Focus Object** isolates the selected object. Closing either sidebar gives
  the viewport more space.
  Drag the divider beside either
  sidebar to resize it. The properties pane can use most of the window
  when you need room for long text. The FPS readout counts newly
  rendered scene frames. It shows **FPS idle** while the viewport is still.
- Click the viewport and use **WASD** to pan in **2D** or move through the
  scene in **3D**. Hold **Shift** for faster travel. In **3D**, use **Space/Ctrl** to
  rise or descend.
  In **Settings → Viewport**, choose a **Movement Speed** of 12, 18, 24 or 36
  units per second (default 18) and a **Right-click Zoom** of 2×, 4×, 6× or 8×
  (default 2×).
  Look drags turn in proportion to how far the pointer travels across the
  viewport. Middle-dragging pans at the depth of the surface under the
  pointer. Under **Settings → Viewport**, **Look Drag Direction** defaults to
  **Grab Scene** and **Look Sensitivity** defaults to **75%**.
  In projects with a rendering profile, **Preview Settings → Lighting → Game**
  uses the game's authored lighting and scene materials. Turn **Editor
  Overlays** off for a clean view. **Flat** shows unlit materials, and
  **Floor Grid → 10 units** adds a reference at world height zero. The
  finer lines follow the camera, fading into a wider 100-unit grid.
  Inside scenes with an enclosure grid, the authored floor markings show
  through the gap in the editor grid.
- **Build Game** opens the build pane. Choose **Debug** or **Release** and
  click **Build**. The build displays Cargo diagnostics and supports **Cancel
  Build**. **Play** builds the project and starts its game window. The toolbar
  changes to **Stop** while the play session is active. Linux builds share the
  development watcher's CPU budget. The bundled example plays without Cargo.
- **Asset Studio** shows any model on its own, live. The tool menu lists
  every `.glb` and `.gltf` model in the project with a thumbnail, filtered
  by **All**, **Skinned** or **Rigid** and by the menu's search.
  Thumbnails render in the background through `steelgum_render`'s job and
  are cached by the file's SHA-256 under `asset-thumbnails-v3/` in the
  Steelgum state folder, so an unchanged model renders once. Choose a
  model and the centre shows it in a live 3D view: drag to orbit,
  middle-drag or Shift-drag to pan, scroll to zoom and press **F** to
  frame it. A skinned model can wear other skinned models bound to its
  skeleton by joint name (**Wear on this skeleton** lists the ones whose
  joints the base all has), carry rigid models
  on its joints (`studio.attach`, for example a prop on `hand_r` with an
  offset), and play its own GLB animations or any `.clip.json` file:
  **Turntable** (the camera circles it as it plays, on the spot),
  **Treadmill** (on the spot over a ground that scrolls by the root's
  travel) or **Free** (it travels; the camera stays), with **Play**, the
  scrub bar, **◀ Frame** and **Frame ▶**, **Loop** and speeds from 0.1×
  to 2×. **Ground**, **Skeleton**, **Trails** and **Contacts** overlays are
  drawn live; trails and contacts follow the joints resting near the
  ground. The side panel lists the base's joints (click one to mark it in
  the view), bounds, meshes and materials, from the same inspection as
  `steelgum_inspect_asset`. **Clearance** colours layer vertices that pass
  through the base red and those within 5 mm amber. `studio.save_look`
  saves the base, layers and attachments as a `steelgum.asset-look`
  document in the project's folder of looks, declaring `looks/` when there
  is none, and `studio.open_look` opens one. In the Agents panel, **Look
  Around in Asset Studio** opens a render or strip of glTF models at the
  agent's camera. Every control is a `studio.*` editor command
  (`panel.asset_studio` opens the studio), and `steelgum_capture` target
  `asset_studio` captures it. Posing runs on the CPU on the live view's
  render thread, through the same code as `steelgum_render`, so the live
  view draws vertex colours, not glTF textures.
- Press **F6** in the installed workspace to check for updates.

**Project → Open Project…** accepts a Git worktree with a `steelgum.json` manifest.
Legacy Door Game worktrees and worktrees with `scenes/room.json` can also
be opened. You can pass a scene path relative to the worktree:

```sh
cargo run --locked -- /path/to/worktree scenes/level.json
```

An open worktree refreshes after the scene, project manifest, or Git `HEAD` changes. The
viewport keeps its camera and selected object while **Changes** updates.
Invalid project data leaves the last valid project visible with an error. The next valid save clears the error. Use **Project → Reload from Disk** or **Retry** for a fresh read.

## Project manifest

Place `steelgum.json` in the game repository root:

```json
{
  "version": 1,
  "name": "Signal Room",
  "scene": "scenes/control-room.json",
  "assets": "assets",
  "runner": { "manifest": "Cargo.toml", "binary": "signal-room" }
}
```

Scene, asset, and runner paths are relative to the Git worktree. The
worktree needs a Git commit. A new scene absent from that commit opens
with all its objects shown as additions. The runner is optional for review-only
projects. When present, Steelgum builds the selected Cargo binary and
launches it from the worktree with `--scene` and the saved scene path.
Build and Play run the project's code and require a compatible Rust
toolchain. Use them with worktrees you trust. Manifest changes update the
runner and assets in the open project. Reopen the folder to switch to a new
starting scene declared in the manifest.

## Agent commands

The installed `steelgum` executable provides a local JSON interface for
coding agents. These commands open the same comparison used by the
workspace and do not require a graphical session.

```sh
steelgum --agent inspect /path/to/game
steelgum --agent select /path/to/game --object beacon
steelgum --agent review /path/to/game --object beacon --note "Check the beacon visibility"
```

Use `--before` to inspect the Git base or `--scene` to choose another
worktree-relative scene. The response includes a protocol version, Git base,
and selected scene. Agents can make changes in the worktree and see them
appear live in the open workspace.

### References and renames

The same reference search and rename run from a shell and print JSON. They
use the current folder unless you pass `--project`:

```sh
steelgum --find-references door
steelgum --find-references --kind object --scene scenes/ground.json door
steelgum --rename-id --scene scenes/ground.json --dry-run object door front-door
steelgum --rename-id material brick clay
```

`--kind` takes `object`, `material`, `scene`, `asset`, `input_action`,
`input_context`, `screen`, `screen_action`, `hud_value`,
`object_property`, `game_setting`, `gameplay_role` or `data_document`.
In the window, **Find References** in a selected object's or group's
properties lists the same results. [Agent interface](../../docs/agent-interface.md#references-and-safe-renames)
describes what each command searches and when a rename is refused.

## Live editor and MCP

`steelgum --mcp` starts a local stdio MCP server. Its project tools read and
edit the game folder directly, so they work without a Steelgum window. Its
live tools talk to an open Steelgum window.

Turn the tools on under **Settings → Agent Access**. They start off, and
every tool call reports that agent access is off until you turn it on. The
setting applies to running servers at their next call. The coding agent
starts the server as its own process and talks to it over standard input and
output. The server opens no network port. **Copy MCP Configuration** copies
an `.mcp.json` entry for the running executable. [Agent interface](../../docs/agent-interface.md)
explains the design and the planned tools.

The live tools are also available from the command line while a Steelgum
window is open:

```sh
steelgum --live status
steelgum --live list-objects
steelgum --live capture
steelgum --live capture divider after
steelgum --live capture-window properties
steelgum --live list-commands
steelgum --live run object.select '{"object_id": "divider"}'
```

A live call waits on the window's progress, not a fixed time, so a busy or
heavily loaded machine only makes it slower. The window takes each request
on its next poll, a few times a second. A call fails only when the window
leaves the request untaken for 30 seconds, or takes it and gives no answer
for 120 seconds. Either means the window is frozen, and the error names
which step stalled.

Add a local stdio MCP server in your coding agent with command
`/full/path/to/steelgum` and arguments `["--mcp"]`. For a source build, use
the full path to `apps/steelgum-gpui/target/debug/steelgum-gpui`. The project
tools use the folder the agent starts the server in. Pass
`["--mcp", "--project", "/path/to/game"]` to choose another folder. A game
repository can commit a `.mcp.json` like Groundsector's so that Claude Code
offers the server when it opens the folder.

### Fresh tools after a rebuild

`steelgum --mcp` is a small supervisor that the coding agent keeps for the
whole session. It runs the real MCP server as a worker process and passes
messages between the two. It watches the worker's binary. When a rebuild
replaces that file, it waits for the file to settle and for the worker to
finish any call in progress. It then starts a new worker from the new build,
replays the session's `initialize`, and sends the agent
`notifications/tools/list_changed`. Claude Code then reads the new tool list,
so new tools and fixes reach a running session without a restart. Calls sent
during the change wait and go to the new worker. If a worker crashes, the
call it was handling returns a JSON-RPC error that says so, and the
supervisor starts a new worker. A worker that exits before answering
anything is not restarted. Rebuild, or switch builds with `steelgum_server`.

To serve the tools from another Steelgum worktree's build, pass
`--engine-worktree`:

```json
{
  "mcpServers": {
    "steelgum": {
      "command": "/path/to/steelgum/apps/steelgum-gpui/target/debug/steelgum-gpui",
      "args": ["--mcp", "--project", "../groundsector",
               "--engine-worktree", "/path/to/steelgum-materials"]
    }
  }
}
```

The worker then runs that worktree's
`apps/steelgum-gpui/target/debug/steelgum-gpui`, which must already exist.
The supervisor never builds it. Run `cargo dev --build-only` in that
worktree first, and rebuild there to update the tools. This option chooses
the Steelgum engine build. `steelgum_play`'s `worktree` field is separate:
it chooses the game checkout to build and run.

The `steelgum_server` tool reports which build serves the tools: the
worker's binary, its `built_at` time (when the file was linked), its Git
`commit` (HEAD when it was built; uncommitted changes are not recorded), the
MCP protocol version, the live window protocol and the engine worktree. It
also reports the supervisor's own binary and commit. Pass
`{"engine_worktree": "/absolute/path"}` to switch the worker to another
worktree's build in a running session, or `{"engine_worktree": null}` to go
back to the configured binary. The tool list then changes. A worker built
before build reporting shows a `null` commit.

The report also names the session's `project`: its `root`, whether
`steelgum_server` `switched` it, and a `problem` when the folder is not a
valid project. `configured_project` is the `--project` the supervisor
started with.

### Working in a game worktree

Pass `{"project": "/absolute/path/to/groundsector-props"}` to
`steelgum_server` to point every project tool (`steelgum_run_recipe`,
`steelgum_edit_document`, `steelgum_validate` and the rest) at another
project folder, such as a game worktree on a branch. The folder must hold a
`steelgum.json` this build validates; otherwise the call fails, names the
problem and keeps the current project. The switch waits until the worker is
idle, as an engine switch does, and the reply gives the new `project` and
the `previous_project`. It lasts for the session, through restarts after a
rebuild or a crash, and never changes the person's settings.
`{"project": null}` returns to the configured project. Both arguments can
be given in one call.

Agent Access and every per-call check still apply. Every live window
request carries the session's project root (window protocol 4), and the
window checks it in the same step that handles the query. Live window tools
(`steelgum_list_objects`, `steelgum_capture`, `steelgum_run_command`) refuse
while the open window shows another project than the session's, and name
both folders. A window from a build before protocol 4 cannot read these
requests and answers with an invalid request error: restart it on the
current build. `steelgum --live` sends no project, so it works with
whichever project the window shows. `steelgum_status` and `steelgum_list_commands` still answer
and report `session_project` and `project_mismatch`. `steelgum_run_command`
`project.open` with the session's folder still runs, so the agent can open
its project in the window. A person does the same from a shell by passing
`--project PATH` to each command, such as `steelgum --run-recipe`,
`steelgum --find-references` or `steelgum --check-setup`, or by opening the
worktree in the editor.

The supervisor itself is not replaced, so a change to the supervisor needs
a new session. A worker's parent process is the supervisor. The supervisor
gives each worker the coding agent's process ID in
`STEELGUM_MCP_CLIENT_PID`. It also sets `STEELGUM_MCP_WORKER=1`, which makes
`--mcp` serve directly. Supervisor messages go to standard error, which
Claude Code keeps in its MCP log.

On Windows a running executable cannot be replaced. Each worker runs from
a copy in a temporary folder, as `cargo dev` does, so the worker never
blocks a build. The supervisor's own executable stays locked while the
session runs. To rebuild that checkout during a session, start the
supervisor from a copy of `steelgum-gpui.exe` or another checkout, and pass
`--engine-worktree` for the checkout you rebuild.

Project tools, which need no window:

- `steelgum_project` for the parsed `steelgum.json`, the scene files the
  Scenes browser lists, and the routes in `playtests/`.
- `steelgum_scene` for a saved scene's objects, groups, and
  `working_sha256`. It reads the starting scene unless you pass `scene`.
  Pass `id_prefix` to filter objects.
- `steelgum_validate` for a compatibility report of the whole project:
  `steelgum.json`, `materials.json`, every scene, playtest route and
  registered data document. Each error has a `file`, the JSON Pointer
  `field`, a `kind` such as `unknown_field`, `newer_version`, `invalid`,
  `reference` or `schema`, and a `message`. Coplanar faces are warnings.
- `steelgum_verify_game` for the `cargo dev verify-game` sequence: the
  compatibility report, the Steelgum path dependency check, `cargo fmt`,
  Clippy and `cargo test` in the game. Builds can take minutes.
- `steelgum_edit_object` for changing an object's `center`, `size`,
  `color`, `blocks` (its collision layers, such as `["camera"]`), or typed
  `properties` in a saved scene. Properties
  are keyed by the IDs in the manifest's `object_properties`; a value sets
  one and `null` removes it. Pass the scene's
  `working_sha256` as `expected_sha256`. A changed file is rejected. If an
  open window shows that worktree and scene, the edit goes through the window
  and enters its Undo history as an agent edit. Otherwise the file is written
  directly, and an open window on another scene refreshes from disk.
- `steelgum_edit_scene` for a batch of scene operations against one
  `working_sha256`: create, duplicate, change and delete objects (including
  `rotation` and `behavior`), and create, assign, ungroup, delete,
  duplicate, move and rotate groups. The batch is validated as a whole and
  written once, through the window's Undo history when it shows the scene.
  The result lists created, changed and deleted IDs. A delete is refused
  while anything still names the deleted object: a trigger in the scene
  that opens it, or a reference in another document found by the
  `steelgum_find_references` search, which the result lists under
  `dangling`.
- `steelgum_documents` lists the JSON documents tools can edit:
  `steelgum.json`, the routes in `playtests/` and the game's registered
  `data_documents`. Pass `document` to read one with its `sha256`, and
  `pointer` to read one part, such as `/weapons/id=m4a1`.
- `steelgum_edit_document` applies a JSON Patch to a document's `sha256`
  revision, or creates a route or folder document from `initial`. It
  supports RFC 6902 operations plus `upsert` and `merge`. The result must
  pass Steelgum's checks, its registered kind's schema and the game's check
  command before it is written.
- `steelgum_run_playtest` for building the game and running one route from
  `playtests/`. It uses the same build, run and evaluation as **Build Game →
  Playtests**, and saves the result to that route's **History**. Pass
  `release: true` for a release build.
- `steelgum_play` for screenshots of the real game. Pass up to eight
  `shots`, each with a `name`, the player's feet `position` as `[x, z]`,
  and optional `yaw_degrees`, `pitch_degrees`, `aim`, `weapon`, `stance`,
  `orbit` (with a `height`, `focus` point or named `target`), `pose` (a
  motion held at a `phase`, or a `strip` of frames through one cycle),
  `wait_frames` and `input`, a script of input actions to play with a
  screenshot per step, plus any fields the game declares, such as `view`.
  `describe: true` returns the game's capture interface instead, and
  `worktree` builds another Git worktree of the project. Each screenshot is
  returned inline. A runner with capture interface version 2 renders
  offscreen with no window; an older runner shows a small window briefly.
  See [Agent interface](../../docs/agent-interface.md).
- `steelgum_render` for still images of one thing in isolation, on a
  plain background with studio lighting. Pass a project-relative `asset`
  (`.glb`, `.gltf` or a preview model `.json`), or scene `objects` and
  `groups` by ID with an optional `scene`. Each of up to eight `views` has a
  `name` and either an `orbit` (`yaw_degrees`, optional `pitch_degrees` and
  `distance`) or an `ortho` side (`front`, `back`, `left`, `right`, `top`,
  `below`) with an optional `frame` height in metres. Optional `focus`,
  `size`, `background` and `show_bounds` adjust the shot. It renders
  offscreen without a window and returns the images inline with the
  subject's bounds. To pose skinned assets on one skeleton, pass `assets`
  (each a `path` with optional `hide_joints`) and a `pose`: a `clip` (a
  `.clip.json` `file`, or an `animation` name in a GLB) with a `time` and
  optional `in_place`, or a `fit_preview`, plus optional local `joints`
  overrides. A view's `focus_joint` frames one joint, and `clearance`
  measures each asset against those listed before it. See
  [Agent interface](../../docs/agent-interface.md#skinned-assets-and-poses).
- `steelgum_inspect_asset` for what a `.glb` or `.gltf` `asset` contains:
  meshes, materials, bounds, the skeleton with every joint's parent, rest
  transform and length, skins, animation clips and morph targets. Pass
  `joints_only` or `joint` (one joint and those below it) to shorten the
  report. `steelgum --inspect-asset MODEL.glb [--joints-only] [--joint NAME]`
  prints the same report.
- `steelgum_import_asset` for copying a `file` (a `.glb` or `.gltf` model
  with the buffers and images it names, a `.png` texture or a `.wav`
  sound) or a `texture_set` (`base_color`, `normal` and `orm` PNG maps)
  into the assets folder, optionally below `folder`. It refuses broken
  input, checks the copy loads and reports bounds, joints, materials with
  their texture maps, UV sets, texture sizes or the sound's format. The
  required `source`, `author` and SPDX `licence`, an optional `purchase`
  note and today's date become each file's provenance. `asset`, a file
  already in the assets folder, records or corrects its provenance
  instead. The same runs from a shell, and from **Assets → Import Asset**
  in the window:

  ```sh
  steelgum --import-asset --source https://ambientcg.com/view?id=Rock030 \
    --author ambientCG --licence CC0-1.0 --folder textures/rock \
    --map base_color=Rock030_Color.png --map normal=Rock030_NormalGL.png
  steelgum --import-asset --source https://www.fab.com/listings/1234 --author "Example Studio" \
    --licence LicenseRef-Fab-Standard --purchase "Fab, order 1234" crate.glb
  ```
- `steelgum_list_capabilities` for what Steelgum can do: each operation
  with the MCP tools, editor commands and command lines that run it, what
  it does and the document kinds and asset types it handles. Filter with
  `kind`, `asset_type` and `text`.
  `steelgum --list-capabilities [--kind KIND_ID] [--asset-type TYPE] [--text WORDS]`
  prints the same index.
- `steelgum_animation_strip` for viewing a clip on skinned `assets` at
  several `times` and from several `views`, with `travel` `root_motion`,
  `in_place` or `treadmill`. `mode` `strip` returns one labelled PNG grid,
  a row per view and a column per time; `frames` writes one PNG per view
  and time. Overlays draw the `ground`, the `skeleton`, joint `trails` and
  ground `contacts`. The result lists per frame the time, root position and
  contact states, and per contact joint its slide in metres while on the
  ground and its contact intervals. `steelgum --animation-strip [--project
  PATH] REQUEST.json OUT_DIR` runs the same operation. See
  [Agent interface](../../docs/agent-interface.md#animation-strips).
- `steelgum_materials` for the surface materials in `materials.json`,
  its `working_sha256`, and which objects in a scene use each one.
- `steelgum_edit_material` for adding a material or replacing one with the
  same `id`. Pass the library's `working_sha256` as `expected_sha256`, or
  `null` when the project has no `materials.json` yet. Every texture file is
  checked before writing.
- `steelgum_assign_material` for setting the `material` of listed `objects`
  and every object in listed `groups` in one edit, or clearing it with
  `null`. Pass the scene's `working_sha256`.
- `steelgum_find_references` for every definition of and reference to an
  `id` or project file path, each with its file, JSON Pointer and kind,
  across scenes, `steelgum.json`, `materials.json`, playtest routes and
  registered data documents. Pass `kind` (such as `object`, `material` or
  `input_action`) and `scene` to narrow it. Exact matches in game data are
  listed as `untyped`, and files that fail to load as `problems`.
  `searched.code` counts the code files searched and lists those that
  matched; `verbose: true` lists every one.
- `steelgum_rename_id` for renaming an object or group (`kind: "object"`
  with its `scenes`, a list or `"all"`) or a material (`kind: "material"`)
  and every typed reference to it in one validated edit, across every scene
  given. Run it with `dry_run: true` first and pass the planned files'
  `sha256_before` values back as `expected`.
- `steelgum_flags` for the objects people flagged with **Flag for Review →
  Save Flag and Copy**, with their note, scene, object ID and the copied
  request. Pass `include_resolved: true` to include handled flags.
- `steelgum_resolve_flag` for marking a flag as handled, with a short note
  about what changed.
- `steelgum_server` for the build that serves the tools, or to switch it
  to another Steelgum worktree's build with `engine_worktree`. See
  [Fresh tools after a rebuild](#fresh-tools-after-a-rebuild).

Every tool accepts an optional `agent` argument, a short name such as
`groundsector-1a/roof-check`. Subagents share their parent's MCP server, so
each should pass its own name to appear on its own row in the Agents panel.
The argument does not change what a tool does. `steelgum_server` accepts
it too, but the supervisor answers that call itself and does not log it.

Flags and the agent activity log are stored per worktree in the Steelgum
state directory, outside the project, so they never enter Git.
**Settings → Agent Access** shows the open project's open flags.

### Agents panel

**Agents** in the workspace sidebar shows what agents are doing in the open
project through the MCP tools. It watches the activity log and refreshes
within a second of each call. Each row is one agent session, named by the
client and the agent's process ID, with a colour that stays the same for
that session, its latest tool call, a summary and the time. A session keeps
its row when the MCP supervisor restarts its worker after a rebuild. Calls that pass an
`agent` name group on their own rows under their session.

Expand a row to see its recent calls. A call lists the objects it changed,
framed or read by ID, and thumbnails of the images it rendered or
captured. Click an object ID to select that object, when the open scene has
it. Click a thumbnail or a call to open it in the **Agent Activity** pane,
with the image shown large and its camera pose: eye, target, up and field
of view. The log keeps the latest 500 calls and 64 MB of images per
worktree; older images are removed first. The same panel shows calls a
person makes through the MCP tools, such as with `steelgum --mcp` in a
script.

Live tools, which need an open Steelgum window:

- `steelgum_status` for the open project, loaded runner, selected object,
  and current project, scene, and build status.
- `steelgum_list_objects` for the displayed revision's objects, the
  current per-object changes, and the saved working scene's SHA-256.
- `steelgum_capture` for the current viewport. Pass an optional
  `object_id` to frame that object, and `revision` to choose `before` or
  `after` for the framed capture. Pass `target: "window"` to capture the
  whole editor window as drawn, panels and viewport together, or a panel
  name (`toolbar`, `navigation`, `scene` or `properties`) for that part.
  Window capture reads the window from X11, so it needs Linux on X11 and a
  window that is not minimised.
- `steelgum_list_commands` for the editor command registry: each
  command's stable `id`, title, shortcut, arguments and whether it is
  enabled now, plus the window state.
- `steelgum_run_command` for running one command by `id`, with optional
  `arguments`, exactly as its button, shortcut or the command palette
  would. It returns the window state afterwards: the tool menu section and
  Properties pane that are open, the selection, the viewport revision and
  projection, whether a draft is unsaved, the job phase and any notice or
  error the window shows. A disabled command returns an error instead of
  running.

Command IDs are grouped by area: `panel.*` opens a tool menu section,
`settings.*` opens a Settings page, `history.*` is Undo and Redo,
`object.*` and `viewport.*` change the selection and view, `scene.open`
shows another scene, `asset.preview` shows an asset from the Assets list, `revision.*` shows the Git base or the working tree, `game.*` plays, stops and builds,
`playtest.run` runs a route, and `review.save_flag` presses **Save Flag
and Copy**. **Ctrl+Shift+P** opens the same list as a command palette.

Captures return a local PNG path, the scene revision, and a hash of the
captured scene model. MCP responses also include an inline preview when the
PNG is small enough. Framing a capture preserves the visible camera and
selection. The stdio server finds the running workspace through the
per-user state directory and exchanges messages in a private temporary
directory. If you set `STEELGUM_STATE_DIR`, use the same value for both
processes. The newest Steelgum window receives
new live requests.

Steelgum owns the comparison and stable authored IDs. GPUI controls the
window and passes camera input to the viewport. Bevy draws offscreen on
GPUI's wgpu device, and GPUI samples the resulting GPU texture. Linux uses
GPUI's normal wgpu renderer. The Windows experiment requests a wgpu renderer
for its Win32 window and that integration needs a native runtime check.

### Play and scene export

**Play** and **Play Scene** use the renderer provided by the project's
declared game runner.

**Settings → Debug → Export scene as GLB…** saves the displayed geometry and
materials with the camera and lighting metadata. Open it through an O3DE
project's asset import workflow to evaluate the geometry in Atom. O3DE's
importer determines which camera and lighting fields it can use. See
[O3DE scene format support](https://docs.o3de.org/docs/user-guide/assets/scene-settings/scene-format-support/).

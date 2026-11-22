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

| Tool | Needs a window | Purpose |
|---|---|---|
| `steelgum_project` | No | Manifest, scene files and playtest routes |
| `steelgum_scene` | No | A saved scene's objects, groups and fingerprint |
| `steelgum_validate` | No | Scene, link and binding errors; coplanar warnings |
| `steelgum_edit_object` | No | Change an object's center, size, color, solid flag or typed properties; through the open window's Undo history when it shows the scene |
| `steelgum_run_playtest` | No | Build the game and run one route, saved to the editor's playtest history. `cargo dev --playtest` runs the same operation from a shell |
| `steelgum_play` | No | Build the game and screenshot listed views in a real game window, returned inline |
| `steelgum_render` | No | Still PNGs of one model asset or a few scene objects in isolation, rendered offscreen, returned inline |
| `steelgum_flags` | No | Objects the person flagged for review, with notes |
| `steelgum_resolve_flag` | No | Mark a flag handled, with what changed |
| `steelgum_status` | Yes | Open project, selection, build state |
| `steelgum_list_objects` | Yes | Displayed objects and changes against Git |
| `steelgum_capture` | Yes | PNG of the viewport or a framed object |

Review flags replace copying requests through the clipboard. The person flags
an object with a note. The agent lists open flags, makes the change and
resolves the flag with a short account. Flags live in the Steelgum state
directory per worktree and never enter Git.

## Planned tools

These are plans, in rough order. Each one follows the principles above.

| Tool | Purpose | Depends on |
|---|---|---|
| `apply_edits` | A batch of scene and manifest edits, applied all-or-nothing against a base revision, returning the diff and validation errors | Generalising the editor's edit commands |
| `describe` | Schemas for scenes, the manifest and game-registered object properties | Typed object properties |
| `capture` (headless) | A whole scene or a game camera preset, rendered offscreen with the scene's own lighting | `steelgum_render`'s offscreen renderer, extended to scene lighting |
| `inspect_asset` | Model bounds, bones, materials, animation clips and a thumbnail | glTF loading in Steelgum |
| `build` | Cargo build with diagnostics | Exposing `steelgum::job::CargoBuild`, which the editor and playtests already share |
| Playtest comparison | Compare a run with the previous one for the same route | None. `steelgum::playtest::history` already reads the saved runs |
| Scripted `play` telemetry | Return game state and telemetry alongside the frames of a scripted `steelgum_play` shot | A game state report in the runner interface |
| `changes` | Git status and diffs grouped like the Changes panel | Moving the grouping into the command layer |
| `logs` | Build, game and update logs | None |
| `edit_input` | Change an input action's default bindings, rejecting conflicts | Exposing `save_input_bindings`; see [Input actions](input-actions.md) |

The playtest job lives in the `steelgum` crate (`steelgum::playtest`, with
the shared build and process handling in `steelgum::job`). **Build Game →
Playtests**, `steelgum_run_playtest` and `cargo dev --playtest` all call it,
so a route builds, runs and passes the same way from each. The MCP server
itself still ships inside the desktop binary as `steelgum --mcp`.

### Isolated renders

`steelgum_render` shows one thing with nothing around it: a model asset, or
a few scene objects or groups by stable ID. It draws on a plain background
with a key, fill and rim light that follow the camera, and no scene, HUD or
motion. Scene objects use the preview model `steelgum.json` binds to them,
or their box. Posed bodies work through preview model JSON, such as
Groundsector's `groundsector --export-body-previews DIR` output.

```json
{"asset": "assets/base-body/previews/male-aim-m4a1.json",
 "views": [
   {"name": "whole", "ortho": "left"},
   {"name": "hands", "orbit": {"yaw_degrees": 110, "pitch_degrees": 10, "distance": 0.7},
    "focus": [-0.1, 1.48, 0.4]}
 ]}
```

Views use world axes, as in `steelgum_play`: orbit yaw 0 and `front` look
from −Z toward +Z, which shows the front of a subject facing −Z, and yaw 90
and `left` look from −X. Positive pitch looks down. Check which way an asset
faces in a fitted view first: Groundsector's body previews face +Z, so their
front is at yaw 180. An orbit without `distance`, or an ortho view without `frame`,
fits the subject. `focus` defaults to the centre of the subject's bounds,
which the result returns, so a fitted view can aim the close-ups that follow.
`size` defaults to 768 × 768 pixels, and `show_bounds` draws the bounding
box and world axes. Images over 1 MiB are returned by path only.

The MCP server checks the request and resolves the subject, then runs
`steelgum --render-job JOB.json`. That short-lived process renders with
Bevy into an offscreen image, without a window, and saves one PNG per view
beside the job in the state directory's capture runs. Keeping it in its own
process keeps GPU state and renderer failures out of the MCP server.

### Runner capture interface, version 1

`steelgum_play` runs the project's Cargo runner as
`RUNNER [--scene PATH] --capture SHOTS.json --capture-dir DIR` from the
project root. The runner shows each shot in its normal window, saves
`DIR/<name>.png`, prints each saved path on stdout and exits with success
once every file exists. The shot list is:

```json
{"version": 1, "shots": [
  {"name": "range", "position": [0, 5.5], "yaw_degrees": 0, "pitch_degrees": -2,
   "aim": true, "weapon": "m4a1", "wait_frames": 45}
]}
```

`position` is the player's feet as world X and Z. Yaw 0 faces −Z and 90
faces −X. Pitch is within ±88°. `aim` raises the weapon to the sights, and
the optional `weapon` names a game catalogue weapon to equip first. The
optional `orbit` (`{"yaw_degrees": 90, "pitch_degrees": 5, "distance": 2}`)
shows the player's body from a camera circling them: yaw 0 looks at their
front and 90 at their left side, pitch within ±80° and distance 0.5–20 m.
Its optional `height` (0–3 m above the player's feet) sets the point the
camera circles, for framing hands or feet up close.
With `aim`, the body shoulders the weapon, for checking poses and holds.
The optional `stance` is `stand` (the default), `crouch` or `prone`. The
first shot waits at least 240 frames while assets load.

The optional `input` plays a script once the player is placed. Each step
holds input actions from the project's `input` section for `frames` frames
by pressing each action's first binding without modifiers, so the game reads
them like a player's keys. `turn_degrees` turns the view over the step as
`[yaw, pitch]`, left and up positive, and `shot` saves a screenshot when the
step ends. The shot's own screenshot follows the script and `wait_frames`:

```json
{"name": "walk-and-fire", "position": [0, 5.5], "weapon": "m4a1", "input": [
  {"actions": ["move-forward"], "frames": 90, "shot": "walked"},
  {"frames": 30, "turn_degrees": [-20, 0]},
  {"actions": ["aim", "fire"], "frames": 20}
]}
``` Groundsector
implements this in `src/capture.rs`. Steelgum keeps the ten latest capture
runs per worktree in its state directory.

The runner interface is the command line the editor uses to launch a game
(`--scene PATH --playtest PATH` today). It needs a written, versioned
contract and a shared parser so every game supports capture and scripted
input the same way.

## Tool requests

Agents add an entry here when a missing tool slowed down or blocked a task.
Name the task, what was missing, and the tool that would have helped. Move an
entry into **Planned tools** once it is scheduled.

| Date | Task | Missing | Tool that would help |
|---|---|---|---|
| 2026-11-22 | Reviewing Groundsector's engine gaps | No way to see the game's own view through MCP | Done: `steelgum_play` |
| 2026-11-22 | Reviewing Groundsector's training lane | Gameplay meaning lives in object ID prefixes, which tools cannot validate | Typed object properties with `describe` and `apply_edits` |
| 2026-11-22 | Building Groundsector's in-game controls screen | Capture shots cannot open a menu or screen, so the new screen could only be checked by a simulated-input test | Capture shots that name a menu screen or game overlay to show |
| 2026-11-22 | Adding typed property fields to the Properties form | `steelgum_capture` grabs only the 3D viewport, so an agent cannot see the editor's panels to check a UI change | A live capture of the whole editor window, or of one named panel |
| 2026-11-22 | Generating Groundsector's base bodies | No way to view a GLB or check its skeleton through Steelgum, so previews were rendered with a Blender script | Views and bounds done: `steelgum_render`. Still needed: `inspect_asset` with a bone list |
| 2026-11-22 | Groundsector armory playtest feedback | Each interactable (armory, kit stations, benches, rover) draws its own prompt in game code | Authored interaction prompts: a HUD prompt bound to an object and an input action, previewed in the editor |
| 2026-11-22 | Testing **Save Flag and Copy** and the Agent Access page | No way for an agent to press an editor button and read the result | A live tool that runs an editor command by ID and returns the window state |
| 2026-11-22 | Retiring the software and LibGodot viewports | Another agent's unfinished edits broke the shared checkout's build, so verifying only this change needed a hand-made worktree with linked target folders | A `cargo dev` command that verifies only selected changes in a temporary worktree and reuses the build cache |
| 2026-11-22 | Adding Groundsector CI against Steelgum `dev` | No single command checks a game project against the current engine, so the workflow repeats fmt, Clippy and test steps and their `--locked` handling | A `cargo dev verify-game <path>` command that runs fmt, Clippy, tests and scene validation for a game, for local use and game CI |
| 2026-11-22 | Designing input actions for Groundsector | Finding every key the game reads meant grepping `KeyCode` and `MouseButton` across its source | A runner report, through MCP, of the inputs a running game reads that are not authored actions |
| 2026-11-22 | Building Groundsector's breakable training shack | MCP can edit an existing object but cannot add objects or groups, so 63 pieces and the `shack` group went in through a generated JSON edit | `steelgum_add_objects` and `steelgum_edit_group` that validate the whole edit and write it with the stale-revision check |
| 2026-11-22 | Building Groundsector's breakable training shack | Scene objects are axis-aligned boxes with no rotation, so the pitched roof had to be stepped and the door could only stand fully open | An optional object rotation (yaw, or a full quaternion) in the scene format, honoured by rendering, collision, shots and coplanar checks |
| 2026-11-22 | Building Groundsector's breakable training shack | The attached MCP server was an older build: it lacked `steelgum_render` and refused Groundsector's `steelgum.json`, so a fresh server had to be started by hand against a worktree | An MCP server that notices a rebuilt binary and restarts, or reports its build and the tools it is missing |
| 2026-11-22 | Building Groundsector's breakable training shack | Checking that the player fits through the doorway meant working out the collision half-width by hand | A clearance query: can the player's stance pass between two points, and which object blocks it |
| 2026-11-22 | Moving the playtest job into the `steelgum` crate | Checking that callers and Groundsector still build meant a full Cargo build of each, and nothing listed which public `steelgum` items a game uses | A command that reports which `steelgum` APIs dependent games and apps call, so an agent can check a crate change without building them |
| 2026-11-22 | Reviewing Groundsector's skeleton for weapon handling | No way to see the soldier's body from outside in a given pose and weapon, so hand, shoulder and head placement can only be judged from Blender renders or by Jack playing | Orbit and stance done in `steelgum_play`. Still needed: `inspect_asset` listing a GLB's bones |
| 2026-11-22 | Fixing Groundsector's crouch feet | `steelgum_play` builds the shared checkout, so other agents' broken uncommitted work blocked it, and an orbit centred on the body cannot frame the feet or show a walk mid-step | `steelgum_play` that builds a given worktree or commit, an orbit framing a body part such as the feet, and a shot that holds a move animation at a fixed phase |
| 2026-11-22 | Building Groundsector's third-person view | `steelgum_play` shots show only first person or an orbit, so the game's own third-person camera needed a hand-run `--capture` | Pass a game-defined shot `view`, such as `third_person`, through `steelgum_play` |
| 2026-11-22 | Building `steelgum_render` | The MCP server refused Groundsector because its `steelgum.json` used an input binding newer than the engine checkout, and nothing reports that mismatch up front | A check, through MCP and `cargo dev`, that a game's `steelgum.json` loads with the current engine, naming each unsupported field |
| 2026-11-22 | Showing Groundsector's real body in first person | `steelgum_play` shots pick a catalogue weapon but not its attachments, so a red dot or holographic sight on the real held weapon could only be checked in a unit test, and no shot can show the instant of a shot's muzzle and tracer | A shot `loadout` (or `attachments`) field, and a shot that fires once and screenshots the next frame |
| 2026-11-22 | Building Groundsector's layered clothing | `steelgum_render` shows one model, so dressing a body in several garment GLBs that share its skeleton, and posing them like a game export, needed a Python script (`tools/dress_preview.py`) that fits joint transforms to a posed preview. Checking that garment layers stay apart was a hand-written clearance script. A long-running MCP session also kept its old tool list and then lost its renderer when the binary was rebuilt | `steelgum_render` accepting several skinned assets bound to one skeleton plus a pose (joint transforms, or a game-exported pose), a check that reports where one mesh comes within a given distance of or crosses another, and an MCP server that picks up a rebuilt binary |
| 2026-11-22 | Building destructible structures in `steelgum-physics` | Glue strengths and blast settings could only be tuned by printing joint loads from tests, and nothing shows which bonds a scene infers or which ones a blast breaks | A physics debug view through MCP and in the editor: inferred bonds coloured by load, anchors, supported and loose pieces, and a step-through of a scripted blast with `broken_bonds` per step |

## Editor work for agents

- **Settings → Agent Access** turns the MCP tools on or off, copies the MCP
  configuration for the running executable, and lists the open project's open
  review flags and ten most recent agent changes.
- Agent edits to a scene the window shows enter its Undo history as "agent
  edit". Edits to other scenes are written directly and recorded in the
  activity log.
- A finer permission choice: read-only, edit data, or build and play.

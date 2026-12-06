# Steelgum architecture

Steelgum is a game engine for building large 3D games through AI agents
and authored data, with a human directing and overseeing the work in the
editor. [Vision](vision.md) explains the goal and the reasons for it. An
agent opens a game project, edits its scenes and data through Steelgum's
tools, runs and inspects the game, corrects it and hands back a
reproducible Git diff. Games hold data, assets and a thin plugin, not
gameplay code. Humans use the same project data and commands through the
editor and the CLI. Windows and Linux are both primary targets. Linux Mint
is the maintainer's daily development environment.

## Ownership and dependencies

```text
Game source, scenes, assets and tests
    |
    v
Steelgum project model and commands  <--- future editor and MCP
    |
    |  scene data and gameplay state
    v
Bevy runner  ---------------------------> window and screenshot
```

- `crates/steelgum` owns the versioned scene model and validation. Stable
  authored IDs identify objects across loads, edits and backend instances.
  A project can be loaded and validated in a headless process.
- `examples/door-game` is a separate package that uses Steelgum's public API.
  It owns the pressure plate, door and other game rules. Keep the game in the
  same repository while the API is taking shape. Move or copy it to a sibling
  repo when it is useful to test the external consumer experience.
- `apps/door-game-bevy` is the door game on Steelgum's runner kit: a
  one-line `main` and a `GamePlugin` that maps the scene and game state to
  Bevy. The runner handles the command line, window, capture, playtests and
  telemetry (see [Runner kit and game declaration](#runner-kit-and-game-declaration)).
  Its manifest is separate so headless Cargo operations do not resolve the
  graphics dependency graph. Bevy 0.20.1 is the first integration. Use
  upstream as a dependency.
- `crates/steelgum-update` owns desktop update discovery, logging and handoff
  to the installers. It has no dependency on the game or renderer.
- `crates/steelgum-platform` holds the process foundations every Steelgum
  program needs before it loads any project data: `user_folders` resolves
  the per-user state, configuration and home folders from the platform's
  variables, `log` writes diagnostics, and `error_chain` shows an error with
  each cause once. It depends on nothing else in Steelgum, so the engine,
  the updater, the editor, game runners and the development tools share it
  without the updater or the tools pulling in the engine. The three
  concerns live in one crate, not three, because logging needs the state
  folder and error display, and each is too small to stand alone; each
  module stays the single owner of its concern.
- `crates/steelgum-physics` answers collision queries over authored scenes
  with Rapier, without Bevy. Games ask by world position and get stable
  object IDs back. Every query names the collision layer it asks about
  (see [Collision layers](#collision-layers)). It builds static colliders
  from scene boxes, casts rays,
  moves colliders such as doors at runtime, and moves capsule characters
  with sliding, step climbing, slope limits and ground snapping. Games keep
  speed, gravity, jumping and stance, and ask whether a stance fits before
  standing. Destructible structures share the same collider set: glued
  pieces that break under impulses, blasts and impacts, and fall when
  nothing holds them up. See [Destructible structures](#destructible-structures).
- `crates/steelgum-model` reads glTF models without Bevy for agent tools:
  inspection, skeletons and clips from a GLB's skins and animations, CPU
  skinning, pose fitting and clearance between posed meshes. See
  [Skeletal animation](#skeletal-animation).
- `crates/steelgum/src/dependencies.rs` owns the external tools and
  libraries Steelgum features rely on: Git, the GPU driver, rustup, the
  pinned Rust toolchain, the ALSA development files, Blender and sccache. Its
  registry gives each one's purpose, minimum version and reason, where to
  look (the path in Settings → Setup, then `PATH`, then each installer's
  folders on Linux and Windows), how to read its version, and the install
  commands for each system. It has no Bevy dependency. The front ends only
  start a GPU renderer, because that start-up is the one reliable test of
  a driver, and pass the result in. See [Setup check](#setup-check).
- [Ownership register](ownership.md) names the single owning module of each shared concern.

The persisted scene owns authored data. A play session owns its changing
state. The graphical runner projects that state into Bevy's world. Replacing
the renderer later means implementing the features the game renders through
Steelgum. Replacing an entire simulation runtime would also require matching
gameplay, timing, input and physics behaviour. Keep that decision open while
learning from the first game.

## First milestone

The first example is a room that opens a door when the player steps on a
pressure plate. Its authored file is `scenes/room.json`.
The game runs a fixed 20 ms simulation step. The headless CLI can load an
edited scene, run a scripted playthrough and report its final state as JSON.
The Bevy runner consumes the same scene and game logic, with an interactive
window and a separate offscreen capture mode. Acceptance includes running
the room on graphics-capable Linux and Windows machines, inspecting the PNG
and checking the controls and goal feedback.

The public API only needs concepts the example actually uses. Keep GPUI,
networking, editor tooling, full physics, generated assets and a second
renderer outside this milestone. GPUI can be evaluated when a native editor
needs to embed a viewport. Bevy BRP MCP, Bevy MCP Harness and Godot MCP are
references for existing capability and possible focused reuse. Steelgum owns
the editing contract and project workflow.

## Parallel authoring direction

Start with normal Git worktrees and readable text scenes. Later, give each
agent a known base revision and an isolated preview. Changes should be
validated before commit. Accept independent changes against the same base
where possible and report overlapping changes or broken references explicitly.
Tie each capture or simulation report to the scene revision it used so results
can be reviewed after an edit lands. Design CLI, MCP and editor clients as
thin callers of a shared command path. [Agent interface](agent-interface.md)
records the MCP tools, the rules they follow and the planned tools.

This is a direction for later authoring work. The first milestone focuses on
one game, one backend, and the ability to check the same logic with and without
a window. [Release and updates](release.md) records the desktop distribution
plan.

The GPUI workspace compares authored scene revisions using stable object IDs.
Viewport clicks resolve to authored objects through the renderer adapter.
The review request copies an optional user note, scene path, selected ID,
resolved Git base commit, and per-object property changes to the clipboard.
The workspace watches the open scene file, project manifest, and Git HEAD, coalesces saves,
and replaces the comparison after both revisions validate. Failed reads
leave the last valid comparison in place. Refresh uses the same validation
path. Worktree changes leave build and play under explicit user control. After
the first worktree commit, a new scene file can be opened before it is
committed. The project review marks its objects as additions.

## Project workspace

The `steelgum.json` manifest, the registered kind `steelgum.project`
(version 2), names the starting scene by its UUID, and locates optional assets and a Cargo
binary for the game. It starts with the file header and the project's
`uuid`, which tools mint once and never change. Desktop and agent commands use the
same manifest discovery and Git comparison. The agent JSON interface
inspects projects, resolves selected objects by stable ID, and formats review
requests.

Projects can declare a `pause_menu` in `steelgum.json` with `title`,
`sensitivity_label`, `resume_label`, and whole-number percentage fields
`sensitivity_default`, `sensitivity_min`, `sensitivity_max`, and
`sensitivity_step`. Labels use 1–24 printable ASCII characters for the
game's built-in font. The UI tool previews the settings over the scene and
saves edits to the same manifest that the game loads at startup. The game
owns input, cursor capture, and the player's current sensitivity.

The optional `screens` list adds screens with a stable `id`, a `uuid` and
a `title`. Expand **UI** in the tool sidebar, then select a
screen to open its preview and properties. Choosing another tool
collapses the screen list.
**New Screen** appends a template. Use **Edit** in a custom screen's
properties to change its title and choose **Menu** or **HUD**. A menu can
have up to four buttons. Move buttons up or down to set keyboard focus
order. Each button can use a registered `screen_actions` ID or open
another menu screen. HUD screens layer up to four text labels at viewport
corners. The preview updates while you edit.

Menu definitions save ordered `buttons` objects with stable IDs, UUIDs
and optional `action` or `target_screen` fields. `target_screen` stores
the UUID of the menu screen it opens. A HUD screen declares
`"kind": "hud"` and `hud_labels` with `id`, `uuid`, `text`, and
`anchor`. Version 1 manifests described a single button with a screen's
`button_label` and `action`; the version 2 migration turns it into a
`primary` button.
Game code chooses where to show the authored screens and implements
the registered actions.
**Open Definition** opens the manifest or the current scene file in the
application configured by `VISUAL`, `EDITOR`, or the system's file association.

**Objects → Add Box** appends a unit box near the viewport target in the
working scene and selects it on refresh. It keeps the source formatting
for existing objects and rejects writes against stale scene contents.
In **Objects → Edit Properties**, edit position, size, hex colour, and the
**Blocks** checkboxes, one per collision layer (see
[Collision layers](#collision-layers)), or **Add trigger**. A trigger either
lifts a door (**Open door (lift)**: a target that blocks movement and has no
mover, lifted by a positive distance the
first time the player enters) or activates a mover (**Activate mover on
enter** or **on interact**; see [Scene logic](#scene-logic-triggers-and-movers)).
An enter trigger must not block movement, so adding one, or a scene exit,
clears its **Movement** box. A referenced target must be unlinked
before deletion. The scene model validates links independently of Bevy, and
`steelgum::logic` runs them; games on the runner kit get them without code.
The **Mover** and **Interactable** sections are generated from those types'
JSON Schemas (see [Interactions](#interactions)).

A pass-through object can instead declare
`"behavior": {"kind":"enter_scene","scene":"scenes/switch-room.json","arrival":"player-start"}`.
Use **Edit Properties → Add scene exit** to pick the scene and an arrival
object, and **Open Destination** to inspect the marker. Arrival IDs point
to a named stable object that is pass-through and has no behavior.
Steelgum validates links reachable from the chosen launch scene before
Play. Groundsector checks spawn clearance, snapshots reachable scenes for
the session, and keeps player settings and facing when moving between rooms.
Room-local trigger and door state resets on entry. The connected replay
checks the ordered exit and arrival events and the final goal, and reports
the SHA-256 of each visited scene.
Selecting a trigger outlines its volume and target in amber. The trigger's
Properties can jump to the target. Click a trigger entry in the **Build Game**
session log to select it in the viewport.

Select an object in the working scene, then use **Move** or **Resize** in the
viewport toolbar. In either tool, hover a visible face in 3D or an edge in
2D to reveal an axis arrow. Drag from the surface or the arrow. **Move**
translates the whole shape. **Resize** moves the dragged face and keeps the
opposite face in place. Hold **Shift** during a face drag to scale
proportionally around the opposite face's center. Resize keeps four corner
handles visible in 2D and shows squares at camera-facing corners in 3D.
The visible square takes priority over the face when you grab it. Corner
drags scale proportionally and keep the opposite corner fixed. In 2D,
transforms affect X and Z. **Snap** uses quarter-unit increments along the dragged
axis, or along the longest active axis when dragging a corner. Releasing a
handle saves one undoable edit. The preview stays in place until the saved
scene is ready to display.
Click empty space or close Objects to clear the selection.

**Duplicate** in Objects creates a new stable ID. **Undo** and **Redo**
restore exact snapshots from this editor session and reject stale disk
revisions. Use **Ctrl+Z** to undo and **Ctrl+Shift+Z** or **Ctrl+Y** to redo.
The toolbar tooltip names the next edit. Each scene keeps its own history
as you switch rooms. The toolbar considers edits in the active scene
and in the project manifest. History covers object edits, project settings,
custom screens, and the pause menu. **Restart** reruns Play from saved files. The
**Build Game** session log includes the scene fingerprint at launch and
Groundsector's trigger events.

**Scenes** lists the valid scene JSON files in `scenes/`, marking the
starting scene, which the manifest names by UUID. Opening a scene changes the
viewport. **New Scene** creates a file with a pass-through **Player start**
marker. **Duplicate Current Scene** copies the reviewed objects and keeps
their local IDs. Self-referencing exits in the copy point to the new file.
Steelgum previews the filename in Properties and opens the scene after
saving. To connect rooms, edit an exit object and choose the destination
scene and arrival object.

**Play from Start** uses the starting scene from Project Settings.
**Play Scene** launches the scene open in the editor. **Restart** keeps the
launch choice.

Games can declare role-to-object references in the optional
`gameplay_bindings` manifest array. Each entry names a `scene` by its
UUID, a stable `role` ID unique within that scene, and an `object` by its
UUID; `steelgum_edit_document` accepts a scene path or object label there
and stores the UUID it names.
An optional `requirement` names a [collision layer](#collision-layers) the
object must block, `{"blocks": "movement"}`, or must let through,
`{"passes": "movement"}`. Project Settings
lists the bindings and links to the object inspector. Object Properties lists
the object's roles. Play checks all declared bindings against the saved scene
files and names the scene, role, and object when a reference is invalid.

**Changes** groups Git status by scene, project and UI, assets, and code or
other project files. Groups start expanded and can be folded independently
using their chevrons. Select a tracked file to see its text diff against HEAD.
The diff shows additions in green, removals in red, and line numbers for both
revisions. **Wrap Lines** switches between wrapping and horizontal scrolling.
Select **Review Scene Objects** on another scene's changed file to open that
scene and compare its objects. The manifest links to affected screens. Sidebar
search matches scenes, objects, screens, assets, and changed files.
**Import Asset** copies
a chosen file into the project's assets folder and rejects an existing
filename. The properties footer can delete a selected screen, object, or
asset after confirmation.

**Warnings** lists pairs of boxes in the open scene whose outward faces
share an area on the same plane. These surfaces can flicker as the camera
moves. Flush joins are valid. Select either object in a warning to open its
properties while keeping the list visible. Warnings are advisory and allow
normal saves and play.

The scene browser uses filename stems as scene labels. Object renaming uses
the loaded worktree bytes to detect stale edits and writes a validated scene
atomically. IDs remain the keys referenced by gameplay and Git comparison.
Assets live under a separate project directory and supported formats can
be previewed in the workspace.

The installed workspace launches a sibling player for its bundled example.
Play sessions launch the built binary with the saved scene.

**Build Game → Playtests** discovers JSON routes in the project's `playtests/`
folder when it has a Cargo runner. A route declares the scene path relative to
the project. Door routes can also declare their expected trigger and door IDs.
Routes that omit both IDs describe their checks with structured assertions.
Older routes can use a matching filename in `scenes/`. Steelgum invokes the runner with
`--scene PATH --playtest PATH`. The runner prints one JSON report containing the
scene SHA-256, tick count, goal result, trigger events, and any structured
assertions it supports. Its exit status determines pass or fail. Open the
result's **Inspect** action to switch to the scene and select the relevant
object. Steelgum keeps five completed runs per route and worktree in local
state. Use **History** to view a saved result and **Compare** to choose a
baseline. The viewer shows pass/fail, tick, and assertion changes. Captures
are saved with each result when the scene fingerprint matches. The playtest
job is `steelgum::playtest` in the core crate, so `cargo dev --playtest` and
the `steelgum_run_playtest` MCP tool run and record routes the same way
without a window.

**Play Scene** and **Play from Start** pause the viewport render worker and
open **Play Session** in its place. The panel follows the Cargo build log
and switches to **Events** when the game process starts. **Logs** shows build
output and both runtime output streams. Drag to select text in either tab
and copy it with the usual keyboard shortcut. Selecting text holds the scroll
position. If selected lines roll out of the live buffer, **Resume Live**
returns to the latest output. If the build or launch fails, the log
stays open until **Back to Scene**. When play ends, the viewport resumes with
its camera and selection. **Build Game** keeps the last Play timeline and log
for the open project. Saved playtest results show their own timeline.

Runners can publish tick, scene, label, optional object
ID, optional world position, and an optional scene SHA-256. Selecting a row
opens its scene and highlights its object or position. The viewport omits
historical positions when a supplied fingerprint differs from the current
scene. Playtest reports carry these entries in the optional `scene_events`
array.

The editor sets `STEELGUM_TELEMETRY=1` when launching Play. A runner can
publish single-line JSON records on stderr with the `STEELGUM_TELEMETRY `
prefix; games on the runner kit send their scene events and scalar state
values this way without code of their own. The shared `steelgum::telemetry::Packet` type defines scene events
and named HUD value snapshots. The live timeline keeps the latest 256 events.
HUD keys bind to whole numbers, booleans, or short one-line text. A label uses
its authored sample until a valid value of the same type arrives during Play.
Groundsector publishes room and door events and a `doors-opened` HUD value.

When a run reports transitions through a newly linked room, **Save Observed
Route** creates a sibling JSON route from the original movement and door
expectations and the observed transitions. It checks the original route's
fingerprint and the reported scene links before saving, then lists the copy
under Playtests for another run.

**Project Settings** shows the display name, starting scene, and assets folder.
**Edit** opens those fields in Properties. **Save** applies the manifest changes
and returns to the summary. Drag the inner edge of either sidebar to resize it.
The splitter also accepts the arrow keys, and Steelgum remembers both widths
locally in `layout.json` (the per-user kind `steelgum.editor-layout`).

Expand **Settings** below the project tools for application
preferences. **Preview Settings** in the scene toolbar opens **Viewport**
in the right pane. Choose **Lighting → Flat** to show authored colours
inside enclosed scenes regardless of shadows. **Floor Grid → 10 units**
draws a grid at world height zero, with a stronger line every 100 units.
These options, shadow quality, render scale, and FPS readout visibility
apply across projects and are saved locally in `settings.json`.
To set the opening view and offer **Go to Scene Start**, add `editor_camera_start` to the scene's
entry in `rendering.scenes` in `steelgum.json`. Set `anchor` to a scene
object ID and `offset` to the camera's world-space XYZ offset from its
center. Set `yaw_degrees` to 0 to face negative Z or 90 to face negative X.
Set `pitch_degrees` between −88 and 88, with positive values looking up.
Opening the scene applies this view in 3D. The button returns to the start
using the anchor from the displayed revision.
Click the viewport and hold **WASD** to pan in **2D** or move through the
scene in **3D**. Hold **Shift** to travel faster in either view. In **3D**,
left-drag to look from the current camera position. Use **Alt + left-drag**
to orbit and **Space/Ctrl** to rise or descend. Holding right-click zooms
into the point under the cursor without moving the camera. Releasing it or
switching focus away from the window restores the normal view. Scroll zoom
applies in **2D**.
In **Settings → Viewport**, **Movement Speed** offers 12, 18, 24 or 36 units
per second and defaults to 18. **Right-click Zoom** offers 2×, 4×, 6× or 8×
and defaults to 2×.
Turn **Preview Settings → Camera Collision** on to keep the 3D camera from
passing through visible scene objects while flying, panning, or orbiting.
It defaults to off.
Look drags turn by the fraction of the viewport crossed, scaled by the
camera's field of view. **Grab Scene** is the default drag direction.
**Mouse Look** reverses both axes. **Look Sensitivity** defaults to **75%**.
Keyboard travel moves the camera independently of a look drag.
Middle-drag pans at the grabbed surface's depth. While dragging an object
transform or middle-dragging, keyboard travel and wheel zoom pause.
The viewport renders on a dedicated worker. GPUI draws the latest published
texture on the same GPU while the worker takes the newest waiting view.
Picking uses the camera and revision of the displayed frame. The FPS readout
counts published viewport frames and idles when the scene stays unchanged.
**Updates** shows the installed version and
runs the same manual update check as F6. **Debug** opens the update log.

The live agent interface queries the open workspace through a per-user local
request directory. A stdio MCP adapter exposes the same status, object list,
and capture commands as the live CLI. A viewport capture copies the displayed
texture. An object capture submits a separate framed render to the worker and
leaves the displayed texture in place. The
MCP scene edits check the open worktree, scene path, and working-text
fingerprint, then apply the same validated batch and undo receipt as the
editor.

### Object groups

A group names a set of objects that belong together, such as a target
plate and its stand. Scene version 2 stores groups in an optional
`groups` list before `objects`:

```json
{
  "version": 2,
  "groups": [
    {"id": "range-target-5", "name": "Target 5 m", "members": ["plate-5", "stand-5"]}
  ],
  "objects": [ ... ]
}
```

Group and object IDs share one namespace. A group needs a display name and
at least one member. Members are object or group IDs, so groups can nest:
Groundsector's "Plate targets" group holds one group per plate and stand.
Every object or group belongs to at most one parent group, and no group
contains itself. Members keep their own world positions, so games,
collisions and renderers read objects as before. Version 1 scenes load
unchanged. The first group edit raises a version 1 file to version 2 and
keeps every object's text.

The Objects list shows each top-level group at its first object, folded by
default, with nested groups indented inside it. Click the arrow to fold or
unfold a group. Selecting something inside a group unfolds the groups
around it once. You can then fold any group, including one that holds the
selection, and it stays folded. Its name turns the accent colour to show the
selection is inside. Selecting an item again reveals it. A search unfolds
groups while it matches inside them. **Expand All** and **Collapse All** sit
above the list when the scene has groups. Each scene keeps its fold state
for the session.
Shift+click objects or groups in the list, or objects in the viewport, to
add them to the selection or remove them. Ctrl stays free for the fly
camera. With several items selected, use **Group → Group Selected** or
**Add to**. Grouping items that share a parent keeps the new group in that
parent. With one item selected, use **New Group** or **Add to**, and
**Remove from Group** to take it out of its parent. A group cannot join
itself or a group inside it. Each of these is one undoable edit.

A selected group lists its members and offers **Move Group**, which moves
every object inside it, nested groups included, so the group's bounds
centre lands on the entered position. It also offers **Duplicate Group**,
**Ungroup** and **Rename**. Duplicating a group copies its nested groups
and objects beside it and points door triggers inside the group at the
copied doors. Ungrouping hands the members to the parent group. Duplicating
a grouped object adds the copy to the same group. Deleting the last object
in a group removes the group, and an emptied parent goes with it.

The viewport outlines every selected object and every object inside a
selected group. It does not yet drag a group as one item. Properties open
over the viewport, between the preview bar and the selection bar.
Gameplay bindings still name single objects.
Undo and Redo cover group edits like any other scene edit.

### Typed object properties

Games declare the gameplay properties their objects can carry in an
`object_properties` list in `steelgum.json`. Each entry has a stable `id`, a
`label`, an optional `description`, and a `kind`: `number` with `min`, `max`
and an optional `unit`, `choice` with a list of `choices`, or `flag`.

```json
"object_properties": [
  {"id": "cover", "label": "Cover material", "kind": "choice", "choices": ["screen", "partition", "shield"]},
  {"id": "resistance", "label": "Resistance", "kind": "number", "min": 0.1, "max": 40, "unit": "rating"}
]
```

A scene object carries values in its `properties` map, such as
`"properties": {"cover": "shield", "resistance": 12}`. The values replace
meaning that games previously encoded in object IDs, so the editor, MCP
tools and validation can see and check it. Scenes with properties use scene
version 3. An edit that first adds properties raises an older scene to
version 3 and keeps the rest of its text.

Steelgum checks the declarations when the manifest loads, the scene shape
when a scene loads, and every value against its declaration when an edit
saves and in `steelgum_validate`. Errors name the object, the property and
the allowed values. `steelgum_edit_object` sets a property with a value and
removes it with `null`. **Objects → Edit Properties** lists every declared
property under **Gameplay properties**: a field for numbers (empty leaves it
unset), one option per choice and an On/Off toggle for flags. The selected
object's properties also appear in its read-only summary.

### Scene version 7

A scene file is the registered kind `steelgum.scene`, version 7. It starts
with the header and the scene's own `uuid`:

```json
{"kind": "steelgum.scene", "version": 7, "uuid": "…",
 "groups": [{"id": "entry", "uuid": "…", "name": "Entry", "members": ["<door uuid>", "<plate uuid>"]}],
 "objects": [
   {"id": "door", "uuid": "<door uuid>", "center": [0, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "blocks": ["movement", "bodies", "camera", "projectiles"]},
   {"id": "plate", "uuid": "<plate uuid>", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "blocks": [],
    "behavior": {"kind": "open_door_on_enter", "target": "<door uuid>", "lift": 2}}]}
```

- Every object and group has a renameable label `id` and an immutable
  `uuid`. Tools mint a UUIDv7 for every created or duplicated record.
- Every reference stores the UUID alone: group members, door and
  `activate` targets, structure `densities` keys and `bonds` ends, an
  object's `material`, an interactable's input `action`, and a scene exit's
  `scene` (the destination file's `uuid`) and `arrival` (an object UUID in
  that scene). Playtest routes name their scenes and objects by UUID too.
- The loader refuses any other version with an error naming
  `steelgum --upgrade-project`, and refuses missing, malformed and
  duplicate UUIDs and references to records the scene lacks. An edit that
  changes a record's UUID is refused, undo and redo included.
- Scene edit operations still take labels: `steelgum_edit_scene` accepts a
  label or a UUID for a behavior's target, an exit's scene (a path or UUID)
  and arrival, and a material, and stores the UUID. A batch can create a
  door and the trigger that opens it together.

Versions 2 to 6 added groups, typed properties, rotation with structures
and group properties, materials, then logic, lights and the environment.
`docs/data-formats.md` records their history.

### Collision layers

Every object lists the collision layers it blocks in its required `blocks`
field, from a closed, genre-neutral set:

| Layer | What stops at it |
| --- | --- |
| `movement` | Characters move against it. |
| `bodies` | Simulated bodies, such as loose structure pieces, collide with it. |
| `camera` | Camera probes stop at it. |
| `projectiles` | Fired things and hit rays stop at it. |

```json
{"id": "wall", "blocks": ["movement", "bodies", "camera", "projectiles"], ...}
{"id": "ceiling", "blocks": ["camera", "projectiles"], ...}
{"id": "mannequin", "blocks": ["camera", "projectiles"], ...}
{"id": "plate", "blocks": [], ...}
```

`[]` blocks nothing, as a trigger volume or an arrival marker. A ceiling
that blocks `camera` but not `movement` stops a third-person camera while
the player jumps through it, and a railing that blocks `movement` but not
`bodies` stops the player while debris falls through it. A collider is a
sensor only when it blocks nothing; simulated bodies touch only colliders
that block `bodies`, through the collision groups. A file may list the layers in any order, each
once; Steelgum writes them in the table's order. Version 6's `"solid": true`
became every layer and `"solid": false` became `[]`.

- `steelgum::CollisionLayer` and `CollisionLayers`
  (`steelgum/collision_layers.rs`) own the set and its rules.
- In play, `Logic::blocks(object)` gives the layers an object blocks now:
  its authored `blocks`, or the layers the game set with
  `Logic::set_blocks(id, layers)`, such as a door it opens without a mover.
  A structure piece must keep `movement`.
- `steelgum-physics` builds a collider for every object, keeps its layers
  in the collider, and takes the layer on every query: `cast_ray`,
  `ray_hits`, `ray_hits_with`, `move_character` and `character_fits`.
  `SceneColliders::follow` applies `Logic::changed_blocks`. An object that
  does not block `movement` is a sensor to the simulation, so loose
  structure pieces fall through it.
- A gameplay binding's `requirement` uses the same layers:
  `{"blocks": "movement"}` or `{"passes": "camera"}`.
- Rules that used to ask whether an object was solid now ask whether it
  blocks `movement`: an enter trigger and a scene exit must not, a door
  lift's target and every structure piece must, structures anchor to
  objects that do, and an arrival marker must not.
- Cost, measured by `measure_layer_query_cost` in
  `steelgum-physics/src/layers_cost_tests.rs` (release, on a loaded
  shared machine, so take ±15%): 400 crates on a floor, `cast_ray` about
  0.5 µs before and after the layer filter, and `move_character` about
  6.5 µs both ways. Adding a collider for each of 400 pads that block
  nothing raises `cast_ray` to about 0.7 µs; building all 801 colliders
  takes 0.5 ms. A scene with many objects that block nothing pays for them
  in the broad phase.
- Tools: `steelgum_edit_scene`'s `create_object` (default: every layer)
  and `set_object`, and `steelgum_edit_object`, take `blocks`. The editor's
  Properties form has a checkbox per layer.

### Object rotation and group properties

An object's `rotation` is `[x, y, z]` in degrees, applied as yaw about Y,
then pitch about X, then roll about Z (Bevy's `EulerRot::YXZ`). `size` is
measured along the rotated axes, so a pitched roof panel is one box with
`"rotation": [0, 0, 30]`. Rapier colliders, the Bevy scene mesh, viewport
picking, group bounds and footprints follow the rotation. Rotating a group
about the vertical axis adds to each member's yaw. The coplanar face check
skips rotated boxes, and the viewport outline and resize handles still draw
the unrotated box.

A group can carry typed `properties`, checked against the same
`object_properties` declarations as objects.

### Destructible structures

A group becomes a destructible structure, such as a shack, when it carries a
`structure` block. The editor and the scene batch operations do not author
structures yet, so add the block to the scene file by hand and set
`"version": 4`.

```json
{
  "id": "shack", "name": "Shack", "members": ["post-a", "post-b", "beam"],
  "structure": {
    "density": 600,
    "glue": 20000,
    "densities": {"beam": 800},
    "bonds": [{"between": ["post-a", "floor"], "glue": 50000}]
  }
}
```

Every object in the group, nested groups included, is a piece. `density`
is in kg/m³ and gives each piece its mass from its size. `densities`
overrides it for single pieces. Pieces must block `movement`, and a structure
cannot contain another structure. Pieces must be unrotated, because glue is
found between axis-aligned faces.

Glue comes from the boxes themselves. Pieces whose faces touch, within
5 mm, are glued to each other. A piece that touches an object outside every
structure that blocks `movement`, such as the floor or a rock, is glued to that object as an
anchor. A rotated object is never an anchor. Boxes that meet only along an edge or at a corner are not glued.
`glue` is the force in newtons that breaks a bond. `bonds` sets a different
strength for one touching pair of pieces, or a piece and an anchor.

Steelgum checks the block when the scene loads. Errors name the group and
the problem: a density or glue that is not a positive number, a density for
an object that is not a piece, a bond between objects whose faces do not
touch, a bond listed twice, a pass-through or rotated piece, or a nested structure.
Deleting an object also removes the densities and bond strengths that name
it. Duplicating a structure group copies its densities and the bond strengths
between its own pieces. A move that separates a pair with a set bond
strength is refused until the bond is removed from the file.

`SceneColliders::with_structures(scene)` builds static colliders for every
other object, as `SceneColliders::new(scene)` does, and simulates every
structure's pieces in the same Rapier world, where loose pieces collide with
the objects that block `movement`, so rays and characters see pieces wherever they are.
Games call `step()` once per fixed 1/60 s tick (`STEP_SECONDS`). Queue
pushes with `apply_impulse(id, point, impulse)`, in newton-seconds, or
`blast(Blast { center, impulse, radius })`, which pushes every piece in
range at its nearest point, falling off linearly to the radius. Static
objects absorb pushes. Read back `pieces()` or `piece(id)` for each piece's
centre, rotation, velocity, and whether it is loose or asleep, and
`broken_bonds()` and `released()` for what changed in the last step. A
renderer draws pieces from these poses and keeps no physics state.

A piece that reaches an anchor through intact glue is supported. Supported
pieces are fixed bodies, so standing structures never sag or jitter. A push
on a supported piece loads its glue instead of moving it: the push is
shared evenly between the piece's intact bonds, and a bond carries the
shares from both sides. Spread over one step as a force, a share larger
than the glue breaks the bond, so glue fails first where pushes are
largest. Pieces that lose support become dynamic, take the pushes that
broke them free, and stay glued to each other by joints that break when
their force, or their torque over half the contact width, exceeds the glue.
A falling chunk can break on landing, and a loose piece that strikes a
supported piece loads that piece's glue on the next step. The model ignores
the weight a supported piece carries and the torque of an off-centre push.
Rigid contact makes landing forces brief and large: two 75 kg blocks set
down from 2 cm load their glue to about 12 kN. Set glue well above the
weight a bond carries.

### Batched scene edits

`steelgum::scene_ops` applies a list of operations to one scene revision:
create, duplicate, change and delete objects, and create, assign, ungroup,
delete, duplicate, move and rotate groups. The operations apply in order
to an in-memory copy, so a later operation sees earlier ones. Each
operation checks only what concerns itself: the objects and groups it names
exist, a new ID is valid and free, a group would not hold itself, and its
offsets and names are usable. Such an error names the operation's index.
The scene rules, typed properties, materials, interaction actions, scene
exits and the search for references to deleted objects run once, on the
result, so a batch may pass through an invalid scene on the way: a door can
gain a mover before its trigger becomes `activate`. A problem in the result
names its JSON Pointer. The batch then writes once, and rejects the write if
the file changed since it was read. Unchanged objects keep their exact
text. The open window applies a batch as one undoable edit.

### Data documents

Besides scenes, tools edit four kinds of JSON document: `steelgum.json`,
playtest routes in `playtests/`, documents of a registered kind (see
[Registered document kinds](#registered-document-kinds)), and the data
files the project lists under `data_documents` in `steelgum.json`:

```json
"game": {"id": "groundsector",
         "kinds": [{"id": "groundsector.arsenal-catalogue", "version": 1}]},
"data_documents": [
  {"id": "arsenal", "label": "Arsenal catalogue", "path": "assets/arsenal/catalogue.json",
   "kind": "groundsector.arsenal-catalogue"},
  {"id": "weapon-sounds", "label": "Weapon sounds", "path": "sounds/weapons.json",
   "kind": "steelgum.sound-bank"}
]
```

An entry names one file (`path`) or a folder of `.json` files (`folder`),
and the registered `kind` of its files: an engine kind, or one of the
game's own kinds (see [Game kinds](data-formats.md#game-kinds)). The kind
supplies the schema, migrations and rules. `steelgum::documents::edit` applies a JSON
Patch to the revision the caller read, or creates a new file, then checks
the result before it writes: a registered kind's schema and rules,
`steelgum.json` must load, a route's scene must exist, and its
`expected_trigger` and `expected_door` must exist in a scene the route can
reach (the starting scene, the scenes its `expected_transitions` name, and
every scene their `enter_scene` exits lead to), and the entry's optional
`check` command must succeed on a candidate copy whose path replaces `{file}`. The
command runs from the project folder with the same trust as the project's
Cargo runner. Only the changed values' text changes. The schema checker
supports draft 2020-12's structural and numeric keywords and local `$ref`s;
a schema that uses any other keyword, such as `pattern`, is rejected rather
than partly checked.

`steelgum::documents::plan` and `steelgum::scene_ops::plan_scene_ops` run
every check of an edit and return the result without writing. MCP exposes
them as `dry_run`. Every document receipt lists each written value before
and after, by JSON Pointer.

### Registered document kinds

Decision: every engine system that reads authored data owns one
registered document kind, and every reader loads it through the registry.
The porting plan turns each generic system into a data asset (character,
camera and locomotion profiles, sound banks, item catalogues), so they
share one base instead of each writing its own loader, schema and editor.

`steelgum::kinds` holds the registry. A kind is a Rust type that
implements `EngineKind`:

```rust
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CharacterProfile {
    pub kind: String,
    pub version: u32,
    /// Walking speed in metres per second.
    #[schemars(range(min = 0.1, max = 20))]
    pub walk_speed: f32,
}

impl EngineKind for CharacterProfile {
    const ID: KindId = KindId::new("steelgum.character-profile");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Character profile";
    const DESCRIPTION: &'static str = "Stance shapes, speeds and jump for a character.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;

    fn migrations() -> Vec<Migration> {
        // Version 1 called it `speed`.
        vec![Migration { from: 1, upgrade: |value, _context| {
            let speed = value.as_object_mut().and_then(|o| o.remove("speed")).ok_or("no speed")?;
            value["walk_speed"] = speed;
            Ok(())
        }}]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new() // Rules a schema cannot state, each with a JSON Pointer.
    }
}
```

The system then adds one line to `register_engine_kinds` in
`crates/steelgum/src/kinds.rs`. Registration derives the JSON Schema with
[schemars](https://github.com/GREsau/schemars) (MIT), so doc comments
become descriptions and `#[schemars(range(...))]` and `length(...)` become
limits, and fixes `kind` to the kind's ID and `version` to its current
version. It rejects a schema that uses a keyword Steelgum's own checker does
not validate, a missing header field, and a migration chain with a gap.
Engine kind IDs are `steelgum.NAME`; a game kind is `GAME.NAME`. A kind lives at a fixed path, such as
`materials.json` for the surface material library or `steelgum.json`
for the manifest, which need no manifest entry; in files found by name,
such as preview models (`**/*.preview.json` and `**/previews/*.json`,
kind `steelgum.preview-model`); or wherever the project declares it with
`kind` in `data_documents`.

`Kind::load` reads the file header (`kind` and `version`), validates the
schema, deserializes the type and runs `check`. Every problem carries a
JSON Pointer, such as `/materials/1/roughness`. It accepts only the
current version: an older authored document is refused with an error that
names `steelgum --upgrade-project`, and a newer one asks for a newer
Steelgum. Only the upgrade (`kinds::upgrade_project`, run by
`steelgum --upgrade-project`, `steelgum_upgrade_project` or the editor's
**Upgrade Project Files**) runs the migrations (`Kind::upgrade`), so a
project moves to a new format as one reviewed Git diff, written in one
stale-checked batch with the `.uid` sidecars migrated references need. Per-user
kinds upgrade through `Kind::upgrade_per_user`, and their owner writes the
result back. Tools, the watcher and typed loaders all use this path, so a
document is checked the same way wherever it is read. Each kind keeps its
schema snapshots, migration fixtures and an example in
`schemas/<kind id>/`, and a test fails when the derived schema of the
current version changes. [Data formats](data-formats.md) has the rules.
The surface material library is the first kind
(`steelgum.surface-materials`, version 1, which predates the `kind`
field). Sound banks (`steelgum.sound-bank`, version 1, see
[Sound banks](#sound-banks)) carry the full header from their first
version, as do character profiles (`steelgum.character-profile`, version
1, see [Character controller](#character-controller)).

A game registers its own kinds in `steelgum.json` under `game`: a schema
in the game's `schemas/` folder under the game's ID namespace
(`GAME.NAME`), without a Rust type. The registry stores kinds type-erased
behind a boxed check, so a game kind is a schema-only `Kind` that
`KindRegistry::project` adds after the engine's kinds for that project.
They are declared in the manifest rather than the runner's game
declaration because validation, document edits and the project upgrade
read them without building the game. Game kinds stay at version 1 until
data-only migrations exist. [Game kinds](data-formats.md#game-kinds) has
the rules.


### Live reload

Decision: a running game picks up edits by polling the project's files,
not by a message from the editor. Files are the source of truth, so the
same path works for the editor, an agent's MCP edit and a hand edit, and
needs no channel between processes or platform file-watching dependency.

`steelgum::reload::ProjectWatcher` follows every registered document the
project lists and the scenes a game says it shows. On each poll it reads
each file once, compares its SHA-256 with the last poll, and loads a
changed file through the same validation as edits: `Kind::load` for a
document; for a scene, the scene format, its materials and its typed
property values. It reports `Reload::Document`, `Reload::Scene` or
`Reload::Rejected` with the reason. Each rejection is reported once, and
the game keeps the last valid data. The game's own `check` command runs on
tool edits only, not on reload. A missing or broken `steelgum.json` is one
such rejection; the watcher keeps following and picks the documents up once
the manifest reads.

The editor's live refresh uses the same watcher. `ProjectWatcher::changes`
lists the changed paths, `steelgum.json` included, without loading them; the
editor reloads through its own project operations once a later poll finds
nothing new, so a save still being written is not read half done.

`steelgum_bevy::live_reload::LiveReloadPlugin` (feature `live-reload`)
polls every 250 ms of real time when `STEELGUM_LIVE_RELOAD=1`, and writes
`DocumentReloaded`, `SceneReloaded` and `ReloadRejected` messages in
`PreUpdate`. Each engine system applies its own data in a hook:

```rust
app.add_plugins(LiveReloadPlugin::new(project_root))
    .on_reload::<MaterialLibrary, _>(apply_materials) // reads Reloaded<MaterialLibrary>
    .on_scene_reload(rebuild_colliders);              // reads SceneReloaded
```

`on_reload::<T>` turns checked documents of kind `T` into typed
`Reloaded<T>` messages and runs the hook in `Update` only on frames with
one. The scene renderer is the first consumer:
`steelgum_bevy::scene::SceneReloadPlugin` follows the scene in the
`DisplayedScene` resource a game inserts beside its `scene_mesh` entities
and its `SurfaceMaterials`.
A changed object gets a new transform, mesh and material, a deleted one is
despawned, and a new one is spawned if the game's `draws` rule accepts it.
A changed `materials.json` is decoded again and every object with a
material is redrawn. A deterministic test drives the whole path in a
headless Bevy app.

Game rules that read the scene, such as colliders and gameplay bindings,
need their own `on_scene_reload` hook. Games on the runner kit get the
live reload and scene reload plugins in play and capture runs; playtests
leave them out so no edit lands halfway through a route. The editor's Play
sets `STEELGUM_LIVE_RELOAD=1`.

### Runner kit and game declaration

Decision: the engine owns the game binary. Each game used to write its own
command line, capture mode, playtest replay, fixed-tick input scripts and
telemetry, about 2,400 lines in Groundsector alone, and every new agent
tool meant changing each game. `steelgum_bevy::runner` (feature `runner`)
owns that binary, so a game's `main` is:

```rust
fn main() -> AppExit {
    steelgum_bevy::runner::Runner::new(env!("CARGO_MANIFEST_DIR"))
        .plugin(GamePlugin)
        .run()
}
```

The game implements `GamePlugin`:

```rust
impl GamePlugin for DoorGamePlugin {
    fn setup(&self, game: &mut GameSetup) -> Result<(), String> {
        game.fixed_step(STEP).title("Door Game");
        game.declare().state(PLAYER_POSITION).state(DOOR_OPEN);
        Ok(())
    }
    fn build(&self, app: &mut App, session: &Session) -> Result<(), String> {
        // Load session.scene(), insert a DisplayedScene with the draw rule,
        // add the game's rules, then:
        app.stage_shots(place_player).publish_state(publish);
        Ok(())
    }
}

const PLAYER_POSITION: StateKey<[f32; 3]> =
    StateKey::new("player.position", "The player's centre in world space.");

fn publish(game: Res<Game>, mut state: ResMut<GameState>) {
    state.set(PLAYER_POSITION, &game.0.status().player);
}
```

`setup` runs before anything loads, so `--describe` and `--help` need no
project. `build` adds the game's systems, its state publisher, its capture
shot staging and, for live reload, the `DisplayedScene` it draws with its
draw rule. An optional `check_shot` checks game shot fields a declaration
cannot state.

The runner finds the project (the working folder if it holds
`steelgum.json`, otherwise the nearest one above the game's Cargo
manifest), picks the scene (`--scene`, then the route's scene, then the
project's starting scene), loads and checks the surface materials of every
linked scene, and adds the project's input actions, or the game's
`default_input` when the project declares none. It then runs one mode:

| Command | What runs |
|---|---|
| `GAME [--scene PATH] [--time-of-day HOUR]` | Play in a window. Live reload follows `STEELGUM_LIVE_RELOAD=1`; telemetry follows `STEELGUM_TELEMETRY=1`. `--time-of-day` fixes the scene's clock in every mode |
| `GAME --headless` | Starts without a window or renderer, runs one tick and prints the published state |
| `GAME --playtest ROUTE.json [--trace-state]` | Plays a scripted route headless, one fixed tick per frame, rules-only unless the route asks for `full`, and prints a playtest report, with a state timeline when asked |
| `GAME --capture SHOTS.json --capture-dir DIR` | Shows each shot, offscreen when the list asks, and saves PNGs and `capture-results.json`, with a visibility report from an ID pass for shots that ask (see [Visibility reports](agent-interface.md#visibility-reports)) |
| `GAME --describe` | Prints the game declaration |
| `GAME --version`, `GAME --help` | The game's version and the usage, with the game's own flags |

Captures and playtests use lockstep time: every frame advances exactly
one fixed tick, so a scripted walk covers the same ground in a capture and
in a playtest. Scripted input presses each action's first binding without
modifiers before input actions resolve. A route step's analog holds and
view turn go into `InputActions` at the same point, and its game commands
go out as `GameCommand` messages on its first tick, so the game reads all
of them as it reads a player's input. Headless runs use Bevy's default
plugins without the window backend and with no render backend, so they need
no GPU, and the runner drives frames itself, as fast as the game's systems
allow. Offscreen captures run unthrottled, so frame times measure the
frames' own cost; a visible window's frame times follow the display.

The runner also lights the game's `DisplayedScene` (see
[Scene environment and lights](#scene-environment-and-lights)) and, with
the `audio` feature, plays its sound banks (see [Sound banks](#sound-banks)).
Only `GAME` in a window is audible: captures, headless runs and playtests
play every sound at zero volume, so a capture never sounds over the
person's own work.

Games may add their own commands, which run instead of the game, and
options, read from `RunOptions`. They are an escape hatch for work no engine
tool covers yet, such as Groundsector's preview exports; each moves into
Steelgum when its porting item lands.

**The game declaration** (`steelgum::declaration`, no Bevy) is the one place
a game states what it accepts and publishes. `GameSetup::declare` builds it
from Rust types; nothing writes it as JSON by hand:

```json
{"version": 1,
 "capture": {"offscreen": true, "orbit_targets": ["feet"], "motions": ["walk"]},
 "shot_fields": [{"id": "view", "label": "View", "kind": "choice",
                  "choices": ["first_person", "third_person"]}],
 "state": {"player.position": {"description": "The player's centre in world space.",
                               "schema": {"type": "array", "items": {"type": "number"},
                                          "minItems": 3, "maxItems": 3}},
           "door.open": {"schema": {"type": "boolean"}}},
 "commands": {"equip": {"description": "Equip a loadout, as the arsenal does.",
                        "schema": {"type": "object", "required": ["primary"],
                                   "properties": {"primary": {"type": "string"}}}}},
 "clip_parameters": [],
 "tools": []}
```

- `shot_fields` and `capture` are the game's capture vocabulary, from which
  Steelgum derives the runner capture interface.
- `state` maps each key (stable IDs joined by dots) to a JSON Schema derived
  with schemars from the key's Rust type, in the style of the document kind
  registry. A `StateKey<T>` constant names a key and its type once, for both
  declaring and publishing, so they cannot drift apart. Capture results and
  playtest reports return the published values, checked against the
  schemas, and playtest routes assert on them. Scalar values (whole numbers,
  booleans and short text) also go to the editor as HUD values, so a HUD key
  is a state key.
- `commands` maps each command name (a stable ID) to a description and the
  JSON Schema of its arguments, derived from a Rust type. A
  `CommandKey<T>` constant names a command and its argument type once:
  `declare().command(EQUIP)` declares it and `GameCommand::read(EQUIP)`
  decodes it. A playtest route step issues a declared command with its
  arguments, checked against the schema when the runner loads the route,
  and the runner delivers it as a `GameCommand` message at the step's
  first tick. Commands are moves a player makes through the game's own
  rules that no input action covers, such as choosing a loadout at an
  arsenal. They are kept apart from `tools`: a game tool is an agent's
  escape hatch, called from MCP with a permission tier, while a command is
  part of play, delivered at a fixed tick so a route replays exactly.
  `GameSetup::command` is unrelated: it adds a command-line flag that runs
  instead of the game.
- `clip_parameters` is reserved for the planned clip export, and `tools` for
  game tools in three tiers (`read`, `edit-data`, `act-live`). Both are
  typed and validated, but nothing uses them yet. Game tools are the escape
  hatch for work no engine tool covers; shared tools stay engine features.

Each section has a JSON Schema (the registered kind's schema, `state_schema`
and `shot_fields_schema`), so the editor and MCP can render forms and
validate values. The declaration is the exchange kind
`steelgum.game-declaration` (see "Exchange formats" in
[Data formats](data-formats.md)): the editor reads only the version its own
build writes, and a runner that cannot print it, or prints another
version, is refused with an error that says to rebuild both from the same
Steelgum. The telemetry packets, shot list, capture results and playtest
report a runner exchanges with the editor are exchange kinds too.

The runner's frame order is: scripted input and input actions in
`PreUpdate`, then `RunnerSystems::StageShot` for the game's shot staging,
the game's fixed ticks (the game's `FixedUpdate`, then the runner's scene
logic in `FixedPostUpdate`), `Update`, and in `PostUpdate`
`RunnerSystems::PublishState` then `RunnerSystems::Collect`, where captures,
playtests and telemetry read the state. Scene events and scene transitions
the game reports through `GameEvents` carry the fixed tick, go to the
editor's timeline as telemetry and into playtest reports.

Every runner also declares and publishes the engine's own state keys, so
routes can assert on scene logic in any game: `logic.movers` (each mover's
phase by object ID: `closed`, `opening`, `open` or `closing`),
`logic.triggers` (the enter triggers the subject stands in),
`interaction.available` (`{object, action, prompt}` and `hold_seconds` for a
held one, or null) and `interaction.progress` (a hold from 0 to 1, or null).

#### Rules-only and full playtests

Decision: headless playtests are rules-only by default. A playtest draws
nothing and its expectations read only declared state and scene events,
so loading models, textures and sounds cost minutes (Groundsector's seven
routes took about five) and checked nothing a route can see. A route opts
into the full mode with `"mode": "full"` when its game's rules read
loaded asset data. `RunMode::Playtest` carries the mode, and
`Session::loads_assets` tells a game which one runs.

| Feature | Rules (default) | Full |
|---|---|---|
| Game rules, fixed ticks, physics, input actions, analog holds, turns, game commands | Yes | Yes |
| Scene logic, interactions, published state, scene events, transitions | Yes | Yes |
| Material library rules and scene material references | Checked | Checked |
| Surface texture files | Not opened or decoded | Opened and decoded |
| The game's `AssetServer` loads (GLBs, images, audio clips) | Never read; handles stay loading | Loaded |
| Embedded assets such as the default font | Loaded | Loaded |
| Runner HUD widgets (the interaction prompt) | Not built | Built (not drawn: headless) |
| Sound banks and declared sounds | Bank data checked; clips not opened | Bank data checked; clips not opened |
| Sound events | Checked against the declaration and banks; nothing plays | Same |
| Rendering and the audio output device | None | None |

In rules mode the runner registers a default asset source whose reads
never finish (`runner/rules_only.rs`), so a game's load calls still
return handles and its systems run unchanged, nothing touches the disk,
and a project copy without its assets logs no missing-path errors. A read
that fails would be logged as an error; these are skipped by choice, and
the runner logs how many were skipped when the route ends. Captures and
play always load everything.

Sound follows the run rather than the route mode: headless runs and every
playtest use `Audibility::Off`. Bevy's audio plugin is left out, so no
output device opens, and `SoundPlugin` loads the banks with
`NamedFiles::Skip`: their JSON is checked and the declared sounds must
still fit a bank event, but no clip file is opened. Emitted events are
still checked against the declaration and the banks, and spawn nothing.
Captures play at zero volume; play is audible.

#### Playtest state timeline

`"trace_state": true` on a route, `--trace-state` on the runner,
`trace_state` on `steelgum_run_playtest` or `cargo dev --playtest ...
--trace-state`, or the third argument of `Runner::playtest`, add a
`timeline` to the report (`steelgum::playtest::trace`):

```json
"timeline": [
  {"tick": 1, "changed": {"goal.reached": false, "player.position": [0, 0.3, 4]}},
  {"tick": 2, "step": {"index": 0, "ticks": 45, "actions": ["move-forward"]},
   "changed": {"player.position": [0, 0.3, 3.9]}},
  {"tick": 47, "step": {"index": 1, "ticks": 1, "actions": ["fire"]},
   "note": "input applied for 1 tick changed no declared state; the game ignored it"}
]
```

The first entry holds every value published before the first tick. Each
later entry lists the declared values that changed in that tick, and the
step that starts on it with the actions, analog holds, turn and commands
it applies. A step that applies input and changes no declared state in
any of its ticks gets the generic note on its last tick; the runner does
not know a game's reasons. A value the game stops publishing shows as
`null`. Reports carry the run's `mode` too. Traced reports may reach 16 MiB
(1 MiB otherwise), so trace short routes or the steps being debugged.

#### Player bindings

`GameSetup::player_bindings("groundsector")` gives a game the player's own
key bindings from `input.json` in its per-user configuration folder,
beside Steelgum's: `~/.config/groundsector/input.json` (or under
`$XDG_CONFIG_HOME`), `%USERPROFILE%\.config\groundsector\input.json` on
Windows. `steelgum_platform::user_folders::game_config` owns the folder and
`PlayerBindings::path_for_game` the file. In play, the only mode with live
input, the runner applies the file over the project's defaults before the
game's plugin builds, so every system and the interaction prompt see the
player's keys. An unreadable, unparseable or newer-version file stops the
game with an error naming it and telling the player to fix or delete it.
A change the declared input refuses (an unknown action, a binding that
does not parse, a conflict) keeps that action's default, is logged as a
warning and is listed in `PlayerBindingsFile::issues` for the game to show.
Captures and playtests press the authored defaults so they replay the same
on every machine. The engine has no rebind screen yet (porting item 6); a
game's own screen saves with `PlayerBindings::save` to
`PlayerBindingsFile::path`, so it and the runner share one file.

#### Cursor capture and screen clicks

The runner owns the mouse pointer in play (`CursorCapture`, a state
machine in `runner/cursor.rs`):

| State | Cursor | Enters when |
|---|---|---|
| `Starting` | Free | Play starts |
| `Captured` | Grabbed and hidden | The first focused frame with no screen open, a screen closing, or a click while `AwaitingClick` |
| `OverScreen` | Free and visible | The game reports a screen open with `set_screen_open(true)` |
| `AwaitingClick` | Free | The window loses focus, or the game calls `release()` |
| `Scripted` | Never grabbed | Captures, playtests and headless runs |

`CursorCapture::playing()` is true while `Captured` or `Scripted`; games
gate play input on it instead of reading the window's grab mode. A primary
click over an open screen arrives as a `PointerClick { position }` message
in window coordinates for the game's screen to hit-test. That click and
the click that grabs the cursor are taken out of the mouse state before
input actions resolve, so neither fires a game action. Drawing screens
and hit-testing their buttons stay with the game until the engine owns
authored screens (porting item 6).

### Scene logic: triggers and movers

Decision: doors, lifts and moving platforms are scene data that the engine
runs, not game code. Each game used to interpret door triggers itself and
move its own colliders; Groundsector's `logic.rs` and its door lifting in
`campaign.rs` are the example. `steelgum::logic` (no Bevy) owns the model,
its validation and the runtime, scene version 6 adds the data, and the
runner kit runs it for every game.

A **mover** sits on the object that moves:

```json
{"id": "door", "blocks": ["movement", "bodies", "camera", "projectiles"], "center": [0, 0.6, 0], "size": [1.7, 1.2, 0.32], "color": [239, 129, 47],
 "mover": {"kind": "door", "axis": "y", "distance": 1.2, "speed": 6, "easing": "smooth", "wait": 3}}
```

- `kind`: a `door` opens while a trigger holds it or after an interaction,
  closes `wait` seconds after its last trigger releases it (it stays open
  without a `wait`), and never closes on the subject standing where it
  rests; a `lift` goes to its other end on each activation and, with a
  `wait`, comes back that long after arriving; a `slider` shuttles between
  its ends while activated, pausing `wait` at each end, runs all the time
  when no trigger targets it, and returns to rest when released.
- `axis` is `x`, `y` or `z` of the object's own frame, after its rotation,
  and `distance` the metres to the far end (negative goes the other way, up
  to 1,000). `speed` is metres per second (up to 1,000). `easing` is
  `linear` or `smooth`.
- A destructible structure piece cannot be a mover.

A **trigger** names the mover's object in an `activate` behavior, the one
trigger-to-target link the scene model owns (`Behavior::target`, which
references, renames and copies all use):

```json
{"id": "plate", "blocks": [], "behavior": {"kind": "activate", "target": "door", "on": "enter"}}
{"id": "lever", "blocks": ["movement", "bodies", "camera", "projectiles"], "interactable": {...},
 "behavior": {"kind": "activate", "target": "door", "on": "interact"}}
```

`"on": "enter"` holds the mover while the subject is inside the
trigger, which must not block movement; `"on": "interact"` activates it each time the subject
uses the trigger's own interactable. Several triggers may target one mover.
The older `open_door_on_enter` behavior still loads: `steelgum::logic` runs
it as an instant door that lifts by `lift` the first time the subject
enters and stays open, and its target must not carry a mover.

`Logic::new(&scene)` builds the runtime; `Logic::step(seconds, subject,
interacted)` advances one fixed step with the subject's body and the
interactables used this step, and returns `LogicEvent`s:
`TriggerActivated`, `MoverOpened` and `MoverClosed`. `Logic::pose` gives
any object's current centre and rotation (`Logic::position` its centre),
`centers` every mover's centre, `poses` every object that is not where the
scene places it, and `phases` and `occupied_triggers` the published state.
`steelgum_physics::SceneColliders::follow` moves the colliders it holds of
those objects to where the logic has them, so rays and character moves see
open doors and driven vehicles, and gives every object the layers
`Logic::blocks` reports for it. The **subject**
(`steelgum::subject::Subject`) is the box-shaped body that triggers test
and interactions measure from: its centre, half extents and facing.

**Game-moved objects.** `Logic` is the one owner of where objects are in
play. A game that moves an object itself, such as a vehicle the player
drives or later a physics prop, tells it where with
`Logic::place(id, Pose { center, rotation })`; from the next step the
object's `activate` triggers, its interactable and, through `follow`, its
colliders use that place. Movers move only by scene logic and destructible
structure pieces only by physics, so placing either is a `PlaceError`, as
is an unknown ID or a non-finite pose. A placed object stays where it was
last placed until the logic restarts.

```rust
scene_logic.place("rover", Pose { center: [4.0, 0.9, -12.0], rotation: Some([0.0, yaw, 0.0]) })?;
```

Validation reports each problem at a JSON Pointer into the scene file
(`SceneError::Problems`), such as `/objects/7/mover/speed` or
`/objects/9/behavior/target`; `steelgum_validate` lists them as separate
problems with that `field`.

In a runner (`steelgum_bevy::runner`), the runner loads the session's scene
into the `SceneLogic` resource before the game's plugin builds. The game
marks the entity the logic follows with `Subject { half_extents }`: its
player, or its camera when it has none; the logic reads its `Transform`
and looks along its forward axis. Each fixed tick, after the game's
`FixedUpdate`, the runner steps the interactions and the logic, reports
`trigger-activated`, `mover-opened`, `mover-closed` and `interacted` scene
events at the objects, and moves the `SceneMesh` of each mover and placed
object in `PostUpdate`. A game marks the top-level entity that carries an
object it moves itself with `GamePlaced { object }`: each fixed tick, after
the game's `FixedUpdate` and before the logic steps, the runner places the
object where that entity's `Transform` is, and logs a refused placement
once. A game without such an entity calls `SceneLogic::place`. A game that
collides with the scene reads `SceneLogic::position`; one on
`steelgum-physics` calls `SceneColliders::follow(scene_logic.logic())`.
`SceneLogic::restart` puts the movers back at rest and placed objects back
where the scene places them. A game playing a scene
the runner did not load, such as a bundled demo outside a project, inserts
its own `SceneLogic::new(scene, None)`. A live scene reload starts the
logic again from rest.

### Interactions

`steelgum::interaction` lets the subject use objects with an input action.
An object carries an `interactable`:

```json
"interactable": {"action": "interact", "prompt": "Open the door", "radius": 1,
                 "cone_degrees": 60, "hold_seconds": 0.5,
                 "requires": {"state": "power.on", "equals": true}}
```

- `action` is an input action ID. Scene validation, `steelgum_validate`,
  scene edits and live reload check it against the project's `input`
  section; a project without one plays its game's default input, so the
  runner checks it at start against the input in effect and refuses to run.
- `prompt` is what using it does, up to 48 characters on one line.
- `radius` is the furthest the subject's box may be from the object's box,
  in metres; touching is zero. Reach runs from the body's box, not its
  centre, so a floor pad's `radius` is a distance across the floor whether
  the subject stands, crouches or lies prone. It is measured along the
  object's own axes, exact for an unrotated object and a little generous
  near a rotated one's corners. `cone_degrees`, optional, is the widest
  angle between the subject's facing (from its centre) and the direction
  to the object's centre; without it any direction works. `hold_seconds`, optional, makes it a hold instead of a
  press.
- `requires`, optional, is a declared state key and the value it must
  equal; the runner checks the key and the value against the game's
  declaration at start.

`Interactions::step` advances one fixed tick. It picks the nearest
available interactable (ties go to the lower ID), and uses it on a new
press of its action, or once the action has been held for `hold_seconds`
on the same object. A hold counts whole fixed ticks: it completes on its
`ceil(hold_seconds / step)`th held tick, at least the first, so it ends on
the same tick in every run and replay. A quotient within 0.0001 of a whole
number counts as that number, so a 3 second hold at 60 ticks a second
completes on tick 180, not 181. `interaction.progress` is the ticks held
over the ticks needed. A press held from before the object came into reach
does not use it. The runner sends the
typed `Interacted { object, action }` message, which game systems read with
a `MessageReader`, and an `interacted` scene event labelled with the prompt.
An `activate` trigger with `"on": "interact"` on the same object also
activates its target's mover.

The **interaction prompt** is a HUD widget. A HUD screen in `steelgum.json`
declares where it shows; only one screen may:

```json
"screens": [{"id": "play-hud", "title": "Play HUD", "kind": "hud",
             "interaction_prompt": {"anchor": "center", "offset": [0, 48]}}]
```

`anchor` is a window corner (`top-left`, `top-right`, `bottom-left`,
`bottom-right`, inset 24 pixels from the edges) or `center`, where a
reticle sits. `offset`, optional, moves the prompt from that point by whole
logical pixels, `[right, down]`, each at most 4,096 either way; manifest
validation refuses anything else. `[0, 48]` under `center` puts the prompt
below the reticle. A corner prompt is aligned by that corner of its text,
and a centred one by the middle of its text.

The runner draws it there on its own layer and 2D camera, as
`[E]  Open the door` or `Hold [F]  Board`, naming the first key bound to
the action in the input map in effect, so a player's rebinding shows
(`Binding::player_label`: `KeyE` reads `E`). It is hidden while nothing is
available. The rest of the HUD runtime is porting item 6.

### Surface materials

A project's surface materials live in `materials.json` beside
`steelgum.json`, the registered kind `steelgum.surface-materials` at
version 2. Each material has a renameable label `id`, an immutable `uuid`
that tools mint, a display `name`, PBR factors, optional texture maps and a
UV layout. A scene object names one
by its UUID in `material` and is drawn with it instead of its flat
`color`. Tools take the material's label or UUID.

```json
{
  "kind": "steelgum.surface-materials",
  "version": 2,
  "materials": [
    {
      "id": "concrete",
      "uuid": "0193b7a2-41c5-7e0a-9c3d-2f6a8b1e4d70",
      "name": "Concrete",
      "roughness": 1.0,
      "textures": {
        "base_color": "0193b7a2-41c5-7e0a-9c3d-2f6a8b1e4d71",
        "normal": "0193b7a2-41c5-7e0a-9c3d-2f6a8b1e4d72",
        "orm": "0193b7a2-41c5-7e0a-9c3d-2f6a8b1e4d73"
      },
      "uv": {"projection": "world_box", "tile_size": 2.0}
    },
    {
      "id": "painted-steel",
      "uuid": "0193b7a2-41c5-7e0a-9c3d-2f6a8b1e4d74",
      "name": "Painted steel",
      "object_tint": true,
      "roughness": 1.0,
      "metallic": 1.0,
      "textures": {"base_color": "0193b7a2-41c5-7e0a-9c3d-2f6a8b1e4d75"},
      "uv": {"projection": "object_box", "tile_size": 1.0}
    }
  ]
}
```

- `base_color` is an sRGB factor, white by default, multiplied with the
  colour texture. With `object_tint`, each object's own `color` multiplies it
  too, so one painted material serves many colours.
- `roughness` and `metallic` multiply the ORM texture's green and blue
  channels. Use 1 with an ORM texture and the real value without one.
- Textures are 8-bit PNG project files of at most 8192 pixels a side and
  64 MiB, each named by its file UUID. The UUID lives in a `.uid` sidecar
  beside the file (`color.png.uid`, kind `steelgum.file-identity`), so a
  texture keeps its identity when it moves with its sidecar.
  `steelgum_edit_material` takes a path or a UUID and writes the sidecar a
  path lacks; `steelgum_materials` lists each UUID's file. `base_color` is sRGB. `normal` is a tangent-space normal
  map in the OpenGL convention, green up. `orm` packs linear occlusion (red),
  roughness (green) and metallic (blue), as glTF does.
- `uv.tile_size` is the metres one texture repeat covers on every face.
  `world_box` projects each face along its axis from world coordinates, so a
  box of any size tiles without stretching and neighbouring boxes continue
  the pattern. `object_box` measures from the object's minimum corner, so
  the pattern moves with the object. Vertical faces are upright. A rotated
  object projects along its own axes, so its texture turns with it.

Loading the library checks its IDs and UUIDs, factors, tile sizes, and
resolves and checks every texture file through the project's sidecars. `steelgum_validate` also reports objects that name a missing material.
The renderer (`steelgum_bevy::scene::SurfaceMaterials`) decodes each texture
once, builds its mip levels, and gives each textured object a unit cube with
UVs and tangents from its size. It describes each material as a
`PbrMaterial`, with the ORM map in both the occlusion and the
metallic-roughness slot, and builds it with `standard_material`, the
builder previews use. The game runner, the editor viewport and
`steelgum_render` all draw through `scene_mesh`. An object whose material
is missing at draw time is magenta; games should reject such scenes at load
with `steelgum::materials::check_references`.

The MCP tools `steelgum_materials`, `steelgum_edit_material` and
`steelgum_assign_material` list the library, add or replace a material, and
set the material of objects or groups. Batched scene edits
(`steelgum_edit_scene`) also take `material` in `create_object` and
`set_object`, checked against the library. They call
`steelgum::materials::save_material` and the `SceneEdit::Material` scene
edit, with the same stale checks as other edits. `steelgum_render` draws
objects with their materials and shows `materials` as a row of 1 m swatch
cubes. The editor does not yet have a material picker; assign materials
through MCP.

### Scene environment and lights

A scene has an optional `environment` block and objects an optional
`light`, beside movers, interactables and `activate` triggers (see
[Scene logic](#scene-logic-triggers-and-movers)). All five arrived in scene
version 6.

```json
{
  "kind": "steelgum.scene",
  "version": 7,
  "uuid": "…",
  "environment": {
    "sun": {
      "position": {"kind": "time_of_day", "hour": 15.5, "latitude_degrees": -37.8,
                   "day_of_year": 300, "north_degrees": 20},
      "color": [255, 238, 214], "illuminance": 6000, "shadows": true
    },
    "ambient": {"color": [196, 212, 255], "brightness": 140},
    "sky": {"kind": "gradient", "zenith": [24, 44, 78], "horizon": [70, 92, 116]},
    "fog": {"color": [48, 62, 78], "start": 14, "end": 40}
  },
  "objects": [
    {"id": "goal-lamp", "center": [0, 2.2, -3.15], "size": [0.5, 0.08, 0.5],
     "color": [235, 245, 220], "blocks": [],
     "light": {"kind": "spot", "color": [170, 255, 200], "intensity": 4000,
               "range": 6, "cone_degrees": 70}}
  ]
}
```

- The sun is `{"kind": "time_of_day", ...}` or `{"kind": "direction",
  "from": [x, y, z]}`. A time-of-day sun stands where it would at that
  local solar time (noon is the highest point; no equation of time), at
  `latitude_degrees` north and on `day_of_year`. `north_degrees` is the
  compass heading of the scene's −Z axis: 0 when −Z points north, 90 when
  it points east. `day_length_seconds`, when set, runs the clock so a whole
  day passes in that time. The sun fades out over its last 10° above the
  horizon and gives no light or shadow below it. `illuminance` is in lux,
  ambient `brightness` in candela per square metre.
- The sky is a flat `color` or a `gradient` from `horizon` to `zenith`;
  below the horizon it keeps the horizon colour. A gradient is drawn as a
  generated sky box on every 3D camera.
- Fog blends objects linearly into its colour from `start` to `end` metres.
- A `light` is a `point` (colour, `intensity` in lumens, `range` in metres)
  or a `spot`, which adds the full cone width `cone_degrees` and shines
  along the object's local −Y axis, so an unrotated spot shines down and
  `rotation` aims it. The light sits at the object's centre, and the
  object's box glows in the light's colour as its fixture. Lights cast no
  shadows yet.

`steelgum::environment` owns the block, its validation, the sun maths and
`resolve`, the one rule for the lighting a scene is drawn with: the scene's
`environment`, else the project's `rendering.environment`, else Steelgum's
default studio light, with a `day_cycle` from `rendering.scenes` applied
over it at the clock's hour. The game runner and the editor viewport both
draw that `Lighting` through `steelgum_bevy::scene` (`SceneLighting`,
`sky_box`, `scene_light`), so the editor shows what the game shows.

In a game on the runner, `runner/environment.rs` lights the scene in the
game's `DisplayedScene`: the clear colour, ambient light, one sun, the sky
and fog on every 3D camera, and one Bevy light per lit object the game's
draw rule draws. The sun lights render layer 0; `GameSetup::sun_layers`
gives it other layers, such as a shadow-only layer. Headless runs and
playtests have no renderer, so they keep only the clock. A reloaded scene relights at once. The game never spawns
a sun. `EnvironmentClock` restarts when the displayed scene's path changes
and runs with game time; a game holds it with
`set_state(ClockState::Paused)`, for instance while its pause menu is open.
`GAME --time-of-day HOUR` fixes the clock at that hour in every run mode,
and warns when the starting scene has neither a time-of-day sun nor a day
cycle. Captures and playtests advance it in lockstep, so a moving sun is
the same in every run.

Edit the block with `steelgum_edit_scene` (`set_environment`, and `light` on
`create_object` and `set_object`), or in the editor: **Environment** in the
scene toolbar opens the scene's environment form, and **Objects → Edit
Properties** has a **Light** section.

### Character controller

A game never writes its player's movement. A character profile, a
document of the registered kind `steelgum.character-profile` listed in
`steelgum.json` `data_documents`, says how a body moves, and the runner
moves the entity the game marks with `Character { profile }`:

```json
"data_documents": [
  {"id": "door-player", "label": "Door game player",
   "path": "examples/door-game/character.json", "kind": "steelgum.character-profile"}
]
```

```json
{
  "kind": "steelgum.character-profile",
  "version": 3,
  "stances": [
    {"id": "stand", "shape": {"kind": "capsule", "height": 1.78, "radius": 0.28},
     "eye_height": 1.65, "speeds": {"walk": 4.5, "sprint": 7.425},
     "acceleration": 1000, "can_jump": true},
    {"id": "prone", "shape": {"kind": "box", "size": [0.56, 0.43, 1.64]},
     "eye_height": 0.41, "speeds": {"walk": 1.125},
     "acceleration": 1000, "can_jump": false}
  ],
  "start_stance": "stand",
  "tiers": [{"id": "walk", "stamina_per_second": 3.333, "directions": {"kind": "any"}},
            {"id": "sprint", "stamina_per_second": -33.333,
             "directions": {"kind": "cone", "max_degrees": 60}}],
  "base_tier": "walk",
  "controls": {"forward": "move-forward", "back": "move-back",
               "left": "move-left", "right": "move-right",
               "stances": {"prone": "prone"}, "tiers": {"sprint": "sprint"},
               "tier_locks": {"sprint": ["aim"]}},
  "gravity": 15, "step_height": 0.3, "max_slope_degrees": 45,
  "snap_to_ground": 0.2, "air_control": 1, "reach": 0.72,
  "jump": {"kind": "impulse", "action": "jump", "speed": 5, "stamina_cost": 8.889},
  "climb": {"kind": "ledge", "max_height": 1.62, "forward": 0.38, "clearance": 0.045,
            "seconds": {"rise": 0.1667, "cross": 0.25, "drop": 0.15}, "stamina_cost": 14.444},
  "vault": {"kind": "over", "max_height": 1.62, "max_depth": 2.65, "max_drop": 1.62,
            "beyond": 0.12, "clearance": 0.045,
            "seconds": {"rise": 0.1667, "cross": 0.25, "drop": 0.15}, "stamina_cost": 14.444},
  "stamina": {"kind": "pool", "pool": 100, "idle_per_second": 13.333,
              "recovery_delay_seconds": 0.6, "ready_at": 33.333},
  "drains": [{"id": "breath", "actions": ["aim", "sprint"],
              "stamina_per_second": 13.333, "max_seconds": 3}],
  "look": {"kind": "free", "degrees_per_pixel": 0.1432, "pitch_degrees": [-88.85, 88.85],
           "free_look": {"kind": "held", "action": "free-look", "yaw_degrees": 80.21,
                         "pitch_degrees": [-37.24, 37.24], "return_per_second": 17}}
}
```

- **Stances** are the body's postures. Each has a shape, an upright
  `capsule` or a `box` (width, height and depth along the facing) that
  turns with the body; an eye height; a speed per tier; and an
  acceleration (a value of at least the speed divided by the tick length
  is instant). A stance without a tier, such as prone without sprint,
  moves at the base tier. The start stance is where every toggle returns.
- **Tiers** are paces. The base tier needs no action; any other is held
  by its action in `controls.tiers`, and when several are held the first
  listed wins. `stamina_per_second` recovers stamina while moving at the
  pace, or drains it when negative. `directions` is `any`, or a `cone`
  of `max_degrees` either side of the facing: outside it, and standing
  still, the body moves at the base tier, so a sprint with a 60 degree
  cone works ahead and on forward diagonals but not on a strafe or a
  backpedal. The base tier applies in any direction.
- **Tier locks** stop a tier: while any action in
  `controls.tier_locks[tier]` is held, such as aiming, the body moves at
  the base tier. A game or command adds locks from its own named sources
  (`Character::tier_locks`); a tier stays locked until every source
  releases it. The base tier cannot be locked.
- **Drains** spend stamina while every one of their `actions` is held,
  such as a held breath: `stamina_per_second` for at most `max_seconds`
  at once. A drain starts only with stamina in reserve, holds off
  recovery while it runs, and once its limit passes or the pool runs dry
  it waits for its actions to be released. Drains need a pool.
- **Controls** name input actions from the project's input map. Each
  stance other than the start stance toggles on its action. A capture
  shot's `stance` sets a stance directly. The runner
  refuses to start when an action is not in the input map.
- `jump`, `climb` and `vault` are each `none` or set. Pressing the jump
  action on the ground in a stance that `can_jump` vaults when moving
  forward at an obstacle with lower ground beyond it, climbs when standing
  still in front of a ledge, and otherwise jumps. Obstacles count from the
  step height (anything lower is walked up) to `max_height`, within
  `reach` ahead of the body. A climb or vault rises to clear the top by
  `clearance`, crosses it and settles, taking the authored seconds for
  each part, and stops if anything enters its path.
- `stamina` is `none` (every rate and cost must be 0) or a `pool`. Costs
  and draining tiers delay recovery by `recovery_delay_seconds`; standing
  still recovers `idle_per_second`; airborne, climbing and vaulting
  bodies neither recover nor drain. When the pool runs dry the body is
  exhausted: draining tiers stay locked until it recovers to `ready_at`.
- `look` is `fixed`, for a body that keeps its facing under an overhead
  camera, or `free`: mouse motion turns it by `degrees_per_pixel` times
  the player's own `Character::look_scale`, scripted look turns add their
  degrees, and the pitch stays within `pitch_degrees`. A free look's
  `free_look` is `none`, or `held`: while its `action` is held, look
  turns only the head, up to `yaw_degrees` either side and within its
  `pitch_degrees` of the body's pitch, and the body keeps its facing.
  Released, the head eases back, keeping `exp(-return_per_second)` of
  its turn per second, while look turns the body again. The view's
  total pitch stays within the look's `pitch_degrees`.

`steelgum::character` owns the kind and the rules. Loading a profile
checks, with a JSON Pointer per problem, that stance and tier IDs are
unique stable IDs, the start stance and base tier exist, every stance
has the base tier's speed, each capsule's radius is under half its
height, eye heights fit their shapes, the step height is below every
stance, every stance and tier but the start and base has an action,
climbs and vaults have a jump to start them, costs are zero without a
pool, and the pitch range is ordered: for instance
`/stances/1/speeds: needs a speed for the base tier "walk"`.

`CharacterMotor` runs the rules without Bevy: a deterministic state
machine (grounded, airborne, climbing, vaulting, suspended) stepped once
per tick from an `Intent` (movement, look, a jump press, a held tier,
the locked tiers, the held drains, free look held, a stance toggle and
the motion of what the body stands on) through the four
queries of the `CharacterWorld` trait: move a body, test that it fits,
cast it and cast a ray. `steelgum-physics` implements them over scene
colliders as `CharacterQueries`, with a `ColliderFilter` (every collider,
loose structure pieces only, or all but named objects), so bodies step
onto and stand on loose debris and `character_overlaps` lists the debris
in the way.

`suspend()` takes the body out of the world, as when it sits in a
vehicle: it keeps its stance, look and stamina (which recovers as at
rest), ignores intents and stops its drains; `resume(feet)` brings it
back at rest at an exit point with the same look. `feet()` is the bottom
of the collision shape, which the solver rests a small gap above the
ground (1% of the body's height in Rapier). `ground_point()` is the feet
lowered by that gap, measured by `move_body` as `GroundContact::gap`:
pose a visible body from it, so it stands on the floor in captures.
`view_angles()` is where the character looks, `[yaw, pitch]` in degrees:
the body's facing and pitch plus the head's free look turn. Cameras and
aim read it; `head_degrees()` is the head's turn alone, for posing the
head on a body that keeps `yaw_degrees()`. `velocity()` is the world
`[x, y, z]` metres per second over the last step, leaving out what a
moving platform carried, which a walk cycle turns into a direction
relative to the facing; `speed()` is its horizontal length.

The runner kit's `character` feature drives it. A game calls
`GameSetup::characters()`, or `default_character_profile(id, profile)`
to ship a profile for projects that list none, and marks its player with
`Character::new(id)` and a `Transform` at the body's centre. Each fixed
tick, in `CharacterSystems`, the runner moves `SceneCollision` (the
scene's solids and structure pieces) with the scene logic, builds the
intent from the profile's actions (presses latched across frames,
movement and held tiers read on the tick, the scripted look turn, and
mouse motion while the cursor is grabbed in play), steps the motor and
writes the body's centre and facing to the `Transform`. It makes the
character the scene logic's `Subject`, sized to the stance's extent
along the world axes, and carries it with the lift or door it stands on.
Capture shots place it at `position`, facing `yaw_degrees` and
`pitch_degrees`, in the shot's `stance` or the profile's start stance,
through `CharacterMotor::set_stance`, which changes a grounded
character's stance at once under the same fit check as a toggle and
refuses an unknown stance or one that does not fit. It publishes `character.stance`, `character.motion`,
`character.tier`, `character.speed`, `character.stamina`,
`character.grounded`, `character.draining` (running drains),
`character.locked-tiers`, `character.input-holds` (the sources holding
input) and `character.view` (`view_angles()`) for playtests, the HUD and
agents. It declares
the commands `character-lock-tier` and `character-unlock-tier`
(`{"tier", "source"}`), `character-start-drain` and
`character-stop-drain` (`{"drain"}`), `character-hold-input` and
`character-release-input` (`{"source"}`), `character-suspend` (`{}`) and
`character-resume` (`{"feet": [x, y, z]}`), which call the same
operations as `Character::tier_locks`, `Character::held_drains`,
`Character::input_holds` and `CharacterMotion::suspend` and `resume`, so
a playtest route or an agent reaches them. While any source holds
input, the player's movement, look, jump, stance, tier, free look and
action-held locks and drains do not reach the motor, but the body still
falls, collides and rides what it stands on, as during an overview
camera or a knockdown. Mouse look is not an input action, so input
contexts cannot gate it; an input hold stops it with the rest. While suspended
the runner leaves the entity's `Transform` to the game. It sends
`CharacterEvent` messages (jumped, landed, climb started and so on), and
applies an edited profile through `on_reload::<CharacterProfile>`; a
profile whose actions the input map lacks is rejected and the last valid
one keeps moving the character. `CharacterMotion` gives the game the
motor (eye, stance, pitch), `ground_point()`, `restart()`, `suspend()`
and `resume(feet)`. Only one entity may be a
`Character`: the runner drives the player. The door game's player
walks this way, with a `box` stance, no jump, a `fixed` look under its
overhead camera, a forward-only sprint that aiming locks, and a short
held breath; `playtests/door-character-rules.json` checks all four
behaviours and suspension.

#### Networking readiness

Steelgum targets networked games, such as Groundsector's 100-player
matches on a dedicated server, so the character controller is built to
run the same step on a server and a client. Networking itself is not
built yet. What it relies on:

- `CharacterMotor::step` is deterministic. Its result depends only on the
  profile, the motor's state, the `Intent`, the world's answers to the
  `CharacterWorld` queries and the tick length, which the runner takes
  from its fixed step, never the frame time. It uses no randomness and no
  hash-ordered iteration (speeds are a `BTreeMap`), and `steelgum-physics`
  builds Rapier with `enhanced-determinism`.
- `Intent` is the whole per-tick input as one plain value with serde:
  movement, look turns, look scale, a jump press, the held tier, a stance
  toggle and the carried platform motion. A client can send one per tick
  and a server replay it; the runner builds it from input actions on each
  fixed tick, after latching presses across frames.
- `CharacterMotor` is the whole movement state as one plain value with
  serde (position, facing, velocity, the grounded, airborne, climbing or
  vaulting state with its path, stance, tier, stamina and ground), so it
  can be snapshotted and restored for rollback and reconciliation.
  `serde_json` round-trips its `f32` values exactly.
- The motor reaches collision only through `CharacterWorld`, so a server
  and a client that hold the same scene colliders take the same step.
- Positions are `f32`. `steelgum::character::WORLD_EXTENT` (8,192 m along
  each axis) is how far out characters behave as at the origin, and
  `POSITION_QUANTUM` (about 1 mm) is the `f32` step there. Every motor
  tolerance on a position, such as the ceiling check and the still
  distance for stamina, is a multiple of it, and compile-time checks keep
  the traversal tolerances above it. A test runs standing, a step-up, a
  crouch under cover and a jump under a roof 4 km out and requires the
  same results as at the origin. Whether positions become `f64` is still
  Jack's decision.

`a_restored_snapshot_replays_to_the_same_bits` in
`steelgum-physics` runs a scripted, serialised intent sequence straight
through and from a restored mid-sequence snapshot, and requires
bit-identical states.

### Sound banks

A game never names a sound file. It emits a sound event by ID, and a sound
bank says what it sounds like. A bank is a document of the registered kind
`steelgum.sound-bank`, listed in `steelgum.json` `data_documents`:

```json
"data_documents": [
  {"id": "door-sounds", "label": "Door game sounds",
   "path": "examples/door-game/sounds.json", "kind": "steelgum.sound-bank"}
]
```

```json
{
  "kind": "steelgum.sound-bank",
  "version": 1,
  "events": [
    {"id": "mover-opened.door", "clips": ["examples/door-game/sounds/door-open.wav"],
     "choice": "random", "volume": 0.7, "pitch": [0.9, 1.0],
     "playback": {"kind": "spatial", "max_distance": 20}, "max_seconds": 1},
    {"id": "goal.reached", "clips": ["examples/door-game/sounds/goal-reached.wav"],
     "choice": "sequential", "volume": 0.5, "pitch": [1, 1],
     "playback": {"kind": "global"}, "max_seconds": 1}
  ]
}
```

- Event IDs are stable IDs joined by dots, unique across every bank of the
  project.
- `clips` are project-relative WAV files. Each play picks one: `random`
  never repeats the previous clip, `sequential` takes them in turn.
- `volume` is linear gain; each play picks a playback speed between the two
  `pitch` values (1 is the recorded pitch).
- `playback` is `global`, heard the same everywhere, or `spatial`, heard
  from the position the game gives and not at all by a listener farther
  than `max_distance` metres.
- `max_seconds` is the longest any clip may last.

`steelgum::audio` owns the kind. Loading a bank checks, with a JSON Pointer
per problem, that each event ID is valid and unique, the pitch range is in
order, and every clip exists inside the project, is a WAV Steelgum plays
(mono or stereo integer PCM of 8, 16, 24 or 32 bits, or 32-bit float, at 8
to 192 kHz) and is no longer than `max_seconds`: for instance
`/events/0/clips/1: sounds/missing.wav cannot be read`. A project whose
banks share an event ID does not start.

`steelgum_bevy::audio` (feature `audio`, which links ALSA on Linux) plays
the events. A game writes `PlaySound::global(ID)` or
`PlaySound::at(ID, position)` with a `SoundId`: a constant,
`SoundId::new("door.open")`, or one built from data,
`SoundId::owned(format!("weapon.{id}.shot"))`. The game declares every
event it emits in its game declaration, as an exact ID or a pattern where
`*` stands for one stable ID: `game.declare().sound("weapon.*.shot")`. The
runner refuses to start when a declared sound fits no bank event, an
undeclared event is logged as an error and not played, and
`cargo dev verify-game` and `steelgum_verify_game` check the declared
sounds against the banks in their `sounds` step, which runs the game's
`--describe`. `SoundPlugin`
picks the clip and pitch from a fixed seed, so a playtest or capture plays
the same sounds every run, and spawns a Bevy audio player marked with a
`PlayedSound` record. An unknown ID, or a spatial event without a position,
is logged as an error and not played. Spatial sounds are heard by the
entity with a `SpatialListener`; when the game has none, the first 3D
camera gets one. The runner adds the plugin when the feature is on, and an
edited bank reloads through `on_reload::<SoundBank>`; a bank that would
clash or fails its checks is rejected and the last valid banks keep
playing. The editor has no audio output yet, so it cannot audition an
event (see the editor work queue).

Scene events sound without game code: when the runner or the game reports
a scene event at an object, such as the scene logic's `mover-opened` at
`door`, and a bank defines the event `KIND.OBJECT` (`mover-opened.door`),
the runner plays it at the object. The game does not declare these
sounds. The door game's plate and door sound this way.

### Camera rigs

A game does not place its camera. The project's camera profile names its
rigs, and the runner drives the camera from the one the game picks. A
profile is a document of the registered kind `steelgum.camera-profile`,
listed in `steelgum.json` `data_documents`; a project lists at most one.
The door game's (`examples/door-game/camera.json`) has an overview, a
first-person view, a `shoulder` view with fallback spots, an `inspect`
orbit round the player and a `lever_ride` mount on the lever, shown here
with only the first two:

```json
{
  "kind": "steelgum.camera-profile",
  "version": 4,
  "default_rig": "overview",
  "rigs": [
    {"id": "overview",
     "view": {"kind": "orbit", "center": {"kind": "point", "position": [0, 0, 0]},
              "distance": 16.0078, "yaw_degrees": 0, "pitch_degrees": 51.3402,
              "follows_view": false, "pitch_limits_degrees": [-80, 80],
              "framing_offset": 0, "distance_limits_metres": [16.0078, 16.0078],
              "pull_in": {"kind": "none"}},
     "fov": {"default_degrees": 45, "aim_degrees": 45, "zoom_degrees": 45, "blend_seconds": 0},
     "near_clip": 0.1},
    {"id": "first_person",
     "view": {"kind": "first_person", "eye": {"kind": "subject"}, "offset": [0, 0, 0],
              "hidden": {"regions": ["body"], "joints": [], "joint_weight": 0.5}},
     "fov": {"default_degrees": 70, "aim_degrees": 55, "zoom_degrees": 30, "blend_seconds": 0.15},
     "near_clip": 0.05}
  ],
  "lenses": []
}
```

Each rig has a `view`, a field of view per view mode and a `near_clip`:

- `first_person` sits at the subject's eye (`{"kind": "subject"}`, the eye
  height the subject reports) or a named joint (`{"kind": "joint",
  "joint": "head", "when_missing": "subject_eye"}`), plus an `offset`
  right, up and back in the view's frame, and looks where the subject
  looks. `when_missing` says what a joint eye does while the subject has no
  such joint, such as in a scene without a posed body: `error` reports it
  and leaves the camera, and `subject_eye` uses the eye height, which the
  runner publishes as `camera.eye` `missing`. A `midpoint` eye
  (`{"kind": "midpoint", "joints": ["foot_l", "foot_r"], "when_missing":
  "error"}`) sits halfway between two to eight joints, missing if any is.
  A `subject_point` eye (`{"kind": "subject_point", "point": "eye",
  "when_missing": "subject_eye"}`) sits at a named point the subject
  supplies each frame in `CameraSubject::points`, such as an eye that
  blends onto a held item's sight line while aiming, or a held item's
  grip; whatever poses the body (the game until an engine module owns
  aiming) writes it. `camera.eye` is `midpoint` or `subject_point`. A mount eye
  (`{"kind": "mount", "object": "vehicle-seat", "offset": [0, 1.52, -0.2],
  "look": "mount_and_subject"}`) rides a scene object: it sits at `offset`
  right, up and back along the object's own axes from its centre, where
  the scene logic has the object now (its mover's travel or where the game
  placed it). `look` is `subject` (the subject's look in the world),
  `mount` (along the object's facing) or `mount_and_subject` (the
  subject's look turned with the object, so a look of zero faces along
  it). A game moves the view onto a vehicle with
  `CameraRequest::UseRig`, not by moving `CameraSubject`; a missing object
  is reported, and `camera.eye` is `mount`. `hidden` lists what its camera
  leaves out of the subject's own body: `regions` the game marks on meshes,
  and skeleton `joints` whose skinned triangles it trims, with the
  `joint_weight` that hides a vertex.
- `shoulder` sits at `offset` (right, up, back) from its `pivot`, an eye
  point as above other than a mount (`{"kind": "subject"}` pivots on the
  eye height, and `subject_point` on the posed eye), moving to
  `aim_offset` over `aim_blend_seconds` in the aim and zoom modes. It
  follows the view's pitch only within `pitch_limits_degrees`. A sphere of
  `probe_radius` cast from the eye stops it short of walls at once; once
  clear it eases back out with the time constant `ease_out_seconds`. It
  turns so its centre ray meets the subject's aim where the aim first meets
  a surface, between the `converge_metres` nearest and farthest distances.
  That distance eases towards each new hit with the time constant
  `converge_seconds`, by ratio, so sweeping the aim from a near wall to
  the far range takes as long as the reverse and never jerks the camera;
  0 follows the hit at once.
  `hide_subject_metres` hides the subject when a wall pulls the camera
  closer than that to its pivot: the camera then sees only the scene's
  layer, without the subject's meshes or any hidden region, and the pose
  reports `inside_subject`. 0 never hides it.
  `fallback` says what it does when a surface blocks its offset:
  `{"kind": "pull_in"}` only pulls in, and `{"kind": "spots", ...}` moves
  it to other spots round the eye (below).
- `orbit` circles a `center` at `distance`, from `yaw_degrees` (0 looks
  towards -Z, 90 towards -X, as capture shots) and `pitch_degrees` above,
  within `pitch_limits_degrees`. With `follows_view` it turns with the
  subject. The centre is the subject raised by `height`
  (`{"kind": "subject", "height": 1}`), a fixed `point`, a point that turns
  with the subject's facing (`{"kind": "facing", "offset": [0, 1.2, 0]}`,
  right, up and back from its origin, turned by its look's yaw), or an eye
  point as a first-person rig places one (`{"kind": "eye", "eye": {"kind":
  "joint", "joint": "hand_r", "when_missing": "subject_eye"}}`).
  `framing_offset` moves the camera and its look to the right by that
  share of the distance, so the centre sits off to one side.
  `pull_in` is `{"kind": "none"}` or `{"kind": "sphere", "radius": 0.15}`,
  which casts a sphere from the centre and stops the camera before what
  blocks cameras. `CameraRequest::Orbit(OrbitView { yaw_degrees,
  pitch_degrees, distance })` shows the active orbit rig from other
  angles, as a drag round a character does, with the distance kept within
  `distance_limits_metres` and the pitch within its limits; a rig that is
  not an orbit refuses it, and a change of rig drops it. A capture shot's
  `rig_orbit` does the same for its `rig`. The view's `center_offset`
  moves the rig's centre right, up and back in the subject's facing frame,
  such as `[0, 0.9, 0]` for a point 0.9 m above a centre at the feet.
- `fov` gives the vertical field of view in degrees for the `default`,
  `aim` and `zoom` modes, and `blend_seconds`, how long a change of mode or
  rig takes. A rig switch blends from the field of view in sight.

A shoulder rig's fallback spots are a list of named offsets, each with an
`aim_offset` and a score `bonus`, such as Groundsector's left shoulder,
straight behind, swung out to either side and raised overhead:

```json
"fallback": {
  "kind": "spots",
  "spots": [
    {"id": "left", "offset": [-0.62, 0.2, 2.3], "aim_offset": [-0.6, 0.12, 1.5], "bonus": 0.0},
    {"id": "swing_left", "offset": [-2.187, 0.2, 0.944], "aim_offset": [-1.548, 0.12, 0.462], "bonus": 0.0},
    {"id": "overhead_left", "offset": [-0.496, 1.05, 0.08], "aim_offset": [-0.48, 0.97, 0.08], "bonus": 0.0}
  ],
  "own_bonus": 0.1,
  "stay_bonus": 0.05,
  "inside_metres": 0.45,
  "framing_axis": [0.0, 0.5, 1.0],
  "framing_weight": 0.5,
  "move_seconds": 0.2
}
```

While the whole of the rig's own offset is clear, the camera stays there
and casts nothing more. Otherwise the own offset and every spot are cast
with the probe sphere and scored: the distance kept, from -1 at the eye
through 0 at `inside_metres` (inside the subject's body) to 1 at the own
offset's full length; plus `framing_weight` times the dot product of the
spot's direction with `framing_axis`, from 0 to 1; plus the spot's `bonus`,
`own_bonus` for the own offset and `stay_bonus` for the place in use. The
highest score wins, and the earlier place on a tie. A change of place keeps
the camera where it was and swings off the difference with the time
constant `move_seconds`, while surfaces still pull it in at once. Spot IDs
are stable IDs used once, and each offset reaches at least 5 cm.
`CameraRuntime::shoulder_spot` names the spot in use. An open frame costs
two casts (the offset and the aim); a blocked frame costs one per spot
more. Against 64 boxes in a release build that is about 1.1 µs open and
5.1 µs in a corner with Groundsector's eight spots.

`lenses` draw a second camera into an image: `view` is the active camera
(an optic) or a scene object's centre and facing (a security camera or a
mirror), `fov_degrees` narrowed by `magnification`, `near_clip`,
`target_size` in pixels (16 to 4096 a side), `display` an `overlay` in the
middle of the screen, `screen_fraction` of its shorter side across, or a
scene `object` whose faces show the image, and `shown` `always` or only in
one `fov_mode`. An overlay's `eyepiece` is `{"kind": "square"}`, the bare
picture, or `{"kind": "round", "surround_color": [0, 0, 0], "reticle":
{"kind": "image", "path": "textures/reticle.png"}}`: a round picture with
the rest of the screen covered in the surround colour, and a PNG from the
assets folder stretched over it (`{"kind": "none"}` for no reticle; a
reticle that fails to load is reported). `CameraRequest::LensMagnification
{ lens, magnification }` sets a lens's magnification at run time, from 1
to 100, such as for the optic the subject holds; an unknown lens or a
value out of range is refused, and a profile reload goes back to each
lens's own. Lenses do not yet reflect like a mirror: an object lens
looks along the object's facing.

`steelgum::camera` owns the kind and the maths, with no Bevy. Loading a
profile checks, with a JSON Pointer per problem, that rig and lens IDs are
stable IDs used once, the default rig exists, pitch limits are within ±89°
and in order, an orbit's pitch is within its limits, `converge_metres` is
in order, hidden regions are stable IDs (at most 8 in all, and at most 8
different sets of hidden joints) and lens images are a valid size: for
instance `/rigs/1/view/pitch_limits_degrees`. `CameraRuntime::solve`
places the camera from two plain values and a `CollisionProbe`,
deterministically for a given time step:

- `SubjectPose { origin, eye }`: where the subject is, in world space.
- `CameraInput { rig, look_degrees, mode }`: the rig to view through,
  where the subject looks as yaw and pitch, and the view mode (default,
  aim or zoom). It serialises as
  `{"rig": "shoulder", "look_degrees": [30.0, -5.0], "mode": "aim"}`.

The runtime holds only smoothing: the field of view and aim blends
(`Blend`, a state machine of settled or blending) and the shoulder
camera's eased distance, spot, swing and converge distance, each heading
for what the input asks. `settle` finishes them all, as a capture shot
starts.
`BoxProbe` casts against boxes. `BoxProbe::camera_blockers` is the one
place that reads which scene objects stop a camera, where the scene's
logic has them: every object that blocks the `camera` collision layer
now, as `Logic::blocks` reports it. `hidden::Skin::kept_triangles` trims a
skinned mesh.

Steelgum is networked from the start, with dedicated servers for up to
100 players. Cameras run on each client and are not replicated, but they
are network-ready: a client solves its camera from a predicted or
interpolated subject pose and a camera input, both of which serialise, so
nothing in the camera depends on the authoritative simulation's private
state. Whatever the camera input carries that gameplay reads, such as the
active rig and an aim mode that narrows spread, is published as declared
state (`camera.rig`, `camera.fov_mode`) rather than held only in the
camera, so the simulation and its replication read it from there. The
networking itself is not built.

`steelgum_bevy::runner::CameraPlugin` drives it. The runner adds it to
every game. A bundled game played in a project without a profile, such as
a starter project, ships its own with `GameSetup::default_camera` (the
door game embeds `examples/door-game/camera.json`); the project's
profile replaces it. With neither the plugin does nothing, and the game
keeps its own camera. With a profile:

- The runner spawns the camera, marked `RigCamera`, and places it each
  frame in `PostUpdate` (`CameraSystems`, before transforms propagate and
  before state is published) from the one top-level entity marked
  `CameraSubject { eye_height, look, joints, points }`. Its `Transform` gives the
  origin. `look` is `SubjectLook::Facing` (along the transform's forward
  axis, as for `Subject`) or `SubjectLook::Degrees([yaw, pitch])`, for a
  body that does not turn with its look. A joint eye is the named `Name`
  entity below the subject (`JointSearch::Subject`) or below another
  entity (`JointSearch::Under(body)`), such as a posed model kept apart
  from the subject's box, one frame behind. `points` holds named world
  positions the game or an engine module supplies each frame for
  `subject_point` eyes and centres. On a `Character`, the
  character runner sets `eye_height` and `look` from the motor each tick
  while it is not suspended.
  An orbit round a fixed point needs no subject.
- The game switches with `CameraRequest::UseRig(id)` and
  `CameraRequest::UseMode(FovMode::Aim)` messages, which change the
  camera input, and reads `Res<ActiveCamera>`: `rig()`, `mode()`, the
  whole `input()` and this frame's `pose()`. The input's look follows the
  subject's transform each frame. An unknown rig is logged and refused.
- The runner publishes `camera.rig`, `camera.fov_mode`, `camera.eye`
  (`subject`, `joint`, `midpoint`, `subject_point`, `missing` or `mount`) and `camera.inside_subject` (the
  camera is pulled inside the subject's body) as declared state, so
  playtests, captures and the HUD can read them.
- A capture shot's `rig` shows the shot through that rig while the shot is
  placed, settled at once on its first frame; a shot without one shows the
  default rig. The capture interface lists the profile's rigs as `rigs`.
- Meshes the game marks `CameraRegion("head")` move to the region's
  render layer, from layer 40, which every camera sees except a rig that
  hides the region. A skinned mesh marked `SubjectMesh` gets one trimmed
  twin per set of hidden joints, on a layer only those rigs see, while the
  full mesh moves to a layer every other camera sees. The runner adds the
  region and full-body layers to the sun's layers, so the hidden parts keep
  their shadows.
- A shoulder rig casts against the game's `CameraCollision` resource when
  it inserts one (for example a physics world), otherwise against the
  scene's camera blockers (`BoxProbe::camera_blockers`).
- The rig camera and the lens cameras draw out to the displayed scene's
  `rendering.scenes` `far_clip` (`steelgum::rendering::game_far_clip`),
  or `DEFAULT_FAR_CLIP` (1,000 m) for a scene without one, and follow it
  when the game displays another scene. Near planes come from the rig and
  the lens. A game never sets the camera's projection.
- Runs that draw frames give each lens a camera drawing into an image,
  active only while its lens is shown, seeing what a camera that hides
  nothing sees. An overlay lens is a sprite on 2D layer 29.
- An edited profile reloads live and keeps the active rig and mode while
  the profile still has the rig; layers of meshes already marked and lens
  cameras keep their first setup until the game restarts.

Editing goes through `steelgum_edit_document`, as every data document;
the editor has no camera preview yet.

## Desktop UI

The native editor keeps colour, spacing, typography, radii, and control sizes
in `apps/steelgum-gpui/src/ui/tokens.rs`. The shared controls own their
appearance and receive the feature's state and actions. Toolbar and sidebar
icons use the same Tabler SVG renderer and logical size. The navigation
sidebar uses shared controls for section headers, lists, rows, commands,
headings, and captions. Child rows share a marker gutter for bullets and
creation plus icons, with labels aligned after the marker. One section can
be expanded at a time, including Settings. Sidebar section hover help uses
the viewport footer.
Single-line editing fields share a blinking caret, pointer and keyboard
selection, double-click word selection, word-wise navigation and deletion,
native text composition, and standard clipboard shortcuts. The search clear
control uses a separate hit target and returns focus to the search field.

Use the offscreen UI kit test to review button variants, selection,
properties, and search together. Hygiene checks for inline colours and
direct SVG rendering in editor UI. Game scene colours and renderer materials
remain in game data and rendering code.

### Setup check

Every part of Steelgum guides a new developer through what it needs. The
editor checks its dependencies on a background task at launch, so the
window opens at once. `dependencies::launch::LaunchCheck`, a state machine
with no GPUI types, decides when the problems window shows: at launch only
when a required dependency, or an optional one the open project uses, has a
problem; after **Check again** while the window is open; and never for an
optional dependency the person dismissed with "Don't show again until it's
needed". The window lists each problem with what it is for, the minimum
version and why, and the install commands for this system with Copy
buttons, plus **Set path…** for a copy installed elsewhere. **Settings →
Setup** shows every dependency's status at any time. The `setup.*` editor
commands, the `setup` block of `steelgum_status` and
`steelgum --check-setup` reach the same check.

Required dependencies stop the editor working: Git, because projects are
Git repositories, and the GPU driver. The rest are optional and named by
the features that need them: rustup and the pinned toolchain to build and
play games, ALSA on Linux to build games with sound, and Blender for asset
recipes. sccache, the shared compile cache, is recommended for an editor run
from a source build and only counts when Cargo uses it as its
`rustc-wrapper`. A project with a runner uses the build features. A dismissed
dependency still names itself when its feature runs: a game build that
cannot start Cargo, a Git read that cannot start Git and a render whose
renderer cannot start each report the dependency, its install steps and
the Setup page instead of a bare "command not found".

### Editor work queue

- Exercise native text composition in live X11, Wayland, and Windows sessions.
- Let projects register scene roles and validate their bindings in Properties.
  Groundsector's training target currently relies on fixed object IDs. Editing
  a binding in the inspector would let authors move, replace, or duplicate
  targets and see broken references before Play.
- Preview audio files in Assets, and audition a sound bank event, at a
  scene position for a spatial one. Sound banks are engine data now, but
  the editor has no audio output, so authors play the game to hear an
  event's clips, pitch range and distance.
- Preview game camera presets and model mounts in the viewport. Groundsector's
  sight alignment currently takes an edit-build-play cycle because the editor
  shows authored boxes and an orbit camera. Previewing a preset would let an
  author check the sight pose without launching the game.
- Add a distance ruler and editable world-space labels. The floor grid
  gives authors a scale reference. A ruler and labels would let them check
  exact distances between objects and annotate stations while moving targets.

## Game FPS overlay

Bevy runners can add the optional `steelgum-bevy` crate and register
`steelgum_bevy::FpsOverlayPlugin` after Bevy's default plugins. Groundsector
enables it in its game window. It reports the game's frame rate from Bevy's
frame-time diagnostics, independently of the editor viewport. The overlay
targets the primary window and reserves render layer 31 and camera order 100.

```rust
app.add_plugins(steelgum_bevy::FpsOverlayPlugin);
```

## Environment and game controls

A scene's own lighting lives in its `environment` block (see
[Scene environment and lights](#scene-environment-and-lights)). A scene may
also declare a `day_cycle` in its entry under `rendering.scenes`, which
`steelgum::environment::resolve` applies over the scene's lighting.
The plain Rust model evaluates the game clock and interpolates lighting
across midnight. Keyframes specify hour, sun azimuth and elevation, sky and
sun RGB, ambient brightness, and sun illuminance. The Bevy adapter consumes
the evaluated environment. Groundsector resets the game clock to the
authored start hour on a scene transition and pauses it with the game.

The **Environment** panel scrubs a temporary preview clock. Save Cycle
writes a validated edit to the project manifest and records it for Undo.
Weather can later supply fog and cloud cover alongside the time-of-day
evaluation. An overcast preset should be usable with any hour.

Games can declare numeric `game_settings` with an ID, label, unit, minimum,
maximum and default. Steelgum edits those values in **Settings → Game
Settings**. The game decides when and how to apply them. **Play Session →
Live State** presents scalar values the runner publishes through its existing
HUD telemetry channel.

Games declare named input actions with default key and mouse bindings in an
`input` section, and read actions instead of keys. Players rebind them in a
settings file outside the project. See [Input actions](input-actions.md).

### Viewport renderer

Bevy is the editor viewport's only renderer. It draws the authored scene with
the editor camera and evaluated environment. Steelgum owns navigation, object
picking, and the camera's position, rotation, projection, and clip planes.
The camera uses a right-handed world with local −Z forward and +Y up. Bevy
translates the camera into Bevy components and publishes a GPU texture to
GPUI. Bevy provides geometry editing, capture, grids, and shadows.

**Settings → Debug → Export scene as GLB…** writes the displayed scene and
camera as an interchange asset for testing in other tools.

### Fixed-pose preview models

In a scene's `rendering.scenes` entry (the scene named by its UUID),
`preview_models` binds preview model files to authored objects. An entry
lists its `asset`, the UUID the preview model file stores, and its
`objects` by UUID. `rendering.editor_only_objects` and the enclosure grid
and camera anchor name objects by UUID too.
Its optional `anchor` places the model origin relative to each object's center
as fractions of the object's size. The default is bottom center
(`[0, -0.5, 0]`). The model keeps its authored scale and the box supplies
picking, selection, and editing bounds.

An asset is a baked preview model `.json` or a `.glb` or `.gltf` file,
named by file UUID: the preview model stores its own, and a glTF file
keeps it in its `.uid` sidecar. `ProjectFiles` turns the UUID into the
file, and `ModelFormat::of` decides the format by that file's extension,
refusing any other. `steelgum_model::static_model::read` is the one reader: a
preview model gives its indexed triangles with positions, normals, linear
vertex colours, roughness and metallic values, and optionally UV sets,
tangents and a full `material` with textures, each image named by file
UUID (`{"kind": "asset", "file": UUID}`); a glTF file gives its meshes
at rest with their glTF materials and textures. `SceneModels::load(world,
root, profile, &files, unlit)` (`steelgum-bevy`) turns them into Bevy
meshes through the preview material chain below, each asset once, and
`SceneModels::get(object.uuid)` gives an object's model.

The editor viewport and the game runner both draw from `SceneModels`, and
`bound_model_transform` places a model for all three of the viewport, the
Asset Studio's renders and the runner: the origin sits at the anchor in
the object's own axes, and the model turns with the object. In the
viewport, the objects of an asset that cannot be read draw as boxes, so
the author can keep working; the log and a notice over the view name
those objects, the file and the reason. The runner checks every binding before the game builds: a bound
object missing from its scene, or a model that cannot be read, stops the
run with the scene, the file and the reason, as a bad surface material
does. A rules-only playtest checks that each bound object is in its
scene but, as with textures and sound clips, needs no model file.

In a running game, each time a scene box (`SceneMesh`) of the displayed
scene is spawned or drawn again, `runner/scene_models.rs` removes the box's
mesh and gives it the model as a `BoundModelRoot` child, with the box's
scale undone so the model keeps its authored size. The box entity stays:
movers move it, its transform keeps the object's place and size, and
colliders and playtests read the scene data, so collision and routes do
not change. The model's parts take the box's render layers, so a camera
region on the box, such as a first-person rig hiding the body, hides the
model too. Trimmed subject twins come only from skinned `SubjectMesh`
entities, which a bound model is not. A lens that shows its image on a
bound object is refused at start with the lens, the object and the model,
because a lens screen draws on the box. A game draws its scene boxes with `scene_mesh` and needs no
code for props. Bound models are drawn lit. Live reload follows scene and
material edits, so a moved or resized bound object updates in place, but
a re-baked model file or an edited binding in `steelgum.json` needs a
restart (see Tool requests). The door game shows it with data alone: the
repository's `steelgum.json` binds `examples/door-game/models/lever.preview.json`
to the `lever` object, and a capture from beside the lever shows the
model in place of the box. Groundsector bakes its
Training Lane soldier uniforms, gear, and initial poses from the running game's
mesh and pose code, and keeps animation and hit reactions in the game.

A Play overlay for joint, hit and
collision bounds would help diagnose mannequin contacts and traversal clearance.
Keep drill layout in the scene editor. Revisit live actor placement and drill
reset once the game has several repeatable drills that need them.
Groundsector's cover drill stores its gameplay preset in object IDs and
exposes per-panel resistance through Game Settings. An editable gameplay
property on the selected object would let designers change cover behavior
and inspect its override directly in the scene.
The Field presentation bay also needs editor controls for surface material
bindings, local light fixtures and spatial audio placement. Static model
preview assets can show the shared geometry while these game-runner effects
are reviewed in Play.
Groundsector's imported Training Lane assets also have separate vertex-colour
preview meshes. A binding can now name the `.glb` itself, which the
viewport and the runner both draw with its textures, so the preview copies
can go once a binding can turn a model (see Tool requests).

### Skeletal animation

`steelgum::animation` is the engine's one animation path, for any game and
any skeleton. It has no renderer dependency.

- A `Skeleton` lists joints parent before child, each with a name, a parent
  and a rest transform relative to the parent, as a glTF skin defines them.
  `steelgum-model` builds one from a GLB's skins; nodes above the root
  joints fold into the root joints' rest transforms.
- A `Clip` holds keyframe curves of local transforms by joint name, an
  optional root motion track and optional attachment tracks. Sampling it at
  a time gives a `Pose`: one local transform per joint, the root transform
  and the placed attachments.
- `Skeleton::world` turns a pose into joint world matrices.
  `skinning_matrices` multiplies them by a mesh's inverse bind matrices,
  matched by joint name, so every skinned asset made on the same skeleton
  shares one pose. Renders, tools and the animation viewer all use this
  path.

Decisions:

1. **Clips are stored in local space**, relative to the parent joint, as glTF
   animations are. A future blending, layering and inverse kinematics system
   works on local transforms, and glTF clips need no conversion.
2. **Root motion is a separate track**: the root's translation and rotation,
   such as yaw. Joints and attachments are relative to it, so a viewer can
   play a clip on the spot (`Pose::in_place`) or with travel.
3. **Attachments are stored relative to a parent joint**, or to the root
   when they have none: an asset path and a transform curve. A rigid grip
   offset is a single key.
4. **Games produce clips through the engine.** A game that solves poses in
   world space, as procedural rigs do, passes each frame to `ClipBuilder` by
   joint name, posed at the origin, with its travel as `root` and its
   attachments either relative to a joint or in the character's own space.
   The builder converts to local space and checks every name. Joints a frame
   leaves out hold their rest pose under their parent.
5. **Clip files are versioned JSON** (`NAME.clip.json`, the registered kind
   `steelgum.animation-clip`, version 2), naming the skeleton's GLB. Each
   clip file keeps its own `uuid`. Loading checks the header, key order and
   every joint against the skeleton; an older clip names
   `steelgum --upgrade-project`. Clips also load
   straight from a GLB's animations; cubic spline curves are resampled to
   linear keys at 60 per second. A 31-frame, 53-joint clip is about 300 KB as
   JSON. Writing clips as glTF animations, or a binary form, is a follow-up the
   format's version field leaves room for.
6. **Ground and contact checks use skinned geometry**, not joint positions:
   foot joints commonly sit several centimetres above or below the sole.

**Animation strips.** `steelgum_animation_strip` and its CLI share one
operation in the desktop app's `studio::animation`. The MCP server checks the request and measures the
motion, and one render process draws every frame, as `steelgum_render`
does. Both build the same plan from the request and skin each frame when
it is needed. Contact and slide measurement is a Bevy-free part of
`steelgum-model` (`motion`): a joint's height comes from the lowest vertex
it and the joints below it move (decision 6), and slide is the joint's
horizontal travel while in contact, at 60 samples per second with root
motion. The Asset Studio poses through the same `Plan` live (below), so
there is one animation path.

**The Asset Studio and live views.** The editor has one live renderer: a
render thread (`viewport::bevy::worker::Worker`) that owns one `Painter`
and draws into a texture on GPUI's own wgpu device, which the canvas
samples without a copy. A newer request replaces a waiting one, so input
never queues behind a slow frame. `viewport::bevy::host::Host` builds the
windowless Bevy app every painter draws with: the shared device, the target
texture, one camera and the system that publishes each rendered texture.
Two painters use it. The scene `Renderer` draws a `View` of a scene review.
The studio painter draws a `StudioView`: an
`Arc<studio::live::LiveSubject>`, a `Staging` (time, travel, overlays,
marked joint, clearance gap) and the render quality, from an
`OrbitCamera` its surface owns. Each live view has its own worker and
Bevy app; Bevy's process-wide logger is installed by the first host only.

The studio subject is posed on the CPU on the render thread, not played as
an image sequence. `LiveSubject::load` (run in the background when the
look, clip or followed joints change) binds the base and its layers with
the posed renders' `Rig`, or plays a clip through the strip's `Plan`, and
loads the look's attachments. For each frame `LiveSubject::frame` skins
every asset, places clip and look attachments (the joint's world matrix
times the attachment's offset), colours clearance with
`steelgum_model::clearance` (every layer against the base, red through and
amber within the gap) and decorates with `Plan::decorate`, the same ground,
skeleton, trail and contact overlays strips draw. The painter respawns the
geometry only when the subject or staging changed; camera moves render
again with the same meshes. Posed parts keep their UV sets, tangents and
glTF material, so the live view shows the model's textures, as posed
renders, strips and thumbnails do (see below).

**Preview materials.** One chain draws every preview's materials:

1. `steelgum-model` reads each glTF material in full (base colour,
   metallic-roughness, normal, occlusion and emissive slots with their UV
   set, sampler and `KHR_texture_transform`, alpha mode and cutoff,
   double-sided, `KHR_materials_unlit` and emissive strength), every
   `TEXCOORD` set and `TANGENT`. When a normal-mapped primitive has no
   tangents it generates MikkTSpace ones, as glTF asks. Images stay encoded
   until a renderer asks; a missing external image fails the load and an
   image that is not a decodable PNG or JPEG fails its decode, both naming
   the image. CPU skinning keeps the UVs and turns the tangents.
2. A posed part carries a renderer-free `steelgum::rendering::material::
   PbrMaterial` whose texture slots name their image as a glTF file and
   index (`ImageRef::Gltf`), an image file (`ImageRef::File`) or, in a
   project's preview model, an image file by UUID (`ImageRef::Asset`). The
   material colour stays in the vertex colours, so clearance colouring
   still replaces it.
3. `steelgum_bevy::scene::standard_material` is the one function that turns
   a `PbrMaterial` into a Bevy `StandardMaterial`, after
   `SlotImages::resolve` finds an image for each slot. Bevy's material reads
   UV sets 0 and 1 and applies one UV transform, so a texture on another
   set, or transforms that differ within a material, are errors.
   `PreviewMaterials` makes each distinct material and image once per
   Bevy world and reads pixels with `steelgum-model`'s `ImageReader`. Surface materials (`SurfaceMaterials`) and flat-coloured
   objects go through the same builder.

Isolated renders draw a glTF asset in its rest pose through this chain
rather than Bevy's glTF loader, so an asset, a posed asset, a strip frame
and the live view are drawn alike.

**Studio lighting.** `studio::render::studio_lighting` lights isolated
renders, strips, thumbnails and the live view the same way: a key light
high on the left, a fill low on the right and a rim behind the subject,
all following the camera without shadows, plus a hemispherical gradient
environment (pale sky, neutral horizon, darker ground) in place of flat
ambient light, so metal and gloss have something to reflect.

`OrbitCamera` is Bevy-free: its yaw and pitch are `steelgum_render`'s
orbit angles, and framing uses the render's own fit. A new subject opens at
`DEFAULT_YAW`, which faces a glTF model's +Z front. The convention is
recorded once, in [Agent interface](agent-interface.md#isolated-renders).
It converts a camera from the agent activity log back to
the same orbit, including straight-down orthographic views, which is how
an agent's render opens in the studio at exactly its camera.

A look the person builds is data: `steelgum.asset-look` documents
(`steelgum::look`), saved and opened through the document kind registry,
so agents author the same files with `steelgum_edit_document`.

Clip timing (seconds, frame rate) and travel (root motion or on the spot)
belong to the engine. Parameters a game declares for its own clips are
separate and will come with the runner's clip export contract.

### Procedural animation

Porting item 11 moves body posing out of games and into
`steelgum::animation`, so an agent tunes gait, stances and postures as
data. It is Bevy-free and genre-neutral: a body walks, crouches, crawls and
holds still; nothing in it knows about weapons or soldiers.

- **Figure.** `figure::Figure` is a neutral biped of 17 points (pelvis,
  spine, chest, neck, head, shoulders, elbows, wrists, hips, knees, ankles)
  in the character's space: it faces -Z, +X is its right, its left side is
  at -X. Segments join the points; their rest lengths come from the
  profile's rest figure, the one source of limb length.
- **IK.** `ik::bend` is two-bone inverse kinematics toward a pole.
  `ik::plant` places an ankle and rolls the foot from heel to toe within
  the profile's flex limits. `ik::conform` fits a posed figure's feet to
  uneven ground from any height function: it drops the body to the lower
  foot and re-bends both legs.
- **Locomotion.** A `steelgum.locomotion-profile` holds the rest figure, a
  gait per character stance (`stride` for upright gaits, `crawl` for
  prone), named postures, a posture per motion phase (airborne, climbing,
  vaulting) and the blend time between them. Speed-dependent values are
  `[speed, value]` tables. `Locomotion::advance` takes a
  `LocomotionInput`, built from the character motor with
  `LocomotionInput::from_motor` (velocity, facing, stance, phase, head
  look), and returns the posed figure. The cycle advances by ground
  distance, so a planted foot slides back at exactly ground speed. A change
  of stance or phase blends from the last shown figure over
  `blend_seconds`, so a stance change never jumps.
  `locomotion::check_character` checks a profile against the character
  profile it animates: every stance has a gait.
- **Retargeting.** A `steelgum.rig-map` anchors each figure point on one or
  more skeleton joints and names a driver for each posed joint: a segment,
  a blend of two segments about a pivot point, a collarbone or a foot.
  `RigSolver::new` checks the map against a skeleton (unknown joints are
  reported at their JSON Pointer; the skeleton must face -Z). It builds the
  rest figure from the skeleton's rest pose, so one profile animates any
  skeleton its map fits. `RigSolver::pose` gives the skeleton's local pose;
  undriven joints, such as fingers, keep their rest pose under their
  parent.
- **Holds.** A `steelgum.hold-frames` document says where each item is
  held, in the item's model space (+X right, +Y up, -Z ahead): the primary
  and support hands' palm frames and the grasp each takes, an optional
  brace point, the sight point and points digits rest on, such as a
  trigger. A `steelgum.hold-profile` says how one body holds anything: its
  primary side, hand size, named grasps (a curl per digit), where its eye
  sits, and hold styles, the posture presets for a held item (shoulder
  lift, lean, blade turn, brace point on the shoulder, cheek weld and
  sight relief, the ready carry and elbow poles). A style's `lean` is the
  value to tune when the torso looks too upright or leans back at the aim;
  the tests keep the body's balance point over its feet. `hold::hold` changes a
  posed figure to aim or carry an item, and returns the item's placement
  and a `retarget::Detail`: each hand's frame, digit curls and contacts,
  and the face's direction.
- **Hands.** Rig map version 2 adds `hand`, `forearm` and `finger`
  drivers. A held hand turns to its item frame, its forearm takes `twist`
  of that roll, its digits curl by their grasp, and a digit with a
  contact reaches for it, tip first. A finger's knuckles hinge about the
  hand's bend axis within the hold profile's `reach.bend_degrees`, and its
  base swings sideways at most `reach.spread_degrees`; a thumb's saddle
  base turns freely, at most `reach.step_degrees` a pass. A free hand stays rigid with its
  forearm. `RigSolver::pose(figure, feet, detail)` takes the detail;
  `Detail::open()` is free hands with straight digits.
- **Bakes.** `locomotion::bake` bakes a steady gait (stance, speed,
  heading, cycles, frame rate) or a held posture into a `Clip` with root
  motion, optionally holding an item, whose model rides along as an
  attachment. `steelgum_render` and `steelgum_animation_strip` accept it as a
  clip source `{"locomotion": {"profile", "rig_map", "bake", "hold"}}`, so agents
  and the Asset Studio view procedural motion through the same path as any
  clip.

Cost, measured in release on a 53-joint skeleton
(`cargo test -p steelgum --release --lib measure_locomotion_cost --
--ignored --nocapture`): advancing and posing the figure takes about 2 µs
a character and the rig solve about 5 to 8 µs, so one character costs
about 10 µs a frame and 100 cost about 0.8 ms a frame on one core.

Not yet built: the runner plugin that advances `Locomotion` for every
character each frame.

### Bevy upgrades

On a Bevy upgrade, update the pinned Bevy versions, `steelgum-bevy`, and
GPUI/WGPU interop as a coordinated change. Run the headless scene and game
tests, build and link the desktop app, and exercise camera navigation,
picking, texture presentation and capture in the native viewport.
